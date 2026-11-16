//! Kanal init <-> `updated` (textove zpravy, jedna na pozadavek).
//!
//! Pozadavky: `status`, `check`, `install <token hex>`, `rollback-info`,
//! `rollback <token hex>`, `confirm`, `server <url>`. Odpoved: `ok <text>` nebo
//! `err <text>`. Init pred `install` a `rollback` ziska grant ukonu spravy
//! `SYSTEM_UPDATE` (parametry z odpovedi `check` / `rollback-info`);
//! `updated` grant overi u sluzby uctu se stejnymi parametry.

use alloc::string::String;
use alloc::vec::Vec;

/// Delka tokenu grantu (stejna jako `accountproto::elevate::TOKEN_LEN`).
pub const TOKEN_LEN: usize = 16;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Request {
    /// Stav slotu (text pro `update status`).
    Status,
    /// Stahne a overi manifest, vrati [`Summary`] (nic nezapisuje).
    Check,
    /// Nainstaluje verzi z posledniho `check` (grant ukonu).
    Install { token: [u8; TOKEN_LEN] },
    /// Stitek druheho slotu pro navrat (parametry ukonu).
    RollbackInfo,
    /// Navrat na druhy slot pri dalsim startu (grant ukonu).
    Rollback { token: [u8; TOKEN_LEN] },
    /// Start se povedl (init po startu zakladnich sluzeb).
    Confirm,
    /// Nova adresa serveru (zmena nastaveni bez restartu sluzby; sit pusti
    /// jen host a port, se kterymi sluzba startovala).
    Server { url: String },
}

impl Request {
    pub fn encode(&self) -> Vec<u8> {
        let s = match self {
            Request::Status => String::from("status"),
            Request::Check => String::from("check"),
            Request::Install { token } => alloc::format!("install {}", hex(token)),
            Request::RollbackInfo => String::from("rollback-info"),
            Request::Rollback { token } => alloc::format!("rollback {}", hex(token)),
            Request::Confirm => String::from("confirm"),
            Request::Server { url } => alloc::format!("server {url}"),
        };
        s.into_bytes()
    }

    pub fn decode(b: &[u8]) -> Option<Self> {
        let s = core::str::from_utf8(b).ok()?;
        let (cmd, arg) = s.split_once(' ').unwrap_or((s, ""));
        Some(match (cmd, arg) {
            ("status", "") => Request::Status,
            ("check", "") => Request::Check,
            ("install", t) => Request::Install { token: unhex(t)? },
            ("rollback-info", "") => Request::RollbackInfo,
            ("rollback", t) => Request::Rollback { token: unhex(t)? },
            ("confirm", "") => Request::Confirm,
            ("server", u) if !u.is_empty() && u.len() <= 256 && !u.contains(char::is_whitespace) => Request::Server { url: String::from(u) },
            _ => return None,
        })
    }
}

/// Overena verze z `check`: z ni init sestavi parametry ukonu
/// (`accountproto::elevate::SystemUpdate::Install`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Summary {
    pub version: u64,
    pub size: u64,
    pub manifest_sha256: [u8; 32],
    pub label: String,
}

impl Summary {
    pub fn encode(&self) -> String {
        alloc::format!("{} {} {} {}", self.version, self.size, hex(&self.manifest_sha256), self.label)
    }

    pub fn decode(s: &str) -> Option<Self> {
        let mut it = s.splitn(4, ' ');
        Some(Self {
            version: it.next()?.parse().ok()?,
            size: it.next()?.parse().ok()?,
            manifest_sha256: unhex(it.next()?)?,
            label: String::from(it.next().unwrap_or("")),
        })
    }
}

/// Odpoved: `Ok(text)` nebo `Err(text)`.
pub fn reply(r: &Result<String, String>) -> Vec<u8> {
    match r {
        Ok(t) => alloc::format!("ok {t}").into_bytes(),
        Err(t) => alloc::format!("err {t}").into_bytes(),
    }
}

pub fn parse_reply(b: &[u8]) -> Result<String, String> {
    let s = String::from_utf8_lossy(b);
    if let Some(t) = s.strip_prefix("ok") {
        return Ok(String::from(t.strip_prefix(' ').unwrap_or(t)));
    }
    Err(String::from(s.strip_prefix("err ").unwrap_or("neplatna odpoved sluzby aktualizaci")))
}

pub fn hex(b: &[u8]) -> String {
    let mut s = String::with_capacity(b.len() * 2);
    for &x in b {
        for n in [x >> 4, x & 0xF] {
            s.push(char::from(if n < 10 { b'0' + n } else { b'a' + n - 10 }));
        }
    }
    s
}

pub fn unhex<const N: usize>(s: &str) -> Option<[u8; N]> {
    if s.len() != 2 * N {
        return None;
    }
    let mut out = [0u8; N];
    for (i, o) in out.iter_mut().enumerate() {
        *o = u8::from_str_radix(s.get(2 * i..2 * i + 2)?, 16).ok()?;
    }
    Some(out)
}
