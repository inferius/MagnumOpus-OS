//! Prikazy `settings` a `keyboard`: sluzba nastaveni relace (stejny kanal
//! jako `theme`, `crate::settings_call`). Hodnoty z shellu se prevedou na
//! druh klice podle hodnoty, kterou sluzba vrati (`get`): pravdivostni
//! `on`/`off`/`true`/`false`, cisla, id moznosti; kontrolu a opravneni
//! dela sluzba.

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

use libos::Error;
use settingsproto::{FromClient, FromService, Kind, Value};
use shlang::host::{ActionRow, SettingRow, SettingValue, SettingsOut, SettingsReq};

fn to_shell(v: &Value) -> SettingValue {
    match v {
        Value::Bool { v } => SettingValue::Bool(*v),
        Value::Int { v } => SettingValue::Int(*v),
        Value::Text { v } | Value::Choice { v } => SettingValue::Text(v.clone()),
    }
}

fn get(key: &str) -> Result<Value, Error> {
    match crate::settings_call(FromClient::Get { key: String::from(key) })? {
        FromService::Value { value } => Ok(value),
        _ => Err(Error::Corrupted),
    }
}

/// Hodnota z shellu na druh soucasne hodnoty klice.
fn from_shell(cur: &Value, v: SettingValue) -> Result<Value, Error> {
    Ok(match (cur, v) {
        (Value::Bool { .. }, SettingValue::Bool(b)) => Value::bool(b),
        (Value::Bool { .. }, SettingValue::Text(t)) => match t.as_str() {
            "on" | "true" => Value::bool(true),
            "off" | "false" => Value::bool(false),
            _ => return Err(Error::InvalidArgs),
        },
        (Value::Int { .. }, SettingValue::Int(n)) => Value::Int { v: n },
        (Value::Int { .. }, SettingValue::Text(t)) => Value::Int { v: t.parse().map_err(|_| Error::InvalidArgs)? },
        (Value::Choice { .. }, SettingValue::Text(t)) => Value::Choice { v: t },
        (Value::Text { .. }, SettingValue::Text(t)) => Value::Text { v: t },
        _ => return Err(Error::InvalidArgs),
    })
}

fn kind_text(k: &Kind) -> String {
    match k {
        Kind::Bool {} => String::from("bool"),
        Kind::Int { min, max, .. } => format!("int {min}..{max}"),
        Kind::Text { max } => format!("text (max {max} B)"),
        Kind::Choice { options } => format!("choice: {}", options.iter().map(|o| o.id.as_str()).collect::<Vec<_>>().join(", ")),
    }
}

fn list() -> Result<Vec<SettingRow>, Error> {
    let mut keys = Vec::new();
    loop {
        match crate::settings_call(FromClient::List { start: keys.len() as u32 })? {
            FromService::Keys { keys: page, more } => {
                keys.extend(page);
                if !more {
                    break;
                }
            }
            _ => return Err(Error::Corrupted),
        }
    }
    Ok(keys
        .into_iter()
        .map(|k| {
            let value = get(&k.key).ok().map(|v| to_shell(&v));
            let options = match &k.kind {
                Kind::Choice { options } => options.iter().map(|o| (o.id.clone(), o.label.clone())).collect(),
                _ => Vec::new(),
            };
            SettingRow { kind: kind_text(&k.kind), key: k.key, label: k.label, system: k.scope == settingsproto::Scope::System, writable: k.writable, options, value }
        })
        .collect())
}

pub fn handle(req: SettingsReq) -> Result<SettingsOut, Error> {
    match req {
        SettingsReq::List => list().map(SettingsOut::Keys),
        SettingsReq::Get(key) => get(&key).map(|v| SettingsOut::Value(to_shell(&v))),
        SettingsReq::Set(key, v) => {
            let value = from_shell(&get(&key)?, v)?;
            crate::settings_set(&key, value).map(|v| SettingsOut::Value(to_shell(&v)))
        }
        SettingsReq::Actions => match crate::settings_call(FromClient::Actions {})? {
            FromService::ActionList { actions } => Ok(SettingsOut::Actions(
                actions.into_iter().map(|a| ActionRow { id: a.id, label: a.label, targets: a.targets.into_iter().map(|t| (t.id, t.label)).collect() }).collect(),
            )),
            _ => Err(Error::Corrupted),
        },
        SettingsReq::Invoke(action, target) => match crate::settings_call(FromClient::Invoke { action, target })? {
            FromService::Done {} => Ok(SettingsOut::Done),
            _ => Err(Error::Corrupted),
        },
    }
}
