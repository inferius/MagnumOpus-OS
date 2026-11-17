//! Sada "ucty": tvrde odvolani aplikace v produkcni ceste
//! (`crate::revoke`, docs/cs/odvolani.md, krok 0). Shell relace uzivatele
//! (termd s kanalem napajeni, pumpa testu misto initu jako v testu
//! aktualizaci) vola `app` a `app revoke`; zadosti provede kolo
//! supervisoru (`revoke::run_pending`, tady pumpa).
//!
//! - `app` bez bezicich aplikaci = prazdny seznam,
//! - sluzbu systemu odvolat nejde (`ACCESS_DENIED`), neexistujici relace
//!   = `NOT_FOUND`,
//! - bezici program ze shellu (`std-exec echo`, ceka na vstup): `app
//!   revoke ... all` mu hned vezme sit a po lhute [`GRACE_ALL`] ho ukonci.

use alloc::format;
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, Ordering};
use core::time::Duration;

use accountproto::client::SelfService;
use libos::{Channel, Error, Startup, time};
use shlang::value::Value;
use term::proto::{ClientMsg, Item, ServerMsg};

use super::accounts::{alice_uid, sign_in};
use super::shell::{Reg, Window, start_termd_power};
use super::{TestResult, fail};
use crate::check;
use crate::revoke::GRACE_ALL;

const STD_EXEC: &str = "org.magnumopus.std-exec";

pub fn shell_revoke(s: &Startup) -> TestResult {
    let uid = alice_uid()?;
    let session = sign_in(uid)?;
    let r = in_session(s, session);
    crate::exec::close_session(session);
    let out = SelfService(crate::session::take_self(session).ok_or_else(|| String::from("kanal self"))?).logout();
    r?;
    out.map_err(|e| fail("odhlaseni", e))
}

fn in_session(s: &Startup, session: u64) -> TestResult {
    let fs = crate::session::connect(session).map_err(|e| fail("relace FS", e))?;
    let exec = crate::exec::endpoint(session).map_err(|e| fail("kanal exec", e))?;
    let (power, power_termd) = Channel::create().map_err(|e| fail("kanal napajeni", e))?;
    let stop = Arc::new(AtomicBool::new(false));
    let pump = {
        let stop = stop.clone();
        libos::thread::spawn("pumpa odvolani", move || pump(power, session, &stop)).map_err(|e| fail("vlakno pumpy", e))?
    };
    let mut reg = Reg { store: Default::default(), chan: None };
    reg.store.home = String::from("/home/alice");
    let r = (|| -> TestResult {
        let (proc, w) = start_termd_power(s, &mut reg, fs, None, Some(exec), Some(power_termd))?;
        let r = run(&w, session);
        let _ = proc.kill();
        r
    })();
    stop.store(true, Ordering::Relaxed);
    let _ = pump.join(Some(time::deadline_after(Duration::from_secs(10))));
    r
}

fn error_code(items: &[Item]) -> Option<String> {
    items.iter().find_map(|i| match i {
        Item::Error { code, .. } => Some(code.clone()),
        _ => None,
    })
}

fn run(w: &Window, session: u64) -> TestResult {
    w.send(ClientMsg::Attach { session: 0 })?;
    let id = match w.recv()? {
        ServerMsg::Attached { session, .. } => session,
        other => return Err(format!("cekal jsem Attached: {other:?}")),
    };
    let v = w.value(id, "app | count")?;
    check!(v == Value::Int(0), format!("aplikace v nove relaci: {v:?}"));
    // Sluzbu systemu odvolat nejde; cizi neexistujici relace NOT_FOUND.
    let (items, ok) = w.run(id, "app revoke initfs.fsd")?;
    check!(!ok && error_code(&items).as_deref() == Some("ACCESS_DENIED"), format!("odvolani fsd: {items:?}"));
    let (items, ok) = w.run(id, "app revoke org.example.neni net --session 999999")?;
    check!(!ok && error_code(&items).as_deref() == Some("NOT_FOUND"), format!("cizi relace: {items:?}"));
    // Ve vlastni relaci bez dialogu; neni co zavrit = 0.
    let v = w.value(id, "app revoke org.example.neni net")?;
    check!(matches!(&v, Value::Str(t) if t.contains("síťových kanálů 0")), format!("odvolani bez aplikace: {v:?}"));
    escalation(w, id, session)
}

