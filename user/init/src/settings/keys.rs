//! Klice sluzby nastaveni: popis (`LIST`), cteni, kontrola a zapis.
//! Hodnoty drzi moduly initu (vzhled `appearance.rs`); tady jen prevod
//! mezi klicem a jejich typem.
//!
//! Vzhled: `appearance.*` = volba uzivatele relace, `appearance.system.*`
//! = systemova volba (prihlasovaci obrazovka, ukon spravy).

use alloc::string::String;
use alloc::vec::Vec;

use libos::{Error, Result};
use settingsproto::{Choice, KeyInfo, Kind, Scope, Value};
use theme::{Pref, Scheme};

const SCHEME: &str = "scheme";
const CONTRAST: &str = "contrast";
const MOTION: &str = "reduce_motion";

fn choice(id: &str, label: &str) -> Choice {
    Choice { id: String::from(id), label: String::from(label) }
}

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
    [SCHEME, CONTRAST, MOTION].contains(&field).then_some((system, field))
}

fn key_name(system: bool, field: &str) -> String {
    if system { alloc::format!("appearance.system.{field}") } else { alloc::format!("appearance.{field}") }
}

/// Vsechny klice (poradi = poradi v rozhrani).
pub fn list() -> Vec<KeyInfo> {
    let mut v = Vec::new();
    for system in [false, true] {
        let scope = if system { Scope::System } else { Scope::User };
        let pre = if system { "Přihlašovací obrazovka: " } else { "" };
        v.push(KeyInfo {
            key: key_name(system, SCHEME),
            label: alloc::format!("{pre}Motiv"),
            scope,
            writable: true,
            kind: Kind::Choice(alloc::vec![choice("auto", "Podle denní doby"), choice("light", "Světlý"), choice("dark", "Tmavý")]),
        });
        v.push(KeyInfo { key: key_name(system, CONTRAST), label: alloc::format!("{pre}Vysoký kontrast"), scope, writable: true, kind: Kind::Bool });
        v.push(KeyInfo { key: key_name(system, MOTION), label: alloc::format!("{pre}Omezit pohyb"), scope, writable: true, kind: Kind::Bool });
    }
    v
}

fn info(key: &str) -> Option<KeyInfo> {
    list().into_iter().find(|k| k.key == key)
}

/// Klic existuje, jde zapisovat a hodnota odpovida druhu.
pub fn check(key: &str, value: &Value) -> Result<KeyInfo> {
    let i = info(key).ok_or(Error::NotFound)?;
    if !i.writable {
        return Err(Error::AccessDenied);
    }
    if !i.kind.accepts(value) {
        return Err(Error::InvalidArgs);
    }
    Ok(i)
}

fn field_value(p: &Pref, field: &str) -> Value {
    match field {
        SCHEME => Value::Choice(String::from(scheme_id(p.scheme))),
        CONTRAST => Value::Bool(p.contrast),
        _ => Value::Bool(p.reduce_motion),
    }
}

fn with_field(mut p: Pref, field: &str, v: &Value) -> Result<Pref> {
    match (field, v) {
        (SCHEME, Value::Choice(id)) => p.scheme = scheme_of(id).ok_or(Error::InvalidArgs)?,
        (CONTRAST, Value::Bool(b)) => p.contrast = *b,
        (MOTION, Value::Bool(b)) => p.reduce_motion = *b,
        _ => return Err(Error::InvalidArgs),
    }
    Ok(p)
}

/// Hodnota klice pro uzivatele `uid`.
pub fn get(uid: u64, key: &str) -> Result<Value> {
    let (system, field) = appearance_key(key).ok_or(Error::NotFound)?;
    let p = if system { crate::appearance::system() } else { crate::appearance::user(uid) };
    Ok(field_value(&p, field))
}

/// Uzivatelsky klic (bez dotazu): ulozit, poslat kompozitoru, ohlasit.
pub fn set_user(uid: u64, key: &str, value: &Value) -> Result<Value> {
    let (system, field) = appearance_key(key).ok_or(Error::NotFound)?;
    if system {
        return Err(Error::AccessDenied);
    }
    let old = crate::appearance::user(uid);
    let p = with_field(old, field, value)?;
    crate::appearance::store_user(uid, &p)?;
    appearance_changed(Some(uid), &old, &p);
    Ok(field_value(&p, field))
}

/// Systemovy klic: ukon spravy za relaci `session` (dialog), pak ulozit.
pub fn set_system(session: u64, key: &str, value: &Value) -> Result<Value> {
    let (system, field) = appearance_key(key).ok_or(Error::NotFound)?;
    if !system {
        return Err(Error::InvalidArgs);
    }
    let old = crate::appearance::system();
    let p = with_field(old, field, value)?;
    crate::appearance::elevate_system(session, &p)?;
    appearance_changed(None, &old, &p);
    Ok(field_value(&p, field))
}

/// Zmena volby vzhledu (sluzba nastaveni, lista, shell): odberatelum
/// klice, ktere se zmenily (`uid` `None` = systemova volba).
pub fn appearance_changed(uid: Option<u64>, old: &Pref, new: &Pref) {
    for field in [SCHEME, CONTRAST, MOTION] {
        let v = field_value(new, field);
        if field_value(old, field) != v {
            super::changed(uid, &key_name(uid.is_none(), field), &v);
        }
    }
}
