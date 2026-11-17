//! Testovaci sluzba nastaveni (host testy): klice vzhledu jako v initu,
//! kontrola druhu, systemovy klic ceka na "potvrzeni" (`confirm`).

use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::vec::Vec;

use settingsproto::{Choice, Error, KeyInfo, Kind, Reply, Request, Scope, Value};

use crate::Backend;

pub struct TestBackend {
    pub keys: Vec<KeyInfo>,
    pub values: BTreeMap<String, Value>,
    /// Odpoved na systemovy klic: `None` = ceka (prijde pozdeji), jinak
    /// vysledek potvrzeni.
    pub confirm: Option<bool>,
    /// Pozadavky (testy).
    pub sent: Vec<Request>,
}

fn choice(id: &str, label: &str) -> Choice {
    Choice { id: id.into(), label: label.into() }
}

impl Default for TestBackend {
    fn default() -> Self {
        let scheme = Kind::Choice(alloc::vec![choice("auto", "Podle denní doby"), choice("light", "Světlý"), choice("dark", "Tmavý")]);
        let keys = alloc::vec![
            KeyInfo { key: "appearance.scheme".into(), label: "Motiv".into(), scope: Scope::User, writable: true, kind: scheme.clone() },
            KeyInfo { key: "appearance.contrast".into(), label: "Vysoký kontrast".into(), scope: Scope::User, writable: true, kind: Kind::Bool },
            KeyInfo { key: "appearance.reduce_motion".into(), label: "Omezit pohyb".into(), scope: Scope::User, writable: true, kind: Kind::Bool },
            KeyInfo { key: "appearance.system.scheme".into(), label: "Přihlašovací obrazovka: Motiv".into(), scope: Scope::System, writable: true, kind: scheme },
        ];
        let mut values = BTreeMap::new();
        values.insert(String::from("appearance.scheme"), Value::Choice("auto".into()));
        values.insert(String::from("appearance.contrast"), Value::Bool(false));
        values.insert(String::from("appearance.reduce_motion"), Value::Bool(false));
        values.insert(String::from("appearance.system.scheme"), Value::Choice("auto".into()));
        TestBackend { keys, values, confirm: Some(true), sent: Vec::new() }
    }
}

impl Backend for TestBackend {
    fn send(&mut self, r: Request) -> Vec<Reply> {
        self.sent.push(r.clone());
        alloc::vec![match r {
            Request::List { req } => Reply::Keys { req, keys: self.keys.clone() },
            Request::Watch { req } => Reply::Result { req, result: Ok(()) },
            Request::Get { req, key } => match self.values.get(&key) {
                Some(v) => Reply::Value { req, key, value: v.clone() },
                None => Reply::Result { req, result: Err(Error::NotFound) },
            },
            Request::Set { req, key, value } => {
                let Some(info) = self.keys.iter().find(|k| k.key == key) else {
                    return alloc::vec![Reply::Result { req, result: Err(Error::NotFound) }];
                };
                if !info.writable || !info.kind.accepts(&value) {
                    return alloc::vec![Reply::Result { req, result: Err(Error::InvalidArgs) }];
                }
                if info.scope == Scope::System {
                    match self.confirm {
                        None => return Vec::new(),
                        Some(false) => return alloc::vec![Reply::Result { req, result: Err(Error::AccessDenied) }],
                        Some(true) => {}
                    }
                }
                self.values.insert(key.clone(), value.clone());
                Reply::Value { req, key, value }
            }
        }]
    }
}
