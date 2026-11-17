//! Protokol sluzby nastaveni (sluzba v initu `user/init/src/settings/`,
//! klienti aplikace Nastaveni `libs/settingsview` a shell; popis
//! `docs/cs/nastaveni.md`).
//!
//! Protokol popisuje `settingsproto.idl` (jazyk: `docs/cs/idl.md`); kod
//! zprav je vygenerovany v `idl.rs` (`cargo xtask idl`), duvody jsou
//! v komentarich `.idl`. Rucne je tu jen to, co jazyk nepopisuje:
//!
//! - [`Kind::accepts`] - jedina kontrola hodnoty proti druhu (sluzba
//!   i klient),
//! - [`Failure`] - chyba odpovedi (vlastni [`SettingsError`] nebo
//!   systemova `abi::Error`) z kodu `error_message` a zpet,
//! - zkratky kodovani bez handlu (kanal sluzby handly nenese).
//!
//! Ramovani `legacy tagged`: odpovedi chodi v poradi pozadavku, udalost
//! `changed` je vlastni zprava (klient ji pozna podle varianty).

#![cfg_attr(not(test), no_std)]

extern crate alloc;

#[rustfmt::skip]
pub mod idl;
pub use idl::*;

#[cfg(test)]
mod idl_tests;
#[cfg(test)]
mod tests;

use alloc::string::String;
use alloc::vec::Vec;

pub use abi::Error;

/// Kanal sluzby handly nenese: kontrola handlu je prazdna.
fn no_handles(_: &(), _: u32, _: u32) -> bool {
    false
}

impl FromClient {
    /// Zprava klienta (verze protokolu [`VERSION`]).
    pub fn to_bytes(self) -> abi::Result<Vec<u8>> {
        Ok(self.encode::<()>(VERSION)?.0)
    }

    pub fn from_bytes(data: &[u8]) -> abi::Result<Self> {
        Self::decode::<()>(data, Vec::new(), VERSION, &no_handles)
    }
}

impl FromService {
    /// Zprava sluzby (verze protokolu [`VERSION`]).
    pub fn to_bytes(self) -> abi::Result<Vec<u8>> {
        Ok(self.encode::<()>(VERSION)?.0)
    }

    pub fn from_bytes(data: &[u8]) -> abi::Result<Self> {
        Self::decode::<()>(data, Vec::new(), VERSION, &no_handles)
    }

    /// Chybova odpoved.
    pub fn error(f: Failure) -> Self {
        Self::ErrorMessage { code: f.code() }
    }
}

/// Chyba odpovedi: vlastni chyba protokolu nebo systemova.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Failure {
    Settings(SettingsError),
    System(Error),
}

impl Failure {
    pub fn code(self) -> i32 {
        match self {
            Self::Settings(e) => e.to_raw(),
            Self::System(e) => e.code(),
        }
    }

    /// Kod z `error_message`; neznamy kod = `IO_ERROR` (pravidlo evoluce
    /// v `docs/cs/idl.md`: novou vlastni chybu stary klient vidi jako `abi`).
    pub fn from_code(code: i32) -> Self {
        if let Ok(e) = SettingsError::from_raw(code) {
            return Self::Settings(e);
        }
        Self::System(Error::from_code(code as i64).unwrap_or(Error::IoError))
    }

    /// Kratky popis pro cloveka (stav okna, hlaska shellu).
    pub fn describe(self) -> &'static str {
        match self {
            Self::Settings(SettingsError::UnknownKey) => "neznámé nastavení",
            Self::Settings(SettingsError::BadValue) => "neplatná hodnota",
            Self::Settings(SettingsError::ReadOnly) => "jen pro čtení",
            Self::Settings(SettingsError::Refused) => "správce změnu nepovolil",
            Self::Settings(SettingsError::UnknownAction) => "neznámý úkon",
            Self::Settings(SettingsError::InUse) => "používá se",
            Self::System(e) => e.description(),
        }
    }
}

/// Pro klienty, kteri hlasi `abi::Error` (shell): vlastni chyby na
/// nejblizsi systemovou.
impl From<Failure> for Error {
    fn from(f: Failure) -> Self {
        match f {
            Failure::Settings(SettingsError::UnknownKey) => Error::NotFound,
            Failure::Settings(SettingsError::BadValue) => Error::InvalidArgs,
            Failure::Settings(SettingsError::ReadOnly | SettingsError::Refused) => Error::AccessDenied,
            Failure::Settings(SettingsError::UnknownAction) => Error::NotSupported,
            Failure::Settings(SettingsError::InUse) => Error::Locked,
            Failure::System(e) => e,
        }
    }
}

impl From<SettingsError> for Failure {
    fn from(e: SettingsError) -> Self {
        Self::Settings(e)
    }
}

impl From<Error> for Failure {
    fn from(e: Error) -> Self {
        Self::System(e)
    }
}

impl Kind {
    /// Odpovida hodnota druhu (typ, meze, krok, moznost)?
    pub fn accepts(&self, v: &Value) -> bool {
        match (self, v) {
            (Kind::Bool {}, Value::Bool { .. }) => true,
            (Kind::Int { min, max, step }, Value::Int { v: x }) => {
                x >= min && x <= max && (*step <= 1 || (x - min) % step == 0)
            }
            (Kind::Text { max }, Value::Text { v: t }) => t.len() <= *max as usize && !t.chars().any(char::is_control),
            (Kind::Choice { options }, Value::Choice { v: id }) => options.iter().any(|x| x.id == *id),
            _ => false,
        }
    }
}

impl Value {
    pub fn bool(v: bool) -> Self {
        Self::Bool { v }
    }

    pub fn choice(id: &str) -> Self {
        Self::Choice { v: String::from(id) }
    }

    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Self::Bool { v } => Some(*v),
            _ => None,
        }
    }

    pub fn as_choice(&self) -> Option<&str> {
        match self {
            Self::Choice { v } => Some(v),
            _ => None,
        }
    }
}

impl ChoiceOpt {
    pub fn new(id: &str, label: &str) -> Self {
        Self { id: String::from(id), label: String::from(label) }
    }
}
