//! Sada "aktualizace" (`docs/cs/aktualizace.md`): jen z xtasku
//! (`cargo xtask test --only aktualizace`, `xtask/src/updatetest.rs`), ktery
//! system startuje opakovane nad jednim diskem (ESP se sloty + nas FS)
//! a podava verze z pomocneho serveru. Faze podle spusteneho slotu:
//!
//! 1. slot a (verze 1): podvrzeny podpis, starsi verze a zmeneny soubor se
//!    odmitnou bez zmeny; spravna verze 2 se zapise do slotu b prikazem
//!    `update` v shellu (termd + shsess, kanal napajeni jako od initu):
//!    `update status`, zruseny dialog = chyba CANCELED, s heslem spravce
//!    instalace (dialog spravy hraje test),
//! 2. slot b zkusebne (verze 2): init sam potvrdi start podle zdravi
//!    sluzeb po vychozi lhute 30 s (`update::test_health`, zadne prime
//!    volani `confirm`), pak nefunkcni verze 3 do a,
//! 3. slot a zkusebne (verze 3, `accountd` nahrazen programem `echo`, lhuta
//!    10 s): start se NEpotvrdi; tak trikrat,
//! 4. slot b (zavadec se vratil): stav ukazuje navrat,
//! 5. stejny disk na virtio-blk: ESP neni k dispozici, `status` hlasi
//!    srozumitelnou chybu.

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use core::time::Duration;

use core::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use accountproto::client::{Login, Setup, session_of};
use accountproto::{Method, Secret};
use alloc::sync::Arc;
use libos::{Channel, Error, Startup};
use shlang::value::Value;
use term::proto::{ClientMsg, Item, ServerMsg};
use updateproto::control::Request;

use super::{TestResult, fail};
use crate::check;

pub const TESTS: &[(&str, fn(&Startup) -> TestResult)] =
    &[("aktualizace od konce do konce", end_to_end), ("uklid: soukromy /tmp uzivatele testu", uklid)];

/// Posledni test sady: soukromy `/tmp/<uid>` z prihlaseni alice
/// (`session::create_tmp`, prvni ucet = 1000); dalsi prihlaseni ho
/// zalozi znovu. Ve fazich bez prihlaseni neexistuje (nic se nestane).
fn uklid(_: &Startup) -> TestResult {
    // updated spusteny sadou (pri zkusebnim startu ho spustil init uz
    // pred sadou - ten patri ke stavu pred ni a zustava).
    if SPAWNED.swap(false, Ordering::Relaxed) {
        crate::update::stop();
    }
    super::restore::remove_paths(&["/tmp/1000"])
}

/// Spustila `updated` tahle sada (ne init pred ni)?
static SPAWNED: AtomicBool = AtomicBool::new(false);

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

/// Jak test odpovi na dialog spravy (pumpa v [`shell_install`]).
const ANSWER_CANCEL: u32 = 0;
const ANSWER_PASSWORD: u32 = 1;

