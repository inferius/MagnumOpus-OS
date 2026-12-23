//! Jmena cest v shellu tak, jak jsou ulozena ve FS (sada `shell`): fsd
//! nerozlisuje velikost pismen, `cd stažené` projde, ale pracovni slozka
//! (zprava `Cwd` pro vyzvu okna, `pwd`) a doplnovani Tabem ukazuji ulozene
//! `Stažené`. Bez diakritiky se jmeno neshoduje.

use alloc::string::String;
use alloc::vec::Vec;
use core::time::Duration;

use libos::time;
use shlang::value::Value;
use term::ctl::Registry;
use term::proto::{ClientMsg, ServerMsg};

use super::shell::{Reg, Window, start_termd_with};
use super::TestResult;

const DIR: &str = "/shell-jmena";

/// Spusti `cd` (nebo jiny radek) a vrati adresar relace ze zpravy `Cwd`,
/// kterou okno dostane po bloku (z ni kresli vyzvu).
fn cwd_after(w: &Window, id: u64, line: &str) -> Result<String, String> {
    w.send(ClientMsg::Run { session: id, line: line.into() })?;
    let mut ok = None;
    loop {
        match w.recv()? {
            ServerMsg::BlockEnd { ok: o, session, .. } if session == id => ok = Some(o),
            ServerMsg::Cwd { session, cwd } if session == id && ok.is_some() => {
                return if ok == Some(true) { Ok(cwd) } else { Err(alloc::format!("'{line}' selhal")) };
            }
            _ => {}
        }
    }
}

fn completions(w: &Window, id: u64, line: &str) -> Result<Vec<String>, String> {
    w.send(ClientMsg::Complete { session: id, line: line.into(), cursor: line.len() as u32, seq: 78 })?;
    let items = w.reply(|m| match m {
        ServerMsg::Completions { seq: 78, items, .. } => Some(items.clone()),
        _ => None,
    })?;
    Ok(items.into_iter().map(|(t, _, _)| t).collect())
}

pub(super) fn stored_names(s: &libos::Startup) -> TestResult {
    let mut reg = Reg { store: Registry::default(), chan: None };
    let (proc, w) = start_termd_with(s, &mut reg, None)?;
    w.send(ClientMsg::Attach { session: 0 })?;
    let id = match w.recv()? {
        ServerMsg::Attached { session, .. } => session,
        other => return Err(alloc::format!("cekal jsem Attached: {other:?}")),
    };
    let r = (|| -> TestResult {
        w.ok(id, "mkdir -p /shell-jmena/Stažené/Dokumenty")?;
        // Jina velikost pismen: vyzva i `pwd` s ulozenym jmenem.
        crate::check_eq!(cwd_after(&w, id, "cd /shell-jmena/stažené")?, "/shell-jmena/Stažené", "cd jinou velikosti");
        crate::check_eq!(w.value(id, "pwd")?, Value::str("/shell-jmena/Stažené"), "pwd");
        // Relativni vnorena cesta, `..` a znovu dolu.
        crate::check_eq!(cwd_after(&w, id, "cd DOKUMENTY")?, "/shell-jmena/Stažené/Dokumenty", "vnorena slozka");
        crate::check_eq!(cwd_after(&w, id, "cd ../../STAŽENÉ/dokumenty")?, "/shell-jmena/Stažené/Dokumenty", "cesta s ..");
        crate::check_eq!(cwd_after(&w, id, "cd /")?, "/", "koren");
        // Bez diakritiky slozka neexistuje.
        let (_, ok) = w.run(id, "cd /shell-jmena/stazene")?;
        crate::check!(!ok, "cd bez diakritiky musi selhat");
        // Doplnovani: bez ohledu na velikost pismen, napsane se nahradi
        // ulozenym jmenem; bez diakritiky nic.
        let c = completions(&w, id, "cd /shell-jmena/st")?;
        crate::check_eq!(c, alloc::vec![String::from("/shell-jmena/Stažené/")], "doplneni st");
        let c = completions(&w, id, "cd /SHELL-JMENA/stažené/do")?;
        crate::check_eq!(c, alloc::vec![String::from("/shell-jmena/Stažené/Dokumenty/")], "doplneni vnorene cesty");
        let c = completions(&w, id, "cd /shell-jmena/staz")?;
        crate::check!(c.is_empty(), alloc::format!("bez diakritiky nic: {c:?}"));
        Ok(())
    })();
    let _ = w.ok(id, &alloc::format!("cd /; rm -r {DIR}"));
    drop(w);
    let _ = proc.wait_exit(Some(time::deadline_after(Duration::from_secs(5))));
    drop(reg);
    r
}
