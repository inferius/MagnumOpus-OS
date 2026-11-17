// Vygenerovano z `libs/netproto/netproto.idl` (`cargo xtask idl`); rucne neupravovat.
// Jazyk a pravidla: docs/cs/idl.md.
#![allow(clippy::all, unused_variables, unused_mut, dead_code)]

use alloc::string::String;
use alloc::vec::Vec;

use abi::{Error, Result};
use wire::{Reader, Writer};

/// Verze protokolu.
pub const VERSION: u32 = 2;
/// Nejstarsi verze, kterou strana prijme.
pub const MIN_VERSION: u32 = 1;
pub const MAX_IO: usize = 61440;
pub const MAX_DATAGRAM: usize = 65507;
pub const MAX_NAME: usize = 255;
pub const MAX_APP_ID: usize = 128;
pub const MAX_RULES: usize = 240;
pub const MAX_DNS_SERVERS: usize = 8;
pub const MAX_ADDRS: usize = 256;
pub const MAX_AUDIT: usize = 128;
pub const MAX_DETAIL: usize = 255;
pub const MAX_STATS: usize = 256;
pub const MAX_PROFILE: usize = 64;

/// Cisla operaci (`CANCEL` a `VERSION` vyhrazene v kazdem protokolu v1).
pub mod op {
    pub const INFO: u32 = 1;
    pub const WAIT_CONFIGURED: u32 = 2;
    pub const TCP_CONNECT: u32 = 3;
    pub const TCP_LISTEN: u32 = 4;
    pub const UDP_BIND: u32 = 5;
    pub const RESOLVE: u32 = 6;
    pub const PING: u32 = 7;
    pub const RESTRICT: u32 = 8;
    pub const SET_DNS: u32 = 9;
    pub const AUDIT: u32 = 10;
    pub const STATS: u32 = 11;
    pub const TCP_BIND: u32 = 12;
    pub const TCP_CONNECT_START: u32 = 13;
    pub const SEND: u32 = 20;
    pub const RECV: u32 = 21;
    pub const SHUTDOWN: u32 = 22;
    pub const ADDRS: u32 = 23;
    pub const ACCEPT: u32 = 30;
    pub const LOCAL_ADDR: u32 = 31;
    pub const LISTEN: u32 = 32;
    pub const CONNECT: u32 = 33;
    pub const CONNECT_START: u32 = 34;
    pub const SEND_TO: u32 = 40;
    pub const RECV_FROM: u32 = 41;
    pub const READINESS: u32 = 50;
    pub const DUP: u32 = 51;
    pub const KIND: u32 = 52;
    pub const SOCK_ERROR: u32 = 53;
    /// Zruseni rozpracovaneho pozadavku (id v hlavicce); vlastni odpoved nema.
    pub const CANCEL: u32 = 0xFFFFFFFF;
    /// () -> (version: u32, min_version: u32); `NOT_SUPPORTED` = verze 1.
    pub const VERSION: u32 = 0xFFFFFFFE;
}

/// Zbyva bajtu ve zprave (kontrola poctu pred alokaci).
fn r_left(r: &Reader) -> usize {
    r.left()
}

fn get_bool(r: &mut Reader) -> Result<bool> {
    match r.u8()? {
        0 => Ok(false),
        1 => Ok(true),
        _ => Err(Error::InvalidArgs),
    }
}

fn get_str(r: &mut Reader, max: usize) -> Result<String> {
    let n = r.u16()? as usize;
    if n > max {
        return Err(Error::InvalidArgs);
    }
    core::str::from_utf8(r.take(n)?).map(String::from).map_err(|_| Error::InvalidArgs)
}

fn get_array<const N: usize>(r: &mut Reader) -> Result<[u8; N]> {
    let mut a = [0u8; N];
    a.copy_from_slice(r.take(N)?);
    Ok(a)
}

fn get_bytes(r: &mut Reader, max: usize) -> Result<Vec<u8>> {
    let n = r.u32()? as usize;
    if n > max {
        return Err(Error::InvalidArgs);
    }
    Ok(r.take(n)?.to_vec())
}

/// Dalsi handle zpravy; `check(handle, druh, prava)` overi druh a prava
/// (v systemu `HANDLE_INFO`; druh 0 = libovolny).
fn take_handle<H, I: Iterator<Item = H>>(hs: &mut I, kind: u32, rights: u32, check: &dyn Fn(&H, u32, u32) -> bool) -> Result<H> {
    let h = hs.next().ok_or(Error::InvalidArgs)?;
    if !check(&h, kind, rights) {
        return Err(Error::InvalidArgs);
    }
    Ok(h)
}

/// Termin "bez limitu".
pub const NO_DEADLINE: u64 = u64::MAX;
/// Termin "jen zkusit" (necekat).
pub const TRY: u64 = 0;
/// Velikost hlavicky pozadavku (op, id, termin).
pub const REQUEST_HEADER: usize = 16;
/// Velikost hlavicky odpovedi (id, stav).
pub const REPLY_HEADER: usize = 8;

/// Hlavicka pozadavku.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Header {
    pub op: u32,
    /// Cislo pozadavku: nenulove, jedinecne mezi rozpracovanymi.
    pub id: u32,
    /// Absolutni termin (monotonni ns), `NO_DEADLINE`, `TRY`.
    pub deadline: u64,
}

fn request(op: u32, id: u32, deadline: u64) -> Writer {
    let mut w = Writer::new();
    w.u32(op).u32(id).u64(deadline);
    w
}

/// Hlavicka pozadavku (i pro neznamou operaci: server odpovi
/// `NOT_SUPPORTED` na jeji id). Id 0 = `INVALID_ARGS`.
pub fn request_header(data: &[u8]) -> Result<Header> {
    let mut r = Reader::new(data);
    let h = Header { op: r.u32()?, id: r.u32()?, deadline: r.u64()? };
    if h.id == 0 {
        return Err(Error::InvalidArgs);
    }
    Ok(h)
}

/// Id zpravy od serveru: 0 = udalost, jinak odpoved na pozadavek.
pub fn reply_id(data: &[u8]) -> Result<u32> {
    Reader::new(data).u32()
}

/// Odpoved s chybou (`code` < 0: `abi::Error` nebo chyba protokolu).
pub fn encode_error(id: u32, code: i32) -> Vec<u8> {
    let mut w = Writer::new();
    w.u32(id).i32(code);
    w.finish()
}

/// Odpoved na neznamou operaci a jine chyby `abi`.
pub fn encode_abi_error(id: u32, e: Error) -> Vec<u8> {
    encode_error(id, e.code())
}

/// Telo odpovedi: stav 0 = ctecka poli, jinak kod chyby.
fn reply_body<'a>(data: &'a [u8]) -> Result<core::result::Result<Reader<'a>, i32>> {
    let mut r = Reader::new(data);
    r.u32()?;
    let status = r.i32()?;
    if status != 0 {
        return Ok(Err(status));
    }
    Ok(Ok(r))
}

fn sys_error(code: i32) -> Error {
    Error::from_code(i64::from(code)).unwrap_or(Error::IoError)
}

/// Pridelovani cisel pozadavku: nikdy 0, nikdy id, ktere je jeste
/// rozpracovane (`busy`). Pri preteceni zacne znovu od 1.
#[derive(Clone, Debug)]
pub struct Ids {
    next: u32,
}

impl Ids {
    pub const fn new() -> Self {
        Self { next: 1 }
    }

    /// Zacit od `next` (0 = 1).
    pub const fn starting(next: u32) -> Self {
        Self { next: if next == 0 { 1 } else { next } }
    }

    /// Dalsi volne id; `NO_RESOURCES`, kdyz je rozpracovane vsechno.
    pub fn take(&mut self, busy: impl Fn(u32) -> bool) -> Result<u32> {
        for _ in 0..u32::MAX {
            let id = self.next;
            self.next = self.next.wrapping_add(1).max(1);
            if id != 0 && !busy(id) {
                return Ok(id);
            }
        }
        Err(Error::NoResources)
    }
}

impl Default for Ids {
    fn default() -> Self {
        Self::new()
    }
}

/// Odpoved na `VERSION`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VersionReply {
    pub version: u32,
    pub min_version: u32,
}

impl VersionReply {
    /// Verze tohoto kodu.
    pub const CURRENT: Self = Self { version: VERSION, min_version: MIN_VERSION };

    pub fn encode(self, id: u32) -> Vec<u8> {
        let mut w = Writer::new();
        w.u32(id).i32(0).u32(self.version).u32(self.min_version);
        w.finish()
    }

    /// `NOT_SUPPORTED` od serveru = verze 1 (protokol pred zavedenim
    /// `VERSION`).
    pub fn decode(data: &[u8]) -> Result<Self> {
        match reply_body(data)? {
            Ok(mut r) => Ok(Self { version: r.u32()?, min_version: r.u32()? }),
            Err(c) if sys_error(c) == Error::NotSupported => Ok(Self { version: 1, min_version: 1 }),
            Err(c) => Err(sys_error(c)),
        }
    }
}

/// Adresa IP: rodina (4 nebo 6) a oktety.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ip {
    V4 { octets: [u8; 4] },
    V6 { octets: [u8; 16] },
}

impl Ip {
    fn put<H>(self, w: &mut Writer, hs: &mut Vec<H>, ver: u32) -> Result<()> {
        match self {
            Self::V4 { octets } => {
                w.u8(4);
                w.bytes(&octets);
            }
            Self::V6 { octets } => {
                w.u8(6);
                w.bytes(&octets);
            }
        }
        Ok(())
    }

    fn get<H, I: Iterator<Item = H>>(r: &mut Reader, hs: &mut I, ver: u32, check: &dyn Fn(&H, u32, u32) -> bool) -> Result<Self> {
        Ok(match r.u8()? {
            4 => {
                let octets = get_array::<4>(r)?;
                Self::V4 { octets }
            }
            6 => {
                let octets = get_array::<16>(r)?;
                Self::V6 { octets }
            }
            _ => return Err(Error::InvalidArgs),
        })
    }
}

/// Adresa a port.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SocketAddr {
    pub ip: Ip,
    pub port: u16,
}

impl SocketAddr {
    fn put<H>(self, w: &mut Writer, hs: &mut Vec<H>, ver: u32) -> Result<()> {
        self.ip.put(w, hs, ver)?;
        w.u16(self.port);
        Ok(())
    }

    fn get<H, I: Iterator<Item = H>>(r: &mut Reader, hs: &mut I, ver: u32, check: &dyn Fn(&H, u32, u32) -> bool) -> Result<Self> {
        let ip = Ip::get(r, hs, ver, check)?;
        let port = r.u16()?;
        Ok(Self { ip, port })
    }
}

