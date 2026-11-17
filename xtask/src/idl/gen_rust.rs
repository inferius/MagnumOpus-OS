//! Generator Rustu (`framing legacy tagged`; `v1` v `gen_v1.rs`): typy, zpravy po stranach
//! kanalu, kodovani a dekodovani nad `libs/wire`. Dekodovani nikdy
//! nepanikari a nealokuje podle neovereneho cisla (pocet a delka se
//! porovnaji s limitem a se zbytkem zpravy driv nez alokace).

use std::fmt::Write as _;

use super::check::{HANDLE_KINDS, MAX_DATA, RIGHTS, max_size};
use super::parse::{Field, Framing, Kind, Protocol, Ty, TypeDef, Value};

pub fn camel(s: &str) -> String {
    s.split('_').map(|p| {
        let mut c = p.chars();
        c.next().map_or(String::new(), |f| f.to_ascii_uppercase().to_string() + c.as_str())
    }).collect()
}

pub(super) fn upper(s: &str) -> String {
    s.to_ascii_uppercase()
}

pub(super) fn has_handles(p: &Protocol, ty: &Ty) -> bool {
    match ty {
        Ty::Handle(..) => true,
        Ty::List(e, _, _) | Ty::Opt(e) => has_handles(p, e),
        Ty::Named(n) => match p.types.iter().find(|t| t.name() == n) {
            Some(TypeDef::Struct { fields, .. }) => fields.iter().any(|f| has_handles(p, &f.ty)),
            Some(TypeDef::Union { variants, .. }) => variants.iter().any(|v| v.fields.iter().any(|f| has_handles(p, &f.ty))),
            _ => false,
        },
        _ => false,
    }
}

/// Typ v Rustu (`H` = handle).
fn rty(ty: &Ty) -> String {
    match ty {
        Ty::U8 => "u8".into(),
        Ty::U16 => "u16".into(),
        Ty::U32 => "u32".into(),
        Ty::U64 => "u64".into(),
        Ty::I32 => "i32".into(),
        Ty::I64 => "i64".into(),
        Ty::Bool => "bool".into(),
        Ty::Str(_) => "String".into(),
        Ty::Bytes(_) => "Vec<u8>".into(),
        Ty::List(e, _, _) => format!("Vec<{}>", rty(e)),
        Ty::Array(n) => format!("[u8; {n}]"),
        Ty::Opt(e) => format!("Option<{}>", rty(e)),
        Ty::Named(n) => camel(n),
        Ty::Handle(_, _, 1) => "H".into(),
        Ty::Handle(..) => "Vec<H>".into(),
    }
}

/// Struktury a unie s handly jsou genericke (`<H>`).
pub(super) fn rty_g(p: &Protocol, ty: &Ty) -> String {
    match ty {
        Ty::Named(n) if has_handles(p, ty) => format!("{}<H>", camel(n)),
        Ty::List(e, _, _) => format!("Vec<{}>", rty_g(p, e)),
        Ty::Opt(e) => format!("Option<{}>", rty_g(p, e)),
        _ => rty(ty),
    }
}

fn rights_mask(r: &[String]) -> u32 {
    r.iter().map(|n| RIGHTS.iter().find(|(x, _)| x == n).map_or(0, |(_, v)| *v)).fold(0, |a, b| a | b)
}

fn kind_num(k: &str) -> u32 {
    HANDLE_KINDS.iter().find(|(n, _)| *n == k).map_or(0, |(_, v)| *v)
}

/// Nejmensi velikost prvku v bajtech (kontrola poctu proti zbytku zpravy).
fn min_size(p: &Protocol, ty: &Ty) -> u64 {
    match ty {
        Ty::U8 | Ty::Bool | Ty::Opt(_) => 1,
        Ty::U16 | Ty::Str(_) => 2,
        Ty::U32 | Ty::I32 | Ty::Bytes(Some(_)) => 4,
        Ty::U64 | Ty::I64 => 8,
        Ty::Bytes(None) | Ty::Handle(..) => 0,
        Ty::List(_, _, w) => u64::from(*w),
        Ty::Array(n) => *n,
        Ty::Named(n) => match p.types.iter().find(|t| t.name() == n) {
            Some(TypeDef::Enum { repr, .. }) | Some(TypeDef::Union { repr, .. }) => super::check::repr_size(repr),
            Some(TypeDef::Struct { fields, .. }) => fields.iter().filter(|f| f.since.is_none()).map(|f| min_size(p, &f.ty)).sum(),
            None => 0,
        },
    }
}

