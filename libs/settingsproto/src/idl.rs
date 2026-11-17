// Vygenerovano z `libs/settingsproto/settingsproto.idl` (`cargo xtask idl`); rucne neupravovat.
// Jazyk a pravidla: docs/cs/idl.md.
#![allow(clippy::all, unused_variables, unused_mut, dead_code)]

use alloc::string::String;
use alloc::vec::Vec;

use abi::{Error, Result};
use wire::{Reader, Writer};

/// Verze protokolu.
pub const VERSION: u32 = 1;
/// Nejstarsi verze, kterou strana prijme.
pub const MIN_VERSION: u32 = 1;
pub const MAX_KEY: usize = 64;
pub const MAX_LABEL: usize = 120;
pub const MAX_TEXT: usize = 256;
pub const MAX_CHOICE: usize = 64;
pub const MAX_CHOICES: usize = 16;
pub const MAX_PAGE: usize = 16;

/// Cisla operaci.
pub mod op {
    pub const LIST: u32 = 1;
    pub const GET: u32 = 2;
    pub const SET: u32 = 3;
    pub const WATCH: u32 = 4;
    pub const ACTIONS: u32 = 5;
    pub const INVOKE: u32 = 6;
    pub const CHANGED: u32 = 110;
    pub const KEYS_CHANGED: u32 = 111;
    pub const KEYS: u32 = 101;
    pub const VALUE: u32 = 102;
    pub const STORED: u32 = 103;
    pub const WATCHING: u32 = 104;
    pub const ACTION_LIST: u32 = 105;
    pub const DONE: u32 = 106;
    pub const ERROR_MESSAGE: u32 = 199;
}

/// Zbyva bajtu ve zprave (kontrola poctu pred alokaci).
fn r_left(r: &Reader) -> usize {
    r.left()
}

fn get_bool(r: &mut Reader) -> Result<bool> {
    match r.u8()? {
        0 => Ok(false),
        1 => Ok(true),
        _ => Err(Error::InvalidArgs),
    }
}

fn get_str(r: &mut Reader, max: usize) -> Result<String> {
    let n = r.u16()? as usize;
    if n > max {
        return Err(Error::InvalidArgs);
    }
    core::str::from_utf8(r.take(n)?).map(String::from).map_err(|_| Error::InvalidArgs)
}

fn get_array<const N: usize>(r: &mut Reader) -> Result<[u8; N]> {
    let mut a = [0u8; N];
    a.copy_from_slice(r.take(N)?);
    Ok(a)
}

fn get_bytes(r: &mut Reader, max: usize) -> Result<Vec<u8>> {
    let n = r.u32()? as usize;
    if n > max {
        return Err(Error::InvalidArgs);
    }
    Ok(r.take(n)?.to_vec())
}

/// Dalsi handle zpravy; `check(handle, druh, prava)` overi druh a prava
/// (v systemu `HANDLE_INFO`; druh 0 = libovolny).
fn take_handle<H, I: Iterator<Item = H>>(hs: &mut I, kind: u32, rights: u32, check: &dyn Fn(&H, u32, u32) -> bool) -> Result<H> {
    let h = hs.next().ok_or(Error::InvalidArgs)?;
    if !check(&h, kind, rights) {
        return Err(Error::InvalidArgs);
    }
    Ok(h)
}

/// Chyba volani: vlastni chyba protokolu (`E`, kody -1000..-1999), nebo
/// systemova (`abi::Error`). Parovani odpovedi: `legacy tagged` v poradi
/// pozadavku (dela volajici), `v1` podle cisla pozadavku.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Failure<E> {
    Proto(E),
    Sys(Error),
}

impl<E> Failure<E> {
    /// Z kodu chyboveho hlaseni (`error_message`): `proto` prevede vlastni
    /// kod (`None` = neni z protokolu), jinak systemova chyba.
    pub fn from_code(code: i32, proto: impl Fn(i32) -> Option<E>) -> Self {
        match proto(code) {
            Some(e) => Failure::Proto(e),
            None => Failure::Sys(Error::from_code(i64::from(code)).unwrap_or(Error::IoError)),
        }
    }
}

