//! Omezena podmnozina TOML pro manifest a seznam klicu (vstup ze site):
//! radky `klic = "text"` nebo `klic = cislo`, hlavicky `[[jmeno]]`,
//! komentare `#`. Text bez escape sekvenci, klice `[a-z][a-z0-9_]*`. Zadna
//! rekurze, pevne limity, zadny `unwrap` ani indexace nad daty.
//! Vystup je platne TOML, ale jine TOML (vnorene tabulky, pole, escape)
//! se odmitne.

use alloc::string::String;
use alloc::vec::Vec;

use crate::Reject;
use crate::limits::{LINE_MAX, TEXT_MAX};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Value {
    Str(String),
    Int(u64),
}

/// Tabulka: dvojice klic - hodnota v poradi souboru.
#[derive(Debug, Default, Clone)]
pub struct Table(pub Vec<(String, Value)>);

impl Table {
    pub fn str(&self, key: &str) -> Result<&str, Reject> {
        match self.0.iter().find(|(k, _)| k == key) {
            Some((_, Value::Str(s))) => Ok(s),
            _ => Err(Reject::Syntax),
        }
    }

    pub fn int(&self, key: &str) -> Result<u64, Reject> {
        match self.0.iter().find(|(k, _)| k == key) {
            Some((_, Value::Int(v))) => Ok(*v),
            _ => Err(Reject::Syntax),
        }
    }

    /// Jen dovolene klice (neznamy klic = spatny tvar, ne tiche ignorovani).
    pub fn only(&self, allowed: &[&str]) -> Result<(), Reject> {
        if self.0.iter().all(|(k, _)| allowed.contains(&k.as_str())) { Ok(()) } else { Err(Reject::Syntax) }
    }
}

/// Dokument: horni tabulka a pole tabulek `[[jmeno]]` (jen jedno jmeno).
#[derive(Debug, Default)]
pub struct Doc {
    pub top: Table,
    pub items: Vec<Table>,
}

/// Rozbor; `section` = jedine dovolene jmeno `[[...]]`, `max_items` = limit.
pub fn parse(bytes: &[u8], section: &str, max_items: usize) -> Result<Doc, Reject> {
    let text = core::str::from_utf8(bytes).map_err(|_| Reject::Syntax)?;
    let header = alloc::format!("[[{section}]]");
    let mut doc = Doc::default();
    for raw in text.split('\n') {
        if raw.len() > LINE_MAX {
            return Err(Reject::TooBig);
        }
        // Tolerantni k CRLF (podepsane jsou presne bajty, ne radky).
        let line = raw.strip_suffix('\r').unwrap_or(raw).trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') {
            if line != header || doc.items.len() >= max_items {
                return Err(Reject::Syntax);
            }
            doc.items.push(Table::default());
            continue;
        }
        let (k, v) = line.split_once('=').ok_or(Reject::Syntax)?;
        let (k, v) = (k.trim(), v.trim());
        let key_ok = k.bytes().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'_')
            && k.bytes().next().is_some_and(|c| c.is_ascii_lowercase());
        if k.len() > TEXT_MAX || !key_ok {
            return Err(Reject::Syntax);
        }
        let value = value(v)?;
        let table = match doc.items.last_mut() {
            Some(t) => t,
            None => &mut doc.top,
        };
        if table.0.iter().any(|(x, _)| x == k) || table.0.len() >= 32 {
            return Err(Reject::Syntax);
        }
        table.0.push((String::from(k), value));
    }
    Ok(doc)
}

/// Hodnota s pripadnym komentarem za ni.
fn value(v: &str) -> Result<Value, Reject> {
    if let Some(rest) = v.strip_prefix('"') {
        let end = rest.find('"').ok_or(Reject::Syntax)?;
        let (s, tail) = rest.split_at(end);
        let tail = tail.get(1..).ok_or(Reject::Syntax)?.trim();
        if !(tail.is_empty() || tail.starts_with('#')) || s.len() > TEXT_MAX || s.contains('\\') || s.chars().any(char::is_control) {
            return Err(Reject::Syntax);
        }
        return Ok(Value::Str(String::from(s)));
    }
    let num = match v.split_once('#') {
        Some((n, _)) => n.trim(),
        None => v,
    };
    if num.is_empty() || num.len() > 20 || !num.bytes().all(|c| c.is_ascii_digit()) {
        return Err(Reject::Syntax);
    }
    num.parse::<u64>().map(Value::Int).map_err(|_| Reject::Syntax)
}

/// Hex text na bajty pevne delky.
pub fn unhex<const N: usize>(s: &str) -> Result<[u8; N], Reject> {
    let b = s.as_bytes();
    if b.len() != 2 * N {
        return Err(Reject::Syntax);
    }
    let mut out = [0u8; N];
    for (o, pair) in out.iter_mut().zip(b.chunks_exact(2)) {
        let hi = nib(pair.first().copied())?;
        let lo = nib(pair.get(1).copied())?;
        *o = (hi << 4) | lo;
    }
    Ok(out)
}

fn nib(c: Option<u8>) -> Result<u8, Reject> {
    match c {
        Some(c @ b'0'..=b'9') => Ok(c - b'0'),
        Some(c @ b'a'..=b'f') => Ok(c - b'a' + 10),
        _ => Err(Reject::Syntax),
    }
}

/// Bajty na hex text (mala pismena).
pub fn hex(b: &[u8]) -> String {
    let mut s = String::with_capacity(b.len() * 2);
    for &x in b {
        for n in [x >> 4, x & 0xF] {
            s.push(char::from(if n < 10 { b'0' + n } else { b'a' + n - 10 }));
        }
    }
    s
}