/// Bezici program: odvolani vseho ho po lhute ukonci.
fn escalation(w: &Window, id: u64, session: u64) -> TestResult {
    w.send(ClientMsg::Run { session: id, line: "std-exec echo".into() })?;
    let end = time::deadline_after(Duration::from_secs(30));
    let mut block = None;
    while !crate::exec::programs_in(session).iter().any(|a| a == STD_EXEC) {
        if time::now() > end {
            return Err(String::from("std-exec se v seznamu programu relace neobjevil"));
        }
        if let Some(ServerMsg::BlockStart { block: b, .. }) = w.recv_for(50)? {
            block.get_or_insert(b);
        }
    }
    // Stejna cesta jako `app revoke` (Nastaveni ji vola take): zadost,
    // kolo supervisoru (pumpa), odpoved na kanal.
    let ch = crate::revoke::from_shell(Some(session), STD_EXEC, powerproto::revoke::ALL, 0).map_err(|r| format!("zadost: {r:?}"))?;
    let m = ch.read(Some(time::deadline_after(Duration::from_secs(10)))).map_err(|e| fail("odpoved odvolani", e))?;
    let t0 = time::now();
    let text = match powerproto::Reply::decode(&m.data) {
        Ok(powerproto::Reply::Text(t)) => t,
        r => return Err(format!("odpoved odvolani: {r:?}")),
    };
    check!(text.contains(STD_EXEC), format!("text odvolani: {text}"));
    // Program skonci po lhute (eskalace), blok s chybou.
    let end = time::deadline_after(GRACE_ALL + Duration::from_secs(15));
    loop {
        if time::now() > end {
            return Err(String::from("program po odvolani vseho neskoncil"));
        }
        match w.recv_for(100)? {
            Some(ServerMsg::BlockStart { block: b, .. }) => {
                block.get_or_insert(b);
            }
            // Vyzvu vstupu nechat bez odpovedi: odmitnuti by zavrelo stdin
            // a program by skoncil sam (ne eskalaci).
            Some(ServerMsg::BlockEnd { ok, block: b, .. }) if Some(b) == block => {
                let waited = (time::now() - t0) / 1_000_000;
                check!(!ok, "blok ukonceneho programu prosel");
                check!(waited + 500 >= GRACE_ALL.as_millis() as u64, format!("ukonceno po {waited} ms, lhuta {} ms", GRACE_ALL.as_millis()));
                break;
            }
            _ => {}
        }
    }
    check!(!crate::exec::programs_in(session).iter().any(|a| a == STD_EXEC), "program zustal v seznamu");
    libos::println!("init: test odvolani: app revoke all ukoncil program po lhute");
    Ok(())
}

/// Init pro test: kanaly relaci z `session` na kanalu napajeni ->
/// `power::request_from_shell`; zadosti o odvolani provede jako kolo
/// supervisoru.
fn pump(power: Channel, session: u64, stop: &AtomicBool) {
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
        crate::revoke::run_pending(&mut crate::supervisor::SUPERVISOR.lock());
        time::sleep(Duration::from_millis(20));
    }
}

