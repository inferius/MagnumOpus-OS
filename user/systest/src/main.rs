//! systest: testy userspace mimo init (Pevny zaklad bod 2, varianta A;
//! `docs/cs/init.md`, kapitola Testy mimo init).
//!
//! Jen testovaci sestaveni: init ho v testovacim behu (`TEST_RUN`) spusti
//! a sady, ktere uz jsou tady, mu preda pres testovaci kanal (`testctl`,
//! bootstrap kanal). Init dal ridi poradi sad, filtr `--only` a kontrolu
//! stavu po sade; systest vypisuje radky `[ok]` / `[SELHAL]` / `[pomaly]`
//! ve stejnem tvaru jako drive init (xtask, QMP a souhrn CI se nemeni).
//!
//! Capability (vse dostane od initu vyslovne, `docs/cs/init.md`, kapitola Testy mimo init):
//! - bootstrap kanal = `testctl` (rizeni behu, ne sluzba systemu),
//! - initfs (programy testu: `echo`, ...),
//! - ridici relace FS (`testctl::tag::FS`, sady FS).
//!
//! Pad testu = pad systestu, ne initu: init sadu oznaci za selhanou
//! a pro dalsi sadu spusti systest znovu.

#![no_std]
#![no_main]

extern crate alloc;

mod ctl;
mod suites;


use libos::{Error, Startup, println};
use libos::Handle;
use testctl::{FromInit, FromSystest, RunError, VERSION};

libos::entry!(main);

fn main(mut startup: Startup) -> i64 {
    suites::init(&mut startup);
    loop {
        let msg = match startup.bootstrap.read(None) {
            Ok(m) => m,
            // Init kanal zavrel (konec behu).
            Err(Error::PeerClosed) => return 0,
            Err(e) => {
                println!("systest: chyba cteni testctl: {e}");
                return 1;
            }
        };
        let check = |h: &Handle, kind: u32, rights: u32| libos::sys::handle_matches(h.raw(), kind, rights);
        let reply = match FromInit::decode(&msg.data, msg.handles, VERSION, &check) {
            Ok(FromInit::Run { suite }) => match suites::run(&startup, &suite) {
                Some((passed, failed)) => FromSystest::Done { passed, failed },
                None => FromSystest::ErrorMessage { code: RunError::UnknownSuite.to_raw() },
            },
            Ok(FromInit::Quit {}) => return 0,
            // Odpoved na hacek mimo sadu (init ji posila jen behem sady).
            Ok(_) | Err(_) => {
                println!("systest: neocekavana zprava testctl");
                return 1;
            }
        };
        let Ok((data, hs)) = reply.encode::<Handle>(VERSION) else {
            println!("systest: odpoved testctl nejde zakodovat");
            return 1;
        };
        if let Err(e) = startup.bootstrap.write(&data, hs) {
            println!("systest: odpoved testctl: {e}");
            return 1;
        }
    }
}
