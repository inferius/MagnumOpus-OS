//! Klientska knihovna: relace ([`Net`]) a sockety nad kanaly sluzby `netd`.
//!
//! Kazdy typ drzi jeden kanal sdileny pres [`mux::Mux`]: typy jsou `Send +
//! Sync`, metody berou `&self` a na jednom kanalu muze cekat vic vlaken
//! najednou (odpovedi se paruji podle cisla dotazu). Spojeni TCP lze cist
//! z jednoho vlakna a zapisovat z druheho (`try_clone`). Dlouhe operace
//! (connect, resolve, accept, recv) jde zrusit tokenem [`CancelToken`].

mod mux;

use alloc::sync::Arc;
use alloc::vec::Vec;
use core::net::{IpAddr, SocketAddr};
use core::sync::atomic::{AtomicU64, Ordering};
use core::time::Duration;

use abi::time::WallTime;
use libos::{Channel, Error, Handle, Message, Result};

pub use mux::CancelToken;
use mux::{Mux, Wait};

use crate::fw::{AppStats, AuditRecord};
use crate::idl::{self, FromClient as Req};
use crate::msg::{self, NO_DEADLINE};
use crate::{Buffers, Info, MAX_DATAGRAM, MAX_IO, Policy, ntp, op};

/// Termin operace: absolutni cas monotonnich hodin jadra v ns.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Deadline(pub u64);

impl Deadline {
    /// Bez limitu.
    pub const NONE: Self = Self(NO_DEADLINE);
    /// Jen zkusit (necekat).
    pub const TRY: Self = Self(msg::TRY);

    /// Za `t` od ted (`None` = bez limitu).
    pub fn after(t: Option<Duration>) -> Self {
        Self(msg::deadline_after(libos::time::now(), t))
    }
}

/// Pripravenost socketu: event, na kterem sluzba nastavuje bity
/// [`crate::ready`] (cteni, zapis, konec, chyba). Pro neblokujici smycky
/// a backend mio: `handle()` se zaregistruje na portu (`Port::wait_async`
/// s maskou podle zajmu), po udalosti se operace zkusi s [`Deadline::TRY`]
/// (`SHOULD_WAIT` = uz neni pripraveny) a registrace se obnovi. Stav je
/// urovnovy, takze bit nastaveny pri registraci se ohlasi hned.
pub struct Readiness(libos::Event);

impl Readiness {
    pub fn handle(&self) -> &Handle {
        self.0.handle()
    }

    /// Pocka, az bude nastaveny nektery z bitu `mask`, nejvys do
    /// `deadline`; vraci vsechny bity (`TIMED_OUT` po terminu).
    pub fn wait(&self, mask: libos::Signals, deadline: Deadline) -> Result<libos::Signals> {
        let d = if deadline == Deadline::NONE { None } else { Some(deadline.0) };
        libos::wait_one(self.handle(), mask, d)
    }

    /// Bity prave ted (bez cekani).
    pub fn current(&self) -> libos::Signals {
        match libos::wait_one(self.handle(), crate::ready::ALL, Some(0)) {
            Ok(s) => libos::Signals(s.0 & crate::ready::ALL.0),
            Err(_) => libos::Signals::NONE,
        }
    }
}

/// Kontrola handlu v odpovedi (druh a prava podle `netproto.idl`).
fn check(h: &Handle, kind: u32, rights: u32) -> bool {
    libos::sys::handle_matches(h.raw(), kind, rights)
}

/// Dekodovani odpovedi vygenerovanym typem `idl::<Typ>`.
macro_rules! reply {
    ($t:ident, $m:expr) => {{
        let m: Message = $m;
        idl::$t::decode(&m.data, m.handles, idl::VERSION, &check)
    }};
}

/// `READINESS` na kanalu socketu.
fn readiness_of(m: &Arc<Mux>) -> Result<Readiness> {
    let r = reply!(ReadinessReply, call_now(m, Req::Readiness {})?)?;
    Ok(Readiness(libos::Event::from_handle(r.event)))
}

/// Posle pozadavek (vygenerovany `idl::FromClient`) a vrati odpoved.
fn call(m: &Arc<Mux>, req: Req, deadline: Deadline, wait: Wait, cancel: Option<&CancelToken>) -> Result<Message> {
    m.call(req, deadline.0, wait, cancel)
}

/// Dotaz bez cekani na sit.
fn call_now(m: &Arc<Mux>, req: Req) -> Result<Message> {
    call(m, req, Deadline::NONE, Wait::Immediate, None)
}

