//! Sada "aktualizace" (`docs/cs/aktualizace.md`): jen z xtasku
//! (`cargo xtask test --only aktualizace`, `xtask/src/updatetest.rs`), ktery
//! system startuje opakovane nad jednim diskem (ESP se sloty + nas FS)
//! a podava verze z pomocneho serveru. Faze podle spusteneho slotu:
//!
//! 1. slot a (verze 1): podvrzeny podpis, starsi verze a zmeneny soubor se
//!    odmitnou bez zmeny; spravna verze 2 se zapise do slotu b (dialog
//!    spravy hraje test),
//! 2. slot b zkusebne (verze 2): potvrzeni, pak nefunkcni verze 3 do a,
//! 3. (po trech neuspesnych startech verze 3) slot b potvrzeny, zavadec
//!    zapsal navrat.

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use core::time::Duration;

use accountproto::client::{Login, Setup, session_of};
use accountproto::{Method, Secret};
use libos::{Error, Startup};
use updateproto::control::Request;

use super::{TestResult, fail};
use crate::check;

pub const TESTS: &[(&str, fn(&Startup) -> TestResult)] = &[("aktualizace od konce do konce", end_to_end)];

const PW: &str = "Aktualizace 2026";

/// Hodnota z initfs (soubor od xtasku).
fn initfs_text(name: &str) -> Option<String> {
    let fs = crate::install::STARTUP_INITFS.get()?;
    Some(String::from(core::str::from_utf8(fs.find(name)?).ok()?.trim()))
}

fn server(path: &str) -> Result<String, String> {
    let port = initfs_text("update-test")
        .and_then(|t| t.strip_prefix("port = ").map(String::from))
        .ok_or_else(|| String::from("initfs bez update-test (sada jen z xtasku)"))?;
    Ok(format!("http://10.0.2.2:{port}/{path}"))
}

fn call(r: &Request) -> Result<String, String> {
    crate::update::call(r, Duration::from_secs(600))
}

/// Ucet s roli spravy (prvni ucet; dalsi starty ho uz maji).
fn alice() -> Result<u64, String> {
    let setup = Setup(crate::accounts::channel("setup").map_err(|e| fail("kanal setup", e))?);
    match setup.create_first("alice", "Alice", Secret::from(PW)) {
        Ok(uid) => return Ok(uid),
        Err(Error::AccessDenied | Error::AlreadyExists) => {}
        Err(e) => return Err(fail("prvni ucet", e)),
    }
    let login = Login(crate::accounts::channel("login").map_err(|e| fail("kanal login", e))?);
    let list = login.list().map_err(|e| fail("list", e))?;
    list.iter().find(|a| a.name == "alice").map(|a| a.uid).ok_or_else(|| String::from("ucet alice"))
}

fn sign_in() -> Result<u64, String> {
    let uid = alice()?;
    let login = Login(crate::accounts::channel("login").map_err(|e| fail("kanal login", e))?);
    session_of(login.auth(uid, Method::Password, Secret::from(PW)).map_err(|e| fail("auth", e))?).map_err(|e| fail("prihlaseni", e))
}

/// `update` za relaci; test hraje systemovy dialog (heslo spravce).
fn update_with_dialog(session: u64, dialog: &libos::Channel) -> Result<String, String> {
    use guiproto::control::{DialogKind, DialogReply, DialogRequest};
    let ch = crate::update::from_shell(Some(session), "").map_err(|_| String::from("update odmitnut"))?;
    let deadline = Some(libos::time::deadline_after(Duration::from_secs(120)));
    loop {
        // Chyba pred dialogem (check selhal) prijde rovnou na kanal.
        if let Ok(m) = ch.try_read() {
            return reply_text(&m.data);
        }
        let m = match dialog.read(Some(libos::time::deadline_after(Duration::from_millis(200)))) {
            Ok(m) => m,
            Err(Error::TimedOut) => {
                if libos::time::now() > deadline.unwrap_or(0) {
                    return Err(String::from("dialog ani odpoved neprisly"));
                }
                continue;
            }
            Err(e) => return Err(fail("dialog", e)),
        };
        match DialogRequest::decode(&m.data) {
            Ok(DialogRequest::Ask { id, kind, text, .. }) => {
                check!(kind == DialogKind::Elevate && text.contains("aktualizaci systému"), &format!("dialog: {text}"));
                let r = DialogReply::Answer { id, choice: 0, text: String::from(PW) };
                dialog.write(&r.encode(), Vec::new()).map_err(|e| fail("odpoved dialogu", e))?;
                break;
            }
            _ => continue,
        }
    }
    let m = ch.read(Some(libos::time::deadline_after(Duration::from_secs(1200)))).map_err(|e| fail("vysledek update", e))?;
    reply_text(&m.data)
}