/// Velikost bufferu socketu v bajtech (0 = vychozi 64 KiB, sluzba omezi na 4 KiB..16 MiB).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Buffers {
    pub rx: u32,
    pub tx: u32,
}

impl Buffers {
    fn put<H>(self, w: &mut Writer, hs: &mut Vec<H>, ver: u32) -> Result<()> {
        w.u32(self.rx);
        w.u32(self.tx);
        Ok(())
    }

    fn get<H, I: Iterator<Item = H>>(r: &mut Reader, hs: &mut I, ver: u32, check: &dyn Fn(&H, u32, u32) -> bool) -> Result<Self> {
        let rx = r.u32()?;
        let tx = r.u32()?;
        Ok(Self { rx, tx })
    }
}

/// Adresa rozhrani s delkou prefixu.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IfAddr {
    pub ip: Ip,
    pub prefix: u8,
}

impl IfAddr {
    fn put<H>(self, w: &mut Writer, hs: &mut Vec<H>, ver: u32) -> Result<()> {
        self.ip.put(w, hs, ver)?;
        w.u8(self.prefix);
        Ok(())
    }

    fn get<H, I: Iterator<Item = H>>(r: &mut Reader, hs: &mut I, ver: u32, check: &dyn Fn(&H, u32, u32) -> bool) -> Result<Self> {
        let ip = Ip::get(r, hs, ver, check)?;
        let prefix = r.u8()?;
        Ok(Self { ip, prefix })
    }
}

/// Stav rozhrani.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Info {
    pub mac: [u8; 6],
    pub mtu: u16,
    /// Bit 0 linka nahore, bit 1 rozhrani ma adresu.
    pub flags: u8,
    pub addr: Option<IfAddr>,
    pub gateway: Option<Ip>,
    pub dns: Vec<Ip>,
    /// Prava relace, ktera se ptala.
    pub rights: u32,
    /// Profil site dovoluje neoverene DNS a NTP jako zalohu.
    pub unauthenticated_fallback: bool,
    /// Verze protokolu sluzby.
    pub version: u32,
}

impl Info {
    fn put<H>(self, w: &mut Writer, hs: &mut Vec<H>, ver: u32) -> Result<()> {
        w.bytes(&self.mac);
        w.u16(self.mtu);
        w.u8(self.flags);
        match self.addr {
            None => { w.u8(0); }
            Some(x) => {
                w.u8(1);
                x.put(w, hs, ver)?;
            }
        }
        match self.gateway {
            None => { w.u8(0); }
            Some(x) => {
                w.u8(1);
                x.put(w, hs, ver)?;
            }
        }
        if self.dns.len() > 255 { return Err(Error::InvalidArgs); }
        w.u8(self.dns.len() as u8);
        for x in self.dns {
            x.put(w, hs, ver)?;
        }
        w.u32(self.rights);
        w.u8(u8::from(self.unauthenticated_fallback));
        if ver >= 2 {
            w.u32(self.version);
        }
        Ok(())
    }

    fn get<H, I: Iterator<Item = H>>(r: &mut Reader, hs: &mut I, ver: u32, check: &dyn Fn(&H, u32, u32) -> bool) -> Result<Self> {
        let mac = get_array::<6>(r)?;
        let mtu = r.u16()?;
        let flags = r.u8()?;
        let addr = match r.u8()? { 0 => None, 1 => Some(IfAddr::get(r, hs, ver, check)?), _ => return Err(Error::InvalidArgs) };
        let gateway = match r.u8()? { 0 => None, 1 => Some(Ip::get(r, hs, ver, check)?), _ => return Err(Error::InvalidArgs) };
        let dns = { let n = r.u8()? as usize; if n > 255 || n.saturating_mul(1) > r_left(r) { return Err(Error::InvalidArgs); } let mut v = Vec::with_capacity(n); for _ in 0..n { v.push(Ip::get(r, hs, ver, check)?); } v };
        let rights = r.u32()?;
        let unauthenticated_fallback = get_bool(r)?;
        let version = if ver >= 2 && !r.is_empty() { r.u32()? } else { 1 };
        Ok(Self { mac, mtu, flags, addr, gateway, dns, rights, unauthenticated_fallback, version })
    }
}

/// Rozsah portu vcetne mezi.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PortRange {
    pub lo: u16,
    pub hi: u16,
}

impl PortRange {
    fn put<H>(self, w: &mut Writer, hs: &mut Vec<H>, ver: u32) -> Result<()> {
        w.u16(self.lo);
        w.u16(self.hi);
        Ok(())
    }

    fn get<H, I: Iterator<Item = H>>(r: &mut Reader, hs: &mut I, ver: u32, check: &dyn Fn(&H, u32, u32) -> bool) -> Result<Self> {
        let lo = r.u16()?;
        let hi = r.u16()?;
        Ok(Self { lo, hi })
    }
}

/// Cil pravidla.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    Any {  },
    Net { addr: Ip, prefix: u8 },
    Host { name: String },
}

impl Target {
    fn put<H>(self, w: &mut Writer, hs: &mut Vec<H>, ver: u32) -> Result<()> {
        match self {
            Self::Any {  } => {
                w.u8(0);
            }
            Self::Net { addr, prefix } => {
                w.u8(1);
                addr.put(w, hs, ver)?;
                w.u8(prefix);
            }
            Self::Host { name } => {
                w.u8(2);
                if name.len() > 255 { return Err(Error::InvalidArgs); }
                w.str(&name);
            }
        }
        Ok(())
    }

    fn get<H, I: Iterator<Item = H>>(r: &mut Reader, hs: &mut I, ver: u32, check: &dyn Fn(&H, u32, u32) -> bool) -> Result<Self> {
        Ok(match r.u8()? {
            0 => {
                Self::Any {  }
            }
            1 => {
                let addr = Ip::get(r, hs, ver, check)?;
                let prefix = r.u8()?;
                Self::Net { addr, prefix }
            }
            2 => {
                let name = get_str(r, 255)?;
                Self::Host { name }
            }
            _ => return Err(Error::InvalidArgs),
        })
    }
}

/// Pravidlo omezeni: protokoly (bity `proto`), cil, porty.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rule {
    pub protos: u8,
    pub target: Target,
    pub ports: PortRange,
}

impl Rule {
    fn put<H>(self, w: &mut Writer, hs: &mut Vec<H>, ver: u32) -> Result<()> {
        w.u8(self.protos);
        self.target.put(w, hs, ver)?;
        self.ports.put(w, hs, ver)?;
        Ok(())
    }

    fn get<H, I: Iterator<Item = H>>(r: &mut Reader, hs: &mut I, ver: u32, check: &dyn Fn(&H, u32, u32) -> bool) -> Result<Self> {
        let protos = r.u8()?;
        let target = Target::get(r, hs, ver, check)?;
        let ports = PortRange::get(r, hs, ver, check)?;
        Ok(Self { protos, target, ports })
    }
}

/// Kde smi relace prijimat.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BindScope {
    /// Sit i loopback.
    Any,
    /// Jen loopback.
    Loopback,
}

impl BindScope {
    pub fn to_raw(self) -> u8 {
        match self {
            Self::Any => 0,
            Self::Loopback => 1,
        }
    }

    pub fn from_raw(v: u8) -> Result<Self> {
        Ok(match v {
            0 => Self::Any,
            1 => Self::Loopback,
            _ => return Err(Error::InvalidArgs),
        })
    }

    fn put<H>(&self, w: &mut Writer, hs: &mut Vec<H>, ver: u32) -> Result<()> {
        w.u8(self.to_raw());
        Ok(())
    }

    fn get<H, I: Iterator<Item = H>>(r: &mut Reader, hs: &mut I, ver: u32, check: &dyn Fn(&H, u32, u32) -> bool) -> Result<Self> {
        Self::from_raw(r.u8()?)
    }
}

/// Jedna vrstva omezeni (`None` = bez omezeni).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Policy {
    pub connect: Option<Vec<Rule>>,
    pub bind: Option<Vec<PortRange>>,
    pub bind_scope: BindScope,
}

impl Policy {
    fn put<H>(self, w: &mut Writer, hs: &mut Vec<H>, ver: u32) -> Result<()> {
        match self.connect {
            None => { w.u8(0); }
            Some(x) => {
                w.u8(1);
                if x.len() > 240 { return Err(Error::InvalidArgs); }
                w.u32(x.len() as u32);
                for x in x {
                    x.put(w, hs, ver)?;
                }
            }
        }
        match self.bind {
            None => { w.u8(0); }
            Some(x) => {
                w.u8(1);
                if x.len() > 240 { return Err(Error::InvalidArgs); }
                w.u32(x.len() as u32);
                for x in x {
                    x.put(w, hs, ver)?;
                }
            }
        }
        self.bind_scope.put(w, hs, ver)?;
        Ok(())
    }

    fn get<H, I: Iterator<Item = H>>(r: &mut Reader, hs: &mut I, ver: u32, check: &dyn Fn(&H, u32, u32) -> bool) -> Result<Self> {
        let connect = match r.u8()? { 0 => None, 1 => Some({ let n = r.u32()? as usize; if n > 240 || n.saturating_mul(6) > r_left(r) { return Err(Error::InvalidArgs); } let mut v = Vec::with_capacity(n); for _ in 0..n { v.push(Rule::get(r, hs, ver, check)?); } v }), _ => return Err(Error::InvalidArgs) };
        let bind = match r.u8()? { 0 => None, 1 => Some({ let n = r.u32()? as usize; if n > 240 || n.saturating_mul(4) > r_left(r) { return Err(Error::InvalidArgs); } let mut v = Vec::with_capacity(n); for _ in 0..n { v.push(PortRange::get(r, hs, ver, check)?); } v }), _ => return Err(Error::InvalidArgs) };
        let bind_scope = BindScope::get(r, hs, ver, check)?;
        Ok(Self { connect, bind, bind_scope })
    }
}

/// Rozpocet identity.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Quota {
    pub sockets: u32,
    pub bytes: u64,
    pub ops: u32,
}

impl Quota {
    fn put<H>(self, w: &mut Writer, hs: &mut Vec<H>, ver: u32) -> Result<()> {
        w.u32(self.sockets);
        w.u64(self.bytes);
        w.u32(self.ops);
        Ok(())
    }

    fn get<H, I: Iterator<Item = H>>(r: &mut Reader, hs: &mut I, ver: u32, check: &dyn Fn(&H, u32, u32) -> bool) -> Result<Self> {
        let sockets = r.u32()?;
        let bytes = r.u64()?;
        let ops = r.u32()?;
        Ok(Self { sockets, bytes, ops })
    }
}