/// `SOCK_ERROR`: chyba neblokujiciho pripojeni (0 = zadna).
fn sock_error_of(m: &Arc<Mux>) -> Result<Option<Error>> {
    let code = reply!(SockErrorReply, call_now(m, Req::SockError {})?)?.code;
    Ok(if code == 0 { None } else { Some(Error::from_code(i64::from(code)).unwrap_or(Error::IoError)) })
}

/// `DUP`: novy kanal ke stejnemu socketu (pro jiny proces).
fn dup_of(m: &Arc<Mux>) -> Result<Channel> {
    Ok(Channel::from_handle(reply!(DupReply, call_now(m, Req::Dup {})?)?.channel))
}

/// Relace u sluzby site (capability). Co smi, urcuji prava a omezeni,
/// se kterymi relaci vytvoril ten, kdo ji programu predal. Klon sdili
/// kanal relace.
#[derive(Clone)]
pub struct Net {
    mux: Arc<Mux>,
}

impl Net {
    pub fn new(ch: Channel) -> Self {
        Self { mux: Mux::new(ch) }
    }

    pub fn channel(&self) -> &Channel {
        self.mux.channel()
    }

    /// Kanal relace (napr. pro predani jinemu procesu). `BAD_STATE`, kdyz
    /// relaci jeste drzi klon nebo na ni bezi dotaz.
    pub fn into_channel(self) -> Result<Channel> {
        Mux::into_channel(self.mux)
    }

    /// Verze protokolu sluzby (vyhrazena operace `VERSION` rameckovani v1;
    /// starsi netd bez ni = verze 1).
    pub fn protocol_version(&self) -> Result<idl::VersionReply> {
        idl::VersionReply::decode(&call_now(&self.mux, Req::Version {})?.data)
    }

    /// Stav rozhrani (pravo `INFO`).
    pub fn info(&self) -> Result<Info> {
        Ok(reply!(InfoReply, call_now(&self.mux, Req::Info {})?)?.info.into())
    }

    /// Pocka, az ma rozhrani adresu (DHCP), nejvys `timeout`.
    pub fn wait_configured(&self, timeout: Option<Duration>) -> Result<Info> {
        let m = call(&self.mux, Req::WaitConfigured {}, Deadline::after(timeout), Wait::Op, None)?;
        Ok(reply!(WaitConfiguredReply, m)?.info.into())
    }

    /// Uzsi relace pro jiny program: prava `rights` (jen podmnozina
    /// vlastnich) a dalsi vrstva omezeni `policy`. Vyzaduje pravo `RESTRICT`.
    pub fn restrict(&self, rights: u32, policy: &Policy) -> Result<Net> {
        self.restrict_with(&crate::Restriction::new(rights, policy.clone()))
    }

    /// Uzsi relace s identitou aplikace, dotazem na uzivatele a rozpoctem
    /// (init podle manifestu aplikace).
    pub fn restrict_with(&self, r: &crate::Restriction) -> Result<Net> {
        let m = call_now(&self.mux, Req::Restrict { restriction: r.into() })?;
        Ok(Net::new(Channel::from_handle(reply!(RestrictReply, m)?.session)))
    }

    /// Zaznamy auditu firewallu od poradoveho cisla `from` (nejvys `max`).
    /// Vraci zaznamy a cislo, od ktereho cist priste. Pravo `AUDIT`.
    pub fn audit(&self, from: u64, max: u16) -> Result<(Vec<AuditRecord>, u64)> {
        let r = reply!(AuditReply, call_now(&self.mux, Req::Audit { from, max })?)?;
        Ok((r.records.into_iter().map(Into::into).collect(), r.next))
    }

    /// Aktivni profil site a provoz podle aplikaci. Pravo `AUDIT`.
    pub fn stats(&self) -> Result<(alloc::string::String, Vec<AppStats>)> {
        let r = reply!(StatsReply, call_now(&self.mux, Req::Stats {})?)?;
        Ok((r.profile, r.apps.into_iter().map(Into::into).collect()))
    }

    /// Nastavi systemove servery DNS (pravo `CONFIGURE`); prazdny seznam =
    /// zpet servery z DHCP. Plati pro vsechny relace.
    pub fn set_dns(&self, servers: &[SocketAddr]) -> Result<()> {
        let servers = servers.iter().take(idl::MAX_DNS_SERVERS).map(|s| (*s).into()).collect();
        reply!(SetDnsReply, call_now(&self.mux, Req::SetDns { servers })?).map(|_| ())
    }

