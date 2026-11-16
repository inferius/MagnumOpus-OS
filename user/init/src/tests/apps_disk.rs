//! Aplikace z disku (`/apps/<id>/`, `docs/cs/aplikace.md`; sada `gui`):
//! registr initu, launchd a spusteni s roli Gui.
//!
//! - `gui-probe` se zkopiruje z initfs do `/apps/org.magnumopus.diskprobe`
//!   s `app.manifest.toml` (program, argumenty `okno`, prikaz `diskprobe`),
//! - podvrzene aplikace se do registru nedostanou: manifest cizího
//!   vlastnika (uzivatel 1000), `app.id` jine nez jmeno adresare, program
//!   mimo adresar (`..`),
//! - launchd najde aplikaci podle id i podle prikazu (`Source::App`),
//! - asociace `[[run]]` (`.sonda`) da argumenty s cestou a pracovni
//!   adresar slozky souboru,
//! - spusteni pres `appdisk::launch_with`: okno s identitou z manifestu
//!   (gui-probe `okno` skonci 0, kdyz okno dostane `CONFIGURE`),
//! - seznam pro spoustec obsahuje aplikaci z disku.

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use core::time::Duration;

use fsproto::{FsClient, kind};
use launchproto::Source;
use libos::initfs::Initfs;
use libos::{Error, Startup, time};

use super::gui::with;
use super::{TestResult, devices, fail};
use crate::appdisk;
use crate::check;
use crate::supervisor::Supervisor;

const APP: &str = "org.magnumopus.diskprobe";
const DIR: &str = "/apps/org.magnumopus.diskprobe";
/// Podvrzene aplikace: cizi vlastnik, jine id, program mimo adresar.
const FOREIGN: &str = "/apps/org.magnumopus.podvrh";
const MISNAMED: &str = "/apps/org.magnumopus.jinejmeno";
const ESCAPE: &str = "/apps/org.magnumopus.unik";

fn fs() -> Result<&'static FsClient, String> {
    devices().and_then(|d| d.fs.as_ref()).ok_or_else(|| String::from("sluzba fsd nebezi"))
}

fn mkdir(fs: &FsClient, p: &str) -> Result<(), String> {
    match fs.create(p, kind::DIR) {
        Ok(()) | Err(Error::AlreadyExists) => Ok(()),
        Err(e) => Err(fail(p, e)),
    }
}

fn put(fs: &FsClient, p: &str, data: &[u8]) -> Result<(), String> {
    let _ = fs.remove(p);
    fs.create(p, kind::FILE).map_err(|e| fail(p, e))?;
    fs.write(p, 0, data).map_err(|e| fail(p, e))
}

fn manifest(id: &str, program: &str) -> String {
    format!(
        "[app]\nid = \"{id}\"\nname = \"Sonda z disku\"\nprogram = \"{program}\"\nargs = [\"okno\"]\n\n[limits]\nmemory = \"32M\"\n\n[[command]]\nname = \"diskprobe\"\n\n[[run]]\nextensions = [\"sonda\"]\nargs = [\"okno\", \"{{path}}\"]\n"
    )
}

/// Aplikace na disk (program z initfs) a podvrhy.
fn prepare(s: &Startup, fs: &FsClient) -> Result<(), String> {
    let initfs = Initfs::open(s).map_err(|e| fail("initfs", e))?;
    let image = initfs.find("gui-probe").ok_or("gui-probe neni v initfs")?;
    mkdir(fs, "/apps")?;
    for d in [DIR, FOREIGN, MISNAMED, ESCAPE] {
        mkdir(fs, d)?;
        mkdir(fs, &format!("{d}/bin"))?;
        put(fs, &format!("{d}/bin/gui-probe"), image)?;
    }
    put(fs, &format!("{DIR}/app.manifest.toml"), manifest(APP, "bin/gui-probe").as_bytes())?;
    put(fs, &format!("{FOREIGN}/app.manifest.toml"), manifest("org.magnumopus.podvrh", "bin/gui-probe").as_bytes())?;
    fs.set_owner(&format!("{FOREIGN}/app.manifest.toml"), 1000).map_err(|e| fail("vlastnik podvrhu", e))?;
    put(fs, &format!("{MISNAMED}/app.manifest.toml"), manifest(APP, "bin/gui-probe").as_bytes())?;
    put(fs, &format!("{ESCAPE}/app.manifest.toml"), manifest("org.magnumopus.unik", "../org.magnumopus.diskprobe/bin/gui-probe").as_bytes())?;
    Ok(())
}