/// Chyby protokolu (vlastni, -1000..-1999). Systemove chyby (`abi`) jen pro selhani sluzby samotne (zapis souboru, kompozitor).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SettingsError {
    /// Sluzba klic nezna.
    UnknownKey,
    /// Hodnota jineho druhu, mimo meze nebo mimo moznosti klice.
    BadValue,
    /// Klic jen pro cteni.
    ReadOnly,
    /// Spravce ukon odmitl (nebo ho relace nesmi zadat).
    Refused,
    /// Sluzba ukon `invoke` nezna.
    UnknownAction,
    /// Cil ukonu se prave pouziva (medium s otevrenymi soubory).
    InUse,
}

impl SettingsError {
    pub fn to_raw(self) -> i32 {
        match self {
            Self::UnknownKey => -1000,
            Self::BadValue => -1001,
            Self::ReadOnly => -1002,
            Self::Refused => -1003,
            Self::UnknownAction => -1004,
            Self::InUse => -1005,
        }
    }

    pub fn from_raw(v: i32) -> Result<Self> {
        Ok(match v {
            -1000 => Self::UnknownKey,
            -1001 => Self::BadValue,
            -1002 => Self::ReadOnly,
            -1003 => Self::Refused,
            -1004 => Self::UnknownAction,
            -1005 => Self::InUse,
            _ => return Err(Error::InvalidArgs),
        })
    }

    fn put<H>(&self, w: &mut Writer, hs: &mut Vec<H>, ver: u32) -> Result<()> {
        w.i32(self.to_raw());
        Ok(())
    }

    fn get<H, I: Iterator<Item = H>>(r: &mut Reader, hs: &mut I, ver: u32, check: &dyn Fn(&H, u32, u32) -> bool) -> Result<Self> {
        Self::from_raw(r.i32()?)
    }
}

/// Komu nastaveni patri.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    /// Uzivatel relace kanalu (zmena bez dotazu).
    User,
    /// Cely pocitac (zmena jen po potvrzeni spravcem, `ELEVATE`).
    System,
}

impl Scope {
    pub fn to_raw(self) -> u8 {
        match self {
            Self::User => 1,
            Self::System => 2,
        }
    }

    pub fn from_raw(v: u8) -> Result<Self> {
        Ok(match v {
            1 => Self::User,
            2 => Self::System,
            _ => return Err(Error::InvalidArgs),
        })
    }

    fn put<H>(&self, w: &mut Writer, hs: &mut Vec<H>, ver: u32) -> Result<()> {
        w.u8(self.to_raw());
        Ok(())
    }

    fn get<H, I: Iterator<Item = H>>(r: &mut Reader, hs: &mut I, ver: u32, check: &dyn Fn(&H, u32, u32) -> bool) -> Result<Self> {
        Self::from_raw(r.u8()?)
    }
}

/// Hodnota klice.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Value {
    Bool { v: bool },
    Int { v: i64 },
    Text { v: String },
    /// Id moznosti volby.
    Choice { v: String },
}

impl Value {
    fn put<H>(self, w: &mut Writer, hs: &mut Vec<H>, ver: u32) -> Result<()> {
        match self {
            Self::Bool { v } => {
                w.u8(1);
                w.u8(u8::from(v));
            }
            Self::Int { v } => {
                w.u8(2);
                w.u64(v as u64);
            }
            Self::Text { v } => {
                w.u8(3);
                if v.len() > 256 { return Err(Error::InvalidArgs); }
                w.str(&v);
            }
            Self::Choice { v } => {
                w.u8(4);
                if v.len() > 64 { return Err(Error::InvalidArgs); }
                w.str(&v);
            }
        }
        Ok(())
    }

