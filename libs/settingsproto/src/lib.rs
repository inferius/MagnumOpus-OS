//! Protokol sluzby nastaveni (verze 1; sluzba v initu `user/init/src/settings/`,
//! klient aplikace Nastaveni `libs/settingsview` a shell; popis
//! `docs/cs/nastaveni.md`).
//!
//! Nastaveni jsou typovane klice (`appearance.scheme`, ...). Klient je
//! nikdy necte ani nepise primo (soubory v `/system` patri initu):
//!
//! - [`Request::List`] -> [`Reply::Keys`]: klice, ktere sluzba zna, s popisem,
//!   rozsahem (uzivatel, system), zda jde zapisovat a druhem hodnoty
//!   (moznosti volby, meze cisla), takze rozhrani nic nehada.
//! - [`Request::Get`] -> [`Reply::Value`] nebo [`Reply::Result`] s chybou.
//! - [`Request::Set`] -> [`Reply::Value`] se skutecne ulozenou hodnotou.
//!   Opravneni vynucuje sluzba: uzivatelsky klic jen pro uzivatele relace
//!   kanalu, systemovy vzdy pres ukon spravy (`ELEVATE`, systemovy dialog
//!   s potvrzenim); odpoved prijde az po nem.
//! - [`Request::Watch`] -> [`Reply::Result`] a pak [`Reply::Changed`] pri
//!   kazde zmene, at ji udelal kdokoli (shell, lista, jine okno).
//!
//! Neznamy klic = `NOT_FOUND`, spatny druh hodnoty nebo hodnota mimo
//! moznosti = `INVALID_ARGS`, klic jen pro cteni = `ACCESS_DENIED`; nikdy
//! tichy uspech. Zprava = kod operace `u32` + pole (`libs/wire`).

#![cfg_attr(not(test), no_std)]

extern crate alloc;

#[cfg(test)]
mod tests;

use alloc::string::String;
use alloc::vec::Vec;

pub use abi::{Error, Result};
use wire::{Reader, Writer};

pub const VERSION: u32 = 1;

/// Limity (delsi text = `INVALID_ARGS`).
pub const MAX_KEY: usize = 64;
pub const MAX_LABEL: usize = 120;
pub const MAX_TEXT: usize = 256;
pub const MAX_CHOICES: usize = 16;
pub const MAX_KEYS: usize = 128;

/// Kody operaci.
pub mod op {
    pub const LIST: u32 = 1;
    pub const GET: u32 = 2;
    pub const SET: u32 = 3;
    pub const WATCH: u32 = 4;
    pub const KEYS: u32 = 100;
    pub const VALUE: u32 = 101;
    pub const RESULT: u32 = 102;
    pub const CHANGED: u32 = 110;
}

/// Komu nastaveni patri.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    /// Uzivatel relace kanalu (zmena bez dotazu).
    User,
    /// Cely pocitac (zmena jen po potvrzeni spravcem, `ELEVATE`).
    System,
}

/// Moznost volby: id (hodnota) a popis pro cloveka.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Choice {
    pub id: String,
    pub label: String,
}

/// Druh hodnoty klice.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Kind {
    Bool,
    /// Cele cislo v mezich s krokem.
    Int { min: i64, max: i64, step: i64 },
    /// Text nejvys `max` znaku.
    Text { max: u32 },
    /// Jedna z moznosti (hodnota = id moznosti).
    Choice(Vec<Choice>),
}

/// Hodnota klice.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Value {
    Bool(bool),
    Int(i64),
    Text(String),
    Choice(String),
}

/// Popis klice (odpoved na `LIST`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyInfo {
    pub key: String,
    pub label: String,
    pub scope: Scope,
    /// `false` = jen pro cteni (verze systemu, ...).
    pub writable: bool,
    pub kind: Kind,
}

