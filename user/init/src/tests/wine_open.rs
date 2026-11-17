//! Programy Windows z GUI (bod 3 Pouzitelnosti, `docs/cs/windows-vrstva.md`;
//! sada `wine`): Wine jako aplikace z disku a otevreni `.exe`.
//!
//! - Wine (`/apps/org.winehq.wine/app.manifest.toml`) je v registru
//!   aplikaci z disku,
//! - sluzba "otevri cestu" najde pro `putty.exe` asociaci `[[run]]` Wine
//!   (argument = cesta, pracovni adresar = slozka souboru, varovani
//!   puvodu zapnute),
//! - spusteni tak jako ze sluzby (`appdisk::launch_with` s argumenty)
//!   otevre okno PuTTY s identitou Wine.

use alloc::format;
use alloc::string::String;
use alloc::vec;
use core::time::Duration;

use libos::{Startup, println, time};

use super::TestResult;
use super::fail;
use super::wine::{TESTS_APP, fs};
use super::wine_gui::{WINE_ID, wine_windows, with};
use crate::appdisk;
use crate::check;

pub fn open_exe(s: &Startup) -> TestResult {
    let (n, bad) = appdisk::refresh().map_err(|e| fail("registr aplikaci", e))?;
    check!(appdisk::find(WINE_ID).is_some(), format!("Wine neni v registru ({n} aplikaci); odmitnute: {}", bad.join("; ")));
    let exe = format!("{TESTS_APP}/putty.exe");
    let (app, args, cwd, warn) = crate::open::run_target(&exe).ok_or("pro .exe neni asociace [[run]]")?;
    check!(app == WINE_ID && args == vec![exe.clone()] && cwd == TESTS_APP && warn, format!("asociace .exe: {app} {args:?} v {cwd}, varovani {warn}"));
    let msi = crate::open::run_target("/x/setup.msi").ok_or("pro .msi neni asociace")?;
    check!(msi.1 == vec![String::from("msiexec"), String::from("/i"), String::from("/x/setup.msi")], format!("asociace .msi: {:?}", msi.1));
    with(s, |w| {
        let ctx = appdisk::Ctx {
            job: libos::job::current().map_err(|e| fail("job", e))?,
            fs: fs()?.connect().map_err(|e| fail("relace FS", e))?,
            uid: 0,
            home: Some(String::from("/home/wine")),
            session: 0,
        };
        let p = appdisk::launch_with(&mut w.sup, &app, Some(args), Some(cwd), ctx).map_err(|e| fail("spusteni Wine z registru", e))?;
        let end = time::deadline_after(Duration::from_secs(240));
        let win = loop {
            if let Some(x) = wine_windows(w, "PuTTY Configuration")?.into_iter().next() {
                break x;
            }
            if let Ok(code) = p.wait_exit(Some(0)) {
                return Err(format!("Wine skoncilo s kodem {code} bez okna"));
            }
            if time::now() > end {
                let _ = p.kill();
                return Err(String::from("okno PuTTY se neobjevilo"));
            }
            w.sup.step(s, Some(time::deadline_after(Duration::from_millis(20))));
        };
        println!("init: test wine: putty.exe otevreny pres [[run]] Wine: okno {:?}", win.rect);
        let _ = p.kill();
        let _ = p.wait_exit(Some(time::deadline_after(Duration::from_secs(10))));
        let end = time::deadline_after(Duration::from_secs(30));
        while !wine_windows(w, "PuTTY")?.is_empty() {
            if time::now() > end {
                return Err(String::from("okno PuTTY po konci zustalo"));
            }
            w.sup.step(s, Some(time::deadline_after(Duration::from_millis(20))));
        }
        Ok(())
    })
}