    fn get<H, I: Iterator<Item = H>>(r: &mut Reader, hs: &mut I, ver: u32, check: &dyn Fn(&H, u32, u32) -> bool) -> Result<Self> {
        Ok(match r.u8()? {
            1 => {
                let v = get_bool(r)?;
                Self::Bool { v }
            }
            2 => {
                let v = r.u64()? as i64;
                Self::Int { v }
            }
            3 => {
                let v = get_str(r, 256)?;
                Self::Text { v }
            }
            4 => {
                let v = get_str(r, 64)?;
                Self::Choice { v }
            }
            _ => return Err(Error::InvalidArgs),
        })
    }
}

/// Moznost volby: id (hodnota) a popis pro cloveka.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChoiceOpt {
    pub id: String,
    pub label: String,
}

impl ChoiceOpt {
    fn put<H>(self, w: &mut Writer, hs: &mut Vec<H>, ver: u32) -> Result<()> {
        if self.id.len() > 64 { return Err(Error::InvalidArgs); }
        w.str(&self.id);
        if self.label.len() > 120 { return Err(Error::InvalidArgs); }
        w.str(&self.label);
        Ok(())
    }

    fn get<H, I: Iterator<Item = H>>(r: &mut Reader, hs: &mut I, ver: u32, check: &dyn Fn(&H, u32, u32) -> bool) -> Result<Self> {
        let id = get_str(r, 64)?;
        let label = get_str(r, 120)?;
        Ok(Self { id, label })
    }
}

/// Druh hodnoty klice (rozhrani podle nej voli ovladaci prvek a nic nehada).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Kind {
    Bool {  },
    /// Cele cislo v mezich s krokem.
    Int { min: i64, max: i64, step: i64 },
    /// Text nejvys `max` bajtu.
    Text { max: u32 },
    /// Jedna z moznosti.
    Choice { options: Vec<ChoiceOpt> },
}

impl Kind {
    fn put<H>(self, w: &mut Writer, hs: &mut Vec<H>, ver: u32) -> Result<()> {
        match self {
            Self::Bool {  } => {
                w.u8(1);
            }
            Self::Int { min, max, step } => {
                w.u8(2);
                w.u64(min as u64);
                w.u64(max as u64);
                w.u64(step as u64);
            }
            Self::Text { max } => {
                w.u8(3);
                w.u32(max);
            }
            Self::Choice { options } => {
                w.u8(4);
                if options.len() > 16 { return Err(Error::InvalidArgs); }
                w.u16(options.len() as u16);
                for x in options {
                    x.put(w, hs, ver)?;
                }
            }
        }
        Ok(())
    }

    fn get<H, I: Iterator<Item = H>>(r: &mut Reader, hs: &mut I, ver: u32, check: &dyn Fn(&H, u32, u32) -> bool) -> Result<Self> {
        Ok(match r.u8()? {
            1 => {
                Self::Bool {  }
            }
            2 => {
                let min = r.u64()? as i64;
                let max = r.u64()? as i64;
                let step = r.u64()? as i64;
                Self::Int { min, max, step }
            }
            3 => {
                let max = r.u32()?;
                Self::Text { max }
            }
            4 => {
                let options = { let n = r.u16()? as usize; if n > 16 || n.saturating_mul(4) > r_left(r) { return Err(Error::InvalidArgs); } let mut v = Vec::with_capacity(n); for _ in 0..n { v.push(ChoiceOpt::get(r, hs, ver, check)?); } v };
                Self::Choice { options }
            }
            _ => return Err(Error::InvalidArgs),
        })
    }
}

/// Popis klice.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyInfo {
    pub key: String,
    pub label: String,
    pub scope: Scope,
    pub writable: bool,
    pub kind: Kind,
}

impl KeyInfo {
    fn put<H>(self, w: &mut Writer, hs: &mut Vec<H>, ver: u32) -> Result<()> {
        if self.key.len() > 64 { return Err(Error::InvalidArgs); }
        w.str(&self.key);
        if self.label.len() > 120 { return Err(Error::InvalidArgs); }
        w.str(&self.label);
        self.scope.put(w, hs, ver)?;
        w.u8(u8::from(self.writable));
        self.kind.put(w, hs, ver)?;
        Ok(())
    }