impl Kind {
    /// Odpovida hodnota druhu (typ, meze, krok, moznost)?
    pub fn accepts(&self, v: &Value) -> bool {
        match (self, v) {
            (Kind::Bool, Value::Bool(_)) => true,
            (Kind::Int { min, max, step }, Value::Int(x)) => x >= min && x <= max && (*step <= 1 || (x - min) % step == 0),
            (Kind::Text { max }, Value::Text(t)) => t.chars().count() <= *max as usize && !t.chars().any(char::is_control),
            (Kind::Choice(c), Value::Choice(id)) => c.iter().any(|x| x.id == *id),
            _ => false,
        }
    }
}

fn str_ok(s: &str, max: usize) -> bool {
    s.len() <= max * 4 && s.chars().count() <= max
}

fn read_str(r: &mut Reader<'_>, max: usize) -> Result<String> {
    let s = r.str()?;
    if str_ok(&s, max) { Ok(s) } else { Err(Error::InvalidArgs) }
}

impl Value {
    fn encode(&self, w: &mut Writer) {
        match self {
            Value::Bool(b) => {
                w.u8(0).u8(*b as u8);
            }
            Value::Int(i) => {
                w.u8(1).u64(*i as u64);
            }
            Value::Text(t) => {
                w.u8(2).str(t);
            }
            Value::Choice(c) => {
                w.u8(3).str(c);
            }
        }
    }

    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        Ok(match r.u8()? {
            0 => Value::Bool(match r.u8()? {
                0 => false,
                1 => true,
                _ => return Err(Error::InvalidArgs),
            }),
            1 => Value::Int(r.u64()? as i64),
            2 => Value::Text(read_str(r, MAX_TEXT)?),
            3 => Value::Choice(read_str(r, MAX_KEY)?),
            _ => return Err(Error::InvalidArgs),
        })
    }
}

impl Kind {
    fn encode(&self, w: &mut Writer) {
        match self {
            Kind::Bool => {
                w.u8(0);
            }
            Kind::Int { min, max, step } => {
                w.u8(1).u64(*min as u64).u64(*max as u64).u64(*step as u64);
            }
            Kind::Text { max } => {
                w.u8(2).u32(*max);
            }
            Kind::Choice(c) => {
                w.u8(3).u8(c.len().min(MAX_CHOICES) as u8);
                for x in c.iter().take(MAX_CHOICES) {
                    w.str(&x.id).str(&x.label);
                }
            }
        }
    }

    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        Ok(match r.u8()? {
            0 => Kind::Bool,
            1 => Kind::Int { min: r.u64()? as i64, max: r.u64()? as i64, step: r.u64()? as i64 },
            2 => Kind::Text { max: r.u32()? },
            3 => {
                let n = r.u8()? as usize;
                if n > MAX_CHOICES {
                    return Err(Error::InvalidArgs);
                }
                let mut v = Vec::with_capacity(n);
                for _ in 0..n {
                    v.push(Choice { id: read_str(r, MAX_KEY)?, label: read_str(r, MAX_LABEL)? });
                }
                Kind::Choice(v)
            }
            _ => return Err(Error::InvalidArgs),
        })
    }
}

impl KeyInfo {
    fn encode(&self, w: &mut Writer) {
        w.str(&self.key).str(&self.label).u8(match self.scope {
            Scope::User => 0,
            Scope::System => 1,
        });
        w.u8(self.writable as u8);
        self.kind.encode(w);
    }

    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        let key = read_str(r, MAX_KEY)?;
        let label = read_str(r, MAX_LABEL)?;
        let scope = match r.u8()? {
            0 => Scope::User,
            1 => Scope::System,
            _ => return Err(Error::InvalidArgs),
        };
        let writable = r.u8()? != 0;
        Ok(KeyInfo { key, label, scope, writable, kind: Kind::decode(r)? })
    }
}

/// Pozadavek klienta (`req` = cislo pozadavku, vrati se v odpovedi).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Request {
    List { req: u32 },
    Get { req: u32, key: String },
    Set { req: u32, key: String, value: Value },
    Watch { req: u32 },
}

