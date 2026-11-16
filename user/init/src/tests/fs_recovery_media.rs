//! Pad fsd s pripojenym vymennym mediem (docs/cs/media.md, Obnova po padu
//! fsd): medium se po obnove vrati do `/media/<jmeno>` a dal cte i pise.
//!
//! Flash disk `OBNOVAFSD` pripoji xtask za behu (QMP, `qmp.rs`
//! `fsd_media_steps`): v plnem behu uz flashky ze startu vytahla sada
//! `vymenna media`. Klient `fsrtest` ma relaci s listkem a `/media`; pred
//! padem cte, zapise a otevre soubor. Po padu: proces media (`volfs`) bezi
//! dal (init drzi konec jeho kanalu), nova instance fsd medium dostane
//! znovu (`removable::replay`), klient se pripoji pres listek a medium cte
//! i pise. Handle otevreny pred padem vrati chybu (handly media drzi fsd,
//! padem zanikly), ne zaseknuti.

use alloc::format;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use core::time::Duration;

use fsproto::perm::Mount;
use fsproto::v2::MEDIA_ROOT;
use libos::{Startup, println, time};

use super::fs_recovery::{Client, TIMEOUT, ask, wait_init_fs, wait_restart};
use super::removable::{count, wait_list};
use super::{TestResult, devices, fail};
use crate::fsd::Recipe;
use crate::supervisor::SUPERVISOR;
use crate::{check, check_eq};

/// Musi sedet s `xtask/src/qmp.rs` (`media::FSD_PLUG`, `FSD_UNPLUG`).
const PLUG: &str = "init: test obnova fsd: zasun flashku";
const UNPLUG: &str = "init: test obnova fsd: vytahni flashku";
/// Jmenovka disku (`xtask/src/mediadisks.rs`, `FSD_LABEL`).
const NAME: &str = "OBNOVAFSD";
const USER: u64 = 4243;

pub fn media_after_crash(s: &Startup) -> TestResult {
    let sys = devices().and_then(|d| d.fs.as_ref()).ok_or("sluzba fsd nebezi")?;
    println!("{PLUG}");
    let r = (|| -> TestResult {
        wait_list(sys, "flash disk testu obnovy", |l| l.iter().any(|m| m.name == NAME))?;
        let mut sup = SUPERVISOR.lock();
        let recipe = Recipe::User { user: USER, groups: Vec::new(), mounts: vec![Mount::new(MEDIA_ROOT, MEDIA_ROOT, 0)] };
        let c = Client::start(&mut sup, s, &recipe)?;
        let root = format!("{MEDIA_ROOT}/{NAME}");

        // Pred padem: cteni, zapis, otevreny soubor.
        check_eq!(ask(&mut sup, s, &c, &format!("read {root}/pred.txt"))?, String::from("ok pred padem\n"), "cteni pred padem");
        check_eq!(ask(&mut sup, s, &c, &format!("write {root}/pred-zapis.txt pred"))?, String::from("ok "), "zapis pred padem");
        let h = ask(&mut sup, s, &c, &format!("open {root}/pred.txt"))?;
        let h: String = h.strip_prefix("ok ").ok_or(format!("open na mediu: {h}"))?.into();
        let volfs = count("volfs");

        // Pad fsd a obnova: medium zpet bez noveho procesu media.
        let p = sup.process("fsd").ok_or("fsd nebezi")?;
        libos::sys::process_kill(p.raw()).map_err(|e| fail("ukonceni fsd", e))?;
        wait_restart(&mut sup, s)?;
        wait_init_fs(&mut sup, s, sys)?;
        let until = time::deadline_after(TIMEOUT);
        loop {
            if sys.media_list().map_err(|e| fail("seznam medii po obnove", e))?.iter().any(|m| m.name == NAME) {
                break;
            }
            if time::now() > until {
                return Err(String::from("medium se po obnove fsd nevratilo do seznamu"));
            }
            sup.step(s, Some(time::deadline_after(Duration::from_millis(20))));
        }
        check_eq!(count("volfs"), volfs, "proces media prezil pad fsd (stejny pocet volfs)");

        // Po obnove: cte i pise (klient se pripojil pres listek).
        check_eq!(ask(&mut sup, s, &c, &format!("read {root}/pred-zapis.txt"))?, String::from("ok pred"), "zapis pred padem zustal");
        check_eq!(ask(&mut sup, s, &c, &format!("write {root}/po-obnove.txt po"))?, String::from("ok "), "zapis po obnove");
        check_eq!(ask(&mut sup, s, &c, &format!("read {root}/po-obnove.txt"))?, String::from("ok po"), "cteni po obnove");
        // Handle z doby pred padem: chyba (ne zaseknuti, `ask` ma termin).
        let old = ask(&mut sup, s, &c, &format!("readh {h}"))?;
        check!(old.starts_with("err "), format!("handle media z doby pred padem: {old}").as_str());
        println!("init: test obnova fsd: medium po obnove cte i pise, stary handle: {old}");
        drop(c);
        Ok(())
    })();
    println!("{UNPLUG}");
    let gone = wait_list(sys, "vytazeny flash disk testu obnovy", |l| !l.iter().any(|m| m.name == NAME)).map(|_| ());
    r.and(gone)
}
