//! Klice sluzby nastaveni: popis (`LIST`), cteni, kontrola a zapis.
//! Hodnoty drzi moduly initu (vzhled `appearance.rs`); tady jen prevod
//! mezi klicem a jejich typem.
//!
//! Vzhled: `appearance.*` = volba uzivatele relace, `appearance.system.*`
//! = systemova volba (prihlasovaci obrazovka, ukon spravy).

use alloc::string::String;
use alloc::vec::Vec;

use libos::Error;
use settingsproto::{ChoiceOpt, Failure, KeyInfo, Kind, Scope, SettingsError, Value};
use theme::{Pref, Scheme};

const SCHEME: &str = "scheme";
const CONTRAST: &str = "contrast";
const MOTION: &str = "reduce_motion";
const TARGETS: &str = "large_targets";
const FIELDS: [&str; 4] = [SCHEME, CONTRAST, MOTION, TARGETS];

fn scheme_id(s: Scheme) -> &'static str {
    match s {
        Scheme::Auto => "auto",
        Scheme::Light => "light",
        Scheme::Dark => "dark",
    }
}

fn scheme_of(id: &str) -> Option<Scheme> {
    match id {
        "auto" => Some(Scheme::Auto),
        "light" => Some(Scheme::Light),
        "dark" => Some(Scheme::Dark),
        _ => None,
    }
}

/// Klic vzhledu: (systemovy, pole).
fn appearance_key(key: &str) -> Option<(bool, &str)> {
    let (system, field) = match key.strip_prefix("appearance.system.") {
        Some(f) => (true, f),
        None => (false, key.strip_prefix("appearance.")?),
    };
    FIELDS.contains(&field).then_some((system, field))
}

fn key_name(system: bool, field: &str) -> String {
    if system { alloc::format!("appearance.system.{field}") } else { alloc::format!("appearance.{field}") }
}

/// Vsechny klice (poradi = poradi v rozhrani).
pub fn list() -> Vec<KeyInfo> {
    let mut v = appearance_list();
    v.extend(super::audio::list());
    v.extend(super::keyboard::list());
    v.extend(super::storage::list());
    #[cfg(feature = "tests")]
    v.extend(super::testkey::list());
    v
}

fn appearance_list() -> Vec<KeyInfo> {
    let mut v = Vec::new();
    for system in [false, true] {
        let scope = if system { Scope::System } else { Scope::User };
        let pre = if system { "Přihlašovací obrazovka: " } else { "" };
        v.push(KeyInfo {
            key: key_name(system, SCHEME),
            label: alloc::format!("{pre}Motiv"),
            scope,
            writable: true,
            kind: Kind::Choice {
                options: alloc::vec![
                    ChoiceOpt::new("auto", "Podle denní doby"),
                    ChoiceOpt::new("light", "Světlý"),
                    ChoiceOpt::new("dark", "Tmavý"),
                ],
            },
        });
        v.push(KeyInfo { key: key_name(system, CONTRAST), label: alloc::format!("{pre}Vysoký kontrast"), scope, writable: true, kind: Kind::Bool {} });
        v.push(KeyInfo { key: key_name(system, MOTION), label: alloc::format!("{pre}Omezit pohyb"), scope, writable: true, kind: Kind::Bool {} });
        v.push(KeyInfo { key: key_name(system, TARGETS), label: alloc::format!("{pre}Větší cíle kliknutí"), scope, writable: true, kind: Kind::Bool {} });
    }
    v
}

fn info(key: &str) -> Option<KeyInfo> {
    list().into_iter().find(|k| k.key == key)
}

/// Klic existuje, jde zapisovat a hodnota odpovida druhu.
pub fn check(key: &str, value: &Value) -> Result<KeyInfo, Failure> {
    let i = info(key).ok_or(SettingsError::UnknownKey)?;
    if !i.writable {
        return Err(SettingsError::ReadOnly.into());
    }
    if !i.kind.accepts(value) {
        return Err(SettingsError::BadValue.into());
    }
    Ok(i)
}