/// Spravce (Alice) odvola aplikaci v relaci jineho uzivatele (Bob): ukon
/// spravy `APP_REVOKE` (10). Dialog ukaze aplikaci, uzivatele relace a co
/// se odebira; zruseni nic nezmeni, potvrzeni odvola jen v Bobove relaci
/// (stejna aplikace v Alicine relaci zustane).
pub fn other_session(_: &Startup) -> TestResult {
    use netproto::{Buffers, Policy, Restriction, rights};
    const APP: &str = "org.magnumopus.test-cizi";
    let alice = sign_in(alice_uid()?)?;
    let bob_uid = super::accounts::login()?
        .list()
        .map_err(|e| fail("list", e))?
        .iter()
        .find(|a| a.name == "bob")
        .map(|a| a.uid)
        .ok_or_else(|| String::from("ucet bob neni (vytvari ho test zvyseni prav)"))?;
    let r = super::accounts::login()?
        .auth(bob_uid, accountproto::Method::Password, accountproto::Secret::from("Bobovo heslo"))
        .map_err(|e| fail("prihlaseni boba", e))?;
    let bob = accountproto::client::session_of(r).map_err(|e| fail("relace boba", e))?;
    let res = (|| -> TestResult {
        let (ours, theirs) = Channel::create().map_err(|e| fail("kanal", e))?;
        crate::accounts::give_dialog(theirs).map_err(|e| fail("dialog pro accountd", e))?;
        // Stejna aplikace v obou relacich (sit s relaci v identite).
        let app_net = |scope: u64| -> Result<netproto::Net, String> {
            let root = super::net::net()?;
            let s = root
                .restrict_with(&Restriction { rights: rights::ALL, policy: Policy::unrestricted(), scope, ..Restriction::default() })
                .map_err(|e| fail("relace uzivatele", e))?;
            s.restrict_with(&Restriction { rights: rights::ALL, policy: Policy::unrestricted(), app: String::from(APP), ..Restriction::default() })
                .map_err(|e| fail("aplikace", e))
        };
        let (in_alice, in_bob) = (app_net(alice)?, app_net(bob)?);
        let alive = |n: &netproto::Net| n.udp_bind_addr(core::net::SocketAddr::new(core::net::IpAddr::V4(core::net::Ipv4Addr::LOCALHOST), 0), Buffers::DEFAULT).is_ok();
        // Zadost, dialog (choice: 0 povolit s heslem, 1 zrusit), vysledek
        // po kole supervisoru.
        let ask = |choice: u32, pw: &str| -> Result<(String, Result<String, Error>), String> {
            let ch = crate::revoke::from_shell(Some(alice), APP, powerproto::revoke::NET, bob).map_err(|r| format!("zadost: {r:?}"))?;
            let text = super::accounts::answer_dialog(&ours, choice, pw)?;
            let end = time::deadline_after(Duration::from_secs(20));
            loop {
                crate::revoke::run_pending(&mut crate::supervisor::SUPERVISOR.lock());
                if let Ok(m) = ch.read(Some(time::deadline_after(Duration::from_millis(50)))) {
                    let r = match powerproto::Reply::decode(&m.data) {
                        Ok(powerproto::Reply::Text(t)) => Ok(t),
                        Ok(powerproto::Reply::Failed(e)) => Err(e),
                        _ => Err(Error::Corrupted),
                    };
                    return Ok((text, r));
                }
                if time::now() > end {
                    return Err(String::from("vysledek odvolani neprisel"));
                }
            }
        };
        let (text, r) = ask(1, "")?;
        check!(text.contains(APP) && text.contains("bob") && text.contains("síť"), format!("text dialogu: {text}"));
        check!(r == Err(Error::Canceled), format!("zrusene: {r:?}"));
        check!(alive(&in_bob) && alive(&in_alice), "zruseni nic nezmenilo");
        let (_, r) = ask(0, super::accounts::PW)?;
        check!(r.as_ref().is_ok_and(|t| t.contains(APP)), format!("potvrzene: {r:?}"));
        check!(!alive(&in_bob), "Bobova relace aplikace po odvolani");
        check!(alive(&in_alice), "Alicina relace aplikace odvolani nezasahlo");
        drop(ours);
        Ok(())
    })();
    for s in [bob, alice] {
        if let Some(ch) = crate::session::take_self(s) {
            let _ = SelfService(ch).logout();
        }
    }
    res
}
