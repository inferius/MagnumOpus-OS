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

use alloc::vec::Vec;

use libos::{Error, Startup, println};
use testctl::{Reply, Request};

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
        let reply = match Request::decode(&msg.data) {
            Some(Request::Run(suite)) => match suites::run(&startup, &suite) {
                Some((passed, failed)) => Reply::Done { passed, failed },
                None => Reply::Unknown(suite),
            },
            Some(Request::Quit) => return 0,
            // Odpoved na hacek mimo sadu (init ji posila jen behem sady).
            Some(Request::HookOk(_) | Request::HookErr(_)) | None => {
                println!("systest: neznamy prikaz testctl");
                return 1;
            }
        };
        if let Err(e) = startup.bootstrap.write(&reply.encode(), Vec::new()) {
            println!("systest: odpoved testctl: {e}");
            return 1;
        }
    }
}
