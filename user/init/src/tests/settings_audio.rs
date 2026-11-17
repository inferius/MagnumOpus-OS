//! Zvuk ve sluzbe nastaveni (sada `zvuk`): klice `audio.*` nad odberem
//! zmen audiod. Zmena pres sluzbu dojde do audiod; zmena primo v audiod
//! (jako lista nebo klavesy medii) dojde odberatelum jako `changed`
//! a sloucene se ulozi uzivateli; po prihlaseni se ulozena volba vrati;
//! chybejici ulozene zarizeni se neprepise. Na konci stav zpet.

use alloc::string::String;
use alloc::vec::Vec;
use core::time::Duration;

use audioproto::client::{Request, Status};
use libos::{Startup, time};
use settingsproto::{FromClient, FromService, Value};

use super::settings_service::{expect, next, send};
use super::{TestResult, fail};
use crate::settings::audio;
use crate::{check, check_eq};

const UID: u64 = 1_000_324;
const SESSION: u64 = 0x5e_7704;

/// Pozadavek primo na audiod (jako lista: mimo sluzbu nastaveni).
fn direct(req: Request) -> Result<Vec<u8>, String> {
    let ch = crate::audio::connect().map_err(|e| fail("kanal audiod", e))?;
    ch.write(&req.encode(), Vec::new()).map_err(|e| fail("zapis audiod", e))?;
    let m = ch.read(Some(time::deadline_after(Duration::from_secs(3)))).map_err(|e| fail("odpoved audiod", e))?;
    audioproto::decode_reply(&m.data).map(|d| d.to_vec()).map_err(|e| fail("audiod", e))
}

fn status() -> Result<Status, String> {
    Status::decode(&direct(Request::Status)?).map_err(|e| fail("stav audiod", e))
}

/// Ceka (a obsluhuje sluzbu), az `pred` plati; `what` do chyby.
fn until(what: &str, ms: u64, pred: impl Fn() -> bool) -> TestResult {
    let end = time::deadline_after(Duration::from_millis(ms));
    loop {
        crate::settings::poll();
        if pred() {
            return Ok(());
        }
        check!(time::now() < end, alloc::format!("{what}: nedoslo"));
        time::sleep(Duration::from_millis(20));
    }
}

/// Ceka na `changed` klice `key` s hodnotou `want` (starsi udalosti,
/// napr. o predchozi zmene, preskoci).
fn changed_to(ch: &libos::Channel, key: &str, want: &Value) -> TestResult {
    let end = time::deadline_after(Duration::from_secs(5));
    let mut seen = Vec::new();
    while time::now() < end {
        if let Some(FromService::Changed { key: k, value }) = next(ch, 200)?
            && k == key
        {
            if value == *want {
                return Ok(());
            }
            seen.push(value);
        }
    }
    Err(alloc::format!("changed {key} = {want:?}: neprislo (prislo {seen:?})"))
}

pub fn sound_keys(_: &Startup) -> TestResult {
    let before = status()?;
    *audio::TEST_UID.lock() = Some(UID);
    let r = (|| -> TestResult {
        let ch = crate::settings::connect_test(SESSION, UID).map_err(|e| fail("kanal nastaveni", e))?;
        send(&ch, FromClient::Watch {})?;
        check!(expect(&ch, "watch")? == FromService::Watching {}, "watch");
        // Odber audiod se navaze v obsluze sluzby; klice pak existuji.
        until("klice zvuku", 5000, || crate::settings::list().iter().any(|k| k.key == audio::VOLUME))?;
        // Zmena pres sluzbu: audiod ji ma, odpoved = ulozena hodnota.
        send(&ch, FromClient::Set { key: String::from(audio::VOLUME), value: Value::Int { v: 37 } })?;
        let r = loop {
            match expect(&ch, "set hlasitosti")? {
                FromService::Changed { .. } | FromService::KeysChanged {} => continue,
                r => break r,
            }
        };
        check_eq!(r, FromService::Stored { value: Value::Int { v: 37 } }, "odpoved na set");
        check_eq!(status()?.master, 37, "hlasitost v audiod");
        // Zmena primo v audiod (lista): odberatel dostane changed a po
        // slouceni se ulozi uzivateli.
        direct(Request::MasterVolume { percent: 55 })?;
        changed_to(&ch, audio::VOLUME, &Value::Int { v: 55 })?;
        until("ulozeni hlasitosti", 5000, || audio::load(UID).is_some_and(|s| s.volume == 55))?;
        // Prihlaseni: ulozena volba zpet do audiod.
        direct(Request::MasterVolume { percent: 20 })?;
        until("hlasitost 20", 3000, || audio::load(UID).is_some_and(|s| s.volume == 20))?;
        let mut saved = audio::load(UID).ok_or("ulozena volba")?;
        saved.volume = 66;
        // Chybejici ulozene zarizeni: hraje vychozi, volba se neprepise.
        saved.output = String::from("Neexistujici karta");
        audio::store_for_test(UID, &saved).map_err(|e| fail("ulozeni volby", e))?;
        crate::settings::session_opened(UID);
        check_eq!(status()?.master, 66, "obnova hlasitosti po prihlaseni");
        direct(Request::MasterVolume { percent: 67 })?;
        until("ulozeni po obnove", 5000, || audio::load(UID).is_some_and(|s| s.volume == 67))?;
        check_eq!(audio::load(UID).map(|s| s.output), Some(String::from("Neexistujici karta")), "chybejici zarizeni zustalo ulozene");
        Ok(())
    })();
    // Zpet: hlasitost a ztlumeni jako pred testem, volba uzivatele pryc.
    let _ = direct(Request::MasterVolume { percent: before.master });
    let _ = direct(Request::Mute { on: before.muted });
    crate::settings::poll();
    audio::discard_pending();
    *audio::TEST_UID.lock() = None;
    crate::settings::close_session(SESSION);
    let _ = audio::remove(UID);
    r
}
