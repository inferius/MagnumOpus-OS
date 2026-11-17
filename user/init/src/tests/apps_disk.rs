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
//! - seznam pro spoustec obsahuje aplikaci z disku,
//! - varovani puvodu (`warn_origin`, `sys.origin`): soubor bez znacky se
//!   spusti bez dotazu, stazeny az po systemovem dialogu; Esc z QEMU =
//!   zruseno, Enter = spustit (spusteni pak selze na tom, ze testovaci
//!   relace nema job - dialog tim je ale za nami).

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use core::time::Duration;

use fsproto::{FsClient, kind};
use launchproto::Source;
use openwith::msg::Reply;
use libos::initfs::Initfs;
use libos::{Error, Startup, time};

use super::gui::{settle, windows, with};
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
/// Znacky pro klavesy z QEMU (musi sedet s `xtask/src/qmp.rs`, `gui`).
const QEMU_ORIGIN_ESC: &str = "init: test aplikace z disku: dialog puvodu ceka na Esc";
const QEMU_ORIGIN_ENTER: &str = "init: test aplikace z disku: dialog puvodu ceka na Enter";
/// Relace testu pro sluzbu "otevri cestu" (bez prihlaseni).
const TEST_SESSION: u64 = 0x0A11_0001;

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
        "[app]\nid = \"{id}\"\nname = \"Sonda z disku\"\nprogram = \"{program}\"\nargs = [\"okno\"]\n\n[limits]\nmemory = \"32M\"\n\n[[command]]\nname = \"diskprobe\"\n\n[[run]]\nextensions = [\"sonda\"]\nargs = [\"okno\", \"{{path}}\"]\nwarn_origin = true\n"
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
    // `/apps` zalozene testem po sobe smazat (stav po sade, `state.rs`).
    let had_apps = fs.stat("/apps").is_ok();
    let r = prepare(s, fs).and_then(|()| run(s, fs));
    cleanup(fs);
    if !had_apps {
        let _ = fs.remove("/apps");
        let _ = appdisk::refresh();
    }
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
            session: 0,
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
                    return origin_dialog(s, st, &mut sup, fs);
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

/// Zadost "otevri cestu" v relaci testu; ridi sluzbu a supervisor, dokud
/// neprijde odpoved.
fn open_path(s: &Startup, st: &super::gui::State, sup: &mut Supervisor, path: &str, marker: Option<&str>) -> Result<Reply, String> {
    // Predchozi dialog (zrusny Esc) musi zmizet, jinak by se jako
    // "zobrazeny" vzal on.
    if marker.is_some() {
        let gone = time::deadline_after(Duration::from_secs(30));
        while st.gui.status().map_err(|e| fail("stav kompozitoru", e))?.dialogs > 0 {
            if time::now() > gone {
                return Err(String::from("predchozi dialog nezmizel"));
            }
            sup.step(s, Some(time::deadline_after(Duration::from_millis(20))));
        }
    }
    let ep = crate::open::endpoint(TEST_SESSION).map_err(|e| fail("kanal sluzby", e))?;
    let (mine, theirs) = libos::Channel::create().map_err(|e| fail("kanal odpovedi", e))?;
    ep.write(&openwith::msg::request(path), alloc::vec![theirs.into_handle()]).map_err(|e| fail("zadost", e))?;
    let end = time::deadline_after(Duration::from_secs(120));
    // Klavesy z QEMU az po stavu "dialog je na obrazovce a prijima vstup":
    // kompozitor hlasi otevreny dialog, obrazovka je ustalena (snimek
    // s dialogem je venku) a od toho uplynula ochranna doba vstupu dialogu
    // (`comp::dialog::INPUT_DELAY`, 300 ms; drivejsi klavesu dialog
    // zahodi). Pevne cekani od zadosti nestacilo na pretizenem hostiteli
    // (snimek s dialogem se kreslil pres 300 ms).
    let mut said = false;
    loop {
        crate::open::poll(s, sup);
        if let Ok(m) = mine.try_read() {
            return Reply::decode(&m.data).ok_or_else(|| String::from("neplatna odpoved sluzby"));
        }
        if let Some(mk) = marker
            && !said
        {
            // Ustaleni po ohlaseni dialogu = snimek s dialogem je na
            // displeji (klidna obrazovka dalsi snimky nekresli).
            if st.gui.status().map_err(|e| fail("stav kompozitoru", e))?.dialogs >= 1 {
                settle(&st.inspect)?;
                time::sleep(Duration::from_millis(2 * 300));
                libos::println!("{mk}");
                said = true;
            }
        }
        if time::now() > end {
            let status = st.gui.status().map(|x| {
                let mut t = String::new();
                let _ = x.format(&mut t);
                t
            });
            let wins: Vec<String> = windows(&st.inspect).unwrap_or_default().into_iter().map(|w| format!("{} ({}) fokus {}", w.title, w.app, w.focused)).collect();
            return Err(format!("{path}: sluzba neodpovedela; klavesa z QEMU {}; kompozitor {status:?}; okna {wins:?}", if said { "poslana" } else { "neposlana (dialog se neukazal)" }));
        }
        sup.step(s, Some(time::deadline_after(Duration::from_millis(20))));
    }
}

/// Varovani puvodu: soubor bez znacky bez dotazu, stazeny po dialogu.
fn origin_dialog(s: &Startup, st: &mut super::gui::State, sup: &mut Supervisor, fs: &FsClient) -> TestResult {
    put(fs, "/dokumenty/mistni.sonda", b"x")?;
    put(fs, "/dokumenty/stazeny.sonda", b"x")?;
    fs.set_xattr("/dokumenty/stazeny.sonda", fsproto::perm::ORIGIN_XATTR, b"https://example.com/stazeny.sonda\n0")
        .map_err(|e| fail("znacka puvodu", e))?;
    crate::open::test_session(TEST_SESSION, fs.connect().map_err(|e| fail("relace FS", e))?).map_err(|e| fail("relace sluzby", e))?;
    crate::open::set_dialog(st.gui.channel(guiproto::control::DIALOG.as_bytes()).map_err(|e| fail("kanal dialogu", e))?);
    let r = (|| {
        // Bez znacky: rovnou spusteni (selze az na jobu testovaci relace).
        let a = open_path(s, st, sup, "/dokumenty/mistni.sonda", None)?;
        check!(matches!(&a, Reply::Failed(m) if m.contains("nejde spustit")), format!("soubor bez znacky: {a:?}"));
        // Se znackou: dialog, Esc = zruseno.
        let b = open_path(s, st, sup, "/dokumenty/stazeny.sonda", Some(QEMU_ORIGIN_ESC))?;
        check!(matches!(&b, Reply::Failed(m) if m.contains("zrušeno")), format!("stazeny, Esc: {b:?}"));
        // Znovu, Enter = spustit.
        let c = open_path(s, st, sup, "/dokumenty/stazeny.sonda", Some(QEMU_ORIGIN_ENTER))?;
        check!(matches!(&c, Reply::Failed(m) if m.contains("nejde spustit")), format!("stazeny, Enter: {c:?}"));
        // Znacka zustala.
        check!(fs.get_xattr("/dokumenty/stazeny.sonda", fsproto::perm::ORIGIN_XATTR).is_ok(), "znacka puvodu po spusteni zmizela");
        Ok(())
    })();
    crate::open::close_session(TEST_SESSION);
    let _ = fs.remove("/dokumenty/mistni.sonda");
    let _ = fs.remove("/dokumenty/stazeny.sonda");
    r
}