    /// Preklad jmena systemovym resolverem (servery z DHCP), IPv4 i IPv6.
    pub fn resolve(&self, name: &str) -> Result<Vec<IpAddr>> {
        // Systemovy preklad muze overovat DNSSEC (vic dotazu): 15 s.
        self.resolve_with(name, 0, None, Some(Duration::from_secs(15))).map(|(a, _)| a)
    }

    /// Preklad jmena: `family` 0 = obe, 4 nebo 6; `server` = vlastni server
    /// DNS (musi ho povolit omezeni relace jako cil UDP). Vraci adresy a TTL.
    /// Jmeno neexistuje = `NOT_FOUND`.
    pub fn resolve_with(
        &self,
        name: &str,
        family: u8,
        server: Option<SocketAddr>,
        timeout: Option<Duration>,
    ) -> Result<(Vec<IpAddr>, u32)> {
        self.resolve_ctx(name, family, server, Deadline::after(timeout), None)
    }

    /// Preklad s terminem a moznosti zruseni. Systemovy preklad bez
    /// terminu ma ve sluzbe limit 30 s.
    pub fn resolve_ctx(
        &self,
        name: &str,
        family: u8,
        server: Option<SocketAddr>,
        deadline: Deadline,
        cancel: Option<&CancelToken>,
    ) -> Result<(Vec<IpAddr>, u32)> {
        let req = Req::Resolve { name: name.into(), family, server: server.map(Into::into) };
        // Vlastni server muze cekat na dotaz firewallu.
        let (wait, deadline) = if server.is_some() {
            (Wait::Gated, deadline)
        } else if deadline == Deadline::NONE {
            (Wait::Op, Deadline::after(Some(Duration::from_secs(30))))
        } else {
            (Wait::Op, deadline)
        };
        let r = reply!(ResolveReply, call(&self.mux, req, deadline, wait, cancel)?)?;
        Ok((r.addrs.into_iter().map(Into::into).collect(), r.ttl))
    }

    /// ICMP echo: vraci dobu odezvy.
    pub fn ping(&self, addr: IpAddr, seq: u16, size: u16, timeout: Duration) -> Result<Duration> {
        let req = Req::Ping { addr: addr.into(), seq, size };
        let r = reply!(PingReply, call(&self.mux, req, Deadline::after(Some(timeout)), Wait::Gated, None)?)?;
        Ok(Duration::from_nanos(r.rtt_ns))
    }

    /// Spojeni TCP (vychozi buffery).
    pub fn tcp_connect(&self, addr: SocketAddr, timeout: Option<Duration>) -> Result<TcpStream> {
        self.tcp_connect_ctx(addr, Deadline::after(timeout), Buffers::DEFAULT, None)
    }

    /// Spojeni TCP s velikosti bufferu (vetsi = vyssi propustnost na
    /// vzdalene lince; strhava se z rozpoctu relace).
    pub fn tcp_connect_with(&self, addr: SocketAddr, timeout: Option<Duration>, buffers: Buffers) -> Result<TcpStream> {
        self.tcp_connect_ctx(addr, Deadline::after(timeout), buffers, None)
    }

    /// Spojeni TCP s terminem a moznosti zruseni. Cas, kdy sluzba ceka na
    /// rozhodnuti uzivatele (firewall), se do terminu nepocita.
    pub fn tcp_connect_ctx(
        &self,
        addr: SocketAddr,
        deadline: Deadline,
        buffers: Buffers,
        cancel: Option<&CancelToken>,
    ) -> Result<TcpStream> {
        let req = Req::TcpConnect { target: addr.into(), buffers: buffers.into() };
        let r = reply!(TcpConnectReply, call(&self.mux, req, deadline, Wait::Gated, cancel)?)?;
        Ok(TcpStream::new(Channel::from_handle(r.stream), r.local.into(), addr))
    }

    /// Spojeni TCP na jmeno: prelozi ho a zkusi adresy postupne.
    pub fn tcp_connect_host(&self, host: &str, port: u16, timeout: Option<Duration>) -> Result<TcpStream> {
        let addrs = self.resolve(host)?;
        let mut last = Error::NotFound;
        for a in addrs {
            match self.tcp_connect(SocketAddr::new(a, port), timeout) {
                Ok(s) => return Ok(s),
                Err(e) => last = e,
            }
        }
        Err(last)
    }