/// Uzsi relace: prava, vrstva omezeni, priznaky (`layer_flags`), identita, rozpocet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Restriction {
    pub rights: u32,
    pub policy: Policy,
    pub flags: u8,
    pub app: String,
    pub quota: Quota,
    /// Relace uzivatele (0 = zdedit / bez relace).
    pub scope: u64,
}

impl Restriction {
    fn put<H>(self, w: &mut Writer, hs: &mut Vec<H>, ver: u32) -> Result<()> {
        w.u32(self.rights);
        self.policy.put(w, hs, ver)?;
        w.u8(self.flags);
        if self.app.len() > 128 { return Err(Error::InvalidArgs); }
        w.str(&self.app);
        self.quota.put(w, hs, ver)?;
        w.u64(self.scope);
        Ok(())
    }

    fn get<H, I: Iterator<Item = H>>(r: &mut Reader, hs: &mut I, ver: u32, check: &dyn Fn(&H, u32, u32) -> bool) -> Result<Self> {
        let rights = r.u32()?;
        let policy = Policy::get(r, hs, ver, check)?;
        let flags = r.u8()?;
        let app = get_str(r, 128)?;
        let quota = Quota::get(r, hs, ver, check)?;
        let scope = r.u64()?;
        Ok(Self { rights, policy, flags, app, quota, scope })
    }
}

/// Zaznam auditu firewallu.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AuditRecord {
    pub seq: u64,
    /// Cas (ns od startu).
    pub time: u64,
    pub kind: u8,
    pub app: String,
    pub proto: u8,
    pub remote: Option<SocketAddr>,
    pub local_port: u16,
    pub detail: String,
}

impl AuditRecord {
    fn put<H>(self, w: &mut Writer, hs: &mut Vec<H>, ver: u32) -> Result<()> {
        w.u64(self.seq);
        w.u64(self.time);
        w.u8(self.kind);
        if self.app.len() > 128 { return Err(Error::InvalidArgs); }
        w.str(&self.app);
        w.u8(self.proto);
        match self.remote {
            None => { w.u8(0); }
            Some(x) => {
                w.u8(1);
                x.put(w, hs, ver)?;
            }
        }
        w.u16(self.local_port);
        if self.detail.len() > 255 { return Err(Error::InvalidArgs); }
        w.str(&self.detail);
        Ok(())
    }

    fn get<H, I: Iterator<Item = H>>(r: &mut Reader, hs: &mut I, ver: u32, check: &dyn Fn(&H, u32, u32) -> bool) -> Result<Self> {
        let seq = r.u64()?;
        let time = r.u64()?;
        let kind = r.u8()?;
        let app = get_str(r, 128)?;
        let proto = r.u8()?;
        let remote = match r.u8()? { 0 => None, 1 => Some(SocketAddr::get(r, hs, ver, check)?), _ => return Err(Error::InvalidArgs) };
        let local_port = r.u16()?;
        let detail = get_str(r, 255)?;
        Ok(Self { seq, time, kind, app, proto, remote, local_port, detail })
    }
}

/// Provoz aplikace.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppStats {
    pub app: String,
    pub sent: u64,
    pub received: u64,
    pub sockets: u64,
}

impl AppStats {
    fn put<H>(self, w: &mut Writer, hs: &mut Vec<H>, ver: u32) -> Result<()> {
        if self.app.len() > 128 { return Err(Error::InvalidArgs); }
        w.str(&self.app);
        w.u64(self.sent);
        w.u64(self.received);
        w.u64(self.sockets);
        Ok(())
    }

    fn get<H, I: Iterator<Item = H>>(r: &mut Reader, hs: &mut I, ver: u32, check: &dyn Fn(&H, u32, u32) -> bool) -> Result<Self> {
        let app = get_str(r, 128)?;
        let sent = r.u64()?;
        let received = r.u64()?;
        let sockets = r.u64()?;
        Ok(Self { app, sent, received, sockets })
    }
}

/// Druh objektu kanalu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SockKind {
    Session,
    Stream,
    Listener,
    Udp,
    Bound,
    /// Neznama hodnota (flexible: novejsi strana).
    Unknown(u8),
}

impl SockKind {
    pub fn to_raw(self) -> u8 {
        match self {
            Self::Session => 0,
            Self::Stream => 1,
            Self::Listener => 2,
            Self::Udp => 3,
            Self::Bound => 4,
            Self::Unknown(v) => v,
        }
    }

    pub fn from_raw(v: u8) -> Result<Self> {
        Ok(match v {
            0 => Self::Session,
            1 => Self::Stream,
            2 => Self::Listener,
            3 => Self::Udp,
            4 => Self::Bound,
            v => Self::Unknown(v),
        })
    }

    fn put<H>(&self, w: &mut Writer, hs: &mut Vec<H>, ver: u32) -> Result<()> {
        w.u8(self.to_raw());
        Ok(())
    }

    fn get<H, I: Iterator<Item = H>>(r: &mut Reader, hs: &mut I, ver: u32, check: &dyn Fn(&H, u32, u32) -> bool) -> Result<Self> {
        Self::from_raw(r.u8()?)
    }
}

/// Pozadavky strany `client` (hlavicka: op, id, termin).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FromClient {
    /// Stav rozhrani (pravo `INFO`).
    Info {  },
    /// Pocka, az ma rozhrani adresu (do terminu).
    WaitConfigured {  },
    /// Spojeni TCP (blokujici do navazani; cas dotazu uzivateli se nepocita).
    TcpConnect { target: SocketAddr, buffers: Buffers },
    /// Naslouchani TCP (`0.0.0.0` nebo adresa rozhrani).
    TcpListen { local: SocketAddr, backlog: u16, buffers: Buffers },
    /// Socket UDP.
    UdpBind { local: SocketAddr, buffers: Buffers },
    /// Preklad jmena (rodina 0 = obe, 4, 6; vlastni server volitelne).
    Resolve { name: String, family: u8, server: Option<SocketAddr> },
    /// ICMP echo: doba odezvy v ns.
    Ping { addr: Ip, seq: u16, size: u16 },
    /// Uzsi relace (pravo `RESTRICT` pro novou identitu).
    Restrict { restriction: Restriction },
    /// Systemove servery DNS (pravo `CONFIGURE`); prazdny seznam = servery z DHCP.
    SetDns { servers: Vec<SocketAddr> },
    /// Zaznamy auditu od poradoveho cisla (pravo `AUDIT`).
    Audit { from: u64, max: u16 },
    /// Profil site a provoz aplikaci (pravo `AUDIT`).
    Stats {  },
    /// Navazany socket TCP (port obsazeny hned).
    TcpBind { local: SocketAddr },
    /// Neblokujici spojeni: socket hned, pripojuje se na pozadi (`READINESS`, `SOCK_ERROR`).
    TcpConnectStart { target: SocketAddr, buffers: Buffers },
    /// Data (nejvys `MAX_IO`) -> prijato bajtu.
    Send { data: Vec<u8> },
    /// Nejvys `max` bajtu; prazdna data = konec proudu. Priznak 1 = jen precist (`MSG_PEEK`).
    Recv { max: u32, flags: u8 },
    /// Ukonci zapis (FIN).
    Shutdown {  },
    /// Mistni a vzdalena adresa.
    Addrs {  },
    /// Prijme spojeni.
    Accept {  },
    /// Mistni adresa (naslouchani, UDP, navazany socket).
    LocalAddr {  },
    /// Naslouchani z navazaneho portu.
    Listen { backlog: u16, buffers: Buffers },
    /// Spojeni z navazaneho portu.
    Connect { target: SocketAddr, buffers: Buffers },
    /// Neblokujici spojeni z navazaneho portu.
    ConnectStart { target: SocketAddr, buffers: Buffers },
    /// Datagram na cil (na misto ve fronte nejvys 5 s).
    SendTo { target: SocketAddr, data: Vec<u8> },
    /// Datagram (nejvys `max` bajtu) a odesilatel.
    RecvFrom { max: u32 },
    /// Event pripravenosti (bity `ready`, klient ma jen `WAIT`).
    Readiness {  },
    /// Novy kanal ke stejnemu socketu.
    Dup {  },
    /// Druh objektu (navazany socket mohl jiny kanal prevest).
    Kind {  },
    /// Chyba neblokujiciho pripojeni (0 = zadna), precteni ji vynuluje (`SO_ERROR`).
    SockError {  },
    /// Verze protokolu druhe strany (vyhrazena operace).
    Version {},
    /// Zruseni pozadavku s id z hlavicky (vyhrazena operace).
    Cancel {},
}