/// Pruchod pres shell: termd s relaci uzivatele a kanalem napajeni, init
/// (tady pumpa testu) preda pozadavky `powerproto` jako
/// `terminal.rs` do `power::request_from_shell`. ELEVATE `SYSTEM_UPDATE`
/// zruseny = chyba prikazu, s heslem spravce = instalace.
fn shell_install(s: &Startup, session: u64, dialog: Channel) -> TestResult {
    let fs = crate::session::connect(session).map_err(|e| fail("relace FS", e))?;
    let (power, power_termd) = Channel::create().map_err(|e| fail("kanal napajeni", e))?;
    let stop = Arc::new(AtomicBool::new(false));
    let mode = Arc::new(AtomicU32::new(ANSWER_CANCEL));
    let asked = Arc::new(AtomicU32::new(0));
    let pump = {
        let (stop, mode, asked) = (stop.clone(), mode.clone(), asked.clone());
        libos::thread::spawn("pumpa update", move || pump(power, dialog, session, &stop, &mode, &asked)).map_err(|e| fail("vlakno pumpy", e))?
    };
    let mut reg = super::shell::Reg { store: Default::default(), chan: None };
    reg.store.home = String::from("/home/alice");
    let r = (|| -> TestResult {
        let (proc, w) = super::shell::start_termd_power(s, &mut reg, fs, None, None, Some(power_termd))?;
        let r = (|| -> TestResult {
            w.send(ClientMsg::Attach { session: 0 })?;
            let id = match w.recv()? {
                ServerMsg::Attached { session, .. } => session,
                other => return Err(format!("cekal jsem Attached: {other:?}")),
            };
            // Stav: hned, bez dialogu.
            let st = w.value(id, "update status")?;
            check!(matches!(&st, Value::Str(t) if t.contains("aktivni slot a")), &format!("update status: {st:?}"));
            check!(asked.load(Ordering::Relaxed) == 0, "update status se ptal na spravu");
            // Bez povyseni (dialog zrusen): chyba, nic se nezapise.
            let (items, ok) = long_run(&w, id, "update")?;
            let canceled = items.iter().any(|i| matches!(i, Item::Error { code, .. } if code == "CANCELED"));
            check!(!ok && canceled, &format!("update se zrusenym dialogem: {items:?}"));
            check!(asked.load(Ordering::Relaxed) == 1, "dialog spravy pri zruseni");
            let st = call(&Request::Status)?;
            check!(!st.contains("zkousi se"), &format!("stav po zruseni: {st}"));
            // S heslem spravce: instalace do slotu b.
            mode.store(ANSWER_PASSWORD, Ordering::Relaxed);
            let (items, ok) = long_run(&w, id, "update")?;
            let done = items.iter().any(|i| matches!(i, Item::Value(Value::Str(t)) if t.contains("slotu b")));
            check!(ok && done, &format!("update s heslem spravce: {items:?}"));
            check!(asked.load(Ordering::Relaxed) == 2, "dialog spravy pri instalaci");
            libos::println!("init: test aktualizaci: prikaz update v shellu (status, zruseni, instalace) prosel");
            Ok(())
        })();
        let _ = proc.kill();
        r
    })();
    stop.store(true, Ordering::Relaxed);
    let _ = pump.join(Some(libos::time::deadline_after(Duration::from_secs(10))));
    r
}

/// Jako `Window::run`, ale instalace muze trvat minuty bez zpravy.
fn long_run(w: &super::shell::Window, session: u64, line: &str) -> Result<(Vec<Item>, bool), String> {
    w.send(ClientMsg::Run { session, line: line.into() })?;
    let end = libos::time::deadline_after(Duration::from_secs(1200));
    let mut items = Vec::new();
    let mut ours = None;
    while libos::time::now() < end {
        match w.recv_for(1000)? {
            Some(ServerMsg::BlockStart { block, .. }) if ours.is_none() => ours = Some(block),
            Some(ServerMsg::Item { item, block, .. }) if Some(block) == ours => items.push(item),
            Some(ServerMsg::BlockEnd { ok, block, .. }) if Some(block) == ours => return Ok((items, ok)),
            _ => {}
        }
    }
    Err(format!("'{line}' nedobehl: {items:?}"))
}

/// Init pro test: kanaly relaci z `session` na kanalu napajeni ->
/// `power::request_from_shell`; dialog spravy podle `mode`.
fn pump(power: Channel, dialog: Channel, session: u64, stop: &AtomicBool, mode: &AtomicU32, asked: &AtomicU32) {
    use guiproto::control::{DialogKind, DialogReply, DialogRequest};
    let mut sessions: Vec<Option<Channel>> = Vec::new();
    while !stop.load(Ordering::Relaxed) {
        while let Ok(m) = power.try_read() {
            if &m.data[..] == b"session" {
                sessions.extend(m.handles.into_iter().map(|h| Some(Channel::from_handle(h))));
            }
        }
        for slot in &mut sessions {
            if let Some(chan) = slot.take() {
                match chan.try_read() {
                    Ok(m) => *slot = crate::power::request_from_shell(&m.data, chan, Some(session)),
                    Err(Error::ShouldWait) => *slot = Some(chan),
                    Err(_) => {}
                }
            }
        }
        // Dialog zaroven jako kratke cekani smycky.
        let Ok(m) = dialog.read(Some(libos::time::deadline_after(Duration::from_millis(20)))) else { continue };
        if let Ok(DialogRequest::Ask { id, kind: DialogKind::Elevate, .. }) = DialogRequest::decode(&m.data) {
            asked.fetch_add(1, Ordering::Relaxed);
            let r = match mode.load(Ordering::Relaxed) {
                ANSWER_PASSWORD => DialogReply::Answer { id, choice: 0, text: String::from(PW) },
                _ => DialogReply::Answer { id, choice: 1, text: String::new() },
            };
            let _ = dialog.write(&r.encode(), Vec::new());
        }
    }
}