    /// Navazani socketu TCP na mistni adresu: port je obsazeny hned
    /// (`0` = prideli sluzba, adresa z `TcpBound::local_addr`), pak
    /// `listen` nebo `connect` z nej. `ADDRESS_IN_USE`, kdyz port drzi
    /// jiny socket.
    pub fn tcp_bind_addr(&self, addr: SocketAddr) -> Result<TcpBound> {
        let r = reply!(TcpBindReply, call_now(&self.mux, Req::TcpBind { local: addr.into() })?)?;
        Ok(TcpBound { mux: Mux::new(Channel::from_handle(r.bound)) })
    }

    /// Neblokujici spojeni (`TCP_CONNECT_START`, verze 2): socket hned,
    /// pripojuje se na pozadi. Hotovo: [`TcpBound::current`] = spojeni
    /// (`READINESS` WRITABLE); chyba: [`TcpBound::sock_error`].
    pub fn tcp_connect_start(&self, addr: SocketAddr, buffers: Buffers) -> Result<TcpBound> {
        let req = Req::TcpConnectStart { target: addr.into(), buffers: buffers.into() };
        let r = reply!(TcpConnectStartReply, call_now(&self.mux, req)?)?;
        Ok(TcpBound { mux: Mux::new(Channel::from_handle(r.bound)) })
    }

    /// Naslouchani TCP na mistnim portu (`0` = prideli sluzba); `backlog`
    /// = kolik spojeni muze cekat na `accept`.
    pub fn tcp_listen(&self, port: u16, backlog: u16) -> Result<TcpListener> {
        self.tcp_listen_with(port, backlog, Buffers::DEFAULT)
    }

    /// Naslouchani s velikosti bufferu prijatych spojeni.
    pub fn tcp_listen_with(&self, port: u16, backlog: u16, buffers: Buffers) -> Result<TcpListener> {
        self.tcp_listen_addr(SocketAddr::from(([0, 0, 0, 0], port)), backlog, buffers)
    }

    /// Naslouchani na mistni adrese: `0.0.0.0` (vsechna rozhrani) nebo
    /// adresa rozhrani, jinak `ADDRESS_NOT_AVAILABLE`.
    pub fn tcp_listen_addr(&self, addr: SocketAddr, backlog: u16, buffers: Buffers) -> Result<TcpListener> {
        let req = Req::TcpListen { local: addr.into(), backlog, buffers: buffers.into() };
        let r = reply!(TcpListenReply, call_now(&self.mux, req)?)?;
        Ok(TcpListener { mux: Mux::new(Channel::from_handle(r.listener)) })
    }

    /// Socket UDP na mistnim portu (`0` = prideli sluzba).
    pub fn udp_bind(&self, port: u16) -> Result<UdpSocket> {
        self.udp_bind_with(port, Buffers::DEFAULT)
    }

    /// Socket UDP s velikosti front (nejvetsi odeslany datagram = `tx`).
    pub fn udp_bind_with(&self, port: u16, buffers: Buffers) -> Result<UdpSocket> {
        self.udp_bind_addr(SocketAddr::from(([0, 0, 0, 0], port)), buffers)
    }

    /// Socket UDP na mistni adrese (jako [`Net::tcp_listen_addr`]).
    pub fn udp_bind_addr(&self, addr: SocketAddr, buffers: Buffers) -> Result<UdpSocket> {
        let req = Req::UdpBind { local: addr.into(), buffers: buffers.into() };
        let r = reply!(UdpBindReply, call_now(&self.mux, req)?)?;
        Ok(UdpSocket { mux: Mux::new(Channel::from_handle(r.socket)) })
    }