    fn get<H, I: Iterator<Item = H>>(r: &mut Reader, hs: &mut I, ver: u32, check: &dyn Fn(&H, u32, u32) -> bool) -> Result<Self> {
        let key = get_str(r, 64)?;
        let label = get_str(r, 120)?;
        let scope = Scope::get(r, hs, ver, check)?;
        let writable = get_bool(r)?;
        let kind = Kind::get(r, hs, ver, check)?;
        Ok(Self { key, label, scope, writable, kind })
    }
}

/// Ukon sluzby (ne nastaveni: odpojit medium, ...). Tabulka ukonu je pevna ve sluzbe, kazdy ma vlastni kontrolu opravneni; `targets` = platne argumenty prave ted (zivy seznam), jiny argument sluzba odmitne (`bad_value`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActionInfo {
    pub id: String,
    pub label: String,
    pub targets: Vec<ChoiceOpt>,
}

impl ActionInfo {
    fn put<H>(self, w: &mut Writer, hs: &mut Vec<H>, ver: u32) -> Result<()> {
        if self.id.len() > 64 { return Err(Error::InvalidArgs); }
        w.str(&self.id);
        if self.label.len() > 120 { return Err(Error::InvalidArgs); }
        w.str(&self.label);
        if self.targets.len() > 16 { return Err(Error::InvalidArgs); }
        w.u16(self.targets.len() as u16);
        for x in self.targets {
            x.put(w, hs, ver)?;
        }
        Ok(())
    }

    fn get<H, I: Iterator<Item = H>>(r: &mut Reader, hs: &mut I, ver: u32, check: &dyn Fn(&H, u32, u32) -> bool) -> Result<Self> {
        let id = get_str(r, 64)?;
        let label = get_str(r, 120)?;
        let targets = { let n = r.u16()? as usize; if n > 16 || n.saturating_mul(4) > r_left(r) { return Err(Error::InvalidArgs); } let mut v = Vec::with_capacity(n); for _ in 0..n { v.push(ChoiceOpt::get(r, hs, ver, check)?); } v };
        Ok(Self { id, label, targets })
    }
}

/// Zpravy, ktere posila strana `client` (pozadavky, odpovedi na pozadavky druhe strany, chyba).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FromClient {
    /// Klice, ktere sluzba zna, od poradi `start`; `more` = dalsi stranka od `start + pocet`.
    List { start: u32 },
    /// Hodnota klice.
    Get { key: String },
    /// Zmena; odpoved nese skutecne ulozenou hodnotu. Systemovy klic odpovi az po dialogu spravy.
    Set { key: String, value: Value },
    /// Odber zmen: po odpovedi chodi `changed` pri kazde zmene, at ji udelal kdokoli (lista, shell, jine okno).
    Watch {  },
    /// Ukony, ktere sluzba zna (tabulka je mala, jedna stranka).
    Actions {  },
    /// Provede ukon `action` s argumentem `target` (id z `ActionInfo.targets`).
    Invoke { action: String, target: String },
}