impl FromClient {
    /// Kodovani s hlavickou; id 0 = `INVALID_ARGS` (0 patri udalostem).
    pub fn encode<H>(self, id: u32, deadline: u64, ver: u32) -> Result<(Vec<u8>, Vec<H>)> {
        if id == 0 {
            return Err(Error::InvalidArgs);
        }
        let mut hs = Vec::new();
        let hs = &mut hs;
        let w = match self {
            Self::Info {  } => {
                let mut wr = request(op::INFO, id, deadline);
                let w = &mut wr;
                wr
            }
            Self::WaitConfigured {  } => {
                let mut wr = request(op::WAIT_CONFIGURED, id, deadline);
                let w = &mut wr;
                wr
            }
            Self::TcpConnect { target, buffers } => {
                let mut wr = request(op::TCP_CONNECT, id, deadline);
                let w = &mut wr;
                target.put(w, hs, ver)?;
                buffers.put(w, hs, ver)?;
                wr
            }
            Self::TcpListen { local, backlog, buffers } => {
                let mut wr = request(op::TCP_LISTEN, id, deadline);
                let w = &mut wr;
                local.put(w, hs, ver)?;
                w.u16(backlog);
                buffers.put(w, hs, ver)?;
                wr
            }
            Self::UdpBind { local, buffers } => {
                let mut wr = request(op::UDP_BIND, id, deadline);
                let w = &mut wr;
                local.put(w, hs, ver)?;
                buffers.put(w, hs, ver)?;
                wr
            }
            Self::Resolve { name, family, server } => {
                let mut wr = request(op::RESOLVE, id, deadline);
                let w = &mut wr;
                if name.len() > 255 { return Err(Error::InvalidArgs); }
                w.str(&name);
                w.u8(family);
                match server {
                    None => { w.u8(0); }
                    Some(x) => {
                        w.u8(1);
                        x.put(w, hs, ver)?;
                    }
                }
                wr
            }
            Self::Ping { addr, seq, size } => {
                let mut wr = request(op::PING, id, deadline);
                let w = &mut wr;
                addr.put(w, hs, ver)?;
                w.u16(seq);
                w.u16(size);
                wr
            }
            Self::Restrict { restriction } => {
                let mut wr = request(op::RESTRICT, id, deadline);
                let w = &mut wr;
                restriction.put(w, hs, ver)?;
                wr
            }
            Self::SetDns { servers } => {
                let mut wr = request(op::SET_DNS, id, deadline);
                let w = &mut wr;
                if servers.len() > 8 { return Err(Error::InvalidArgs); }
                w.u8(servers.len() as u8);
                for x in servers {
                    x.put(w, hs, ver)?;
                }
                wr
            }
            Self::Audit { from, max } => {
                let mut wr = request(op::AUDIT, id, deadline);
                let w = &mut wr;
                w.u64(from);
                w.u16(max);
                wr
            }
            Self::Stats {  } => {
                let mut wr = request(op::STATS, id, deadline);
                let w = &mut wr;
                wr
            }
            Self::TcpBind { local } => {
                let mut wr = request(op::TCP_BIND, id, deadline);
                let w = &mut wr;
                local.put(w, hs, ver)?;
                wr
            }
            Self::TcpConnectStart { target, buffers } => {
                let mut wr = request(op::TCP_CONNECT_START, id, deadline);
                let w = &mut wr;
                target.put(w, hs, ver)?;
                buffers.put(w, hs, ver)?;
                wr
            }
            Self::Send { data } => {
                let mut wr = request(op::SEND, id, deadline);
                let w = &mut wr;
                w.bytes(&data);
                wr
            }
            Self::Recv { max, flags } => {
                let mut wr = request(op::RECV, id, deadline);
                let w = &mut wr;
                w.u32(max);
                if ver >= 2 {
                    w.u8(flags);
                }
                wr
            }
            Self::Shutdown {  } => {
                let mut wr = request(op::SHUTDOWN, id, deadline);
                let w = &mut wr;
                wr
            }
            Self::Addrs {  } => {
                let mut wr = request(op::ADDRS, id, deadline);
                let w = &mut wr;
                wr
            }
            Self::Accept {  } => {
                let mut wr = request(op::ACCEPT, id, deadline);
                let w = &mut wr;
                wr
            }
            Self::LocalAddr {  } => {
                let mut wr = request(op::LOCAL_ADDR, id, deadline);
                let w = &mut wr;
                wr
            }
            Self::Listen { backlog, buffers } => {
                let mut wr = request(op::LISTEN, id, deadline);
                let w = &mut wr;
                w.u16(backlog);
                buffers.put(w, hs, ver)?;
                wr
            }
            Self::Connect { target, buffers } => {
                let mut wr = request(op::CONNECT, id, deadline);
                let w = &mut wr;
                target.put(w, hs, ver)?;
                buffers.put(w, hs, ver)?;
                wr
            }
            Self::ConnectStart { target, buffers } => {
                let mut wr = request(op::CONNECT_START, id, deadline);
                let w = &mut wr;
                target.put(w, hs, ver)?;
                buffers.put(w, hs, ver)?;
                wr
            }
            Self::SendTo { target, data } => {
                let mut wr = request(op::SEND_TO, id, deadline);
                let w = &mut wr;
                target.put(w, hs, ver)?;
                w.bytes(&data);
                wr
            }
            Self::RecvFrom { max } => {
                let mut wr = request(op::RECV_FROM, id, deadline);
                let w = &mut wr;
                w.u32(max);
                wr
            }
            Self::Readiness {  } => {
                let mut wr = request(op::READINESS, id, deadline);
                let w = &mut wr;
                wr
            }
            Self::Dup {  } => {
                let mut wr = request(op::DUP, id, deadline);
                let w = &mut wr;
                wr
            }
            Self::Kind {  } => {
                let mut wr = request(op::KIND, id, deadline);
                let w = &mut wr;
                wr
            }
            Self::SockError {  } => {
                let mut wr = request(op::SOCK_ERROR, id, deadline);
                let w = &mut wr;
                wr
            }
            Self::Version {} => request(op::VERSION, id, deadline),
            Self::Cancel {} => request(op::CANCEL, id, deadline),
        };
        let data = w.finish();
        if data.len() > 65536 {
            return Err(Error::InvalidArgs);
        }
        Ok((data, core::mem::take(hs)))
    }

    /// Dekodovani pozadavku; neznama operace = `NOT_SUPPORTED` (id vrati
    /// `request_header`), poskozena zprava = `INVALID_ARGS`. Nikdy nepanikari.
    pub fn decode<H>(data: &[u8], handles: Vec<H>, ver: u32, check: &dyn Fn(&H, u32, u32) -> bool) -> Result<(Header, Self)> {
        let h = request_header(data)?;
        let mut r = Reader::new(&data[REQUEST_HEADER..]);
        let r = &mut r;
        let mut it = handles.into_iter();
        let hs = &mut it;
        let msg = match h.op {
            op::INFO => {
                Self::Info {  }
            }
            op::WAIT_CONFIGURED => {
                Self::WaitConfigured {  }
            }
            op::TCP_CONNECT => {
                let target = SocketAddr::get(r, hs, ver, check)?;
                let buffers = Buffers::get(r, hs, ver, check)?;
                Self::TcpConnect { target, buffers }
            }
            op::TCP_LISTEN => {
                let local = SocketAddr::get(r, hs, ver, check)?;
                let backlog = r.u16()?;
                let buffers = Buffers::get(r, hs, ver, check)?;
                Self::TcpListen { local, backlog, buffers }
            }
            op::UDP_BIND => {
                let local = SocketAddr::get(r, hs, ver, check)?;
                let buffers = Buffers::get(r, hs, ver, check)?;
                Self::UdpBind { local, buffers }
            }
            op::RESOLVE => {
                let name = get_str(r, 255)?;
                let family = r.u8()?;
                let server = match r.u8()? { 0 => None, 1 => Some(SocketAddr::get(r, hs, ver, check)?), _ => return Err(Error::InvalidArgs) };
                Self::Resolve { name, family, server }
            }
            op::PING => {
                let addr = Ip::get(r, hs, ver, check)?;
                let seq = r.u16()?;
                let size = r.u16()?;
                Self::Ping { addr, seq, size }
            }
            op::RESTRICT => {
                let restriction = Restriction::get(r, hs, ver, check)?;
                Self::Restrict { restriction }
            }
            op::SET_DNS => {
                let servers = { let n = r.u8()? as usize; if n > 8 || n.saturating_mul(3) > r_left(r) { return Err(Error::InvalidArgs); } let mut v = Vec::with_capacity(n); for _ in 0..n { v.push(SocketAddr::get(r, hs, ver, check)?); } v };
                Self::SetDns { servers }
            }
            op::AUDIT => {
                let from = r.u64()?;
                let max = r.u16()?;
                Self::Audit { from, max }
            }
            op::STATS => {
                Self::Stats {  }
            }
            op::TCP_BIND => {
                let local = SocketAddr::get(r, hs, ver, check)?;
                Self::TcpBind { local }
            }
            op::TCP_CONNECT_START => {
                let target = SocketAddr::get(r, hs, ver, check)?;
                let buffers = Buffers::get(r, hs, ver, check)?;
                Self::TcpConnectStart { target, buffers }
            }
            op::SEND => {
                let data = r.rest().to_vec();
                Self::Send { data }
            }
            op::RECV => {
                let max = r.u32()?;
                let flags = if ver >= 2 && !r.is_empty() { r.u8()? } else { 0 };
                Self::Recv { max, flags }
            }
            op::SHUTDOWN => {
                Self::Shutdown {  }
            }
            op::ADDRS => {
                Self::Addrs {  }
            }
            op::ACCEPT => {
                Self::Accept {  }
            }
            op::LOCAL_ADDR => {
                Self::LocalAddr {  }
            }
            op::LISTEN => {
                let backlog = r.u16()?;
                let buffers = Buffers::get(r, hs, ver, check)?;
                Self::Listen { backlog, buffers }
            }
            op::CONNECT => {
                let target = SocketAddr::get(r, hs, ver, check)?;
                let buffers = Buffers::get(r, hs, ver, check)?;
                Self::Connect { target, buffers }
            }
            op::CONNECT_START => {
                let target = SocketAddr::get(r, hs, ver, check)?;
                let buffers = Buffers::get(r, hs, ver, check)?;
                Self::ConnectStart { target, buffers }
            }
            op::SEND_TO => {
                let target = SocketAddr::get(r, hs, ver, check)?;
                let data = r.rest().to_vec();
                Self::SendTo { target, data }
            }
            op::RECV_FROM => {
                let max = r.u32()?;
                Self::RecvFrom { max }
            }
            op::READINESS => {
                Self::Readiness {  }
            }
            op::DUP => {
                Self::Dup {  }
            }
            op::KIND => {
                Self::Kind {  }
            }
            op::SOCK_ERROR => {
                Self::SockError {  }
            }
            op::VERSION => Self::Version {},
            op::CANCEL => Self::Cancel {},
            _ => return Err(Error::NotSupported),
        };
        if hs.next().is_some() {
            return Err(Error::InvalidArgs);
        }
        Ok((h, msg))
    }
}

/// Odpoved na `info`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InfoReply {
    pub info: Info,
}

impl InfoReply {
    pub fn encode<H>(self, id: u32, ver: u32) -> Result<(Vec<u8>, Vec<H>)> {
        let mut hs = Vec::new();
        let hs = &mut hs;
        let mut wr = Writer::new();
        let w = &mut wr;
        w.u32(id).i32(0);
        self.info.put(w, hs, ver)?;
        let data = wr.finish();
        if data.len() > 65536 {
            return Err(Error::InvalidArgs);
        }
        Ok((data, core::mem::take(hs)))
    }

    /// Odpoved (stav 0) nebo chyba ze stavu; poskozena zprava = `INVALID_ARGS`.
    pub fn decode<H>(data: &[u8], handles: Vec<H>, ver: u32, check: &dyn Fn(&H, u32, u32) -> bool) -> Result<Self> {
        let mut r = match reply_body(data)? {
            Ok(r) => r,
            Err(c) => return Err(sys_error(c)),
        };
        Self::fields(&mut r, handles, ver, check)
    }

    fn fields<H>(r: &mut Reader, handles: Vec<H>, ver: u32, check: &dyn Fn(&H, u32, u32) -> bool) -> Result<Self> {
        let mut it = handles.into_iter();
        let hs = &mut it;
        let info = Info::get(r, hs, ver, check)?;
        if hs.next().is_some() {
            return Err(Error::InvalidArgs);
        }
        Ok(Self { info })
    }
}