    /// Dotaz NTP na `server`: presny cas a posun mistnich hodin. Hodiny
    /// nenastavuje - to smi jen sluzba casu (`timed`), viz `docs/cs/cas.md`.
    pub fn ntp_query(&self, server: SocketAddr, timeout: Duration) -> Result<NtpSync> {
        let sock = self.udp_bind(0)?;
        let deadline = libos::time::deadline_after(timeout);
        let mut attempt_timeout = Duration::from_secs(1);
        loop {
            let t1 = libos::time::wall().unwrap_or(WallTime::UNIX_EPOCH);
            let mono1 = libos::time::now();
            sock.send_to(&ntp::build_request(t1), server)?;
            let wait_until = libos::time::now().saturating_add(attempt_timeout.as_nanos() as u64);
            loop {
                let until = wait_until.min(deadline);
                if libos::time::now() >= until {
                    break;
                }
                let mut buf = [0u8; 128];
                match sock.recv_from_ctx(&mut buf, Deadline(until), None) {
                    Ok((n, from)) if from == server => {
                        let t4 = libos::time::wall().unwrap_or(WallTime::UNIX_EPOCH);
                        if ntp::clock_stepped(t1, t4, libos::time::now() - mono1) {
                            // Hodiny se behem mereni posunuly: novy dotaz.
                            break;
                        }
                        match ntp::parse_reply(t1, &buf[..n]) {
                            Ok(reply) => {
                                let (offset, delay) = ntp::offset_delay(t1, &reply, t4);
                                if !ntp::plausible(&ntp::Sample { offset_ns: offset, delay_ns: delay }) {
                                    continue;
                                }
                                return Ok(NtpSync {
                                    time: ntp::corrected(t4, offset),
                                    offset_ns: offset,
                                    delay_ns: delay,
                                    stratum: reply.stratum,
                                });
                            }
                            Err(Error::InvalidArgs) => continue,
                            Err(e) => return Err(e),
                        }
                    }
                    Ok(_) => continue,
                    Err(Error::TimedOut) => break,
                    Err(e) => return Err(e),
                }
            }
            if libos::time::now() >= deadline {
                return Err(Error::TimedOut);
            }
            attempt_timeout = (attempt_timeout * 2).min(Duration::from_secs(4));
        }
    }
}

/// Vysledek dotazu NTP.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NtpSync {
    /// Opraveny cas v okamziku prijeti odpovedi.
    pub time: WallTime,
    /// Posun mistnich hodin v ns (kladny = mistni hodiny jdou pozadu).
    pub offset_ns: i128,
    /// Zpozdeni cesty tam a zpet v ns.
    pub delay_ns: i128,
    pub stratum: u8,
}

/// Limit cekani v ns (`u64::MAX` = bez limitu), sdileny klony socketu
/// (jako `SO_RCVTIMEO` u socketu POSIX).
struct Timeout(AtomicU64);

impl Timeout {
    const NONE: u64 = u64::MAX;

    fn new() -> Self {
        Self(AtomicU64::new(Self::NONE))
    }

    fn set(&self, t: Option<Duration>) {
        let v = t.map_or(Self::NONE, |d| u64::try_from(d.as_nanos()).unwrap_or(Self::NONE - 1).min(Self::NONE - 1));
        self.0.store(v, Ordering::Relaxed);
    }

    fn get(&self) -> Option<Duration> {
        match self.0.load(Ordering::Relaxed) {
            Self::NONE => None,
            ns => Some(Duration::from_nanos(ns)),
        }
    }
}

struct StreamShared {
    read_timeout: Timeout,
    write_timeout: Timeout,
}

/// Spojeni TCP. Zavreni (drop posledniho klonu) spojeni ukonci; data,
/// ktera sluzba prijala, jeste dorazi (sluzba spojeni zavira postupne).
///
/// Cteni a zapis z ruznych vlaken si neprekazi (sluzba drzi na spojeni
/// zvlast rozpracovany RECV a SEND). Vic ctenaru (zapisovatelu) najednou
/// sluzba obslouzi postupne ve fronte (nejvys [`crate::DIRECTION_QUEUE`]).
pub struct TcpStream {
    mux: Arc<Mux>,
    shared: Arc<StreamShared>,
    local: SocketAddr,
    remote: SocketAddr,
}

impl TcpStream {
    fn new(ch: Channel, local: SocketAddr, remote: SocketAddr) -> Self {
        Self::with_mux(Mux::new(ch), local, remote)
    }

    fn with_mux(mux: Arc<Mux>, local: SocketAddr, remote: SocketAddr) -> Self {
        Self {
            mux,
            shared: Arc::new(StreamShared {
                read_timeout: Timeout::new(),
                write_timeout: Timeout::new(),
            }),
            local,
            remote,
        }
    }

    pub fn local_addr(&self) -> SocketAddr {
        self.local
    }

    pub fn peer_addr(&self) -> SocketAddr {
        self.remote
    }

    /// Dalsi handle na stejne spojeni (sdileny kanal a limity cekani).
    pub fn try_clone(&self) -> Result<TcpStream> {
        Ok(Self {
            mux: self.mux.clone(),
            shared: self.shared.clone(),
            local: self.local,
            remote: self.remote,
        })
    }

    /// Limit cekani na data (`None` = bez limitu). Vyprseni = `TIMED_OUT`.
    pub fn set_read_timeout(&self, t: Option<Duration>) {
        self.shared.read_timeout.set(t);
    }

