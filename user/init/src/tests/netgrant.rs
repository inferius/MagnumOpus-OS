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
//! - `std-exec-bez` (bez manifestu) take ne.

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
