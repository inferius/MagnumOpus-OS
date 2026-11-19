//! Sit pro potomka stejne aplikace (launchd -> init, `docs/cs/rust-std.md`,
//! kapitola Sit potomka podle manifestu).
//!
//! Proces aplikace bez site (napr. UI prohlizece) spousti svuj proces
//! se siti (`org.magnumopus.browser` -> `org.magnumopus.browser.net`):
//! potomek ma dostat relaci podle **sveho** `[network]`, ne zuzenim relace
//! rodice (ta neni). Sit drzi jen init, launchd ji nema: zepta se initu
//! kanalem, ktery mu init dal ridici zpravou `netgrant` (vlakno initu,
//! obsluha nezavisla na smycce supervisoru).
//!
//! Plati jen pro **stejnou aplikaci**: id rodice je teckovy prefix id
//! potomka ([`same_app`]) a oba jsou nainstalovane spolu ([`same_install`]:
//! oba z initfs, nebo potomek je program uvnitr `/apps/<id rodice>/`).
//! Jinak se pouzije dnesni pravidlo (zuzeni relace rodice), aby aplikace
//! bez site nemohla sit pujcit pres cizi program (zmateny zastupce).
//!
//! Pozadavek: `rodic str` (id z manifestu rodice), zdroj rodice
//! ([`super::Source`]), `job rodice u64` (cislo jobu; relace uzivatele),
//! zdroj potomka. Odpoved: `status i32`, `zprava str`; pri uspechu handle
//! relace site (zuzena `[network]` potomka, identita aplikace = id
//! potomka, relace uzivatele jako u rodice). Init manifest potomka cte sam
//! (initfs, disk) a pravidla overi znovu; odmitnuti = `ACCESS_DENIED`
//! s duvodem i do logu.

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

use abi::{Error, Result};
use wire::{Reader, Writer};

use super::Source;

/// Ridici zprava initu pro launchd: `netgrant` + handle kanalu.
pub const CONTROL: &[u8] = b"netgrant";

/// Zadost launchd o sit pro potomka.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Grant {
    /// Id aplikace rodice (z jeho manifestu, launchd ho spustil).
    pub parent_app: String,
    /// Odkud se vzal program rodice.
    pub parent: Source,
    /// Cislo jobu rodice (`JobInfo::id`): init podle nej najde relaci
    /// uzivatele (procesy jobu relace a jeho podjobu).
    pub parent_job: u64,
    /// Odkud se vezme program potomka.
    pub child: Source,
}

impl Grant {
    pub fn encode(&self) -> Vec<u8> {
        let mut w = Writer::new();
        w.str(&self.parent_app);
        self.parent.encode(&mut w);
        w.u64(self.parent_job);
        self.child.encode(&mut w);
        w.finish()
    }

    pub fn decode(b: &[u8]) -> Result<Self> {
        let mut r = Reader::new(b);
        let g = Grant { parent_app: r.str()?, parent: Source::decode(&mut r)?, parent_job: r.u64()?, child: Source::decode(&mut r)? };
        if !r.is_empty() {
            return Err(Error::Corrupted);
        }
        Ok(g)
    }
}

/// Odpoved: `status i32`, `zprava str` (popis odmitnuti).
pub fn encode_reply(r: core::result::Result<(), (Error, &str)>) -> Vec<u8> {
    let mut w = Writer::new();
    match r {
        Ok(()) => {
            w.i32(0).str("");
        }
        Err((e, msg)) => {
            w.i32(e.code()).str(msg);
        }
    }
    w.finish()
}

pub fn decode_reply(b: &[u8]) -> Result<core::result::Result<(), (Error, String)>> {
    let mut r = Reader::new(b);
    let status = r.i32()?;
    let msg = r.str()?;
    if status == 0 {
        return Ok(Ok(()));
    }
    Ok(Err((Error::from_code(i64::from(status)).ok_or(Error::Corrupted)?, msg)))
}

/// Je `child` pomocny program aplikace `parent` (id rodice je teckovy
/// prefix: `org.x.app` -> `org.x.app.net`, ne `org.x.appka` ani samo sebe)?
pub fn same_app(parent: &str, child: &str) -> bool {
    !parent.is_empty() && child.len() > parent.len() + 1 && child.starts_with(parent) && child.as_bytes()[parent.len()] == b'.'
}

/// Jsou rodic a potomek nainstalovani spolu: oba z initfs (obraz systemu,
/// i `--extra`), nebo rodic je aplikace z disku `parent_app` a program
/// potomka lezi v jejim adresari `/apps/<id>/`.
pub fn same_install(parent_app: &str, parent: &Source, child: &Source) -> bool {
    match (parent, child) {
        (Source::Initfs(_), Source::Initfs(_)) => true,
        (Source::App { id, .. }, Source::Path(p) | Source::App { path: p, .. }) if id == parent_app => {
            let dir = format!("{}/{id}/", super::apps::APPS_DIR);
            p.starts_with(&dir) && !p.contains("/../") && !p.ends_with("/..")
        }
        _ => false,
    }
}

/// Obe pravidla najednou; `Err` = duvod odmitnuti pro uzivatele a log.
pub fn check(g: &Grant, child_app: &str) -> core::result::Result<(), String> {
    if !same_app(&g.parent_app, child_app) {
        return Err(format!("{child_app} neni soucast aplikace {} (id rodice musi byt prefix id potomka po teckach)", g.parent_app));
    }
    if !same_install(&g.parent_app, &g.parent, &g.child) {
        return Err(format!("{child_app} neni nainstalovany s aplikaci {} (oba z obrazu systemu, nebo v /apps/{}/)", g.parent_app, g.parent_app));
    }
    Ok(())
}