    pub fn read_timeout(&self) -> Option<Duration> {
        self.shared.read_timeout.get()
    }

    /// Limit cekani na misto v odesilaci fronte.
    pub fn set_write_timeout(&self, t: Option<Duration>) {
        self.shared.write_timeout.set(t);
    }

    pub fn write_timeout(&self) -> Option<Duration> {
        self.shared.write_timeout.get()
    }

    /// Event pripravenosti spojeni (viz [`Readiness`]).
    pub fn readiness(&self) -> Result<Readiness> {
        readiness_of(&self.mux)
    }

    /// Ukonci zapis (druha strana dostane konec proudu), cteni zustava.
    pub fn shutdown_write(&self) -> Result<()> {
        reply!(ShutdownReply, call_now(&self.mux, Req::Shutdown {})?).map(|_| ())
    }

    /// Kanal spojeni.
    pub fn channel(&self) -> &Channel {
        self.mux.channel()
    }

    /// Kanal spojeni (napr. pro predani jinemu procesu). `BAD_STATE`, kdyz
    /// spojeni drzi klon nebo na nem bezi dotaz.
    pub fn into_channel(self) -> Result<Channel> {
        Mux::into_channel(self.mux)
    }

    /// Novy kanal ke stejnemu spojeni (`DUP`): pro jiny proces (`SCM_RIGHTS`,
    /// dedeni); spojeni zanikne az se zavrenim posledniho kanalu.
    pub fn dup(&self) -> Result<Channel> {
        dup_of(&self.mux)
    }

    /// Spojeni z kanalu, ktery prisel od jineho procesu.
    pub fn from_channel(ch: Channel) -> Result<Self> {
        let s = Self::new(ch, SocketAddr::from(([0, 0, 0, 0], 0)), SocketAddr::from(([0, 0, 0, 0], 0)));
        let r = reply!(AddrsReply, call_now(&s.mux, Req::Addrs {})?)?;
        Ok(Self { local: r.local.into(), remote: r.remote.into(), ..s })
    }

    /// Cteni s terminem a moznosti zruseni: pocet bajtu, 0 = konec proudu.
    pub fn recv_ctx(&self, buf: &mut [u8], deadline: Deadline, cancel: Option<&CancelToken>) -> Result<usize> {
        self.recv_flags(buf, 0, deadline, cancel)
    }

    /// Jako [`TcpStream::recv_ctx`], data ale zustanou ve fronte (C
    /// `MSG_PEEK`; sdileny socket po `DUP` je vidi kazdy kanal).
    pub fn peek_ctx(&self, buf: &mut [u8], deadline: Deadline, cancel: Option<&CancelToken>) -> Result<usize> {
        self.recv_flags(buf, op::RECV_PEEK, deadline, cancel)
    }

    fn recv_flags(&self, buf: &mut [u8], flags: u8, deadline: Deadline, cancel: Option<&CancelToken>) -> Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        let req = Req::Recv { max: buf.len().min(MAX_IO) as u32, flags };
        let b = reply!(RecvReply, call(&self.mux, req, deadline, Wait::Op, cancel)?)?.data;
        let n = b.len().min(buf.len());
        buf[..n].copy_from_slice(&b[..n]);
        Ok(n)
    }

    /// Cteni s limitem z [`TcpStream::set_read_timeout`].
    pub fn read(&self, buf: &mut [u8]) -> Result<usize> {
        self.recv_ctx(buf, Deadline::after(self.read_timeout()), None)
    }

    /// Zapis s terminem: pocet prijatych bajtu (cast, kdyz termin vyprsel
    /// po prijeti casti; nic = `TIMED_OUT`).
    pub fn send_ctx(&self, buf: &[u8], deadline: Deadline) -> Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        let req = Req::Send { data: buf[..buf.len().min(MAX_IO)].to_vec() };
        match reply!(SendReply, call(&self.mux, req, deadline, Wait::Op, None)?)?.accepted as usize {
            0 => Err(Error::TimedOut),
            n => Ok(n),
        }
    }

    /// Zapis s limitem z [`TcpStream::set_write_timeout`].
    pub fn write(&self, buf: &[u8]) -> Result<usize> {
        self.send_ctx(buf, Deadline::after(self.write_timeout()))
    }
}

impl crate::io::Read for TcpStream {
    fn read(&mut self, buf: &mut [u8]) -> Result<usize> {
        TcpStream::read(self, buf)
    }
}

impl crate::io::Write for TcpStream {
    fn write(&mut self, buf: &[u8]) -> Result<usize> {
        TcpStream::write(self, buf)
    }
}

