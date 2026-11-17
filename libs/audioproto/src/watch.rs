//! Odber zmen stavu zvuku (`WATCH`, jen systemova relace).
//!
//! Po odpovedi na [`crate::client::Request::Watch`] posila sluzba na stejny
//! kanal udalost [`StateEvent`] pri kazde zmene hlavni hlasitosti,
//! ztlumeni, vybraneho vystupu nebo vstupu a seznamu zarizeni, at zmenu
//! udelal kdokoli (lista, shell, klavesy medii, sluzba nastaveni).
//! Odberatel je init (sluzba nastaveni): uklada stav na uzivatele
//! a posila `changed` svym klientum.
//!
//! Ramovani jako `legacy signed` v `docs/cs/idl.md`: odpoved zacina stavem
//! `i32` <= 0 ([`crate::encode_reply`]), udalost cislem operace `u32` > 0
//! ([`is_event`]). Zarizeni se v udalosti jmenuji (`Info::name`), ne
//! indexem: index se po restartu ovladace muze zmenit, jmeno zustane.

use alloc::string::String;
use alloc::vec::Vec;

use wire::{Reader, Writer};

use crate::{Error, Result};

pub mod event {
    /// Stav zvuku ([`super::StateEvent`]).
    pub const STATE: u32 = 100;
}

/// Nejdelsi jmeno zarizeni v udalosti (bajty) a nejvic zarizeni.
pub const MAX_NAME: usize = 64;
pub const MAX_DEVICES: usize = 16;

/// Stav zvuku pro odberatele.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct StateEvent {
    pub master: u8,
    pub muted: bool,
    /// Jmeno aktivniho zarizeni (prazdne = zadne).
    pub output: String,
    /// Jmeno zvoleneho zarizeni pro nahravani; prazdne = automaticky.
    pub input: String,
    /// Pripojena zarizeni s vystupem a se vstupem (jmena, poradi sluzby).
    pub outputs: Vec<String>,
    pub inputs: Vec<String>,
}

fn name(r: &mut Reader<'_>) -> Result<String> {
    let s = r.str()?;
    if s.len() > MAX_NAME {
        return Err(Error::InvalidArgs);
    }
    Ok(s)
}

fn names(r: &mut Reader<'_>) -> Result<Vec<String>> {
    let n = r.u8()? as usize;
    if n > MAX_DEVICES {
        return Err(Error::InvalidArgs);
    }
    (0..n).map(|_| name(r)).collect()
}

/// Jmeno zkracene na [`MAX_NAME`] bajtu (na hranici znaku).
fn clip(s: &str) -> &str {
    let mut end = s.len().min(MAX_NAME);
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    &s[..end]
}

impl StateEvent {
    pub fn encode(&self) -> Vec<u8> {
        let mut w = Writer::op(event::STATE);
        w.u8(self.master.min(100)).u8(self.muted as u8).str(clip(&self.output)).str(clip(&self.input));
        for list in [&self.outputs, &self.inputs] {
            let n = list.len().min(MAX_DEVICES);
            w.u8(n as u8);
            for d in list.iter().take(n) {
                w.str(clip(d));
            }
        }
        w.finish()
    }

    pub fn decode(m: &[u8]) -> Result<Self> {
        let mut r = Reader::new(m);
        if r.u32()? != event::STATE {
            return Err(Error::NotSupported);
        }
        let master = r.u8()?;
        if master > 100 {
            return Err(Error::InvalidArgs);
        }
        let muted = r.u8()? != 0;
        let (output, input) = (name(&mut r)?, name(&mut r)?);
        let (outputs, inputs) = (names(&mut r)?, names(&mut r)?);
        Ok(Self { master, muted, output, input, outputs, inputs })
    }
}

/// Je zprava od sluzby udalost (cislo operace > 0), ne odpoved (stav <= 0)?
pub fn is_event(m: &[u8]) -> bool {
    m.get(..4).and_then(|b| b.try_into().ok()).is_some_and(|b| i32::from_le_bytes(b) > 0)
}