fn reply_text(b: &[u8]) -> Result<String, String> {
    match powerproto::Reply::decode(b) {
        Ok(powerproto::Reply::Text(t)) => Ok(t),
        r => Err(format!("odpoved update: {r:?}")),
    }
}

fn end_to_end(_: &Startup) -> TestResult {
    let slot = *crate::update::SLOT.get().ok_or_else(|| String::from("jadro nepredalo slot"))?;
    let marker = initfs_text("update-marker").unwrap_or_default();
    let devices = super::devices().ok_or_else(|| String::from("zarizeni"))?;
    libos::println!("init: test aktualizaci: slot {}, zkusebni {}, verze {marker}", slot.slot, slot.trial());
    crate::update::spawn(devices, None, &slot, true, &server("good")?).map_err(|e| fail("updated", e))?;
    match (slot.slot, slot.trial(), marker.as_str()) {
        (1, false, "1") => phase1(),
        (2, true, "2") => phase2(),
        (2, false, "2") => phase3(),
        s => Err(format!("necekany stav startu {s:?}")),
    }
}

fn dialog() -> Result<libos::Channel, String> {
    let (ours, theirs) = libos::Channel::create().map_err(|e| fail("kanal", e))?;
    crate::accounts::give_dialog(theirs).map_err(|e| fail("dialog pro accountd", e))?;
    Ok(ours)
}

fn phase1() -> TestResult {
    let session = sign_in()?;
    let d = dialog()?;
    // Podvrzeny podpis: odmitnuto uz pri kontrole (zadny dialog).
    call(&Request::Server { url: server("badsig")? })?;
    let e = call(&Request::Check).err().unwrap_or_default();
    check!(e.contains("podpis"), &format!("spatny podpis: {e}"));
    // Stejna (starsi) verze: odmitnuta.
    call(&Request::Server { url: server("old")? })?;
    let e = call(&Request::Check).err().unwrap_or_default();
    check!(e.contains("novější"), &format!("starsi verze: {e}"));
    // Spravne podepsany manifest, ale zmeneny soubor: po dialogu odmitnuto
    // otiskem, slot b smazan, stav bez zkouseni.
    call(&Request::Server { url: server("badhash")? })?;
    let r = update_with_dialog(session, &d)?;
    check!(r.contains("otisk"), &format!("zmeneny soubor: {r}"));
    let st = call(&Request::Status)?;
    check!(!st.contains("zkousi se"), &format!("stav po odmitnuti: {st}"));
    // Spravna verze 2 do slotu b.
    call(&Request::Server { url: server("good")? })?;
    let r = update_with_dialog(session, &d)?;
    check!(r.contains("slotu b"), &format!("instalace: {r}"));
    let st = call(&Request::Status)?;
    check!(st.contains("zkousi se b (zbyva 3 pokusu)"), &format!("stav po instalaci: {st}"));
    libos::println!("init: test aktualizaci: faze 1 hotova");
    Ok(())
}

fn phase2() -> TestResult {
    let r = call(&Request::Confirm)?;
    check!(r.contains("slot b potvrzen"), &format!("potvrzeni: {r}"));
    let st = call(&Request::Status)?;
    check!(st.contains("aktivni slot b") && !st.contains("zkousi se"), &format!("stav po potvrzeni: {st}"));
    // Nefunkcni verze 3 (initfs bez init) do slotu a.
    let session = sign_in()?;
    let d = dialog()?;
    call(&Request::Server { url: server("broken")? })?;
    let r = update_with_dialog(session, &d)?;
    check!(r.contains("slotu a"), &format!("instalace nefunkcni verze: {r}"));
    libos::println!("init: test aktualizaci: faze 2 hotova");
    Ok(())
}

fn phase3() -> TestResult {
    let st = call(&Request::Status)?;
    check!(st.contains("aktivni slot b") && st.contains("navrat b") && !st.contains("zkousi se"), &format!("stav po navratu: {st}"));
    libos::println!("init: test aktualizaci: faze 3 hotova (navrat po 3 neuspesnych startech)");
    Ok(())
}