/// Odpoved na `wait_configured`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WaitConfiguredReply {
    pub info: Info,
}

impl WaitConfiguredReply {
    pub fn encode<H>(self, id: u32, ver: u32) -> Result<(Vec<u8>, Vec<H>)> {
        let mut hs = Vec::new();
        let hs = &mut hs;
        let mut wr = Writer::new();
        let w = &mut wr;
        w.u32(id).i32(0);
        self.info.put(w, hs, ver)?;
        let data = wr.finish();
        if data.len() > 65536 {
            return Err(Error::InvalidArgs);
        }
        Ok((data, core::mem::take(hs)))
    }

    /// Odpoved (stav 0) nebo chyba ze stavu; poskozena zprava = `INVALID_ARGS`.
    pub fn decode<H>(data: &[u8], handles: Vec<H>, ver: u32, check: &dyn Fn(&H, u32, u32) -> bool) -> Result<Self> {
        let mut r = match reply_body(data)? {
            Ok(r) => r,
            Err(c) => return Err(sys_error(c)),
        };
        Self::fields(&mut r, handles, ver, check)
    }

    fn fields<H>(r: &mut Reader, handles: Vec<H>, ver: u32, check: &dyn Fn(&H, u32, u32) -> bool) -> Result<Self> {
        let mut it = handles.into_iter();
        let hs = &mut it;
        let info = Info::get(r, hs, ver, check)?;
        if hs.next().is_some() {
            return Err(Error::InvalidArgs);
        }
        Ok(Self { info })
    }
}

/// Odpoved na `tcp_connect`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TcpConnectReply<H> {
    pub local: SocketAddr,
    pub stream: H,
}

impl<H> TcpConnectReply<H> {
    pub fn encode(self, id: u32, ver: u32) -> Result<(Vec<u8>, Vec<H>)> {
        let mut hs = Vec::new();
        let hs = &mut hs;
        let mut wr = Writer::new();
        let w = &mut wr;
        w.u32(id).i32(0);
        self.local.put(w, hs, ver)?;
        hs.push(self.stream);
        let data = wr.finish();
        if data.len() > 65536 {
            return Err(Error::InvalidArgs);
        }
        Ok((data, core::mem::take(hs)))
    }

    /// Odpoved (stav 0) nebo chyba ze stavu; poskozena zprava = `INVALID_ARGS`.
    pub fn decode(data: &[u8], handles: Vec<H>, ver: u32, check: &dyn Fn(&H, u32, u32) -> bool) -> Result<Self> {
        let mut r = match reply_body(data)? {
            Ok(r) => r,
            Err(c) => return Err(sys_error(c)),
        };
        Self::fields(&mut r, handles, ver, check)
    }

    fn fields(r: &mut Reader, handles: Vec<H>, ver: u32, check: &dyn Fn(&H, u32, u32) -> bool) -> Result<Self> {
        let mut it = handles.into_iter();
        let hs = &mut it;
        let local = SocketAddr::get(r, hs, ver, check)?;
        let stream = take_handle(hs, 4, 0x0, check)?;
        if hs.next().is_some() {
            return Err(Error::InvalidArgs);
        }
        Ok(Self { local, stream })
    }
}

/// Odpoved na `tcp_listen`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TcpListenReply<H> {
    pub local: SocketAddr,
    pub listener: H,
}

impl<H> TcpListenReply<H> {
    pub fn encode(self, id: u32, ver: u32) -> Result<(Vec<u8>, Vec<H>)> {
        let mut hs = Vec::new();
        let hs = &mut hs;
        let mut wr = Writer::new();
        let w = &mut wr;
        w.u32(id).i32(0);
        self.local.put(w, hs, ver)?;
        hs.push(self.listener);
        let data = wr.finish();
        if data.len() > 65536 {
            return Err(Error::InvalidArgs);
        }
        Ok((data, core::mem::take(hs)))
    }

    /// Odpoved (stav 0) nebo chyba ze stavu; poskozena zprava = `INVALID_ARGS`.
    pub fn decode(data: &[u8], handles: Vec<H>, ver: u32, check: &dyn Fn(&H, u32, u32) -> bool) -> Result<Self> {
        let mut r = match reply_body(data)? {
            Ok(r) => r,
            Err(c) => return Err(sys_error(c)),
        };
        Self::fields(&mut r, handles, ver, check)
    }

    fn fields(r: &mut Reader, handles: Vec<H>, ver: u32, check: &dyn Fn(&H, u32, u32) -> bool) -> Result<Self> {
        let mut it = handles.into_iter();
        let hs = &mut it;
        let local = SocketAddr::get(r, hs, ver, check)?;
        let listener = take_handle(hs, 4, 0x0, check)?;
        if hs.next().is_some() {
            return Err(Error::InvalidArgs);
        }
        Ok(Self { local, listener })
    }
}

/// Odpoved na `udp_bind`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UdpBindReply<H> {
    pub local: SocketAddr,
    pub socket: H,
}

impl<H> UdpBindReply<H> {
    pub fn encode(self, id: u32, ver: u32) -> Result<(Vec<u8>, Vec<H>)> {
        let mut hs = Vec::new();
        let hs = &mut hs;
        let mut wr = Writer::new();
        let w = &mut wr;
        w.u32(id).i32(0);
        self.local.put(w, hs, ver)?;
        hs.push(self.socket);
        let data = wr.finish();
        if data.len() > 65536 {
            return Err(Error::InvalidArgs);
        }
        Ok((data, core::mem::take(hs)))
    }

    /// Odpoved (stav 0) nebo chyba ze stavu; poskozena zprava = `INVALID_ARGS`.
    pub fn decode(data: &[u8], handles: Vec<H>, ver: u32, check: &dyn Fn(&H, u32, u32) -> bool) -> Result<Self> {
        let mut r = match reply_body(data)? {
            Ok(r) => r,
            Err(c) => return Err(sys_error(c)),
        };
        Self::fields(&mut r, handles, ver, check)
    }

    fn fields(r: &mut Reader, handles: Vec<H>, ver: u32, check: &dyn Fn(&H, u32, u32) -> bool) -> Result<Self> {
        let mut it = handles.into_iter();
        let hs = &mut it;
        let local = SocketAddr::get(r, hs, ver, check)?;
        let socket = take_handle(hs, 4, 0x0, check)?;
        if hs.next().is_some() {
            return Err(Error::InvalidArgs);
        }
        Ok(Self { local, socket })
    }
}

/// Odpoved na `resolve`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResolveReply {
    pub addrs: Vec<Ip>,
    pub ttl: u32,
}

impl ResolveReply {
    pub fn encode<H>(self, id: u32, ver: u32) -> Result<(Vec<u8>, Vec<H>)> {
        let mut hs = Vec::new();
        let hs = &mut hs;
        let mut wr = Writer::new();
        let w = &mut wr;
        w.u32(id).i32(0);
        if self.addrs.len() > 256 { return Err(Error::InvalidArgs); }
        w.u16(self.addrs.len() as u16);
        for x in self.addrs {
            x.put(w, hs, ver)?;
        }
        w.u32(self.ttl);
        let data = wr.finish();
        if data.len() > 65536 {
            return Err(Error::InvalidArgs);
        }
        Ok((data, core::mem::take(hs)))
    }

    /// Odpoved (stav 0) nebo chyba ze stavu; poskozena zprava = `INVALID_ARGS`.
    pub fn decode<H>(data: &[u8], handles: Vec<H>, ver: u32, check: &dyn Fn(&H, u32, u32) -> bool) -> Result<Self> {
        let mut r = match reply_body(data)? {
            Ok(r) => r,
            Err(c) => return Err(sys_error(c)),
        };
        Self::fields(&mut r, handles, ver, check)
    }

    fn fields<H>(r: &mut Reader, handles: Vec<H>, ver: u32, check: &dyn Fn(&H, u32, u32) -> bool) -> Result<Self> {
        let mut it = handles.into_iter();
        let hs = &mut it;
        let addrs = { let n = r.u16()? as usize; if n > 256 || n.saturating_mul(1) > r_left(r) { return Err(Error::InvalidArgs); } let mut v = Vec::with_capacity(n); for _ in 0..n { v.push(Ip::get(r, hs, ver, check)?); } v };
        let ttl = r.u32()?;
        if hs.next().is_some() {
            return Err(Error::InvalidArgs);
        }
        Ok(Self { addrs, ttl })
    }
}

/// Odpoved na `ping`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PingReply {
    pub rtt_ns: u64,
}

impl PingReply {
    pub fn encode<H>(self, id: u32, ver: u32) -> Result<(Vec<u8>, Vec<H>)> {
        let mut hs = Vec::new();
        let hs = &mut hs;
        let mut wr = Writer::new();
        let w = &mut wr;
        w.u32(id).i32(0);
        w.u64(self.rtt_ns);
        let data = wr.finish();
        if data.len() > 65536 {
            return Err(Error::InvalidArgs);
        }
        Ok((data, core::mem::take(hs)))
    }

    /// Odpoved (stav 0) nebo chyba ze stavu; poskozena zprava = `INVALID_ARGS`.
    pub fn decode<H>(data: &[u8], handles: Vec<H>, ver: u32, check: &dyn Fn(&H, u32, u32) -> bool) -> Result<Self> {
        let mut r = match reply_body(data)? {
            Ok(r) => r,
            Err(c) => return Err(sys_error(c)),
        };
        Self::fields(&mut r, handles, ver, check)
    }

    fn fields<H>(r: &mut Reader, handles: Vec<H>, ver: u32, check: &dyn Fn(&H, u32, u32) -> bool) -> Result<Self> {
        let mut it = handles.into_iter();
        let hs = &mut it;
        let rtt_ns = r.u64()?;
        if hs.next().is_some() {
            return Err(Error::InvalidArgs);
        }
        Ok(Self { rtt_ns })
    }
}

/// Odpoved na `restrict`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RestrictReply<H> {
    pub session: H,
}

impl<H> RestrictReply<H> {
    pub fn encode(self, id: u32, ver: u32) -> Result<(Vec<u8>, Vec<H>)> {
        let mut hs = Vec::new();
        let hs = &mut hs;
        let mut wr = Writer::new();
        let w = &mut wr;
        w.u32(id).i32(0);
        hs.push(self.session);
        let data = wr.finish();
        if data.len() > 65536 {
            return Err(Error::InvalidArgs);
        }
        Ok((data, core::mem::take(hs)))
    }