/// Kod zapisu hodnoty `v` (vyraz) typu `ty`.
fn put(p: &Protocol, out: &mut String, ty: &Ty, v: &str, ind: &str) {
    match ty {
        Ty::U8 => writeln!(out, "{ind}w.u8({v});").unwrap(),
        Ty::U16 => writeln!(out, "{ind}w.u16({v});").unwrap(),
        Ty::U32 => writeln!(out, "{ind}w.u32({v});").unwrap(),
        Ty::U64 => writeln!(out, "{ind}w.u64({v});").unwrap(),
        Ty::I32 => writeln!(out, "{ind}w.i32({v});").unwrap(),
        Ty::I64 => writeln!(out, "{ind}w.u64({v} as u64);").unwrap(),
        Ty::Bool => writeln!(out, "{ind}w.u8(u8::from({v}));").unwrap(),
        Ty::Str(max) => {
            writeln!(out, "{ind}if {v}.len() > {max} {{ return Err(Error::InvalidArgs); }}").unwrap();
            writeln!(out, "{ind}w.str(&{v});").unwrap();
        }
        Ty::Bytes(Some(max)) => {
            writeln!(out, "{ind}if {v}.len() > {max} {{ return Err(Error::InvalidArgs); }}").unwrap();
            writeln!(out, "{ind}w.u32({v}.len() as u32);").unwrap();
            writeln!(out, "{ind}w.bytes(&{v});").unwrap();
        }
        Ty::Bytes(None) => writeln!(out, "{ind}w.bytes(&{v});").unwrap(),
        Ty::Array(_) => writeln!(out, "{ind}w.bytes(&{v});").unwrap(),
        Ty::List(e, max, wd) => {
            writeln!(out, "{ind}if {v}.len() > {max} {{ return Err(Error::InvalidArgs); }}").unwrap();
            if *wd == 1 {
                writeln!(out, "{ind}w.u8({v}.len() as u8);").unwrap();
            } else if *wd == 2 {
                writeln!(out, "{ind}w.u16({v}.len() as u16);").unwrap();
            } else {
                writeln!(out, "{ind}w.u32({v}.len() as u32);").unwrap();
            }
            writeln!(out, "{ind}for x in {v} {{").unwrap();
            put(p, out, e, "x", &format!("{ind}    "));
            writeln!(out, "{ind}}}").unwrap();
        }
        Ty::Opt(e) => {
            writeln!(out, "{ind}match {v} {{").unwrap();
            writeln!(out, "{ind}    None => {{ w.u8(0); }}").unwrap();
            writeln!(out, "{ind}    Some(x) => {{").unwrap();
            writeln!(out, "{ind}        w.u8(1);").unwrap();
            put(p, out, e, "x", &format!("{ind}        "));
            writeln!(out, "{ind}    }}").unwrap();
            writeln!(out, "{ind}}}").unwrap();
        }
        Ty::Named(_) => writeln!(out, "{ind}{v}.put(w, hs, ver)?;").unwrap(),
        Ty::Handle(_, _, 1) => writeln!(out, "{ind}hs.push({v});").unwrap(),
        Ty::Handle(_, _, n) => {
            writeln!(out, "{ind}if {v}.len() != {n} {{ return Err(Error::InvalidArgs); }}").unwrap();
            writeln!(out, "{ind}hs.extend({v});").unwrap();
        }
    }
}

