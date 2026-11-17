//! Klic `keyboard.layout` (systemovy): hlavni rozlozeni klavesnice.
//!
//! Pravda je `/system/config/system.toml` (`klavesnice = [...]`, zapsal
//! instalator; `installplan::config::Settings`). Prvni rozlozeni seznamu
//! plati hned, dalsi se prepinaji levym Alt + levym Shiftem. Zmena hlavniho
//! rozlozeni ho da na zacatek seznamu (ostatni zustanou v puvodnim poradi),
//! zapise soubor a hned ho posle sluzbe vstupu (`inputd`, prikaz
//! `layouts`). Jen pres ukon spravy `SYSTEM_SETTING`.

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

use keymap::LayoutId;
use libos::println;
use settingsproto::{ChoiceOpt, Failure, KeyInfo, Kind, Scope, SettingsError, Value};

pub const LAYOUT: &str = "keyboard.layout";

/// Klice klavesnice.
pub fn list() -> Vec<KeyInfo> {
    let options = LayoutId::ALL.iter().map(|l| ChoiceOpt::new(l.name(), l.description())).collect();
    alloc::vec![KeyInfo {
        key: String::from(LAYOUT),
        label: String::from("Rozložení klávesnice"),
        scope: Scope::System,
        writable: true,
        kind: Kind::Choice { options },
    }]
}

pub fn get(key: &str) -> Option<Value> {
    (key == LAYOUT).then(|| Value::Choice { v: primary(&crate::install::load_settings().keyboards) })
}

/// Hlavni (prvni) rozlozeni seznamu; prazdny seznam = vychozi.
fn primary(list: &[String]) -> String {
    list.first().cloned().unwrap_or_else(|| crate::install::default_settings().keyboards.first().cloned().unwrap_or_default())
}

/// Novy seznam: `name` na zacatek, ostatni v puvodnim poradi.
pub fn reorder(list: &[String], name: &str) -> Vec<String> {
    let mut v = alloc::vec![String::from(name)];
    v.extend(list.iter().filter(|l| l.as_str() != name).cloned());
    v
}

/// Zmena za relaci `session`: ukon spravy, zapis `system.toml`, `inputd`.
pub fn set(session: u64, key: &str, value: &Value) -> Result<Value, Failure> {
    if key != LAYOUT {
        return Err(SettingsError::UnknownKey.into());
    }
    let Value::Choice { v: name } = value else { return Err(SettingsError::BadValue.into()) };
    let layout = LayoutId::from_name(name).ok_or(SettingsError::BadValue)?;
    let mut s = crate::install::load_settings();
    let old = primary(&s.keyboards);
    let text = format!("Rozložení klávesnice: {}", layout.description());
    super::elevate::system_setting(session, key, layout.name(), &text)?;
    s.keyboards = reorder(&s.keyboards, layout.name());
    crate::install::store_settings(&s)?;
    if let Some(i) = crate::system::devices().and_then(|d| d.input.as_ref())
        && let Err(e) = i.set_layouts(&s.keyboards)
    {
        // Soubor uz plati (po restartu inputd i pri dalsim startu).
        println!("init: nastaveni: rozlozeni pro inputd: {e}");
    }
    println!("init: nastaveni: klavesnice {}", s.keyboards.join(", "));
    let stored = Value::Choice { v: String::from(layout.name()) };
    if old != layout.name() {
        super::changed(None, LAYOUT, &stored);
    }
    Ok(stored)
}