    /// Odpoved (stav 0) nebo chyba ze stavu; poskozena zprava = `INVALID_ARGS`.
    pub fn decode(data: &[u8], handles: Vec<H>, ver: u32, check: &dyn Fn(&H, u32, u32) -> bool) -> Result<Self> {
        let mut r = match reply_body(data)? {
            Ok(r) => r,
            Err(c) => return Err(sys_error(c)),
        };
        Self::fields(&mut r, handles, ver, check)
    }

    fn fields(r: &mut Reader, handles: Vec<H>, ver: u32, check: &dyn Fn(&H, u32, u32) -> bool) -> Result<Self> {
        let mut it = handles.into_iter();
        let hs = &mut it;
        let session = take_handle(hs, 4, 0x0, check)?;
        if hs.next().is_some() {
            return Err(Error::InvalidArgs);
        }
        Ok(Self { session })
    }
}

/// Odpoved na `set_dns`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SetDnsReply {
}

impl SetDnsReply {
    pub fn encode<H>(self, id: u32, ver: u32) -> Result<(Vec<u8>, Vec<H>)> {
        let mut hs = Vec::new();
        let hs = &mut hs;
        let mut wr = Writer::new();
        let w = &mut wr;
        w.u32(id).i32(0);
        let data = wr.finish();
        if data.len() > 65536 {
            return Err(Error::InvalidArgs);
        }
        Ok((data, core::mem::take(hs)))
    }

    /// Odpoved (stav 0) nebo chyba ze stavu; poskozena zprava = `INVALID_ARGS`.
    pub fn decode<H>(data: &[u8], handles: Vec<H>, ver: u32, check: &dyn Fn(&H, u32, u32) -> bool) -> Result<Self> {
        let mut r = match reply_body(data)? {
            Ok(r) => r,
            Err(c) => return Err(sys_error(c)),
        };
        Self::fields(&mut r, handles, ver, check)
    }

    fn fields<H>(r: &mut Reader, handles: Vec<H>, ver: u32, check: &dyn Fn(&H, u32, u32) -> bool) -> Result<Self> {
        let mut it = handles.into_iter();
        let hs = &mut it;
        if hs.next().is_some() {
            return Err(Error::InvalidArgs);
        }
        Ok(Self {  })
    }
}

/// Odpoved na `audit`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AuditReply {
    pub next: u64,
    pub records: Vec<AuditRecord>,
}

impl AuditReply {
    pub fn encode<H>(self, id: u32, ver: u32) -> Result<(Vec<u8>, Vec<H>)> {
        let mut hs = Vec::new();
        let hs = &mut hs;
        let mut wr = Writer::new();
        let w = &mut wr;
        w.u32(id).i32(0);
        w.u64(self.next);
        if self.records.len() > 128 { return Err(Error::InvalidArgs); }
        w.u16(self.records.len() as u16);
        for x in self.records {
            x.put(w, hs, ver)?;
        }
        let data = wr.finish();
        if data.len() > 65536 {
            return Err(Error::InvalidArgs);
        }
        Ok((data, core::mem::take(hs)))
    }

    /// Odpoved (stav 0) nebo chyba ze stavu; poskozena zprava = `INVALID_ARGS`.
    pub fn decode<H>(data: &[u8], handles: Vec<H>, ver: u32, check: &dyn Fn(&H, u32, u32) -> bool) -> Result<Self> {
        let mut r = match reply_body(data)? {
            Ok(r) => r,
            Err(c) => return Err(sys_error(c)),
        };
        Self::fields(&mut r, handles, ver, check)
    }

    fn fields<H>(r: &mut Reader, handles: Vec<H>, ver: u32, check: &dyn Fn(&H, u32, u32) -> bool) -> Result<Self> {
        let mut it = handles.into_iter();
        let hs = &mut it;
        let next = r.u64()?;
        let records = { let n = r.u16()? as usize; if n > 128 || n.saturating_mul(25) > r_left(r) { return Err(Error::InvalidArgs); } let mut v = Vec::with_capacity(n); for _ in 0..n { v.push(AuditRecord::get(r, hs, ver, check)?); } v };
        if hs.next().is_some() {
            return Err(Error::InvalidArgs);
        }
        Ok(Self { next, records })
    }
}

/// Odpoved na `stats`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StatsReply {
    pub profile: String,
    pub apps: Vec<AppStats>,
}

impl StatsReply {
    pub fn encode<H>(self, id: u32, ver: u32) -> Result<(Vec<u8>, Vec<H>)> {
        let mut hs = Vec::new();
        let hs = &mut hs;
        let mut wr = Writer::new();
        let w = &mut wr;
        w.u32(id).i32(0);
        if self.profile.len() > 64 { return Err(Error::InvalidArgs); }
        w.str(&self.profile);
        if self.apps.len() > 256 { return Err(Error::InvalidArgs); }
        w.u16(self.apps.len() as u16);
        for x in self.apps {
            x.put(w, hs, ver)?;
        }
        let data = wr.finish();
        if data.len() > 65536 {
            return Err(Error::InvalidArgs);
        }
        Ok((data, core::mem::take(hs)))
    }

    /// Odpoved (stav 0) nebo chyba ze stavu; poskozena zprava = `INVALID_ARGS`.
    pub fn decode<H>(data: &[u8], handles: Vec<H>, ver: u32, check: &dyn Fn(&H, u32, u32) -> bool) -> Result<Self> {
        let mut r = match reply_body(data)? {
            Ok(r) => r,
            Err(c) => return Err(sys_error(c)),
        };
        Self::fields(&mut r, handles, ver, check)
    }

    fn fields<H>(r: &mut Reader, handles: Vec<H>, ver: u32, check: &dyn Fn(&H, u32, u32) -> bool) -> Result<Self> {
        let mut it = handles.into_iter();
        let hs = &mut it;
        let profile = get_str(r, 64)?;
        let apps = { let n = r.u16()? as usize; if n > 256 || n.saturating_mul(26) > r_left(r) { return Err(Error::InvalidArgs); } let mut v = Vec::with_capacity(n); for _ in 0..n { v.push(AppStats::get(r, hs, ver, check)?); } v };
        if hs.next().is_some() {
            return Err(Error::InvalidArgs);
        }
        Ok(Self { profile, apps })
    }
}

/// Odpoved na `tcp_bind`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TcpBindReply<H> {
    pub local: SocketAddr,
    pub bound: H,
}

impl<H> TcpBindReply<H> {
    pub fn encode(self, id: u32, ver: u32) -> Result<(Vec<u8>, Vec<H>)> {
        let mut hs = Vec::new();
        let hs = &mut hs;
        let mut wr = Writer::new();
        let w = &mut wr;
        w.u32(id).i32(0);
        self.local.put(w, hs, ver)?;
        hs.push(self.bound);
        let data = wr.finish();
        if data.len() > 65536 {
            return Err(Error::InvalidArgs);
        }
        Ok((data, core::mem::take(hs)))
    }

    /// Odpoved (stav 0) nebo chyba ze stavu; poskozena zprava = `INVALID_ARGS`.
    pub fn decode(data: &[u8], handles: Vec<H>, ver: u32, check: &dyn Fn(&H, u32, u32) -> bool) -> Result<Self> {
        let mut r = match reply_body(data)? {
            Ok(r) => r,
            Err(c) => return Err(sys_error(c)),
        };
        Self::fields(&mut r, handles, ver, check)
    }

    fn fields(r: &mut Reader, handles: Vec<H>, ver: u32, check: &dyn Fn(&H, u32, u32) -> bool) -> Result<Self> {
        let mut it = handles.into_iter();
        let hs = &mut it;
        let local = SocketAddr::get(r, hs, ver, check)?;
        let bound = take_handle(hs, 4, 0x0, check)?;
        if hs.next().is_some() {
            return Err(Error::InvalidArgs);
        }
        Ok(Self { local, bound })
    }
}

/// Odpoved na `tcp_connect_start`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TcpConnectStartReply<H> {
    pub local: SocketAddr,
    pub bound: H,
}

impl<H> TcpConnectStartReply<H> {
    pub fn encode(self, id: u32, ver: u32) -> Result<(Vec<u8>, Vec<H>)> {
        let mut hs = Vec::new();
        let hs = &mut hs;
        let mut wr = Writer::new();
        let w = &mut wr;
        w.u32(id).i32(0);
        self.local.put(w, hs, ver)?;
        hs.push(self.bound);
        let data = wr.finish();
        if data.len() > 65536 {
            return Err(Error::InvalidArgs);
        }
        Ok((data, core::mem::take(hs)))
    }

    /// Odpoved (stav 0) nebo chyba ze stavu; poskozena zprava = `INVALID_ARGS`.
    pub fn decode(data: &[u8], handles: Vec<H>, ver: u32, check: &dyn Fn(&H, u32, u32) -> bool) -> Result<Self> {
        let mut r = match reply_body(data)? {
            Ok(r) => r,
            Err(c) => return Err(sys_error(c)),
        };
        Self::fields(&mut r, handles, ver, check)
    }

    fn fields(r: &mut Reader, handles: Vec<H>, ver: u32, check: &dyn Fn(&H, u32, u32) -> bool) -> Result<Self> {
        let mut it = handles.into_iter();
        let hs = &mut it;
        let local = SocketAddr::get(r, hs, ver, check)?;
        let bound = take_handle(hs, 4, 0x0, check)?;
        if hs.next().is_some() {
            return Err(Error::InvalidArgs);
        }
        Ok(Self { local, bound })
    }
}

/// Odpoved na `send`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SendReply {
    pub accepted: u32,
}

impl SendReply {
    pub fn encode<H>(self, id: u32, ver: u32) -> Result<(Vec<u8>, Vec<H>)> {
        let mut hs = Vec::new();
        let hs = &mut hs;
        let mut wr = Writer::new();
        let w = &mut wr;
        w.u32(id).i32(0);
        w.u32(self.accepted);
        let data = wr.finish();
        if data.len() > 65536 {
            return Err(Error::InvalidArgs);
        }
        Ok((data, core::mem::take(hs)))
    }

    /// Odpoved (stav 0) nebo chyba ze stavu; poskozena zprava = `INVALID_ARGS`.
    pub fn decode<H>(data: &[u8], handles: Vec<H>, ver: u32, check: &dyn Fn(&H, u32, u32) -> bool) -> Result<Self> {
        let mut r = match reply_body(data)? {
            Ok(r) => r,
            Err(c) => return Err(sys_error(c)),
        };
        Self::fields(&mut r, handles, ver, check)
    }