/// Vyraz cteni typu `ty` (`r` = Reader, `hs` = iterator handlu).
fn get(p: &Protocol, ty: &Ty) -> String {
    match ty {
        Ty::U8 => "r.u8()?".into(),
        Ty::U16 => "r.u16()?".into(),
        Ty::U32 => "r.u32()?".into(),
        Ty::U64 => "r.u64()?".into(),
        Ty::I32 => "r.i32()?".into(),
        Ty::I64 => "r.u64()? as i64".into(),
        Ty::Bool => "get_bool(r)?".into(),
        Ty::Str(max) => format!("get_str(r, {max})?"),
        Ty::Bytes(Some(max)) => format!("get_bytes(r, {max})?"),
        Ty::Bytes(None) => "r.rest().to_vec()".into(),
        Ty::List(e, max, wd) => format!(
            "{{ let n = {}; if n > {max} || n.saturating_mul({}) > r_left(r) {{ return Err(Error::InvalidArgs); }} let mut v = Vec::with_capacity(n); for _ in 0..n {{ v.push({}); }} v }}",
            match wd {
                1 => "r.u8()? as usize",
                2 => "r.u16()? as usize",
                _ => "r.u32()? as usize",
            },
            min_size(p, e),
            get(p, e)
        ),
        Ty::Array(n) => format!("get_array::<{n}>(r)?"),
        Ty::Opt(e) => format!("match r.u8()? {{ 0 => None, 1 => Some({}), _ => return Err(Error::InvalidArgs) }}", get(p, e)),
        Ty::Named(n) => format!("{}::get(r, hs, ver, check)?", camel(n)),
        Ty::Handle(k, rights, 1) => format!("take_handle(hs, {}, {:#x}, check)?", kind_num(k), rights_mask(rights)),
        Ty::Handle(k, rights, n) => format!(
            "{{ let mut v = Vec::new(); for _ in 0..{n} {{ v.push(take_handle(hs, {}, {:#x}, check)?); }} v }}",
            kind_num(k),
            rights_mask(rights)
        ),
    }
}

fn default_expr(f: &Field) -> String {
    match &f.default {
        Some(Value::Num(n)) => format!("{n}"),
        Some(Value::Str(s)) => format!("String::from({s:?})"),
        Some(Value::Bool(b)) => format!("{b}"),
        Some(Value::None) => "None".into(),
        Some(Value::Variant(t, v)) => format!("{}::{}", camel(t), camel(v)),
        None => "Default::default()".into(),
    }
}

/// Zapis poli (s ohledem na `since`); pole jsou v promennych stejneho jmena.
pub(super) fn put_fields(p: &Protocol, out: &mut String, fields: &[Field], prefix: &str, ind: &str) {
    for f in fields {
        let v = format!("{prefix}{}", f.name);
        if let Some(s) = f.since {
            writeln!(out, "{ind}if ver >= {s} {{").unwrap();
            put(p, out, &f.ty, &v, &format!("{ind}    "));
            writeln!(out, "{ind}}}").unwrap();
        } else {
            put(p, out, &f.ty, &v, ind);
        }
    }
}

pub(super) fn get_fields(p: &Protocol, out: &mut String, fields: &[Field], ind: &str) {
    for f in fields {
        let g = get(p, &f.ty);
        match f.since {
            // Starsi odesilatel pole nema (zprava konci driv): vychozi hodnota.
            Some(s) => writeln!(out, "{ind}let {} = if ver >= {s} && !r.is_empty() {{ {g} }} else {{ {} }};", f.name, default_expr(f)).unwrap(),
            None => writeln!(out, "{ind}let {} = {g};", f.name).unwrap(),
        }
    }
}

/// Komentare v `.rs` jsou ASCII (pravidlo projektu): ceska pismena bez
/// diakritiky, ostatni neASCII znaky `?`. Stranka docs diakritiku ma.
pub fn ascii(d: &str) -> String {
    const FROM: &str = "\u{e1}\u{10d}\u{10f}\u{e9}\u{11b}\u{ed}\u{148}\u{f3}\u{159}\u{161}\u{165}\u{fa}\u{16f}\u{fd}\u{17e}\u{c1}\u{10c}\u{10e}\u{c9}\u{11a}\u{cd}\u{147}\u{d3}\u{158}\u{160}\u{164}\u{da}\u{16e}\u{dd}\u{17d}";
    const TO: &[u8] = b"acdeeinorstuuyzACDEEINORSTUUYZ";
    d.chars()
        .map(|c| match FROM.chars().position(|x| x == c) {
            Some(i) => TO[i] as char,
            None if c.is_ascii() => c,
            None => '?',
        })
        .collect()
}

pub(super) fn doc(out: &mut String, d: &str, ind: &str) {
    if !d.is_empty() {
        writeln!(out, "{ind}/// {}", ascii(d)).unwrap();
    }
}

pub(super) fn field_list(fields: &[Field]) -> String {
    fields.iter().map(|f| f.name.clone()).collect::<Vec<_>>().join(", ")
}

/// Zprava jedne strany: (jmeno varianty, cislo operace, pole, dokumentace).
pub struct Msg {
    pub name: String,
    pub op: u32,
    pub fields: Vec<Field>,
    pub doc: String,
}

