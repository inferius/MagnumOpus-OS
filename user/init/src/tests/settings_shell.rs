//! Prikazy `settings` a `keyboard` v shellu (sada `shell`): termd
//! s kanalem napajeni, relace shellu si vyzada kanal sluzby nastaveni
//! (`powerproto::Request::Settings`, tady pumpa testu jako `power.rs`)
//! a meni klice stejnou sluzbou jako aplikace Nastaveni.

use alloc::format;
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, Ordering};
use core::time::Duration;

use libos::{Channel, Error, Startup};
use powerproto::{Reply, Request};
use shlang::value::Value;
use term::proto::{ClientMsg, ServerMsg};

use super::{TestResult, devices, fail};
use crate::check;

const UID: u64 = 1_000_325;
const SESSION: u64 = 0x5e_7705;

/// Kanaly relaci od termd: `Settings` dostane kanal sluzby nastaveni,
/// jine pozadavky `NOT_SUPPORTED`; mezitim obsluha sluzby nastaveni.
fn pump(power: Channel, stop: &AtomicBool) {
    let mut sessions: Vec<Channel> = Vec::new();
    while !stop.load(Ordering::Relaxed) {
        while let Ok(m) = power.try_read() {
            if &m.data[..] == b"session" {
                sessions.extend(m.handles.into_iter().map(Channel::from_handle));
            }
        }
        for chan in &sessions {
            while let Ok(m) = chan.try_read() {
                let r = match Request::decode(&m.data) {
                    Ok(Request::Settings) => crate::settings::connect_test(SESSION, UID).map(|c| (Reply::Ok, alloc::vec![c.into_handle()])),
                    _ => Err(Error::NotSupported),
                };
                let _ = match r {
                    Ok((reply, hs)) => chan.write(&reply.encode(), hs),
                    Err(e) => chan.write(&Reply::Failed(e).encode(), Vec::new()),
                };
            }
        }
        crate::settings::poll();
        libos::time::sleep(Duration::from_millis(5));
    }
}

pub fn settings_commands(s: &Startup) -> TestResult {
    let fs = devices().and_then(|d| d.fs.as_ref()).ok_or("sluzba fsd nebezi")?;
    let own = fs.connect().map_err(|e| fail("relace fsd", e))?;
    let (power, power_termd) = Channel::create().map_err(|e| fail("kanal napajeni", e))?;
    let stop = Arc::new(AtomicBool::new(false));
    let pumper = {
        let stop = stop.clone();
        libos::thread::spawn("pumpa nastaveni", move || pump(power, &stop)).map_err(|e| fail("vlakno pumpy", e))?
    };
    let mut reg = super::shell::Reg { store: Default::default(), chan: None };
    let r = (|| -> TestResult {
        let (proc, w) = super::shell::start_termd_power(s, &mut reg, own, None, None, Some(power_termd))?;
        let r = (|| -> TestResult {
            w.send(ClientMsg::Attach { session: 0 })?;
            let id = match w.recv()? {
                ServerMsg::Attached { session, .. } => session,
                other => return Err(format!("cekal jsem Attached: {other:?}")),
            };
            let v = w.value(id, "settings get appearance.large_targets")?;
            check!(v == Value::Bool(false), format!("get: {v:?}"));
            let v = w.value(id, "settings set appearance.large_targets on")?;
            check!(v == Value::Bool(true), format!("set: {v:?}"));
            check!(crate::appearance::user(UID).large_targets, "ulozena volba uzivatele");
            let v = w.value(id, "settings list | where key == \"keyboard.layout\" | first")?;
            check!(v.field("scope") == Some(Value::str("system")), format!("radek klavesnice: {v:?}"));
            let v = w.value(id, "keyboard layout")?;
            check!(matches!(v.field("available"), Some(Value::List(l)) if l.len() >= 2), format!("keyboard layout: {v:?}"));
            // Systemovy klic bez ukonu spravy (testovaci relace nema self
            // kanal): chyba, nikdy tichy uspech.
            let (_, ok) = w.run(id, "keyboard layout us")?;
            check!(!ok, "keyboard layout us bez spravce melo selhat");
            let (_, ok) = w.run(id, "settings get neni.klic")?;
            check!(!ok, "neznamy klic melo selhat");
            Ok(())
        })();
        let _ = proc.kill();
        r
    })();
    stop.store(true, Ordering::Relaxed);
    let _ = pumper.join(Some(libos::time::deadline_after(Duration::from_secs(5))));
    crate::settings::close_session(SESSION);
    let _ = crate::appearance::remove_user(UID);
    r
}
