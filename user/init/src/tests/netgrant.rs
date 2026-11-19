//! Sada `sit potomka`: relace site potomka podle jeho manifestu
//! (`launchproto::netgrant`, init `netgrant.rs`, `docs/cs/rust-std.md`).
//!
//! `std-exec-app` (aplikace `org.magnumopus.std-exec-app` bez `[network]`)
//! spusteny launchd spusti se siti (`CommandExt::network`):
//!
//! - `std-exec-app-net` (`org.magnumopus.std-exec-app.net`, `[network]`,
//!   oba z initfs) sit dostane (`sit: ano`),
//! - `std-exec` (cizi aplikace se siti) ji nedostane: rodic bez site si
//!   ji nesmi pujcit pres cizi program (spusteni skonci `AccessDenied`),
//! - `std-exec-bez` (bez manifestu) take ne,
//! - stejnou cestou jako ze spoustece (`appdisk::launch_app`: relace FS
//!   uzivatele, okno, zvuk a sit od initu podle manifestu, launchd jmenem
//!   programu): pomocny proces s `ask` a pravidly cilu sit dostane (relace
//!   od initu se v launchd uz nezuzuje podruhe).

use alloc::format;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use core::time::Duration;

use launchproto::{Launch, Role};
use libos::{Channel, Error, Process, Startup, time};

use super::{Test, TestResult, fail};
use crate::check;

pub const TESTS: &[Test] = &[
    ("pomocny proces stejne aplikace dostane sit podle manifestu", same_app),
    ("cizi program ani program bez manifestu sit nedostane", foreign),
    ("aplikace spustena jako ze spoustece: pomocny proces s ask dostane sit", from_launcher),
    // Posledni: kompozitor sady skonci.
    ("konec - kompozitor sady skonci", finish),
];

const LIMIT: Duration = Duration::from_secs(30);

/// `std-exec-app spawn-net <child>` pres launchd (job, stdout, stderr, bez
/// site); vraci jeho vystup.
fn run_app(child: &str) -> Result<String, String> {
    let launch = crate::launch::client().map_err(|e| fail("kanal k launchd", e))?;
    let params = libos::params::Params {
        cwd: b"/".to_vec(),
        args: ["std-exec-app", "spawn-net", child].iter().map(|a| a.as_bytes().to_vec()).collect(),
        env: Vec::new(),
        flags: 0,
        fds: Vec::new(),
    }
    .encode()
    .map_err(|e| fail("blok parametru", e))?;
    let req = Launch { program: String::from("std-exec-app"), flags: 0, roles: vec![Role::Job, Role::Stdout, Role::Stderr], params }
        .encode(1)
        .map_err(|e| fail("pozadavek", e))?;
    let job = libos::job::current().map_err(|e| fail("job", e))?;
    let (out, out_child) = Channel::create().map_err(|e| fail("kanal stdout", e))?;
    let (err, err_child) = Channel::create().map_err(|e| fail("kanal stderr", e))?;
    launch
        .write(&req, vec![job.duplicate(None).map_err(|e| fail("job", e))?.into_handle(), out_child.into_handle(), err_child.into_handle()])
        .map_err(|e| fail("LAUNCH", e))?;
    let m = launch.read(Some(time::deadline_after(Duration::from_secs(10)))).map_err(|e| fail("odpoved launchd", e))?;
    let (_, r) = launchproto::parse_reply(&m.data).map_err(|e| fail("odpoved launchd", e))?;
    if let Err((e, msg)) = r {
        return Err(format!("launchd: {e}: {msg}"));
    }
    let mut hs = m.handles;
    let _control = hs.pop();
    let process = Process::from_handle(hs.pop().ok_or("chybi proces")?);
    let end = time::deadline_after(LIMIT);
    let mut text = Vec::new();
    loop {
        for ch in [&out, &err] {
            while let Ok(m) = ch.try_read() {
                text.extend_from_slice(&m.data);
            }
        }
        match process.wait_exit(Some(time::deadline_after(Duration::from_millis(20)))) {
            Ok(_) => break,
            Err(Error::TimedOut) if time::now() <= end => {}
            Err(e) => {
                let _ = process.kill();
                return Err(format!("std-exec-app: {e}; {}", String::from_utf8_lossy(&text)));
            }
        }
    }
    for ch in [&out, &err] {
        while let Ok(m) = ch.try_read() {
            text.extend_from_slice(&m.data);
        }
    }
    Ok(String::from_utf8_lossy(&text).into_owned())
}