    fn fields<H>(r: &mut Reader, handles: Vec<H>, ver: u32, check: &dyn Fn(&H, u32, u32) -> bool) -> Result<Self> {
        let mut it = handles.into_iter();
        let hs = &mut it;
        let accepted = r.u32()?;
        if hs.next().is_some() {
            return Err(Error::InvalidArgs);
        }
        Ok(Self { accepted })
    }
}

/// Odpoved na `recv`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecvReply {
    pub data: Vec<u8>,
}

impl RecvReply {
    pub fn encode<H>(self, id: u32, ver: u32) -> Result<(Vec<u8>, Vec<H>)> {
        let mut hs = Vec::new();
        let hs = &mut hs;
        let mut wr = Writer::new();
        let w = &mut wr;
        w.u32(id).i32(0);
        w.bytes(&self.data);
        let data = wr.finish();
        if data.len() > 65536 {
            return Err(Error::InvalidArgs);
        }
        Ok((data, core::mem::take(hs)))
    }

    /// Odpoved (stav 0) nebo chyba ze stavu; poskozena zprava = `INVALID_ARGS`.
    pub fn decode<H>(data: &[u8], handles: Vec<H>, ver: u32, check: &dyn Fn(&H, u32, u32) -> bool) -> Result<Self> {
        let mut r = match reply_body(data)? {
            Ok(r) => r,
            Err(c) => return Err(sys_error(c)),
        };
        Self::fields(&mut r, handles, ver, check)
    }

    fn fields<H>(r: &mut Reader, handles: Vec<H>, ver: u32, check: &dyn Fn(&H, u32, u32) -> bool) -> Result<Self> {
        let mut it = handles.into_iter();
        let hs = &mut it;
        let data = r.rest().to_vec();
        if hs.next().is_some() {
            return Err(Error::InvalidArgs);
        }
        Ok(Self { data })
    }
}

/// Odpoved na `shutdown`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShutdownReply {
}

impl ShutdownReply {
    pub fn encode<H>(self, id: u32, ver: u32) -> Result<(Vec<u8>, Vec<H>)> {
        let mut hs = Vec::new();
        let hs = &mut hs;
        let mut wr = Writer::new();
        let w = &mut wr;
        w.u32(id).i32(0);
        let data = wr.finish();
        if data.len() > 65536 {
            return Err(Error::InvalidArgs);
        }
        Ok((data, core::mem::take(hs)))
    }

    /// Odpoved (stav 0) nebo chyba ze stavu; poskozena zprava = `INVALID_ARGS`.
    pub fn decode<H>(data: &[u8], handles: Vec<H>, ver: u32, check: &dyn Fn(&H, u32, u32) -> bool) -> Result<Self> {
        let mut r = match reply_body(data)? {
            Ok(r) => r,
            Err(c) => return Err(sys_error(c)),
        };
        Self::fields(&mut r, handles, ver, check)
    }

    fn fields<H>(r: &mut Reader, handles: Vec<H>, ver: u32, check: &dyn Fn(&H, u32, u32) -> bool) -> Result<Self> {
        let mut it = handles.into_iter();
        let hs = &mut it;
        if hs.next().is_some() {
            return Err(Error::InvalidArgs);
        }
        Ok(Self {  })
    }
}

/// Odpoved na `addrs`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AddrsReply {
    pub local: SocketAddr,
    pub remote: SocketAddr,
}

impl AddrsReply {
    pub fn encode<H>(self, id: u32, ver: u32) -> Result<(Vec<u8>, Vec<H>)> {
        let mut hs = Vec::new();
        let hs = &mut hs;
        let mut wr = Writer::new();
        let w = &mut wr;
        w.u32(id).i32(0);
        self.local.put(w, hs, ver)?;
        self.remote.put(w, hs, ver)?;
        let data = wr.finish();
        if data.len() > 65536 {
            return Err(Error::InvalidArgs);
        }
        Ok((data, core::mem::take(hs)))
    }

    /// Odpoved (stav 0) nebo chyba ze stavu; poskozena zprava = `INVALID_ARGS`.
    pub fn decode<H>(data: &[u8], handles: Vec<H>, ver: u32, check: &dyn Fn(&H, u32, u32) -> bool) -> Result<Self> {
        let mut r = match reply_body(data)? {
            Ok(r) => r,
            Err(c) => return Err(sys_error(c)),
        };
        Self::fields(&mut r, handles, ver, check)
    }

    fn fields<H>(r: &mut Reader, handles: Vec<H>, ver: u32, check: &dyn Fn(&H, u32, u32) -> bool) -> Result<Self> {
        let mut it = handles.into_iter();
        let hs = &mut it;
        let local = SocketAddr::get(r, hs, ver, check)?;
        let remote = SocketAddr::get(r, hs, ver, check)?;
        if hs.next().is_some() {
            return Err(Error::InvalidArgs);
        }
        Ok(Self { local, remote })
    }
}

/// Odpoved na `accept`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AcceptReply<H> {
    pub remote: SocketAddr,
    pub local: SocketAddr,
    pub stream: H,
}

impl<H> AcceptReply<H> {
    pub fn encode(self, id: u32, ver: u32) -> Result<(Vec<u8>, Vec<H>)> {
        let mut hs = Vec::new();
        let hs = &mut hs;
        let mut wr = Writer::new();
        let w = &mut wr;
        w.u32(id).i32(0);
        self.remote.put(w, hs, ver)?;
        self.local.put(w, hs, ver)?;
        hs.push(self.stream);
        let data = wr.finish();
        if data.len() > 65536 {
            return Err(Error::InvalidArgs);
        }
        Ok((data, core::mem::take(hs)))
    }

    /// Odpoved (stav 0) nebo chyba ze stavu; poskozena zprava = `INVALID_ARGS`.
    pub fn decode(data: &[u8], handles: Vec<H>, ver: u32, check: &dyn Fn(&H, u32, u32) -> bool) -> Result<Self> {
        let mut r = match reply_body(data)? {
            Ok(r) => r,
            Err(c) => return Err(sys_error(c)),
        };
        Self::fields(&mut r, handles, ver, check)
    }

    fn fields(r: &mut Reader, handles: Vec<H>, ver: u32, check: &dyn Fn(&H, u32, u32) -> bool) -> Result<Self> {
        let mut it = handles.into_iter();
        let hs = &mut it;
        let remote = SocketAddr::get(r, hs, ver, check)?;
        let local = SocketAddr::get(r, hs, ver, check)?;
        let stream = take_handle(hs, 4, 0x0, check)?;
        if hs.next().is_some() {
            return Err(Error::InvalidArgs);
        }
        Ok(Self { remote, local, stream })
    }
}

/// Odpoved na `local_addr`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LocalAddrReply {
    pub local: SocketAddr,
}

impl LocalAddrReply {
    pub fn encode<H>(self, id: u32, ver: u32) -> Result<(Vec<u8>, Vec<H>)> {
        let mut hs = Vec::new();
        let hs = &mut hs;
        let mut wr = Writer::new();
        let w = &mut wr;
        w.u32(id).i32(0);
        self.local.put(w, hs, ver)?;
        let data = wr.finish();
        if data.len() > 65536 {
            return Err(Error::InvalidArgs);
        }
        Ok((data, core::mem::take(hs)))
    }

    /// Odpoved (stav 0) nebo chyba ze stavu; poskozena zprava = `INVALID_ARGS`.
    pub fn decode<H>(data: &[u8], handles: Vec<H>, ver: u32, check: &dyn Fn(&H, u32, u32) -> bool) -> Result<Self> {
        let mut r = match reply_body(data)? {
            Ok(r) => r,
            Err(c) => return Err(sys_error(c)),
        };
        Self::fields(&mut r, handles, ver, check)
    }

    fn fields<H>(r: &mut Reader, handles: Vec<H>, ver: u32, check: &dyn Fn(&H, u32, u32) -> bool) -> Result<Self> {
        let mut it = handles.into_iter();
        let hs = &mut it;
        let local = SocketAddr::get(r, hs, ver, check)?;
        if hs.next().is_some() {
            return Err(Error::InvalidArgs);
        }
        Ok(Self { local })
    }
}

/// Odpoved na `listen`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ListenReply {
    pub local: SocketAddr,
}

impl ListenReply {
    pub fn encode<H>(self, id: u32, ver: u32) -> Result<(Vec<u8>, Vec<H>)> {
        let mut hs = Vec::new();
        let hs = &mut hs;
        let mut wr = Writer::new();
        let w = &mut wr;
        w.u32(id).i32(0);
        self.local.put(w, hs, ver)?;
        let data = wr.finish();
        if data.len() > 65536 {
            return Err(Error::InvalidArgs);
        }
        Ok((data, core::mem::take(hs)))
    }

    /// Odpoved (stav 0) nebo chyba ze stavu; poskozena zprava = `INVALID_ARGS`.
    pub fn decode<H>(data: &[u8], handles: Vec<H>, ver: u32, check: &dyn Fn(&H, u32, u32) -> bool) -> Result<Self> {
        let mut r = match reply_body(data)? {
            Ok(r) => r,
            Err(c) => return Err(sys_error(c)),
        };
        Self::fields(&mut r, handles, ver, check)
    }

    fn fields<H>(r: &mut Reader, handles: Vec<H>, ver: u32, check: &dyn Fn(&H, u32, u32) -> bool) -> Result<Self> {
        let mut it = handles.into_iter();
        let hs = &mut it;
        let local = SocketAddr::get(r, hs, ver, check)?;
        if hs.next().is_some() {
            return Err(Error::InvalidArgs);
        }
        Ok(Self { local })
    }
}

/// Odpoved na `connect`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConnectReply {
    pub local: SocketAddr,
}

impl ConnectReply {
    pub fn encode<H>(self, id: u32, ver: u32) -> Result<(Vec<u8>, Vec<H>)> {
        let mut hs = Vec::new();
        let hs = &mut hs;
        let mut wr = Writer::new();
        let w = &mut wr;
        w.u32(id).i32(0);
        self.local.put(w, hs, ver)?;
        let data = wr.finish();
        if data.len() > 65536 {
            return Err(Error::InvalidArgs);
        }
        Ok((data, core::mem::take(hs)))
    }

    /// Odpoved (stav 0) nebo chyba ze stavu; poskozena zprava = `INVALID_ARGS`.
    pub fn decode<H>(data: &[u8], handles: Vec<H>, ver: u32, check: &dyn Fn(&H, u32, u32) -> bool) -> Result<Self> {
        let mut r = match reply_body(data)? {
            Ok(r) => r,
            Err(c) => return Err(sys_error(c)),
        };
        Self::fields(&mut r, handles, ver, check)
    }

