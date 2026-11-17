//! Testovaci sluzba nastaveni (host testy): klice vzhledu jako v initu,
//! kontrola druhu, systemovy klic ceka na "potvrzeni" (`confirm`).
//! Odpovedi v poradi pozadavku jako sluzba v initu: dokud systemovy `set`
//! ceka, odpovedi dalsich pozadavku se drzi (`held`).

use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::vec::Vec;

use settingsproto::{ActionInfo, ChoiceOpt, Failure, FromClient, FromService, KeyInfo, Kind, Scope, SettingsError, Value};

use crate::Backend;

pub struct TestBackend {
    pub keys: Vec<KeyInfo>,
    pub values: BTreeMap<String, Value>,
    /// Odpoved na systemovy klic: `None` = ceka (prijde pozdeji), jinak
    /// vysledek potvrzeni.
    pub confirm: Option<bool>,
    /// Pozadavky (testy).
    pub sent: Vec<FromClient>,
    /// Klicu na stranku `list` (test strankovani).
    pub page: usize,
    /// Odpovedi drzene za cekajicim systemovym `set` (`None` = nic neceka).
    pub held: Option<Vec<FromService>>,
    /// Ukony sluzby (`actions`); `invoke` cil odebere (odpojene medium).
    pub actions: Vec<ActionInfo>,
}

impl Default for TestBackend {
    fn default() -> Self {
        let scheme = Kind::Choice {
            options: alloc::vec![
                ChoiceOpt::new("auto", "Podle denní doby"),
                ChoiceOpt::new("light", "Světlý"),
                ChoiceOpt::new("dark", "Tmavý"),
            ],
        };
        let keys = alloc::vec![
            KeyInfo { key: "appearance.scheme".into(), label: "Motiv".into(), scope: Scope::User, writable: true, kind: scheme.clone() },
            KeyInfo { key: "appearance.contrast".into(), label: "Vysoký kontrast".into(), scope: Scope::User, writable: true, kind: Kind::Bool {} },
            KeyInfo { key: "appearance.reduce_motion".into(), label: "Omezit pohyb".into(), scope: Scope::User, writable: true, kind: Kind::Bool {} },
            KeyInfo { key: "appearance.system.scheme".into(), label: "Přihlašovací obrazovka: Motiv".into(), scope: Scope::System, writable: true, kind: scheme },
        ];
        let mut values = BTreeMap::new();
        values.insert(String::from("appearance.scheme"), Value::choice("auto"));
        values.insert(String::from("appearance.contrast"), Value::bool(false));
        values.insert(String::from("appearance.reduce_motion"), Value::bool(false));
        values.insert(String::from("appearance.system.scheme"), Value::choice("auto"));
        TestBackend { keys, values, confirm: Some(true), sent: Vec::new(), page: 16, held: None, actions: Vec::new() }
    }
}

fn err(e: SettingsError) -> FromService {
    FromService::error(Failure::Settings(e))
}

impl TestBackend {
    fn answer(&mut self, r: FromClient) -> Option<FromService> {
        Some(match r {
            FromClient::List { start } => {
                let start = (start as usize).min(self.keys.len());
                let end = (start + self.page).min(self.keys.len());
                FromService::Keys { keys: self.keys[start..end].to_vec(), more: end < self.keys.len() }
            }
            FromClient::Watch {} => FromService::Watching {},
            FromClient::Actions {} => FromService::ActionList { actions: self.actions.clone() },
            FromClient::Invoke { action, target } => {
                let Some(a) = self.actions.iter_mut().find(|a| a.id == action) else {
                    return Some(err(SettingsError::UnknownAction));
                };
                let Some(i) = a.targets.iter().position(|t| t.id == target) else {
                    return Some(err(SettingsError::BadValue));
                };
                a.targets.remove(i);
                FromService::Done {}
            }
            FromClient::ErrorMessage { .. } => return None,
            FromClient::Get { key } => match self.values.get(&key) {
                Some(v) => FromService::Value { value: v.clone() },
                None => err(SettingsError::UnknownKey),
            },
            FromClient::Set { key, value } => {
                let Some(info) = self.keys.iter().find(|k| k.key == key) else {
                    return Some(err(SettingsError::UnknownKey));
                };
                if !info.writable {
                    return Some(err(SettingsError::ReadOnly));
                }
                if !info.kind.accepts(&value) {
                    return Some(err(SettingsError::BadValue));
                }
                if info.scope == Scope::System {
                    match self.confirm {
                        None => {
                            self.held = Some(Vec::new());
                            return None;
                        }
                        Some(false) => return Some(err(SettingsError::Refused)),
                        Some(true) => {}
                    }
                }
                self.values.insert(key, value.clone());
                FromService::Stored { value }
            }
        })
    }

    /// Dialog spravy skoncil: odpoved na cekajici `set` a drzene odpovedi
    /// (do [`crate::Settings::reply`] v tomto poradi).
    pub fn release(&mut self, confirmed: bool, key: &str, value: Value) -> Vec<FromService> {
        let first = if confirmed {
            self.values.insert(String::from(key), value.clone());
            FromService::Stored { value }
        } else {
            err(SettingsError::Refused)
        };
        let mut out = alloc::vec![first];
        out.extend(self.held.take().unwrap_or_default());
        out
    }
}

impl Backend for TestBackend {
    fn send(&mut self, r: FromClient) -> Vec<FromService> {
        self.sent.push(r.clone());
        let held = self.held.is_some();
        let Some(a) = self.answer(r) else { return Vec::new() };
        match &mut self.held {
            Some(h) if held => {
                h.push(a);
                Vec::new()
            }
            _ => alloc::vec![a],
        }
    }
}
