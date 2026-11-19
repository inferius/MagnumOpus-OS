//! Sada "ucty": graficky program z terminalu (sluzba exec initu,
//! `user/init/src/exec.rs`, `window`).
//!
//! Program s `[window]` v manifestu (`gui-probe-okno`) dostane z relace
//! terminalu relaci okna jako ze spoustece a okno otevre; stejny program
//! bez `[window]` (`gui-probe`) relaci nedostane. Program s oknem, ktery
//! bezi dele nez prodleva vyzvy vstupu a sam skonci (zavreni okna), nedostane
//! vyzvu vstupu a dalsi radek jde zase shellu.

use alloc::string::String;
use alloc::vec::Vec;

use accountproto::client::SelfService;
use libos::Startup;
use shlang::value::Value;
use term::proto::{ClientMsg, Item, ServerMsg};

use super::accounts::{alice_uid, sign_in};
use super::shell::{Reg, start_termd_fs};
use super::{TestResult, fail};
use crate::check;

pub fn window_programs(s: &Startup) -> TestResult {
    let uid = alice_uid()?;
    let session = sign_in(uid)?;
    let r = (|| {
        super::browser::ensure_gui(s)?;
        super::gui::with(|st| {
            *crate::gui::TEST_COMPD.lock() = Some(st.gui.shared.clone());
            Ok(())
        })?;
        run(s, session)
    })();
    *crate::gui::TEST_COMPD.lock() = None;
    super::browser::stop_gui();
    crate::exec::close_session(session);
    let out = SelfService(crate::session::take_self(session).ok_or_else(|| String::from("kanal self"))?).logout();
    r?;
    out.map_err(|e| fail("odhlaseni", e))
}

fn values(items: &[Item]) -> Vec<String> {
    items
        .iter()
        .filter_map(|i| match i {
            Item::Value(Value::Str(s)) => Some(s.clone()),
            _ => None,
        })
        .collect()
}

fn run(s: &Startup, session: u64) -> TestResult {
    let fs = crate::session::connect(session).map_err(|e| fail("relace FS", e))?;
    let exec = crate::exec::endpoint(session).map_err(|e| fail("kanal exec", e))?;
    let mut reg = Reg { store: Default::default(), chan: None };
    reg.store.home = String::from("/home/alice");
    let (proc, w) = start_termd_fs(s, &mut reg, fs, None, Some(exec))?;
    let r = (|| -> TestResult {
        w.send(ClientMsg::Attach { session: 0 })?;
        let id = match w.recv()? {
            ServerMsg::Attached { session, .. } => session,
            other => return Err(alloc::format!("cekal jsem Attached: {other:?}")),
        };
        // S [window] okno ano (program ho otevre a skonci).
        let v = values(&w.ok(id, "gui-probe-okno okno")?);
        check!(v == ["gui-probe: okno otevreno"], alloc::format!("program s [window] z terminalu: {v:?}"));
        // Bez [window] relaci okna nedostane (gui-probe skonci kodem
        // "bez relace").
        let (items, ok) = w.run(id, "gui-probe okno")?;
        check!(!ok && !values(&items).iter().any(|v| v.contains("otevreno")), alloc::format!("program bez [window] dostal okno: {items:?}"));
        // Program s oknem bezi vterinu a skonci: zadna vyzva vstupu
        // (`launched::WINDOW`), blok skonci a dalsi radek zpracuje shell.
        let mut tasks = super::tasks::Watch::new("test-exec", true)?;
        w.send(ClientMsg::Run { session: id, line: "gui-probe-okno chvili".into() })?;
        let mut ours = None;
        let mut out = Vec::new();
        loop {
            match w.recv()? {
                ServerMsg::BlockStart { block, .. } if ours.is_none() => ours = Some(block),
                ServerMsg::Ask { question, .. } => return Err(alloc::format!("program s oknem dostal vyzvu vstupu: {question}")),
                ServerMsg::Item { item, block, .. } if Some(block) == ours => out.push(item),
                ServerMsg::BlockEnd { ok, block, .. } if Some(block) == ours => {
                    check!(ok, alloc::format!("gui-probe-okno chvili: {out:?}"));
                    break;
                }
                _ => {}
            }
        }
        check!(values(&out) == ["gui-probe: okno zavreno"], alloc::format!("vystup: {out:?}"));
        // Uloha aplikace z terminalu: jmeno a id z manifestu, po konci hotova.
        tasks.until("uloha programu z terminalu", |t| {
            t.iter().any(|t| t.who == "org.magnumopus.gui-probe-okno" && t.name.contains("Test okna z terminalu") && t.state.finished())
        })?;
        let v = values(&w.ok(id, "\"zpet v shellu\"")?);
        check!(v == ["zpet v shellu"], alloc::format!("dalsi radek po programu s oknem: {v:?}"));
        programs_known(&w, id)?;
        Ok(())
    })();
    let _ = proc.kill();
    r
}

/// Zvyrazneni a doplnovani znaji programy, ktere by exec spustil
/// (`launchproto::exec::LIST` -> launchd `LIST`): s manifestem ano, pomocne
/// procesy a sluzby (`[app] hidden`) ne.
fn programs_known(w: &super::shell::Window, id: u64) -> TestResult {
    let complete = |line: &str, seq: u32| -> Result<Vec<String>, String> {
        w.send(ClientMsg::Complete { session: id, line: line.into(), cursor: line.len() as u32, seq })?;
        loop {
            if let ServerMsg::Completions { seq: q, items, .. } = w.recv()?
                && q == seq
            {
                return Ok(items.into_iter().map(|(t, _, _)| t).collect());
            }
        }
    };
    let c = complete("std-ex", 1)?;
    check!(c.iter().any(|t| t == "std-exec") && !c.iter().any(|t| t == "std-exec-app" || t == "std-exec-app-net"), alloc::format!("doplneni std-ex: {c:?}"));
    let c = complete("pin", 2)?;
    check!(c.iter().any(|t| t == "ping"), alloc::format!("doplneni pin: {c:?}"));
    let c = complete("net", 3)?;
    check!(!c.iter().any(|t| t == "netd"), alloc::format!("sluzba v doplnovani: {c:?}"));
    let unknown = shlang::highlight::Class::Unknown as u8;
    let classes = |line: &str, seq: u32| -> Result<Vec<(u32, u32, u8)>, String> {
        w.send(ClientMsg::Highlight { session: id, line: line.into(), seq })?;
        loop {
            if let ServerMsg::Highlighted { seq: q, spans, .. } = w.recv()?
                && q == seq
            {
                return Ok(spans);
            }
        }
    };
    let h = classes("std-exec net", 4)?;
    check!(!h.iter().any(|s| s.2 == unknown), alloc::format!("std-exec podtrzen: {h:?}"));
    let h = classes("netd", 5)?;
    check!(h.iter().any(|s| s.2 == unknown), alloc::format!("sluzba netd neni podtrzena: {h:?}"));
    Ok(())
}
