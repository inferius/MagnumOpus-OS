//! Testovaci kanal mezi initem a `systest` (Pevny zaklad bod 2, varianta A;
//! `docs/cs/init.md`, kapitola Testy mimo init). Jen testovaci sestaveni: v
//! produkcnim initfs `systest` neni (`xtask/src/testcode.rs`).
//!
//! Protokol popisuje `testctl.idl` (jazyk: `docs/cs/idl.md`); kod zprav
//! je vygenerovany v `idl.rs` (`cargo xtask idl`), duvody kazdeho hacku
//! jsou v komentarich `.idl`. Init ridi poradi sad a predava je systestu
//! (`FromInit::Run`), systest vraci pocty (`FromSystest::Done`) a behem
//! sady vola hacky do stavu initu (`Generation`, `Kill`, `Hold`,
//! `Release`, `Launch`).
//!
//! Capability systestu: handly se stitkem ([`tag`], ne soucast zprav);
//! co init preda, je v `docs/cs/init.md` (Testy mimo init).

#![no_std]

extern crate alloc;

#[rustfmt::skip]
pub mod idl;
pub use idl::*;

#[cfg(test)]
mod idl_tests;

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