impl FromClient {
    /// Kodovani (verze spojeni `ver`): data a handly v poradi poli.
    pub fn encode<H>(self, ver: u32) -> Result<(Vec<u8>, Vec<H>)> {
        let mut hs = Vec::new();
        let hs = &mut hs;
        let mut w = match self {
            Self::List { start } => {
                let mut wr = Writer::op(op::LIST);
                let w = &mut wr;
                w.u32(start);
                wr
            }
            Self::Get { key } => {
                let mut wr = Writer::op(op::GET);
                let w = &mut wr;
                if key.len() > 64 { return Err(Error::InvalidArgs); }
                w.str(&key);
                wr
            }
            Self::Set { key, value } => {
                let mut wr = Writer::op(op::SET);
                let w = &mut wr;
                if key.len() > 64 { return Err(Error::InvalidArgs); }
                w.str(&key);
                value.put(w, hs, ver)?;
                wr
            }
            Self::Watch {  } => {
                let mut wr = Writer::op(op::WATCH);
                let w = &mut wr;
                wr
            }
            Self::Actions {  } => {
                let mut wr = Writer::op(op::ACTIONS);
                let w = &mut wr;
                wr
            }
            Self::Invoke { action, target } => {
                let mut wr = Writer::op(op::INVOKE);
                let w = &mut wr;
                if action.len() > 64 { return Err(Error::InvalidArgs); }
                w.str(&action);
                if target.len() > 64 { return Err(Error::InvalidArgs); }
                w.str(&target);
                wr
            }
        };
        let data = w.finish();
        if data.len() > 65536 {
            return Err(Error::InvalidArgs);
        }
        Ok((data, core::mem::take(hs)))
    }

    /// Dekodovani; neznama operace = `NOT_SUPPORTED`, poskozena zprava
    /// nebo spatne handly = `INVALID_ARGS`. Nikdy nepanikari.
    pub fn decode<H>(data: &[u8], handles: Vec<H>, ver: u32, check: &dyn Fn(&H, u32, u32) -> bool) -> Result<Self> {
        let mut r = Reader::new(data);
        let r = &mut r;
        let mut it = handles.into_iter();
        let hs = &mut it;
        let msg = match r.u32()? {
            op::LIST => {
                let start = r.u32()?;
                Self::List { start }
            }
            op::GET => {
                let key = get_str(r, 64)?;
                Self::Get { key }
            }
            op::SET => {
                let key = get_str(r, 64)?;
                let value = Value::get(r, hs, ver, check)?;
                Self::Set { key, value }
            }
            op::WATCH => {
                Self::Watch {  }
            }
            op::ACTIONS => {
                Self::Actions {  }
            }
            op::INVOKE => {
                let action = get_str(r, 64)?;
                let target = get_str(r, 64)?;
                Self::Invoke { action, target }
            }
            _ => return Err(Error::NotSupported),
        };
        // Nadbytecne handly = chyba (zbytek dat smi byt: pole novejsi verze).
        if hs.next().is_some() {
            return Err(Error::InvalidArgs);
        }
        Ok(msg)
    }
}

/// Zpravy, ktere posila strana `service` (pozadavky, odpovedi na pozadavky druhe strany, chyba).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FromService {
    /// Zmena klice (jen po `watch`).
    Changed { key: String, value: Value },
    /// Klice, ukony nebo jejich moznosti se zmenily (pripojene zarizeni, medium); klient zavola `list` a `actions` znovu (jen po `watch`).
    KeysChanged {  },
    /// Odpoved na `list`.
    Keys { keys: Vec<KeyInfo>, more: bool },
    /// Odpoved na `get`.
    Value { value: Value },
    /// Odpoved na `set`.
    Stored { value: Value },
    /// Odpoved na `watch`.
    Watching {  },
    /// Odpoved na `actions`.
    ActionList { actions: Vec<ActionInfo> },
    /// Odpoved na `invoke`.
    Done {  },
    /// Chybova odpoved (kod `abi::Error` nebo vlastni chyby protokolu).
    ErrorMessage { code: i32 },
}