impl crate::io::Read for &TcpStream {
    fn read(&mut self, buf: &mut [u8]) -> Result<usize> {
        TcpStream::read(self, buf)
    }
}

impl crate::io::Write for &TcpStream {
    fn write(&mut self, buf: &[u8]) -> Result<usize> {
        TcpStream::write(self, buf)
    }
}

/// Mistni adresa od sluzby (meni se s adresou rozhrani, napr. po DHCP).
fn local_addr_of(m: &Arc<Mux>) -> Result<SocketAddr> {
    Ok(reply!(LocalAddrReply, call_now(m, Req::LocalAddr {})?)?.local.into())
}

/// Navazany socket TCP (`bind` bez `listen`/`connect`): drzi port. `listen`
/// a `connect` kanal prevedou na naslouchani / spojeni (sdileji ho).
pub struct TcpBound {
    mux: Arc<Mux>,
}

/// Stav navazaneho socketu u sluzby ([`TcpBound::current`]).
pub enum BoundNow {
    /// Porad navazany.
    Bound,
    /// Jiny kanal po `DUP` ho prevedl na naslouchani.
    Listener(TcpListener),
    /// ... nebo na spojeni.
    Stream(TcpStream),
}

impl TcpBound {
    /// Co je socket ted (jiny kanal po `DUP`, napr. wineserver, ho mohl
    /// prevest); naslouchani a spojeni sdileji kanal tohoto objektu.
    pub fn current(&self) -> Result<BoundNow> {
        match reply!(KindReply, call_now(&self.mux, Req::Kind {})?)?.kind {
            idl::SockKind::Bound => Ok(BoundNow::Bound),
            idl::SockKind::Listener => Ok(BoundNow::Listener(TcpListener { mux: self.mux.clone() })),
            idl::SockKind::Stream => {
                let a = reply!(AddrsReply, call_now(&self.mux, Req::Addrs {})?)?;
                Ok(BoundNow::Stream(TcpStream::with_mux(self.mux.clone(), a.local.into(), a.remote.into())))
            }
            _ => Err(Error::BadState),
        }
    }

    /// Mistni adresa (port pridelen uz pri navazani).
    pub fn local_addr(&self) -> Result<SocketAddr> {
        local_addr_of(&self.mux)
    }

    /// Novy kanal ke stejnemu socketu (`DUP`, pro jiny proces).
    pub fn dup(&self) -> Result<Channel> {
        dup_of(&self.mux)
    }

    /// Navazany socket z kanalu od jineho procesu.
    pub fn from_channel(ch: Channel) -> Self {
        Self { mux: Mux::new(ch) }
    }

    /// Naslouchani na portu navazani.
    pub fn listen(&self, backlog: u16, buffers: Buffers) -> Result<TcpListener> {
        reply!(ListenReply, call_now(&self.mux, Req::Listen { backlog, buffers: buffers.into() })?)?;
        Ok(TcpListener { mux: self.mux.clone() })
    }

    /// Neblokujici spojeni z portu navazani (`CONNECT_START`, verze 2).
    pub fn connect_start(&self, addr: SocketAddr, buffers: Buffers) -> Result<()> {
        let req = Req::ConnectStart { target: addr.into(), buffers: buffers.into() };
        reply!(ConnectStartReply, call_now(&self.mux, req)?).map(|_| ())
    }

    /// Chyba neblokujiciho pripojeni (`SOCK_ERROR`, C `SO_ERROR`): `None` =
    /// zadna; precteni ji vynuluje.
    pub fn sock_error(&self) -> Result<Option<Error>> {
        sock_error_of(&self.mux)
    }

    /// Event pripravenosti (WRITABLE = spojeno, ERROR = pripojeni selhalo).
    pub fn readiness_start(&self) -> Result<Readiness> {
        readiness_of(&self.mux)
    }

    /// Spojeni z portu navazani (termin a zruseni jako
    /// [`Net::tcp_connect_ctx`]).
    pub fn connect_ctx(
        &self,
        addr: SocketAddr,
        deadline: Deadline,
        buffers: Buffers,
        cancel: Option<&CancelToken>,
    ) -> Result<TcpStream> {
        let req = Req::Connect { target: addr.into(), buffers: buffers.into() };
        let r = reply!(ConnectReply, call(&self.mux, req, deadline, Wait::Gated, cancel)?)?;
        Ok(TcpStream::with_mux(self.mux.clone(), r.local.into(), addr))
    }
}