/// Zpravy, ktere posila strana `side`: jeji pozadavky, oneway a udalosti,
/// odpovedi na pozadavky druhe strany a chybova zprava.
pub fn side_msgs(p: &Protocol, side: &str) -> Vec<Msg> {
    let mut v = Vec::new();
    for m in &p.methods {
        if m.from == side {
            v.push(Msg { name: m.name.clone(), op: m.op, fields: m.params.clone(), doc: m.doc.clone() });
        }
    }
    for m in &p.methods {
        if m.from != side && m.kind == Kind::Call
            && let Some((Some((rn, rop)), f)) = &m.resp
        {
            v.push(Msg { name: rn.clone(), op: *rop, fields: f.clone(), doc: format!("Odpov\u{11b}\u{10f} na `{}`.", m.name) });
        }
    }
    // Chybovou zpravu posila jen strana, ktera na neco odpovida.
    let answers = p.methods.iter().any(|m| m.from != side && m.kind == Kind::Call);
    if let Some((op, f)) = &p.error_message
        && answers
    {
        v.push(Msg { name: String::from("error_message"), op: *op, fields: f.clone(), doc: String::from("Chybov\u{e1} odpov\u{11b}\u{10f} (k\u{f3}d `abi::Error` nebo vlastn\u{ed} chyby protokolu).") });
    }
    v
}