fn field_value(p: &Pref, field: &str) -> Value {
    match field {
        SCHEME => Value::choice(scheme_id(p.scheme)),
        CONTRAST => Value::bool(p.contrast),
        TARGETS => Value::bool(p.large_targets),
        _ => Value::bool(p.reduce_motion),
    }
}

fn with_field(mut p: Pref, field: &str, v: &Value) -> Result<Pref, Failure> {
    match (field, v) {
        (SCHEME, Value::Choice { v }) => p.scheme = scheme_of(v).ok_or(SettingsError::BadValue)?,
        (CONTRAST, Value::Bool { v }) => p.contrast = *v,
        (MOTION, Value::Bool { v }) => p.reduce_motion = *v,
        (TARGETS, Value::Bool { v }) => p.large_targets = *v,
        _ => return Err(SettingsError::BadValue.into()),
    }
    Ok(p)
}

/// Hodnota klice pro uzivatele `uid`.
pub fn get(uid: u64, key: &str) -> Result<Value, Failure> {
    if let Some(v) = super::keyboard::get(key) {
        return Ok(v);
    }
    if let Some(r) = super::audio::get(key).or_else(|| super::storage::get(key)) {
        return r;
    }
    #[cfg(feature = "tests")]
    if let Some(v) = super::testkey::get(key) {
        return Ok(v);
    }
    let (system, field) = appearance_key(key).ok_or(SettingsError::UnknownKey)?;
    let p = if system { crate::appearance::system() } else { crate::appearance::user(uid) };
    Ok(field_value(&p, field))
}

/// Uzivatelsky klic (bez dotazu): ulozit, poslat kompozitoru, ohlasit.
pub fn set_user(uid: u64, key: &str, value: &Value) -> Result<Value, Failure> {
    if key.starts_with("audio.") {
        return super::audio::set(key, value);
    }
    let (system, field) = appearance_key(key).ok_or(SettingsError::UnknownKey)?;
    if system {
        return Err(SettingsError::Refused.into());
    }
    let old = crate::appearance::user(uid);
    let p = with_field(old, field, value)?;
    crate::appearance::store_user(uid, &p)?;
    appearance_changed(Some(uid), &old, &p);
    Ok(field_value(&p, field))
}

/// Systemovy klic: ukon spravy za relaci `session` (dialog), pak ulozit.
pub fn set_system(session: u64, key: &str, value: &Value) -> Result<Value, Failure> {
    if key.starts_with("keyboard.") {
        return super::keyboard::set(session, key, value);
    }
    #[cfg(feature = "tests")]
    if key == super::testkey::KEY {
        let _ = session;
        return super::testkey::set(value);
    }
    let (system, field) = appearance_key(key).ok_or(SettingsError::UnknownKey)?;
    if !system {
        return Err(SettingsError::UnknownKey.into());
    }
    let old = crate::appearance::system();
    let p = with_field(old, field, value)?;
    // Odmitnuti v dialogu (nebo relace bez prava zadat) = `refused`;
    // jine chyby jsou selhani sluzby.
    crate::appearance::elevate_system(session, &p).map_err(|e| match e {
        Error::AccessDenied | Error::Canceled => Failure::Settings(SettingsError::Refused),
        e => Failure::System(e),
    })?;
    appearance_changed(None, &old, &p);
    Ok(field_value(&p, field))
}

/// Zmena volby vzhledu (sluzba nastaveni, lista, shell): odberatelum
/// klice, ktere se zmenily (`uid` `None` = systemova volba).
pub fn appearance_changed(uid: Option<u64>, old: &Pref, new: &Pref) {
    for field in FIELDS {
        let v = field_value(new, field);
        if field_value(old, field) != v {
            super::changed(uid, &key_name(uid.is_none(), field), &v);
        }
    }
}

/// Systemovy klic (`set` jde pres ukon spravy)?
pub fn is_system(key: &str) -> bool {
    info(key).is_some_and(|i| i.scope == Scope::System)
}
