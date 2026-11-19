//! Vnejsi std programy z `cargo xtask ... --extra <adresar>` (prohlizec,
//! `docs/cs/rust-std.md`, kapitola Vnejsi programy v obrazu).
//!
//! xtask je da do initfs s manifestem a jejich jmena do souboru
//! `extra-apps`. Init z nich udela aplikace spoustece (jako aplikace
//! z disku: relace uzivatele, okno, zvuk, sit podle manifestu, spusteni
//! pres launchd jmenem programu); `[app] hidden = true` (pomocny proces,
//! napr. proces obsahu prohlizece) ve spousteci neni, launchd ho spusti
//! jmenem dal. Systemova aplikace (odznak) to nikdy neni: program je
//! sestaveny mimo repozitar systemu.

use alloc::string::String;
use alloc::vec::Vec;

use launchproto::apps::DiskApp;
use libos::initfs::Initfs;
use libos::{Error, Process, Result, Startup, println};
use manifest::Manifest;

use crate::supervisor::Supervisor;

/// Soubor initfs se jmeny programu (`xtask/src/extra.rs`, `LIST`).
pub const LIST: &str = "extra-apps";

/// Jmena vnejsich programu v initfs.
pub fn programs(startup: &Startup) -> Vec<String> {
    let Ok(fs) = Initfs::open(startup) else { return Vec::new() };
    programs_in(&fs)
}

/// Jako [`programs`] nad uz otevrenym initfs.
pub fn programs_in(fs: &Initfs) -> Vec<String> {
    let Some(text) = fs.find(LIST).and_then(|t| core::str::from_utf8(t).ok()) else { return Vec::new() };
    text.lines().map(str::trim).filter(|l| !l.is_empty()).map(String::from).collect()
}

/// Program jako aplikace (manifest z initfs); `None` = bez platneho
/// manifestu (xtask ho kontroluje, tady jen do logu).
fn app(fs: &Initfs, program: &str) -> Option<DiskApp> {
    let text = fs.find(&alloc::format!("{program}.manifest.toml")).and_then(|t| core::str::from_utf8(t).ok())?;
    match Manifest::parse(text) {
        Ok(m) => Some(DiskApp {
            id: m.id,
            name: m.name,
            dir: String::new(),
            program: String::from(program),
            args: m.args,
            manifest: String::from(text),
        }),
        Err(e) => {
            println!("init: vnejsi program {program}: manifest: {}", e.0);
            None
        }
    }
}

/// Vsechny vnejsi programy jako aplikace.
pub fn apps(startup: &Startup) -> Vec<DiskApp> {
    let Ok(fs) = Initfs::open(startup) else { return Vec::new() };
    programs(startup).iter().filter_map(|p| app(&fs, p)).collect()
}

/// Radky spoustece (bez `hidden`).
pub fn launcher_lines(startup: &Startup) -> String {
    apps(startup).iter().map(crate::appdisk::launcher_line).collect()
}

/// Je `id` vnejsi program (a ne skryty)?
pub fn find(startup: &Startup, id: &str) -> Option<DiskApp> {
    apps(startup).into_iter().find(|a| a.id == id && Manifest::parse(&a.manifest).is_ok_and(|m| !m.hidden))
}

/// Spusti vnejsi program `a` v relaci `session` (ze spoustece).
pub fn launch(startup: &Startup, sup: &mut Supervisor, id: &str, session: u64) -> Result<Process> {
    let a = find(startup, id).ok_or(Error::NotFound)?;
    let ctx = crate::appdisk::Ctx {
        job: crate::session::job(session)?,
        fs: crate::session::connect(session)?,
        uid: crate::session::uid(session).unwrap_or(0),
        home: crate::session::user_name(session).map(|u| alloc::format!("/home/{u}")),
        session,
    };
    let p = crate::appdisk::launch_app(sup, &a, &a.program, None, None, ctx)?;
    println!("init: vnejsi program {} spusten v relaci {session}", a.program);
    crate::appdisk::track(session, &p)?;
    Ok(p)
}