/// Zacatek souboru: hlavicka, importy, verze a konstanty.
pub(super) fn prologue(p: &Protocol, o: &mut String, src_name: &str) {
    writeln!(o, "// Vygenerovano z `{src_name}` (`cargo xtask idl`); rucne neupravovat.").unwrap();
    writeln!(o, "// Jazyk a pravidla: docs/cs/idl.md.").unwrap();
    writeln!(o, "#![allow(clippy::all, unused_variables, unused_mut, dead_code)]").unwrap();
    writeln!(o).unwrap();
    writeln!(o, "use alloc::string::String;
use alloc::vec::Vec;

use abi::{{Error, Result}};
use wire::{{Reader, Writer}};
").unwrap();
    writeln!(o, "/// Verze protokolu.
pub const VERSION: u32 = {};
/// Nejstarsi verze, kterou strana prijme.
pub const MIN_VERSION: u32 = {};", p.version, p.min_version).unwrap();
    for (n, v) in &p.consts {
        // Limity a jine nezaporne konstanty jako usize (pouziti s delkami),
        // zaporne jako i64.
        if *v >= 0 {
            writeln!(o, "pub const {n}: usize = {v};").unwrap();
        } else {
            writeln!(o, "pub const {n}: i64 = {v};").unwrap();
        }
    }
}

pub fn generate(p: &Protocol, src_name: &str) -> String {
    if p.framing == Framing::V1 {
        return super::gen_v1::generate(p, src_name);
    }
    let mut o = String::new();
    prologue(p, &mut o, src_name);
    writeln!(o, "\n/// Cisla operaci.\npub mod op {{").unwrap();
    let mut seen = Vec::new();
    for side in &p.sides {
        for m in side_msgs(p, side) {
            if !seen.contains(&m.op) {
                seen.push(m.op);
                writeln!(o, "    pub const {}: u32 = {};", upper(&m.name), m.op).unwrap();
            }
        }
    }
    writeln!(o, "}}\n").unwrap();
    // Pomocne funkce dekodovani.
    o.push_str(HELPERS);
    if p.error_message.is_some() {
        o.push_str(FAILURE);
    }
    for t in &p.types {
        gen_type(p, &mut o, t);
    }
    for side in &p.sides {
        gen_side(p, &mut o, side);
    }
    o
}

pub(super) const FAILURE: &str = r#"/// Chyba volani: vlastni chyba protokolu (`E`, kody -1000..-1999), nebo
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

"#;

pub(super) const HELPERS: &str = r#"/// Zbyva bajtu ve zprave (kontrola poctu pred alokaci).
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

"#;

pub(super) fn gen_type(p: &Protocol, o: &mut String, t: &TypeDef) {
    match t {
        TypeDef::Enum { name, repr, strict, variants, doc: d, .. } => {
            let n = camel(name);
            doc(o, d, "");
            writeln!(o, "#[derive(Clone, Copy, Debug, PartialEq, Eq)]\npub enum {n} {{").unwrap();
            for v in variants {
                doc(o, &v.doc, "    ");
                writeln!(o, "    {},", camel(&v.name)).unwrap();
            }
            if !strict {
                writeln!(o, "    /// Neznama hodnota (flexible: novejsi strana).\n    Unknown({repr}),").unwrap();
            }
            writeln!(o, "}}\n\nimpl {n} {{\n    pub fn to_raw(self) -> {repr} {{\n        match self {{").unwrap();
            for v in variants {
                writeln!(o, "            Self::{} => {},", camel(&v.name), v.value).unwrap();
            }
            if !strict {
                writeln!(o, "            Self::Unknown(v) => v,").unwrap();
            }
            writeln!(o, "        }}\n    }}\n\n    pub fn from_raw(v: {repr}) -> Result<Self> {{\n        Ok(match v {{").unwrap();
            for v in variants {
                writeln!(o, "            {} => Self::{},", v.value, camel(&v.name)).unwrap();
            }
            if *strict {
                writeln!(o, "            _ => return Err(Error::InvalidArgs),").unwrap();
            } else {
                writeln!(o, "            v => Self::Unknown(v),").unwrap();
            }
            writeln!(o, "        }})\n    }}\n").unwrap();
            writeln!(o, "    fn put<H>(&self, w: &mut Writer, hs: &mut Vec<H>, ver: u32) -> Result<()> {{\n        w.{repr}(self.to_raw());\n        Ok(())\n    }}\n").unwrap();
            writeln!(o, "    fn get<H, I: Iterator<Item = H>>(r: &mut Reader, hs: &mut I, ver: u32, check: &dyn Fn(&H, u32, u32) -> bool) -> Result<Self> {{\n        Self::from_raw(r.{repr}()?)\n    }}\n}}\n").unwrap();
        }
        TypeDef::Struct { name, fields, doc: d, .. } => {
            let g = has_handles(p, &Ty::Named(name.clone()));
            let (tp, n) = (if g { "<H>" } else { "" }, camel(name));
            doc(o, d, "");
            writeln!(o, "#[derive(Clone, Debug, PartialEq, Eq)]\npub struct {n}{tp} {{").unwrap();
            for f in fields {
                doc(o, &f.doc, "    ");
                writeln!(o, "    pub {}: {},", f.name, rty_g(p, &f.ty)).unwrap();
            }
            writeln!(o, "}}\n").unwrap();
            let hp = if g { "" } else { "<H>" };
            writeln!(o, "impl{tp} {n}{tp} {{").unwrap();
            writeln!(o, "    fn put{hp}(self, w: &mut Writer, hs: &mut Vec<H>, ver: u32) -> Result<()> {{").unwrap();
            put_fields(p, o, fields, "self.", "        ");
            writeln!(o, "        Ok(())\n    }}\n").unwrap();
            writeln!(o, "    fn get<{}I: Iterator<Item = H>>(r: &mut Reader, hs: &mut I, ver: u32, check: &dyn Fn(&H, u32, u32) -> bool) -> Result<Self> {{", if g { "" } else { "H, " }).unwrap();
            get_fields(p, o, fields, "        ");
            writeln!(o, "        Ok(Self {{ {} }})\n    }}\n}}\n", field_list(fields)).unwrap();
        }
        TypeDef::Union { name, repr, variants, doc: d, .. } => {
            let g = has_handles(p, &Ty::Named(name.clone()));
            let (tp, n) = (if g { "<H>" } else { "" }, camel(name));
            doc(o, d, "");
            writeln!(o, "#[derive(Clone, Debug, PartialEq, Eq)]\npub enum {n}{tp} {{").unwrap();
            for v in variants {
                doc(o, &v.doc, "    ");
                let fs: Vec<String> = v.fields.iter().map(|f| format!("{}: {}", f.name, rty_g(p, &f.ty))).collect();
                writeln!(o, "    {} {{ {} }},", camel(&v.name), fs.join(", ")).unwrap();
            }
            writeln!(o, "}}\n").unwrap();
            let hp = if g { "" } else { "<H>" };
            writeln!(o, "impl{tp} {n}{tp} {{\n    fn put{hp}(self, w: &mut Writer, hs: &mut Vec<H>, ver: u32) -> Result<()> {{\n        match self {{").unwrap();
            for v in variants {
                writeln!(o, "            Self::{} {{ {} }} => {{\n                w.{repr}({});", camel(&v.name), field_list(&v.fields), v.value).unwrap();
                put_fields(p, o, &v.fields, "", "                ");
                writeln!(o, "            }}").unwrap();
            }
            writeln!(o, "        }}\n        Ok(())\n    }}\n").unwrap();
            writeln!(o, "    fn get<{}I: Iterator<Item = H>>(r: &mut Reader, hs: &mut I, ver: u32, check: &dyn Fn(&H, u32, u32) -> bool) -> Result<Self> {{\n        Ok(match r.{repr}()? {{", if g { "" } else { "H, " }).unwrap();
            for v in variants {
                writeln!(o, "            {} => {{", v.value).unwrap();
                get_fields(p, o, &v.fields, "                ");
                writeln!(o, "                Self::{} {{ {} }}\n            }}", camel(&v.name), field_list(&v.fields)).unwrap();
            }
            writeln!(o, "            _ => return Err(Error::InvalidArgs),\n        }})\n    }}\n}}\n").unwrap();
        }
    }
}

fn gen_side(p: &Protocol, o: &mut String, side: &str) {
    let msgs = side_msgs(p, side);
    let g = msgs.iter().any(|m| m.fields.iter().any(|f| has_handles(p, &f.ty)));
    let tp = if g { "<H>" } else { "" };
    let en = format!("From{}", camel(side));
    writeln!(o, "/// Zpravy, ktere posila strana `{side}` (pozadavky, odpovedi na pozadavky druhe strany, chyba).").unwrap();
    writeln!(o, "#[derive(Clone, Debug, PartialEq, Eq)]\npub enum {en}{tp} {{").unwrap();
    for m in &msgs {
        doc(o, &m.doc, "    ");
        let fs: Vec<String> = m.fields.iter().map(|f| format!("{}: {}", f.name, rty_g(p, &f.ty))).collect();
        writeln!(o, "    {} {{ {} }},", camel(&m.name), fs.join(", ")).unwrap();
    }
    writeln!(o, "}}\n").unwrap();
    let hp = if g { "" } else { "<H>" };
    writeln!(o, "impl{tp} {en}{tp} {{").unwrap();
    writeln!(o, "    /// Kodovani (verze spojeni `ver`): data a handly v poradi poli.").unwrap();
    writeln!(o, "    pub fn encode{hp}(self, ver: u32) -> Result<(Vec<u8>, Vec<H>)> {{\n        let mut hs = Vec::new();\n        let hs = &mut hs;").unwrap();
    writeln!(o, "        let mut w = match self {{").unwrap();
    for m in &msgs {
        writeln!(o, "            Self::{} {{ {} }} => {{\n                let mut wr = Writer::op(op::{});\n                let w = &mut wr;", camel(&m.name), field_list(&m.fields), upper(&m.name)).unwrap();
        put_fields(p, o, &m.fields, "", "                ");
        writeln!(o, "                wr\n            }}").unwrap();
    }
    writeln!(o, "        }};\n        let data = w.finish();\n        if data.len() > {MAX_DATA} {{\n            return Err(Error::InvalidArgs);\n        }}\n        Ok((data, core::mem::take(hs)))\n    }}\n").unwrap();
    writeln!(o, "    /// Dekodovani; neznama operace = `NOT_SUPPORTED`, poskozena zprava").unwrap();
    writeln!(o, "    /// nebo spatne handly = `INVALID_ARGS`. Nikdy nepanikari.").unwrap();
    writeln!(o, "    pub fn decode{hp}(data: &[u8], handles: Vec<H>, ver: u32, check: &dyn Fn(&H, u32, u32) -> bool) -> Result<Self> {{").unwrap();
    writeln!(o, "        let mut r = Reader::new(data);\n        let r = &mut r;\n        let mut it = handles.into_iter();\n        let hs = &mut it;").unwrap();
    writeln!(o, "        let msg = match r.u32()? {{").unwrap();
    for m in &msgs {
        writeln!(o, "            op::{} => {{", upper(&m.name)).unwrap();
        get_fields(p, o, &m.fields, "                ");
        writeln!(o, "                Self::{} {{ {} }}\n            }}", camel(&m.name), field_list(&m.fields)).unwrap();
    }
    writeln!(o, "            _ => return Err(Error::NotSupported),\n        }};").unwrap();
    writeln!(o, "        // Nadbytecne handly = chyba (zbytek dat smi byt: pole novejsi verze).\n        if hs.next().is_some() {{\n            return Err(Error::InvalidArgs);\n        }}\n        Ok(msg)\n    }}\n}}\n").unwrap();
    let _ = max_size;
}
