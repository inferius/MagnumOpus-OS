//! (Testy) Systemovy klic `test.wait`, jehoz `set` ceka, dokud ho test
//! neuvolni ([`release`]): napodobi systemovy `set`, ktery ceka na dialog
//! spravy (ve vlakne jako `ELEVATE`), bez dialogu. Klic existuje jen
//! v testovacim sestaveni a jen kdyz ho test zapne ([`enable`]), jinak ho
//! `list` neukaze (aplikace Nastaveni ho nevidi).

use alloc::string::String;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, Ordering};
use core::time::Duration;

use libos::time;
use settingsproto::{Failure, KeyInfo, Kind, Scope, SettingsError, Value};

pub const KEY: &str = "test.wait";

static ENABLED: AtomicBool = AtomicBool::new(false);
static RELEASED: AtomicBool = AtomicBool::new(false);
static VALUE: AtomicBool = AtomicBool::new(false);

/// Zapne klic (test); `false` ho zase skryje.
pub fn enable(on: bool) {
    ENABLED.store(on, Ordering::SeqCst);
    RELEASED.store(false, Ordering::SeqCst);
    VALUE.store(false, Ordering::SeqCst);
}

/// Uvolni cekajici `set`.
pub fn release() {
    RELEASED.store(true, Ordering::SeqCst);
}

pub fn list() -> Vec<KeyInfo> {
    if !ENABLED.load(Ordering::SeqCst) {
        return Vec::new();
    }
    alloc::vec![KeyInfo { key: String::from(KEY), label: String::from("Test: čeká"), scope: Scope::System, writable: true, kind: Kind::Bool {} }]
}

pub fn get(key: &str) -> Option<Value> {
    (key == KEY && ENABLED.load(Ordering::SeqCst)).then(|| Value::bool(VALUE.load(Ordering::SeqCst)))
}

/// Ve vlakne sluzby (jako ukon spravy): ceka na [`release`], nejdele 30 s.
pub fn set(value: &Value) -> Result<Value, Failure> {
    let Value::Bool { v } = value else { return Err(SettingsError::BadValue.into()) };
    let end = time::deadline_after(Duration::from_secs(30));
    while !RELEASED.load(Ordering::SeqCst) {
        if time::now() >= end {
            return Err(SettingsError::Refused.into());
        }
        time::sleep(Duration::from_millis(5));
    }
    VALUE.store(*v, Ordering::SeqCst);
    Ok(Value::bool(*v))
}
