//! Neblokujici pripojeni (netproto verze 2: `TCP_CONNECT_START`,
//! `CONNECT_START`, `SOCK_ERROR`) a to, ze blokujici `connect` nebrzdi
//! jine dotazy relace. Proti pomocnym serverum hostitele
//! (`xtask/src/nethelper.rs`). Zruseni dotazu firewallu pri zavreni
//! socketu je v `firewall.rs` (potrebuje agenta uzivatele).

use alloc::format;
use alloc::string::String;
use alloc::sync::Arc;
use core::net::{IpAddr, Ipv4Addr, SocketAddr};
use core::time::Duration;

use libos::sync::Mutex;
use libos::{Error, Startup, time};
use netproto::auth::{Quota, Restriction};
use netproto::{Buffers, BoundNow, CancelToken, Deadline, Policy, Rule, Target, proto, ready, rights};

use super::net::{HOST, configured, host, net, ports};
use super::{Test, TestResult, fail};
use crate::{check, check_eq};

pub const TESTS: &[Test] = &[
    ("neblokujici connect: socket hned, WRITABLE, echo", start_echo),
    ("neblokujici connect: odmitnute spojeni -> SOCK_ERROR", start_refused),
    ("neblokujici connect: zavreni behem navazovani nic nenecha", start_close),
    ("blokujici connect: zruseni, termin, jine dotazy relace bezi", blocking_connect),
];

/// Cil, ktery neodpovida (TEST-NET-1, RFC 5737).
const SILENT: SocketAddr = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(192, 0, 2, 1)), 9);

fn wait_writable(r: &netproto::Readiness, what: &str) -> Result<libos::Signals, String> {
    r.wait(ready::WRITABLE | ready::ERROR, Deadline(time::deadline_after(Duration::from_secs(15))))
        .map_err(|e| fail(what, e))
}

fn start_echo(s: &Startup) -> TestResult {
    let Some(p) = ports(s, "neblokujici connect")? else {
        return Ok(());
    };
    let net = net()?;
    configured(net)?;
    check!(net.info().map_err(|e| fail("INFO", e))?.version >= 2, "INFO: verze netd >= 2");
    // Vyhrazena operace VERSION (framing v1) rika totez.
    let v = net.protocol_version().map_err(|e| fail("VERSION", e))?;
    check_eq!((v.version, v.min_version), (netproto::VERSION, netproto::idl::MIN_VERSION), "VERSION");
    let start = time::now();
    let b = net.tcp_connect_start(host(p.echo), Buffers::DEFAULT).map_err(|e| fail("TCP_CONNECT_START", e))?;
    // Odpoved prisla hned (navazovani bezi na pozadi).
    check!((time::now() - start) / 1_000_000 < 5_000, "START neodpovedel hned");
    let r = b.readiness_start().map_err(|e| fail("READINESS", e))?;
    let bits = wait_writable(&r, "cekani na spojeni")?;
    check!(bits.0 & ready::ERROR.0 == 0, format!("chyba pripojeni: {:?}", b.sock_error()));
    check_eq!(b.sock_error().map_err(|e| fail("SOCK_ERROR", e))?, None, "zadna chyba");
    let BoundNow::Stream(st) = b.current().map_err(|e| fail("KIND", e))? else {
        return Err(String::from("po WRITABLE neni socket spojeni"));
    };
    st.set_read_timeout(Some(Duration::from_secs(10)));
    st.write(b"ahoj").map_err(|e| fail("zapis", e))?;
    let mut buf = [0u8; 4];
    let mut got = 0;
    while got < 4 {
        match st.read(&mut buf[got..]).map_err(|e| fail("cteni", e))? {
            0 => return Err(String::from("echo skoncilo")),
            n => got += n,
        }
    }
    check_eq!(&buf, b"ahoj", "echo pres neblokujici spojeni");
    Ok(())
}