fn reply_text(b: &[u8]) -> Result<String, String> {
    match powerproto::Reply::decode(b) {
        Ok(powerproto::Reply::Text(t)) => Ok(t),
        r => Err(format!("odpoved update: {r:?}")),
    }
}

fn end_to_end(s: &Startup) -> TestResult {
    let slot = *crate::update::SLOT.get().ok_or_else(|| String::from("jadro nepredalo slot"))?;
    let marker = initfs_text("update-marker").unwrap_or_default();
    let devices = super::devices().ok_or_else(|| String::from("zarizeni"))?;
    libos::println!("init: test aktualizaci: slot {}, zkusebni {}, verze {marker}", slot.slot, slot.trial());
    if (slot.slot, slot.trial(), marker.as_str()) == (1, true, "3") {
        return broken();
    }
    let virtio = devices.boot_esp.lock().is_empty() && !crate::update::running();
    // Pri zkusebnim startu uz updated spustil init (test_health).
    if !crate::update::running() {
        crate::update::spawn(devices, None, &slot, true, &server("good")?).map_err(|e| fail("updated", e))?;
        SPAWNED.store(true, Ordering::Relaxed);
    }
    match (slot.slot, slot.trial(), marker.as_str()) {
        (1, false, "1") => phase1(s),
        (2, true, "2") => phase2(),
        (2, false, "2") if virtio => no_esp(),
        (2, false, "2") => phase3(),
        s => Err(format!("necekany stav startu {s:?}")),
    }
}

fn dialog() -> Result<libos::Channel, String> {
    let (ours, theirs) = libos::Channel::create().map_err(|e| fail("kanal", e))?;
    crate::accounts::give_dialog(theirs).map_err(|e| fail("dialog pro accountd", e))?;
    Ok(ours)
}

fn phase1(s: &Startup) -> TestResult {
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
    // Spravna verze 2 do slotu b: prikazem `update` v shellu.
    call(&Request::Server { url: server("good")? })?;
    shell_install(s, session, d)?;
    let st = call(&Request::Status)?;
    check!(st.contains("zkousi se b (zbyva 3 pokusu)"), &format!("stav po instalaci: {st}"));
    libos::println!("init: test aktualizaci: faze 1 hotova");
    Ok(())
}

fn phase2() -> TestResult {
    // Potvrdil init sam (zdravi sluzeb), po vychozi lhute.
    let secs = crate::update::TEST_SECS.load(core::sync::atomic::Ordering::Relaxed);
    let window = crate::update::window();
    check!(crate::update::confirmed(), &format!("start verze 2 se nepotvrdil ({secs} s)"));
    check!(window == crate::update::HEALTHY_FOR, &format!("lhuta {window:?}, cekana vychozi"));
    check!(secs >= window.as_secs(), &format!("potvrzeno driv nez po lhute: {secs} s"));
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

/// Verze 3: accountd nenabehl, init start nepotvrdil (zadne updated:
/// bez accountd neni kanal grantu; navrat overi dalsi starty a hostitel).
fn broken() -> TestResult {
    let secs = crate::update::TEST_SECS.load(core::sync::atomic::Ordering::Relaxed);
    let window = crate::update::window();
    check!(window == Duration::from_secs(10), &format!("lhuta verze 3: {window:?}"));
    check!(!crate::update::confirmed(), "nefunkcni verze 3 se potvrdila");
    check!(secs > window.as_secs(), &format!("init cekal jen {secs} s"));
    libos::println!("init: test aktualizaci: verze 3 nepotvrzena (accountd nebezi)");
    Ok(())
}

/// Spousteci disk na virtio-blk: ESP pohled neni, chyba rika proc.
fn no_esp() -> TestResult {
    let e = call(&Request::Status).err().unwrap_or_default();
    check!(e.contains("virtio-blk") && e.contains("NVMe"), &format!("status bez ESP: {e}"));
    libos::println!("init: test aktualizaci: bez ESP srozumitelna chyba: {e}");
    Ok(())
}

fn phase3() -> TestResult {
    let st = call(&Request::Status)?;
    check!(st.contains("aktivni slot b") && st.contains("navrat b") && !st.contains("zkousi se"), &format!("stav po navratu: {st}"));
    libos::println!("init: test aktualizaci: faze 3 hotova (navrat po 3 neuspesnych startech)");
    Ok(())
}