fn same_app(_: &Startup) -> TestResult {
    let out = run_app("std-exec-app-net")?;
    check!(out.contains("potomek: sit: ano"), format!("pomocny proces stejne aplikace bez site: {out}"));
    Ok(())
}

fn foreign(_: &Startup) -> TestResult {
    let out = run_app("std-exec")?;
    check!(out.contains("potomek: chyba PermissionDenied"), format!("cizi program dostal sit nebo jina chyba: {out}"));
    let out = run_app("std-exec-bez")?;
    check!(out.contains("potomek: sit: ne") || out.contains("potomek: chyba"), format!("program bez manifestu: {out}"));
    check!(!out.contains("sit: ano"), format!("program bez manifestu dostal sit: {out}"));
    Ok(())
}

/// Jako `extra::launch` ze spoustece: `appdisk::launch_app` s relaci FS
/// uzivatele (`connect_as`), vlastnim jobem a supervisorem testu (okno);
/// vysledek je kod `std-exec-app` (0 = potomek mel sit).
fn from_launcher(s: &Startup) -> TestResult {
    super::browser::ensure_gui(s)?;
    let fs = libos::initfs::Initfs::open(s).map_err(|e| fail("initfs", e))?;
    let text = fs.find("std-exec-app.manifest.toml").and_then(|t| core::str::from_utf8(t).ok()).ok_or("chybi manifest std-exec-app")?;
    let m = manifest::Manifest::parse(text).map_err(|e| format!("manifest: {}", e.0))?;
    let app = launchproto::apps::DiskApp {
        id: m.id.clone(),
        name: m.name.clone(),
        dir: String::new(),
        program: String::from("std-exec-app"),
        args: vec![String::from("spawn-net"), String::from("std-exec-app-net")],
        manifest: String::from(text),
    };
    let mut tasks = super::tasks::Watch::new("test-spoustec", true)?;
    super::gui::with(|st| {
        let mut sup = crate::supervisor::Supervisor::for_tests(Duration::from_secs(10));
        st.gui.register(&mut sup);
        let job = libos::job::Job::create(&libos::job::current().map_err(|e| fail("job", e))?).map_err(|e| fail("job aplikace", e))?;
        let ctx = crate::appdisk::Ctx { job: job.duplicate(None).map_err(|e| fail("job", e))?, fs: super::browser::user_fs()?, uid: accountproto::ids::FIRST_USER, home: None, session: 0 };
        let p = crate::appdisk::launch_app(&mut sup, &app, "std-exec-app", None, None, ctx).map_err(|e| fail("launch_app", e))?;
        let end = time::deadline_after(LIMIT);
        let code = loop {
            match p.wait_exit(Some(time::deadline_after(Duration::from_millis(20)))) {
                Ok(c) => break c,
                Err(Error::TimedOut) if time::now() <= end => {
                    sup.step(s, Some(time::deadline_after(Duration::from_millis(20))));
                }
                Err(e) => {
                    let _ = job.kill(0);
                    return Err(fail("std-exec-app", e));
                }
            }
        };
        let _ = job.kill(0);
        check!(code == 0, format!("pomocny proces aplikace ze spoustece bez site: kod {code} (4 = bez site, 5 = spusteni selhalo; log launchd/init)"));
        Ok(())
    })?;
    // Uloha aplikace ze spoustece (jeji pomocny proces je proces jejiho
    // jobu, ne zvlastni uloha), po konci hotova.
    tasks.until("uloha aplikace ze spoustece", |t| {
        t.iter().any(|t| t.who == "org.magnumopus.std-exec-app" && t.state.finished())
            && !t.iter().any(|t| t.name.contains("std-exec-app-net"))
    })
}

fn finish(_: &Startup) -> TestResult {
    super::browser::stop_gui();
    Ok(())
}
