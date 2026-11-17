//! Pomocne servery hostitele pro testy site (`xtask/src/nethelper.rs`,
//! soubor `net-test` v initfs): porty, adresa hostitele ze site slirp,
//! cekani na konfiguraci site. Sdilene initem (sady site) a systestem
//! (sady std, cstd).

use alloc::format;
use alloc::string::String;
use core::net::{IpAddr, Ipv4Addr, SocketAddr};
use core::time::Duration;

use libos::Startup;
use libos::initfs::Initfs;
use netproto::Net;

use crate::fail;

/// Hostitel ze site slirp.
pub const HOST: IpAddr = IpAddr::V4(Ipv4Addr::new(10, 0, 2, 2));

/// Limit dotazu DNS v testech: s rezervou pro beh pod TCG a zatezi (cela
/// sada s FS a GUI). Lokalni server odpovida hned, resolver opakuje po 1 s.
pub const DNS_TIMEOUT: Duration = Duration::from_secs(30);

/// Porty pomocnych serveru z `net-test`.
pub struct Ports {
    pub echo: u16,
    pub udp_echo: u16,
    pub dns: u16,
    pub closed: u16,
    /// Hlasi slirp odmitnuti spojeni na hostitele (RST)? Na Windows ne.
    pub refuses: bool,
    pub reset: u16,
    pub callback: u16,
    /// Port v hostovi, na ktery slirp presmeruje spojeni z hostitele
    /// (`hostfwd`).
    pub forwarded: u16,
}

pub fn ports(s: &Startup, test: &str) -> Result<Option<Ports>, String> {
    let p = ports_quiet(s)?;
    if p.is_none() {
        libos::println!("[preskoceno] sit: {test}: chybi pomocne servery (jen `cargo xtask test`)");
    }
    Ok(p)
}

pub fn ports_quiet(s: &Startup) -> Result<Option<Ports>, String> {
    let fs = Initfs::open(s).map_err(|e| fail("initfs", e))?;
    let Some(cfg) = fs.find("net-test") else {
        return Ok(None);
    };
    let text = core::str::from_utf8(cfg).map_err(|_| String::from("net-test neni UTF-8"))?;
    let get = |key: &str| -> Result<u16, String> {
        text.lines()
            .filter_map(|l| l.split_once('='))
            .find(|(k, _)| k.trim() == key)
            .and_then(|(_, v)| v.trim().parse().ok())
            .ok_or_else(|| format!("net-test: chybi {key}"))
    };
    Ok(Some(Ports {
        echo: get("echo")?,
        udp_echo: get("udp_echo")?,
        dns: get("dns")?,
        closed: get("closed")?,
        refuses: get("refuses")? != 0,
        reset: get("reset")?,
        callback: get("callback")?,
        forwarded: get("forwarded")?,
    }))
}

pub fn host(port: u16) -> SocketAddr {
    SocketAddr::new(HOST, port)
}

pub fn configured(net: &Net) -> Result<(), String> {
    net.wait_configured(Some(Duration::from_secs(15)))
        .map(|_| ())
        .map_err(|e| fail("DHCP", e))
}