impl FromService {
    /// Kodovani (verze spojeni `ver`): data a handly v poradi poli.
    pub fn encode<H>(self, ver: u32) -> Result<(Vec<u8>, Vec<H>)> {
        let mut hs = Vec::new();
        let hs = &mut hs;
        let mut w = match self {
            Self::Changed { key, value } => {
                let mut wr = Writer::op(op::CHANGED);
                let w = &mut wr;
                if key.len() > 64 { return Err(Error::InvalidArgs); }
                w.str(&key);
                value.put(w, hs, ver)?;
                wr
            }
            Self::KeysChanged {  } => {
                let mut wr = Writer::op(op::KEYS_CHANGED);
                let w = &mut wr;
                wr
            }
            Self::Keys { keys, more } => {
                let mut wr = Writer::op(op::KEYS);
                let w = &mut wr;
                if keys.len() > 16 { return Err(Error::InvalidArgs); }
                w.u16(keys.len() as u16);
                for x in keys {
                    x.put(w, hs, ver)?;
                }
                w.u8(u8::from(more));
                wr
            }
            Self::Value { value } => {
                let mut wr = Writer::op(op::VALUE);
                let w = &mut wr;
                value.put(w, hs, ver)?;
                wr
            }
            Self::Stored { value } => {
                let mut wr = Writer::op(op::STORED);
                let w = &mut wr;
                value.put(w, hs, ver)?;
                wr
            }
            Self::Watching {  } => {
                let mut wr = Writer::op(op::WATCHING);
                let w = &mut wr;
                wr
            }
            Self::ActionList { actions } => {
                let mut wr = Writer::op(op::ACTION_LIST);
                let w = &mut wr;
                if actions.len() > 16 { return Err(Error::InvalidArgs); }
                w.u16(actions.len() as u16);
                for x in actions {
                    x.put(w, hs, ver)?;
                }
                wr
            }
            Self::Done {  } => {
                let mut wr = Writer::op(op::DONE);
                let w = &mut wr;
                wr
            }
            Self::ErrorMessage { code } => {
                let mut wr = Writer::op(op::ERROR_MESSAGE);
                let w = &mut wr;
                w.i32(code);
                wr
            }
        };
        let data = w.finish();
        if data.len() > 65536 {
            return Err(Error::InvalidArgs);
        }
        Ok((data, core::mem::take(hs)))
    }

    /// Dekodovani; neznama operace = `NOT_SUPPORTED`, poskozena zprava
    /// nebo spatne handly = `INVALID_ARGS`. Nikdy nepanikari.
    pub fn decode<H>(data: &[u8], handles: Vec<H>, ver: u32, check: &dyn Fn(&H, u32, u32) -> bool) -> Result<Self> {
        let mut r = Reader::new(data);
        let r = &mut r;
        let mut it = handles.into_iter();
        let hs = &mut it;
        let msg = match r.u32()? {
            op::CHANGED => {
                let key = get_str(r, 64)?;
                let value = Value::get(r, hs, ver, check)?;
                Self::Changed { key, value }
            }
            op::KEYS_CHANGED => {
                Self::KeysChanged {  }
            }
            op::KEYS => {
                let keys = { let n = r.u16()? as usize; if n > 16 || n.saturating_mul(7) > r_left(r) { return Err(Error::InvalidArgs); } let mut v = Vec::with_capacity(n); for _ in 0..n { v.push(KeyInfo::get(r, hs, ver, check)?); } v };
                let more = get_bool(r)?;
                Self::Keys { keys, more }
            }
            op::VALUE => {
                let value = Value::get(r, hs, ver, check)?;
                Self::Value { value }
            }
            op::STORED => {
                let value = Value::get(r, hs, ver, check)?;
                Self::Stored { value }
            }
            op::WATCHING => {
                Self::Watching {  }
            }
            op::ACTION_LIST => {
                let actions = { let n = r.u16()? as usize; if n > 16 || n.saturating_mul(6) > r_left(r) { return Err(Error::InvalidArgs); } let mut v = Vec::with_capacity(n); for _ in 0..n { v.push(ActionInfo::get(r, hs, ver, check)?); } v };
                Self::ActionList { actions }
            }
            op::DONE => {
                Self::Done {  }
            }
            op::ERROR_MESSAGE => {
                let code = r.i32()?;
                Self::ErrorMessage { code }
            }
            _ => return Err(Error::NotSupported),
        };
        // Nadbytecne handly = chyba (zbytek dat smi byt: pole novejsi verze).
        if hs.next().is_some() {
            return Err(Error::InvalidArgs);
        }
        Ok(msg)
    }
}