fn start_refused(s: &Startup) -> TestResult {
    let Some(p) = ports(s, "neblokujici connect odmitnuti")? else {
        return Ok(());
    };
    // Slirp na Windows odmitnuti z hostitele nehlasi: pak loopback (port
    // bez naslouchani odmitne netd sam).
    let target = if p.refuses { host(p.closed) } else { SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 1) };
    let net = net()?;
    configured(net)?;
    let b = net.tcp_connect_start(target, Buffers::DEFAULT).map_err(|e| fail("TCP_CONNECT_START", e))?;
    let r = b.readiness_start().map_err(|e| fail("READINESS", e))?;
    let bits = wait_writable(&r, "cekani na odmitnuti")?;
    check!(bits.0 & ready::ERROR.0 != 0, "odmitnute spojeni bez ERROR");
    check_eq!(b.sock_error().map_err(|e| fail("SOCK_ERROR", e))?, Some(Error::ConnectionRefused), "SOCK_ERROR");
    // Precteni chybu vynuluje (C SO_ERROR).
    check_eq!(b.sock_error().map_err(|e| fail("SOCK_ERROR 2", e))?, None, "SOCK_ERROR po precteni");
    Ok(())
}

/// Zavreni socketu behem navazovani (na cil, ktery neodpovida) uvolni
/// socket i port: relace s limitem 4 sockety zvladne 20 pokusu za sebou.
fn start_close(s: &Startup) -> TestResult {
    if ports(s, "neblokujici connect zavreni")?.is_none() {
        return Ok(());
    }
    let net = net()?;
    configured(net)?;
    let mut r = Restriction::new(rights::CLIENT, Policy::only(alloc::vec![Rule::any_port(proto::TCP, Target::Net { addr: SILENT.ip(), prefix: 32 })]));
    r.quota = Quota { sockets: 4, ..Quota::UNLIMITED };
    let small = net.restrict_with(&r).map_err(|e| fail("relace s limitem", e))?;
    for i in 0..20 {
        let b = small.tcp_connect_start(SILENT, Buffers::DEFAULT).map_err(|e| fail(&format!("START {i}"), e))?;
        drop(b);
    }
    Ok(())
}

/// Blokujici `connect`: zruseni z jineho vlakna, termin u cile, ktery
/// neodpovida, a behem cekani jine dotazy teze relace odpovidaji hned.
fn blocking_connect(s: &Startup) -> TestResult {
    let Some(p) = ports(s, "blokujici connect")? else {
        return Ok(());
    };
    let net = net()?;
    configured(net)?;
    let net2 = net.clone();
    let token = CancelToken::new();
    let tk = token.clone();
    let out = Arc::new(Mutex::new(None));
    let o = out.clone();
    let t = libos::thread::spawn("net-start-connect", move || {
        *o.lock() = Some(net2.tcp_connect_ctx(SILENT, Deadline::NONE, Buffers::DEFAULT, Some(&tk)).map(|_| ()));
    })
    .map_err(|e| fail("vlakno", e))?;
    time::sleep(Duration::from_millis(200));
    // Jiny dotaz relace behem visiciho connectu: hned.
    let t0 = time::now();
    net.info().map_err(|e| fail("INFO behem connectu", e))?;
    let echo = net.tcp_connect(host(p.echo), Some(Duration::from_secs(10))).map_err(|e| fail("druhe spojeni behem connectu", e))?;
    drop(echo);
    let ms = (time::now() - t0) / 1_000_000;
    check!(ms < 10_000, format!("dotazy behem connectu trvaly {ms} ms"));
    token.cancel();
    t.join(Some(time::deadline_after(Duration::from_secs(20)))).map_err(|e| fail("vlakno nedobehlo", e))?;
    let got = out.lock().take().ok_or("vlakno nic nevratilo")?;
    check!(matches!(got, Err(Error::Canceled) | Err(Error::Unreachable) | Err(Error::ConnectionRefused)), format!("zruseny connect: {got:?}"));
    // Termin: cil, ktery neodpovida, skonci nejpozdeji s terminem.
    let t1 = time::now();
    let r = net.tcp_connect(SILENT, Some(Duration::from_secs(2)));
    let ms = (time::now() - t1) / 1_000_000;
    check!(r.is_err(), "spojeni na cil, ktery neodpovida");
    check!(ms < 6_000, format!("connect s terminem 2 s trval {ms} ms"));
    let _ = HOST;
    Ok(())
}