/// Odpoved nebo udalost sluzby.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reply {
    Keys { req: u32, keys: Vec<KeyInfo> },
    /// Hodnota klice (na `GET`, na `SET` skutecne ulozena).
    Value { req: u32, key: String, value: Value },
    /// Vysledek bez hodnoty (`WATCH`) nebo chyba pozadavku.
    Result { req: u32, result: Result<()> },
    /// Zmena klice (po `WATCH`), at ji udelal kdokoli.
    Changed { key: String, value: Value },
}

impl Request {
    pub fn encode(&self) -> Vec<u8> {
        let mut w;
        match self {
            Request::List { req } => {
                w = Writer::op(op::LIST);
                w.u32(*req);
            }
            Request::Get { req, key } => {
                w = Writer::op(op::GET);
                w.u32(*req).str(key);
            }
            Request::Set { req, key, value } => {
                w = Writer::op(op::SET);
                w.u32(*req).str(key);
                value.encode(&mut w);
            }
            Request::Watch { req } => {
                w = Writer::op(op::WATCH);
                w.u32(*req);
            }
        }
        w.finish()
    }

    pub fn decode(data: &[u8]) -> Result<Self> {
        let mut r = Reader::new(data);
        let m = match r.u32()? {
            op::LIST => Request::List { req: r.u32()? },
            op::GET => Request::Get { req: r.u32()?, key: read_str(&mut r, MAX_KEY)? },
            op::SET => Request::Set { req: r.u32()?, key: read_str(&mut r, MAX_KEY)?, value: Value::decode(&mut r)? },
            op::WATCH => Request::Watch { req: r.u32()? },
            _ => return Err(Error::InvalidArgs),
        };
        Ok(m)
    }

    /// Cislo pozadavku (odpoved na chybu dekodovani dostane 0).
    pub fn req(&self) -> u32 {
        match self {
            Request::List { req } | Request::Get { req, .. } | Request::Set { req, .. } | Request::Watch { req } => *req,
        }
    }
}

impl Reply {
    pub fn encode(&self) -> Vec<u8> {
        let mut w;
        match self {
            Reply::Keys { req, keys } => {
                w = Writer::op(op::KEYS);
                w.u32(*req).u32(keys.len().min(MAX_KEYS) as u32);
                for k in keys.iter().take(MAX_KEYS) {
                    k.encode(&mut w);
                }
            }
            Reply::Value { req, key, value } => {
                w = Writer::op(op::VALUE);
                w.u32(*req).str(key);
                value.encode(&mut w);
            }
            Reply::Result { req, result } => {
                w = Writer::op(op::RESULT);
                w.u32(*req).i32(match result {
                    Ok(()) => 0,
                    Err(e) => *e as i32,
                });
            }
            Reply::Changed { key, value } => {
                w = Writer::op(op::CHANGED);
                w.str(key);
                value.encode(&mut w);
            }
        }
        w.finish()
    }

    pub fn decode(data: &[u8]) -> Result<Self> {
        let mut r = Reader::new(data);
        Ok(match r.u32()? {
            op::KEYS => {
                let req = r.u32()?;
                let n = r.u32()? as usize;
                if n > MAX_KEYS {
                    return Err(Error::InvalidArgs);
                }
                let mut keys = Vec::with_capacity(n);
                for _ in 0..n {
                    keys.push(KeyInfo::decode(&mut r)?);
                }
                Reply::Keys { req, keys }
            }
            op::VALUE => Reply::Value { req: r.u32()?, key: read_str(&mut r, MAX_KEY)?, value: Value::decode(&mut r)? },
            op::RESULT => {
                let req = r.u32()?;
                let code = r.i32()?;
                let result = if code == 0 { Ok(()) } else { Err(Error::from_code(code as i64).ok_or(Error::InvalidArgs)?) };
                Reply::Result { req, result }
            }
            op::CHANGED => Reply::Changed { key: read_str(&mut r, MAX_KEY)?, value: Value::decode(&mut r)? },
            _ => return Err(Error::InvalidArgs),
        })
    }
}