    fn fields<H>(r: &mut Reader, handles: Vec<H>, ver: u32, check: &dyn Fn(&H, u32, u32) -> bool) -> Result<Self> {
        let mut it = handles.into_iter();
        let hs = &mut it;
        let local = SocketAddr::get(r, hs, ver, check)?;
        if hs.next().is_some() {
            return Err(Error::InvalidArgs);
        }
        Ok(Self { local })
    }
}

/// Odpoved na `connect_start`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConnectStartReply {
    pub local: SocketAddr,
}

impl ConnectStartReply {
    pub fn encode<H>(self, id: u32, ver: u32) -> Result<(Vec<u8>, Vec<H>)> {
        let mut hs = Vec::new();
        let hs = &mut hs;
        let mut wr = Writer::new();
        let w = &mut wr;
        w.u32(id).i32(0);
        self.local.put(w, hs, ver)?;
        let data = wr.finish();
        if data.len() > 65536 {
            return Err(Error::InvalidArgs);
        }
        Ok((data, core::mem::take(hs)))
    }

    /// Odpoved (stav 0) nebo chyba ze stavu; poskozena zprava = `INVALID_ARGS`.
    pub fn decode<H>(data: &[u8], handles: Vec<H>, ver: u32, check: &dyn Fn(&H, u32, u32) -> bool) -> Result<Self> {
        let mut r = match reply_body(data)? {
            Ok(r) => r,
            Err(c) => return Err(sys_error(c)),
        };
        Self::fields(&mut r, handles, ver, check)
    }

    fn fields<H>(r: &mut Reader, handles: Vec<H>, ver: u32, check: &dyn Fn(&H, u32, u32) -> bool) -> Result<Self> {
        let mut it = handles.into_iter();
        let hs = &mut it;
        let local = SocketAddr::get(r, hs, ver, check)?;
        if hs.next().is_some() {
            return Err(Error::InvalidArgs);
        }
        Ok(Self { local })
    }
}

/// Odpoved na `send_to`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SendToReply {
}

impl SendToReply {
    pub fn encode<H>(self, id: u32, ver: u32) -> Result<(Vec<u8>, Vec<H>)> {
        let mut hs = Vec::new();
        let hs = &mut hs;
        let mut wr = Writer::new();
        let w = &mut wr;
        w.u32(id).i32(0);
        let data = wr.finish();
        if data.len() > 65536 {
            return Err(Error::InvalidArgs);
        }
        Ok((data, core::mem::take(hs)))
    }

    /// Odpoved (stav 0) nebo chyba ze stavu; poskozena zprava = `INVALID_ARGS`.
    pub fn decode<H>(data: &[u8], handles: Vec<H>, ver: u32, check: &dyn Fn(&H, u32, u32) -> bool) -> Result<Self> {
        let mut r = match reply_body(data)? {
            Ok(r) => r,
            Err(c) => return Err(sys_error(c)),
        };
        Self::fields(&mut r, handles, ver, check)
    }

    fn fields<H>(r: &mut Reader, handles: Vec<H>, ver: u32, check: &dyn Fn(&H, u32, u32) -> bool) -> Result<Self> {
        let mut it = handles.into_iter();
        let hs = &mut it;
        if hs.next().is_some() {
            return Err(Error::InvalidArgs);
        }
        Ok(Self {  })
    }
}

/// Odpoved na `recv_from`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecvFromReply {
    pub from: SocketAddr,
    pub data: Vec<u8>,
}

impl RecvFromReply {
    pub fn encode<H>(self, id: u32, ver: u32) -> Result<(Vec<u8>, Vec<H>)> {
        let mut hs = Vec::new();
        let hs = &mut hs;
        let mut wr = Writer::new();
        let w = &mut wr;
        w.u32(id).i32(0);
        self.from.put(w, hs, ver)?;
        w.bytes(&self.data);
        let data = wr.finish();
        if data.len() > 65536 {
            return Err(Error::InvalidArgs);
        }
        Ok((data, core::mem::take(hs)))
    }

    /// Odpoved (stav 0) nebo chyba ze stavu; poskozena zprava = `INVALID_ARGS`.
    pub fn decode<H>(data: &[u8], handles: Vec<H>, ver: u32, check: &dyn Fn(&H, u32, u32) -> bool) -> Result<Self> {
        let mut r = match reply_body(data)? {
            Ok(r) => r,
            Err(c) => return Err(sys_error(c)),
        };
        Self::fields(&mut r, handles, ver, check)
    }

    fn fields<H>(r: &mut Reader, handles: Vec<H>, ver: u32, check: &dyn Fn(&H, u32, u32) -> bool) -> Result<Self> {
        let mut it = handles.into_iter();
        let hs = &mut it;
        let from = SocketAddr::get(r, hs, ver, check)?;
        let data = r.rest().to_vec();
        if hs.next().is_some() {
            return Err(Error::InvalidArgs);
        }
        Ok(Self { from, data })
    }
}

/// Odpoved na `readiness`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReadinessReply<H> {
    pub event: H,
}

impl<H> ReadinessReply<H> {
    pub fn encode(self, id: u32, ver: u32) -> Result<(Vec<u8>, Vec<H>)> {
        let mut hs = Vec::new();
        let hs = &mut hs;
        let mut wr = Writer::new();
        let w = &mut wr;
        w.u32(id).i32(0);
        hs.push(self.event);
        let data = wr.finish();
        if data.len() > 65536 {
            return Err(Error::InvalidArgs);
        }
        Ok((data, core::mem::take(hs)))
    }

    /// Odpoved (stav 0) nebo chyba ze stavu; poskozena zprava = `INVALID_ARGS`.
    pub fn decode(data: &[u8], handles: Vec<H>, ver: u32, check: &dyn Fn(&H, u32, u32) -> bool) -> Result<Self> {
        let mut r = match reply_body(data)? {
            Ok(r) => r,
            Err(c) => return Err(sys_error(c)),
        };
        Self::fields(&mut r, handles, ver, check)
    }

    fn fields(r: &mut Reader, handles: Vec<H>, ver: u32, check: &dyn Fn(&H, u32, u32) -> bool) -> Result<Self> {
        let mut it = handles.into_iter();
        let hs = &mut it;
        let event = take_handle(hs, 1, 0x40, check)?;
        if hs.next().is_some() {
            return Err(Error::InvalidArgs);
        }
        Ok(Self { event })
    }
}

/// Odpoved na `dup`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DupReply<H> {
    pub channel: H,
}

impl<H> DupReply<H> {
    pub fn encode(self, id: u32, ver: u32) -> Result<(Vec<u8>, Vec<H>)> {
        let mut hs = Vec::new();
        let hs = &mut hs;
        let mut wr = Writer::new();
        let w = &mut wr;
        w.u32(id).i32(0);
        hs.push(self.channel);
        let data = wr.finish();
        if data.len() > 65536 {
            return Err(Error::InvalidArgs);
        }
        Ok((data, core::mem::take(hs)))
    }

    /// Odpoved (stav 0) nebo chyba ze stavu; poskozena zprava = `INVALID_ARGS`.
    pub fn decode(data: &[u8], handles: Vec<H>, ver: u32, check: &dyn Fn(&H, u32, u32) -> bool) -> Result<Self> {
        let mut r = match reply_body(data)? {
            Ok(r) => r,
            Err(c) => return Err(sys_error(c)),
        };
        Self::fields(&mut r, handles, ver, check)
    }

    fn fields(r: &mut Reader, handles: Vec<H>, ver: u32, check: &dyn Fn(&H, u32, u32) -> bool) -> Result<Self> {
        let mut it = handles.into_iter();
        let hs = &mut it;
        let channel = take_handle(hs, 4, 0x0, check)?;
        if hs.next().is_some() {
            return Err(Error::InvalidArgs);
        }
        Ok(Self { channel })
    }
}

/// Odpoved na `kind`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KindReply {
    pub kind: SockKind,
}

impl KindReply {
    pub fn encode<H>(self, id: u32, ver: u32) -> Result<(Vec<u8>, Vec<H>)> {
        let mut hs = Vec::new();
        let hs = &mut hs;
        let mut wr = Writer::new();
        let w = &mut wr;
        w.u32(id).i32(0);
        self.kind.put(w, hs, ver)?;
        let data = wr.finish();
        if data.len() > 65536 {
            return Err(Error::InvalidArgs);
        }
        Ok((data, core::mem::take(hs)))
    }

    /// Odpoved (stav 0) nebo chyba ze stavu; poskozena zprava = `INVALID_ARGS`.
    pub fn decode<H>(data: &[u8], handles: Vec<H>, ver: u32, check: &dyn Fn(&H, u32, u32) -> bool) -> Result<Self> {
        let mut r = match reply_body(data)? {
            Ok(r) => r,
            Err(c) => return Err(sys_error(c)),
        };
        Self::fields(&mut r, handles, ver, check)
    }

    fn fields<H>(r: &mut Reader, handles: Vec<H>, ver: u32, check: &dyn Fn(&H, u32, u32) -> bool) -> Result<Self> {
        let mut it = handles.into_iter();
        let hs = &mut it;
        let kind = SockKind::get(r, hs, ver, check)?;
        if hs.next().is_some() {
            return Err(Error::InvalidArgs);
        }
        Ok(Self { kind })
    }
}

/// Odpoved na `sock_error`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SockErrorReply {
    pub code: i32,
}

impl SockErrorReply {
    pub fn encode<H>(self, id: u32, ver: u32) -> Result<(Vec<u8>, Vec<H>)> {
        let mut hs = Vec::new();
        let hs = &mut hs;
        let mut wr = Writer::new();
        let w = &mut wr;
        w.u32(id).i32(0);
        w.i32(self.code);
        let data = wr.finish();
        if data.len() > 65536 {
            return Err(Error::InvalidArgs);
        }
        Ok((data, core::mem::take(hs)))
    }

    /// Odpoved (stav 0) nebo chyba ze stavu; poskozena zprava = `INVALID_ARGS`.
    pub fn decode<H>(data: &[u8], handles: Vec<H>, ver: u32, check: &dyn Fn(&H, u32, u32) -> bool) -> Result<Self> {
        let mut r = match reply_body(data)? {
            Ok(r) => r,
            Err(c) => return Err(sys_error(c)),
        };
        Self::fields(&mut r, handles, ver, check)
    }

    fn fields<H>(r: &mut Reader, handles: Vec<H>, ver: u32, check: &dyn Fn(&H, u32, u32) -> bool) -> Result<Self> {
        let mut it = handles.into_iter();
        let hs = &mut it;
        let code = r.i32()?;
        if hs.next().is_some() {
            return Err(Error::InvalidArgs);
        }
        Ok(Self { code })
    }
}

