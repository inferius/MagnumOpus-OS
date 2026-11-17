//! Sluzba nastaveni z terminalu: obecny prikaz `settings` (vsechny klice
//! a ukony jako v aplikaci Nastaveni, i pres SSH a bez GUI) a pohodlny
//! alias `keyboard layout`. Hodnoty prevadi na druh klice hostitel;
//! opravneni (systemove klice pres ukon spravy) vynucuje sluzba.

use alloc::string::String;
use alloc::vec::Vec;

use super::super::call::Args;
use super::super::{Flow, R};
use crate::error::{ShError, code};
use crate::host::{Host, SettingValue, SettingsOut, SettingsReq};
use crate::value::Value;

const USAGE: &str = "settings: list, get <klíč>, set <klíč> <hodnota>, actions, invoke <úkon> <cíl>";
const KB_USAGE: &str = "keyboard: layout [rozložení]";
const LAYOUT: &str = "keyboard.layout";

pub(super) fn call(host: &mut dyn Host, name: &str, a: Args) -> R<Value> {
    match name {
        "keyboard" => keyboard(host, &a),
        _ => settings(host, &a),
    }
}

fn word(a: &Args, i: usize, cmd: &str) -> R<Option<String>> {
    match a.pos(i) {
        Some(Value::Str(s)) => Ok(Some(s.clone())),
        None => Ok(None),
        Some(other) => Err(a.err(code::TYPE, alloc::format!("{cmd}: čekám slovo, dostal jsem {}", other.type_name()))),
    }
}

/// Hodnota klice v shellu (bool, cislo, text).
fn value(v: &SettingValue) -> Value {
    match v {
        SettingValue::Bool(b) => Value::Bool(*b),
        SettingValue::Int(i) => Value::Int(*i),
        SettingValue::Text(t) => Value::str(t.clone()),
    }
}

/// Argument hodnoty: slovo, cislo nebo pravdivostni hodnota.
fn arg_value(a: &Args, i: usize) -> R<SettingValue> {
    match a.pos(i) {
        Some(Value::Bool(b)) => Ok(SettingValue::Bool(*b)),
        Some(Value::Int(n)) => Ok(SettingValue::Int(*n)),
        Some(Value::Str(s)) => Ok(SettingValue::Text(s.clone())),
        Some(other) => Err(a.err(code::TYPE, alloc::format!("settings set: hodnota nemůže být {}", other.type_name()))),
        None => Err(a.err(code::ARGS, USAGE)),
    }
}

fn fail(a: &Args, e: abi::Error, what: &str) -> Flow {
    match e {
        abi::Error::InvalidArgs => a.err(code::ARGS, alloc::format!("{what}: neplatná hodnota")),
        e => Flow::Err(ShError::sys(e, what).at(a.span)),
    }
}

fn ask(host: &mut dyn Host, a: &Args, req: SettingsReq, what: &str) -> R<SettingsOut> {
    host.settings(req).map_err(|e| fail(a, e, what))
}

fn settings(host: &mut dyn Host, a: &Args) -> R<Value> {
    let op = word(a, 0, "settings")?;
    match op.as_deref() {
        None | Some("list") => match ask(host, a, SettingsReq::List, "nastavení")? {
            SettingsOut::Keys(keys) => Ok(Value::List(
                keys.iter()
                    .map(|k| {
                        Value::record(&[
                            ("key", Value::str(k.key.clone())),
                            ("label", Value::str(k.label.clone())),
                            ("scope", Value::str(if k.system { "system" } else { "user" })),
                            ("writable", Value::Bool(k.writable)),
                            ("kind", Value::str(k.kind.clone())),
                            ("value", k.value.as_ref().map_or(Value::Nothing, value)),
                        ])
                    })
                    .collect(),
            )),
            _ => Err(a.err(code::ARGS, USAGE)),
        },
        Some("get") => {
            let key = word(a, 1, "settings get")?.ok_or_else(|| a.err(code::ARGS, USAGE))?;
            match ask(host, a, SettingsReq::Get(key.clone()), &key)? {
                SettingsOut::Value(v) => Ok(value(&v)),
                _ => Err(a.err(code::ARGS, USAGE)),
            }
        }
        Some("set") => {
            let key = word(a, 1, "settings set")?.ok_or_else(|| a.err(code::ARGS, USAGE))?;
            let v = arg_value(a, 2)?;
            match ask(host, a, SettingsReq::Set(key.clone(), v), &key)? {
                SettingsOut::Value(v) => Ok(value(&v)),
                _ => Err(a.err(code::ARGS, USAGE)),
            }
        }
        Some("actions") => match ask(host, a, SettingsReq::Actions, "úkony nastavení")? {
            SettingsOut::Actions(list) => {
                let mut rows = Vec::new();
                for act in &list {
                    for (id, label) in &act.targets {
                        rows.push(Value::record(&[
                            ("action", Value::str(act.id.clone())),
                            ("label", Value::str(act.label.clone())),
                            ("target", Value::str(id.clone())),
                            ("detail", Value::str(label.clone())),
                        ]));
                    }
                }
                Ok(Value::List(rows))
            }
            _ => Err(a.err(code::ARGS, USAGE)),
        },
        Some("invoke") => {
            let (Some(act), Some(target)) = (word(a, 1, "settings invoke")?, word(a, 2, "settings invoke")?) else {
                return Err(a.err(code::ARGS, USAGE));
            };
            ask(host, a, SettingsReq::Invoke(act.clone(), target), &act)?;
            Ok(Value::Nothing)
        }
        Some(_) => Err(a.err(code::ARGS, USAGE)),
    }
}

/// `keyboard layout [jmeno]`: bez jmena soucasne a dostupna rozlozeni,
/// se jmenem zmena (cely pocitac, potvrdi spravce).
fn keyboard(host: &mut dyn Host, a: &Args) -> R<Value> {
    if word(a, 0, "keyboard")?.as_deref() != Some("layout") {
        return Err(a.err(code::ARGS, KB_USAGE));
    }
    if let Some(name) = word(a, 1, "keyboard layout")? {
        return match ask(host, a, SettingsReq::Set(String::from(LAYOUT), SettingValue::Text(name)), "rozložení klávesnice")? {
            SettingsOut::Value(v) => Ok(Value::record(&[("layout", value(&v))])),
            _ => Err(a.err(code::ARGS, KB_USAGE)),
        };
    }
    let SettingsOut::Keys(keys) = ask(host, a, SettingsReq::List, "rozložení klávesnice")? else {
        return Err(a.err(code::ARGS, KB_USAGE));
    };
    let k = keys.into_iter().find(|k| k.key == LAYOUT).ok_or_else(|| fail(a, abi::Error::NotSupported, "rozložení klávesnice"))?;
    let available = k.options.iter().map(|(id, label)| Value::record(&[("layout", Value::str(id.clone())), ("name", Value::str(label.clone()))])).collect();
    Ok(Value::record(&[("layout", k.value.as_ref().map_or(Value::Nothing, value)), ("available", Value::List(available))]))
}
