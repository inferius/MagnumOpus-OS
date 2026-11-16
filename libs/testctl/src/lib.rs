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
//! zprava kanalu = jeden textovy prikaz; handle nese jen odpoved na
//! `hook launch`.
//!
//! Operace a proc nejdou verejnym protokolem:
//! - `run <sada>` / `done <proslo> <selhalo>` / `unknown <sada>`: rizeni
//!   behu testu - neni to sluzba systemu, jen poradi sad a vysledek.
//! - `quit`: konec behu (systest skonci s kodem 0).
//!
//! Hacky do stavu initu ([`Hook`], systest -> init behem sady, init odpovi
//! `hookok <text>` / `hookerr <chyba>`). Supervisor bezi jen v initu; init
//! ho behem cekani na sadu ridi sam (listky `NARROW`/`RECONNECT`, jako
//! drive testy v initu):
//! - `hook generation <sluzba>` -> `<generace> running|stopped` nebo
//!   `none`: testy obnovy (libd) overuji novou generaci po padu. Generace
//!   je stav registru supervisoru, verejny protokol ji nema (klienti ji
//!   nepotrebuji, listek je zakryje).
//! - `hook kill <sluzba>` -> `<generace pred>`: zamerny pad sluzby
//!   (`Supervisor::kill_for_test`, nepocita se do limitu restartu). Jen
//!   sluzby ze seznamu initu (`systest.rs`, `KILLABLE`: `libd`) - verejny
//!   protokol zabijeni sluzeb nema a mit nebude.
//! - `hook launch` -> `hookok` + handle: novy klientsky kanal sluzby
//!   spousteni `launchd` (`launch::client` initu). Programy testu (ctest,
//!   std-proc) ho dostavaji jako svuj kanal ke spousteni, kazdy vlastni;
//!   klientsky kanal launchd neumi vytvorit dalsi (to umi jen init pres
//!   ridici kanal launchd, ktery systest nedostane).
//! - `hook hold` / `hook release`: init prestane / zacne ridit supervisor.
//!   Test poradi "pad libd driv, nez supervisor zpracuje `ADOPT`" potrebuje
//!   chvili, kdy supervisor nebezi; mimo testy ho nikdo nezastavuje.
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
    /// Relace site jen s pravy klienta (`rights::CLIENT`) a cilem hostitel
    /// slirp (10.0.2.2, TCP i UDP): sady std, cstd a cpp mluvi s pomocnymi
    /// servery hostitele (`xtask/src/nethelper.rs`). Zadny koren site,
    /// zadne naslouchani; testy si z ni delaji jeste uzsi relace.
    pub const NET: u32 = 2;
}

/// Init -> systest.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Request {
    /// Spust vsechny testy sady (jmeno ze `SUITES` initu).
    Run(String),
    /// Konec behu.
    Quit,
    /// Odpoved na [`Hook`]: vysledek, nebo jmeno chyby.
    HookOk(String),
    HookErr(String),
}

/// Hacek do stavu initu (systest -> init behem sady), duvody v hlavicce.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Hook {
    Generation(String),
    Kill(String),
    Hold,
    Release,
    Launch,
}

/// Systest -> init.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reply {
    /// Sada dobehla: pocty testu.
    Done { passed: u32, failed: u32 },
    /// Systest sadu nema (init ji ma pustit sam nebo ohlasit chybu).
    Unknown(String),
    /// Hacek behem sady (init odpovi `Request::HookOk/HookErr`).
    Hook(Hook),
}

impl Request {
    pub fn encode(&self) -> Vec<u8> {
        match self {
            Request::Run(s) => format!("run {s}").into_bytes(),
            Request::Quit => b"quit".to_vec(),
            Request::HookOk(t) => format!("hookok {t}").into_bytes(),
            Request::HookErr(e) => format!("hookerr {e}").into_bytes(),
        }
    }

    pub fn decode(b: &[u8]) -> Option<Self> {
        let t = core::str::from_utf8(b).ok()?;
        match t.split_once(' ') {
            Some(("run", s)) if !s.is_empty() => Some(Request::Run(s.to_string())),
            Some(("hookok", s)) => Some(Request::HookOk(s.to_string())),
            Some(("hookerr", s)) => Some(Request::HookErr(s.to_string())),
            None if t == "quit" => Some(Request::Quit),
            None if t == "hookok" => Some(Request::HookOk(String::new())),
            _ => None,
        }
    }
}

impl Reply {
    pub fn encode(&self) -> Vec<u8> {
        match self {
            Reply::Done { passed, failed } => format!("done {passed} {failed}").into_bytes(),
            Reply::Unknown(s) => format!("unknown {s}").into_bytes(),
            Reply::Hook(Hook::Generation(s)) => format!("hook generation {s}").into_bytes(),
            Reply::Hook(Hook::Kill(s)) => format!("hook kill {s}").into_bytes(),
            Reply::Hook(Hook::Hold) => b"hook hold".to_vec(),
            Reply::Hook(Hook::Release) => b"hook release".to_vec(),
            Reply::Hook(Hook::Launch) => b"hook launch".to_vec(),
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
            "hook" => Some(Reply::Hook(match rest.split_once(' ') {
                Some(("generation", s)) if !s.is_empty() => Hook::Generation(s.to_string()),
                Some(("kill", s)) if !s.is_empty() => Hook::Kill(s.to_string()),
                None if rest == "hold" => Hook::Hold,
                None if rest == "release" => Hook::Release,
                None if rest == "launch" => Hook::Launch,
                _ => return None,
            })),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests;
