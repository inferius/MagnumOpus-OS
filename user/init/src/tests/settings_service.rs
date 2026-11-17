//! Sluzba nastaveni bez okna (sada `gui`): poradi odpovedi a blokovani.
//! Systemovy `set`, ktery ceka (dialog spravy; tady testovaci klic
//! `test.wait`), drzi jen sveho klienta: jeho dalsi pozadavky cekaji ve
//! fronte a odpovedi prijdou v poradi az po nem, jiny klient mezitim
//! dostane odpovedi i udalosti `changed`, a udalosti dostane i cekajici
//! klient. Na konci stav zpet (klic skryty, volba uzivatele smazana).

use alloc::string::String;
use alloc::vec::Vec;
use core::time::Duration;

use libos::{Channel, Error, Startup, time};
use settingsproto::{FromClient, FromService, Value};

use super::{TestResult, fail};
use crate::check;
use crate::settings::testkey;

const UID: u64 = 1_000_322;
const SESSION: u64 = 0x5e_7702;

pub(super) fn send(ch: &Channel, m: FromClient) -> TestResult {
    let data = m.to_bytes().map_err(|e| fail("kodovani", e))?;
    ch.write(&data, Vec::new()).map_err(|e| fail("zapis", e))
}

/// Dalsi zprava klienta (sluzbu mezitim obsluhuje test); `None` = do
/// `ms` nic neprislo.
pub(super) fn next(ch: &Channel, ms: u64) -> Result<Option<FromService>, String> {
    let end = time::deadline_after(Duration::from_millis(ms));
    loop {
        crate::settings::poll();
        match ch.try_read() {
            Ok(m) => return FromService::from_bytes(&m.data).map(Some).map_err(|e| fail("odpoved", e)),
            Err(Error::ShouldWait) => {}
            Err(e) => return Err(fail("cteni", e)),
        }
        if time::now() >= end {
            return Ok(None);
        }
        time::sleep(Duration::from_millis(5));
    }
}

pub(super) fn expect(ch: &Channel, what: &str) -> Result<FromService, String> {
    next(ch, 5000)?.ok_or_else(|| alloc::format!("{what}: zadna zprava"))
}

pub fn blocking_set_holds_only_its_client(_: &Startup) -> TestResult {
    testkey::enable(true);
    let r = (|| -> TestResult {
        let a = crate::settings::connect_test(SESSION, UID).map_err(|e| fail("klient A", e))?;
        let b = crate::settings::connect_test(SESSION, UID).map_err(|e| fail("klient B", e))?;
        for (ch, n) in [(&a, "A"), (&b, "B")] {
            send(ch, FromClient::Watch {})?;
            let r = expect(ch, n)?;
            check!(r == FromService::Watching {}, alloc::format!("watch {n}: {r:?}"));
        }
        // A: systemovy set ceka; za nim get ve fronte.
        send(&a, FromClient::Set { key: String::from(testkey::KEY), value: Value::bool(true) })?;
        send(&a, FromClient::Get { key: String::from("appearance.contrast") })?;
        // B mezitim: uzivatelsky set projde hned, udalost dostanou oba.
        send(&b, FromClient::Set { key: String::from("appearance.contrast"), value: Value::bool(true) })?;
        let mut got_b = Vec::new();
        for _ in 0..2 {
            got_b.push(expect(&b, "B behem cekani A")?);
        }
        let changed = FromService::Changed { key: String::from("appearance.contrast"), value: Value::bool(true) };
        check!(got_b.contains(&FromService::Stored { value: Value::bool(true) }) && got_b.contains(&changed), alloc::format!("B: {got_b:?}"));
        let ev = expect(&a, "udalost pro cekajiciho A")?;
        check!(ev == changed, alloc::format!("A behem cekani: {ev:?}"));
        // A nema zadnou odpoved, dokud set ceka (ani na get ve fronte).
        let early = next(&a, 300)?;
        check!(early.is_none(), alloc::format!("A predbehl cekajici set: {early:?}"));
        // Uvolnit: odpovedi A v poradi pozadavku.
        testkey::release();
        let r1 = expect(&a, "A: odpoved na set")?;
        check!(r1 == FromService::Stored { value: Value::bool(true) }, alloc::format!("A prvni: {r1:?}"));
        let r2 = expect(&a, "A: odpoved na get")?;
        check!(r2 == FromService::Value { value: Value::bool(true) }, alloc::format!("A druha: {r2:?}"));
        // Systemovy klic bez relace s pravem (testovaci relace nema self
        // kanal): klavesnice odmitnuta, nikdy tichy uspech.
        send(&b, FromClient::Set { key: String::from("keyboard.layout"), value: Value::choice("us") })?;
        let r3 = expect(&b, "B: klavesnice bez ukonu spravy")?;
        check!(matches!(r3, FromService::ErrorMessage { .. }), alloc::format!("klavesnice bez ukonu: {r3:?}"));
        Ok(())
    })();
    testkey::enable(false);
    crate::settings::close_session(SESSION);
    let _ = crate::appearance::remove_user(UID);
    r
}

/// Vzdalena relace (SSH): `list` jen uzivatelske klice vzhledu, jine klice
/// jsou pro ni nezname, ukony zadne; uzivatelsky klic vzhledu zmeni.
pub fn remote_session_sees_only_appearance(_: &Startup) -> TestResult {
    use settingsproto::SettingsError;
    const R_UID: u64 = 1_000_326;
    const R_SESSION: u64 = 0x5e_7706;
    let r = (|| -> TestResult {
        let ch = crate::settings::connect_test_remote(R_SESSION, R_UID).map_err(|e| fail("vzdaleny klient", e))?;
        send(&ch, FromClient::List { start: 0 })?;
        let keys = match expect(&ch, "list")? {
            FromService::Keys { keys, .. } => keys,
            r => return Err(alloc::format!("list: {r:?}")),
        };
        check!(!keys.is_empty() && keys.iter().all(|k| k.key.starts_with("appearance.") && !k.key.starts_with("appearance.system.")), alloc::format!("klice vzdalene relace: {:?}", keys.iter().map(|k| k.key.clone()).collect::<Vec<_>>()));
        let unknown = FromService::ErrorMessage { code: SettingsError::UnknownKey.to_raw() };
        for key in ["keyboard.layout", "appearance.system.scheme", "storage.system.free"] {
            send(&ch, FromClient::Get { key: String::from(key) })?;
            let r = expect(&ch, key)?;
            check!(r == unknown, alloc::format!("get {key}: {r:?}"));
        }
        send(&ch, FromClient::Set { key: String::from("keyboard.layout"), value: Value::choice("us") })?;
        check!(expect(&ch, "set klavesnice")? == unknown, "set systemoveho klice");
        send(&ch, FromClient::Actions {})?;
        check!(expect(&ch, "ukony")? == FromService::ActionList { actions: Vec::new() }, "zadne ukony");
        send(&ch, FromClient::Invoke { action: String::from("media.eject"), target: String::from("X") })?;
        check!(expect(&ch, "invoke")? == FromService::ErrorMessage { code: SettingsError::UnknownAction.to_raw() }, "invoke odmitnut");
        send(&ch, FromClient::Set { key: String::from("appearance.contrast"), value: Value::bool(true) })?;
        check!(expect(&ch, "set vzhledu")? == FromService::Stored { value: Value::bool(true) }, "vzhled uzivatele");
        Ok(())
    })();
    crate::settings::close_session(R_SESSION);
    let _ = crate::appearance::remove_user(R_UID);
    r
}