fn cleanup(fs: &FsClient) {
    for d in [DIR, FOREIGN, MISNAMED, ESCAPE] {
        let _ = fs.remove(&format!("{d}/bin/gui-probe"));
        let _ = fs.remove(&format!("{d}/bin"));
        let _ = fs.remove(&format!("{d}/app.manifest.toml"));
        let _ = fs.remove(d);
    }
    let _ = appdisk::refresh();
}

/// `LOOKUP` u launchd: zdroj programu.
fn lookup(program: &str) -> Result<Source, String> {
    let ch = crate::launch::client().map_err(|e| fail("kanal k launchd", e))?;
    ch.write(&launchproto::simple(launchproto::op::LOOKUP, 1, Some(program)), Vec::new()).map_err(|e| fail("LOOKUP", e))?;
    let m = ch.read(Some(time::deadline_after(Duration::from_secs(5)))).map_err(|e| fail("odpoved", e))?;
    let (_, r) = launchproto::parse_reply(&m.data).map_err(|e| fail("odpoved", e))?;
    let body = r.map_err(|(e, msg)| format!("LOOKUP {program}: {e}: {msg}"))?;
    Source::decode(&mut launchproto::Reader::new(&body)).map_err(|e| fail("zdroj", e))
}

pub fn registry_and_launch(s: &Startup) -> TestResult {
    let fs = fs()?;
    prepare(s, fs)?;
    let r = run(s, fs);
    cleanup(fs);
    r
}

fn run(s: &Startup, fs: &FsClient) -> TestResult {
    let (n, bad) = appdisk::refresh().map_err(|e| fail("registr", e))?;
    let ids: Vec<String> = appdisk::all().into_iter().map(|a| a.id).collect();
    check!(ids.iter().any(|i| i == APP), format!("registr bez {APP}: {ids:?}"));
    for id in ["org.magnumopus.podvrh", "org.magnumopus.jinejmeno", "org.magnumopus.unik"] {
        check!(!ids.iter().any(|i| i == id), format!("podvrh {id} v registru: {ids:?}"));
    }
    let why = bad.join("; ");
    check!(why.contains("vlastnik 1000"), format!("duvod cizi vlastnik: {why}"));
    check!(why.contains("neni jmeno adresare"), format!("duvod jine id: {why}"));
    check!(why.contains("app.program"), format!("duvod program mimo adresar: {why}"));
    libos::println!("init: test aplikace z disku: {n} v registru, odmitnuto {}", bad.len());
    // launchd: podle id i podle prikazu z manifestu.
    let path = format!("{DIR}/bin/gui-probe");
    for name in [APP, "diskprobe"] {
        match lookup(name)? {
            Source::App { id, path: p } if id == APP && p == path => {}
            other => return Err(format!("LOOKUP {name}: {other:?}")),
        }
    }
    check!(appdisk::launcher_lines().contains(&format!("{APP}\tSonda z disku\tsingle")), "spoustec bez aplikace z disku");
    // Spusteni s roli Gui (identita z manifestu): `okno` skonci 0.
    with(|st| {
        let mut sup = Supervisor::for_tests(Duration::from_secs(10));
        st.gui.register(&mut sup);
        let ctx = appdisk::Ctx {
            job: libos::job::current().map_err(|e| fail("job", e))?,
            fs: fs.connect().map_err(|e| fail("relace FS", e))?,
            uid: 0,
            home: None,
        };
        // Jako dvojklik na soubor `.sonda`: asociace [[run]] aplikace z disku.
        let (app, args, cwd, _) = crate::open::run_target("/dokumenty/mereni.sonda").ok_or("pro .sonda neni asociace [[run]]")?;
        check!(app == APP && args == ["okno", "/dokumenty/mereni.sonda"] && cwd == "/dokumenty", format!("asociace .sonda: {app} {args:?} v {cwd}"));
        let p = appdisk::launch_with(&mut sup, &app, Some(args), Some(cwd), ctx).map_err(|e| fail("spusteni z disku", e))?;
        let end = time::deadline_after(Duration::from_secs(60));
        loop {
            match p.wait_exit(Some(time::deadline_after(Duration::from_millis(2)))) {
                Ok(code) => {
                    check!(code == 0, format!("gui-probe z disku: kod {code} (3 = bez relace okna, 4 = odmitnuto)"));
                    return Ok(());
                }
                Err(Error::TimedOut) if time::now() <= end => {
                    sup.step(s, Some(time::deadline_after(Duration::from_millis(20))));
                }
                Err(e) => {
                    let _ = p.kill();
                    return Err(fail("cekani na gui-probe", e));
                }
            }
        }
    })
}