/// Naslouchani TCP.
pub struct TcpListener {
    mux: Arc<Mux>,
}

impl TcpListener {
    /// Mistni adresa (pred nastavenim rozhrani 0.0.0.0:port).
    pub fn local_addr(&self) -> Result<SocketAddr> {
        local_addr_of(&self.mux)
    }

    pub fn try_clone(&self) -> Result<TcpListener> {
        Ok(Self { mux: self.mux.clone() })
    }

    /// Novy kanal ke stejnemu naslouchani (`DUP`, pro jiny proces).
    pub fn dup(&self) -> Result<Channel> {
        dup_of(&self.mux)
    }

    /// Naslouchani z kanalu od jineho procesu.
    pub fn from_channel(ch: Channel) -> Self {
        Self { mux: Mux::new(ch) }
    }

    /// Event pripravenosti (`READABLE` = ceka spojeni na `accept`).
    pub fn readiness(&self) -> Result<Readiness> {
        readiness_of(&self.mux)
    }

    /// Pocka na prichozi spojeni.
    pub fn accept(&self) -> Result<(TcpStream, SocketAddr)> {
        self.accept_ctx(Deadline::NONE, None)
    }

    pub fn accept_timeout(&self, timeout: Option<Duration>) -> Result<(TcpStream, SocketAddr)> {
        self.accept_ctx(Deadline::after(timeout), None)
    }

    /// Prijeti spojeni s terminem a moznosti zruseni.
    pub fn accept_ctx(&self, deadline: Deadline, cancel: Option<&CancelToken>) -> Result<(TcpStream, SocketAddr)> {
        let r = reply!(AcceptReply, call(&self.mux, Req::Accept {}, deadline, Wait::Op, cancel)?)?;
        let remote = r.remote.into();
        Ok((TcpStream::new(Channel::from_handle(r.stream), r.local.into(), remote), remote))
    }
}

/// Socket UDP.
pub struct UdpSocket {
    mux: Arc<Mux>,
}

impl UdpSocket {
    /// Mistni adresa (pred nastavenim rozhrani 0.0.0.0:port).
    pub fn local_addr(&self) -> Result<SocketAddr> {
        local_addr_of(&self.mux)
    }

    pub fn try_clone(&self) -> Result<UdpSocket> {
        Ok(Self { mux: self.mux.clone() })
    }

    /// Novy kanal ke stejnemu socketu (`DUP`, pro jiny proces).
    pub fn dup(&self) -> Result<Channel> {
        dup_of(&self.mux)
    }

    /// Socket z kanalu od jineho procesu.
    pub fn from_channel(ch: Channel) -> Self {
        Self { mux: Mux::new(ch) }
    }

    /// Event pripravenosti (`READABLE` = datagram, `WRITABLE` = misto).
    pub fn readiness(&self) -> Result<Readiness> {
        readiness_of(&self.mux)
    }

    /// Posle datagram (nejvys [`MAX_DATAGRAM`] bajtu).
    pub fn send_to(&self, data: &[u8], to: SocketAddr) -> Result<()> {
        if data.len() > MAX_DATAGRAM {
            return Err(Error::OutOfRange);
        }
        let req = Req::SendTo { target: to.into(), data: data.to_vec() };
        // Muze cekat na dotaz firewallu (neznamy cil) a na misto v plne
        // fronte socketu (sluzba nejvys 5 s).
        let m = call(&self.mux, req, Deadline::after(Some(Duration::from_secs(5))), Wait::Gated, None)?;
        reply!(SendToReply, m).map(|_| ())
    }

    /// Prijme datagram: (delka, odesilatel). Delsi datagram se zkrati.
    pub fn recv_from(&self, buf: &mut [u8], timeout: Option<Duration>) -> Result<(usize, SocketAddr)> {
        self.recv_from_ctx(buf, Deadline::after(timeout), None)
    }

    /// Prijeti datagramu s terminem a moznosti zruseni.
    pub fn recv_from_ctx(
        &self,
        buf: &mut [u8],
        deadline: Deadline,
        cancel: Option<&CancelToken>,
    ) -> Result<(usize, SocketAddr)> {
        let req = Req::RecvFrom { max: buf.len().min(MAX_DATAGRAM) as u32 };
        let r = reply!(RecvFromReply, call(&self.mux, req, deadline, Wait::Op, cancel)?)?;
        let n = r.data.len().min(buf.len());
        buf[..n].copy_from_slice(&r.data[..n]);
        Ok((n, r.from.into()))
    }
}
