//! Testovaci kanal mezi initem a `systest` (Pevny zaklad bod 2, varianta A;
//! `docs/cs/init.md`, kapitola Testy mimo init). Jen testovaci sestaveni: v produkcnim initfs
//! `systest` neni (`xtask/src/testcode.rs`).
//!
//! Init ridi poradi sad (`SUITES`, filtr `--only`, kontrola stavu po sade)
//! a sadu, kterou uz ma `systest`, mu preda ([`Request::Run`]). `systest`
//! vypisuje radky `[ok]` / `[SELHAL]` sam (stejny format, xtask ani QMP se
//! nemeni) a vrati pocty ([`Reply::Done`]).
//!
//! Protokol je zamerne rucni a jednoduchy (kandidat na prevod do IDL): jedna
//! zprava kanalu = jeden textovy prikaz, bez handlu.
//!
//! Operace a proc nejdou verejnym protokolem:
//! - `run <sada>` / `done <proslo> <selhalo>` / `unknown <sada>`: rizeni
//!   behu testu - neni to sluzba systemu, jen poradi sad a vysledek.
//! - `quit`: konec behu (systest skonci s kodem 0).
//!
//! Hacky do stavu initu (supervisor, registry) pribudou az s presunem sad,
//! ktere je potrebuji (krok 3), kazdy s duvodem tady.
//!
//! Capability systestu: handly se stitkem ([`tag`]); co init preda, je
//! v `docs/cs/init.md` (Testy mimo init).

#![no_std]

extern crate alloc;

use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

/// Stitky handlu, ktere systest dostane od initu (`StartHandle::tagged`).
pub mod tag {
    /// Ridici (korenova) relace FS (`connect_control`). Sady FS testuji
    /// opravneni `/`, datasety, scrub a historii celeho svazku: uzivatelska
    /// relace by je nevidela. Uzsi relace pro sady, ktere ji nepotrebuji,
    /// az pribudou.
    pub const FS: u32 = 1;
}

/// Init -> systest.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Request {
    /// Spust vsechny testy sady (jmeno ze `SUITES` initu).
    Run(String),
    /// Konec behu.
    Quit,
}

/// Systest -> init.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reply {
    /// Sada dobehla: pocty testu.
    Done { passed: u32, failed: u32 },
    /// Systest sadu nema (init ji ma pustit sam nebo ohlasit chybu).
    Unknown(String),
}

impl Request {
    pub fn encode(&self) -> Vec<u8> {
        match self {
            Request::Run(s) => format!("run {s}").into_bytes(),
            Request::Quit => b"quit".to_vec(),
        }
    }

    pub fn decode(b: &[u8]) -> Option<Self> {
        let t = core::str::from_utf8(b).ok()?;
        match t.split_once(' ') {
            Some(("run", s)) if !s.is_empty() => Some(Request::Run(s.to_string())),
            None if t == "quit" => Some(Request::Quit),
            _ => None,
        }
    }
}

impl Reply {
    pub fn encode(&self) -> Vec<u8> {
        match self {
            Reply::Done { passed, failed } => format!("done {passed} {failed}").into_bytes(),
            Reply::Unknown(s) => format!("unknown {s}").into_bytes(),
        }
    }

    pub fn decode(b: &[u8]) -> Option<Self> {
        let t = core::str::from_utf8(b).ok()?;
        let (op, rest) = t.split_once(' ')?;
        match op {
            "done" => {
                let (p, f) = rest.split_once(' ')?;
                Some(Reply::Done { passed: p.parse().ok()?, failed: f.parse().ok()? })
            }
            "unknown" if !rest.is_empty() => Some(Reply::Unknown(rest.to_string())),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests;
