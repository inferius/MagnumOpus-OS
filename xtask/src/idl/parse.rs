//! Parser IDL -> strom (`Protocol`). Gramatika: `docs/cs/idl.md`.

use super::lex::{Tok, Token};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Framing {
    LegacyStatus,
    LegacySigned,
    LegacyTagged,
    V1,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Ty {
    U8,
    U16,
    U32,
    U64,
    I32,
    I64,
    Bool,
    /// Delka `u16` (jako dnesni `wire::str`), limit v bajtech.
    Str(u64),
    /// Delka `u32` + bajty, nebo zbytek zpravy (`rest`).
    Bytes(Option<u64>),
    /// Prvek, limit, sirka poctu (1, 2 nebo 4 bajty).
    List(Box<Ty>, u64, u8),
    /// Pevny pocet bajtu bez delky (`array<u8, N>`: MAC, oktety adresy).
    Array(u64),
    Opt(Box<Ty>),
    Named(String),
    /// Druh, prava, presny pocet.
    Handle(String, Vec<String>, u64),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Num(i64),
    Str(String),
    Bool(bool),
    None,
    Variant(String, String),
}

#[derive(Clone, Debug)]
pub struct Field {
    pub name: String,
    pub ty: Ty,
    pub default: Option<Value>,
    pub since: Option<u32>,
    pub doc: String,
    pub at: (usize, usize),
}

#[derive(Clone, Debug)]
pub struct Variant {
    pub name: String,
    pub value: i64,
    pub fields: Vec<Field>,
    pub since: Option<u32>,
    pub doc: String,
}

#[derive(Clone, Debug)]
pub enum TypeDef {
    Enum { name: String, repr: String, strict: bool, variants: Vec<Variant>, doc: String, at: (usize, usize) },
    Struct { name: String, strict: bool, sized: bool, fields: Vec<Field>, doc: String, at: (usize, usize) },
    Union { name: String, repr: String, strict: bool, variants: Vec<Variant>, doc: String, at: (usize, usize) },
}

impl TypeDef {
    pub fn name(&self) -> &str {
        match self {
            TypeDef::Enum { name, .. } | TypeDef::Struct { name, .. } | TypeDef::Union { name, .. } => name,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Call,
    Oneway,
    Event,
}

#[derive(Clone, Debug)]
pub struct Method {
    pub kind: Kind,
    pub name: String,
    pub op: u32,
    pub from: String,
    pub params: Vec<Field>,
    /// Odpoved: (jmeno a cislo operace v `legacy tagged`, pole).
    pub resp: Option<(Option<(String, u32)>, Vec<Field>)>,
    /// `None` = jen chyby prenosu; `Some("abi")` nebo jmeno enumu.
    pub error: Option<String>,
    pub since: Option<u32>,
    pub doc: String,
    pub at: (usize, usize),
}

#[derive(Clone, Debug)]
pub struct Protocol {
    pub name: String,
    pub doc: String,
    pub version: u32,
    pub min_version: u32,
    pub framing: Framing,
    pub unknown_reply: bool,
    pub sides: Vec<String>,
    pub consts: Vec<(String, i64)>,
    pub types: Vec<TypeDef>,
    /// `error_message @N (pole);` (`legacy tagged`).
    pub error_message: Option<(u32, Vec<Field>)>,
    pub methods: Vec<Method>,
}

pub type PResult<T> = Result<T, (usize, usize, String)>;

struct P<'a> {
    t: &'a [Token],
    i: usize,
    consts: Vec<(String, i64)>,
}

impl P<'_> {
    fn at(&self) -> (usize, usize) {
        self.t.get(self.i).or(self.t.last()).map_or((1, 1), |t| (t.line, t.col))
    }
    fn err<T>(&self, m: impl Into<String>) -> PResult<T> {
        let (l, c) = self.at();
        Err((l, c, m.into()))
    }
    fn peek(&self) -> Option<&Tok> {
        self.t.get(self.i).map(|t| &t.tok)
    }
    fn docs(&mut self) -> String {
        let mut d = Vec::new();
        while let Some(Tok::Doc(s)) = self.peek() {
            d.push(s.clone());
            self.i += 1;
        }
        d.join(" ")
    }
    fn sym(&mut self, s: &str) -> PResult<()> {
        match self.peek() {
            Some(Tok::Sym(x)) if *x == s => {
                self.i += 1;
                Ok(())
            }
            other => self.err(format!("ocekavano '{s}', je {}", show(other))),
        }
    }
    fn is_sym(&self, s: &str) -> bool {
        matches!(self.peek(), Some(Tok::Sym(x)) if *x == s)
    }
    fn is_kw(&self, s: &str) -> bool {
        matches!(self.peek(), Some(Tok::Ident(x)) if x == s)
    }
    fn kw(&mut self, s: &str) -> PResult<()> {
        if self.is_kw(s) {
            self.i += 1;
            Ok(())
        } else {
            self.err(format!("ocekavano '{s}', je {}", show(self.peek())))
        }
    }
    fn ident(&mut self) -> PResult<String> {
        match self.peek() {
            Some(Tok::Ident(s)) => {
                let s = s.clone();
                self.i += 1;
                Ok(s)
            }
            other => self.err(format!("ocekavan identifikator, je {}", show(other))),
        }
    }
    /// Cislo nebo jmeno konstanty.
    fn num(&mut self) -> PResult<i64> {
        match self.peek() {
            Some(Tok::Num(v)) => {
                let v = *v;
                self.i += 1;
                Ok(v)
            }
            Some(Tok::Ident(s)) => {
                let s = s.clone();
                match self.consts.iter().find(|(n, _)| *n == s) {
                    Some((_, v)) => {
                        self.i += 1;
                        Ok(*v)
                    }
                    None => self.err(format!("neznama konstanta {s}")),
                }
            }
            other => self.err(format!("ocekavano cislo, je {}", show(other))),
        }
    }
    fn u32n(&mut self) -> PResult<u32> {
        let v = self.num()?;
        u32::try_from(v).or_else(|_| self.err(format!("{v} mimo rozsah u32")))
    }
    fn since(&mut self) -> PResult<Option<u32>> {
        if self.is_kw("since") {
            self.i += 1;
            Ok(Some(self.u32n()?))
        } else {
            Ok(None)
        }
    }

    fn ty(&mut self) -> PResult<Ty> {
        let name = self.ident()?;
        Ok(match name.as_str() {
            "u8" => Ty::U8,
            "u16" => Ty::U16,
            "u32" => Ty::U32,
            "u64" => Ty::U64,
            "i32" => Ty::I32,
            "i64" => Ty::I64,
            "bool" => Ty::Bool,
            "str" => {
                if !self.is_sym("(") {
                    return self.err("str bez limitu: povinne str(max N)");
                }
                self.sym("(")?;
                self.kw("max")?;
                let n = self.num()?;
                self.sym(")")?;
                Ty::Str(n as u64)
            }
            "bytes" => {
                if !self.is_sym("(") {
                    return self.err("bytes bez limitu: povinne bytes(max N) nebo bytes(rest)");
                }
                self.sym("(")?;
                let t = if self.is_kw("rest") {
                    self.i += 1;
                    Ty::Bytes(None)
                } else {
                    self.kw("max")?;
                    Ty::Bytes(Some(self.num()? as u64))
                };
                self.sym(")")?;
                t
            }
            "list" => {
                self.sym("<")?;
                let e = self.ty()?;
                self.sym(">")?;
                if !self.is_sym("(") {
                    return self.err("list bez limitu: povinne list<T>(max N)");
                }
                self.sym("(")?;
                self.kw("max")?;
                let n = self.num()? as u64;
                let mut w = 4;
                if self.is_sym(",") {
                    self.sym(",")?;
                    self.kw("count")?;
                    w = match self.ident()?.as_str() {
                        "u8" => 1,
                        "u16" => 2,
                        "u32" => 4,
                        o => return self.err(format!("sirka poctu jen u8, u16 nebo u32, je {o}")),
                    };
                }
                self.sym(")")?;
                Ty::List(Box::new(e), n, w)
            }
            "array" => {
                self.sym("<")?;
                if self.ident()? != "u8" {
                    return self.err("array jen s prvkem u8 (array<u8, N>)");
                }
                self.sym(",")?;
                let n = self.num()?;
                self.sym(">")?;
                if !(1..=4096).contains(&n) {
                    return self.err("array<u8, N>: N 1..=4096");
                }
                Ty::Array(n as u64)
            }
            "opt" => {
                self.sym("<")?;
                let e = self.ty()?;
                self.sym(">")?;
                Ty::Opt(Box::new(e))
            }
            "handle" => {
                self.sym("<")?;
                let kind = self.ident()?;
                let mut rights = Vec::new();
                if self.is_sym(",") {
                    self.sym(",")?;
                    rights.push(self.ident()?);
                    while self.is_sym("|") {
                        self.sym("|")?;
                        rights.push(self.ident()?);
                    }
                }
                self.sym(">")?;
                let mut n = 1;
                if self.is_sym("(") {
                    self.sym("(")?;
                    n = self.num()? as u64;
                    self.sym(")")?;
                }
                Ty::Handle(kind, rights, n)
            }
            _ => Ty::Named(name),
        })
    }

    fn value(&mut self) -> PResult<Value> {
        match self.peek().cloned() {
            Some(Tok::Num(v)) => {
                self.i += 1;
                Ok(Value::Num(v))
            }
            Some(Tok::Str(s)) => {
                self.i += 1;
                Ok(Value::Str(s))
            }
            Some(Tok::Ident(s)) if s == "none" => {
                self.i += 1;
                Ok(Value::None)
            }
            Some(Tok::Ident(s)) if s == "true" || s == "false" => {
                self.i += 1;
                Ok(Value::Bool(s == "true"))
            }
            Some(Tok::Ident(s)) => {
                self.i += 1;
                if self.is_sym(".") {
                    self.sym(".")?;
                    Ok(Value::Variant(s, self.ident()?))
                } else if let Some((_, v)) = self.consts.iter().find(|(n, _)| *n == s) {
                    Ok(Value::Num(*v))
                } else {
                    self.err(format!("neznama hodnota {s}"))
                }
            }
            other => self.err(format!("ocekavana hodnota, je {}", show(other.as_ref()))),
        }
    }

    /// `jmeno: typ [= hodnota] [since N]`.
    fn field(&mut self, doc: String) -> PResult<Field> {
        let at = self.at();
        let name = self.ident()?;
        self.sym(":")?;
        let ty = self.ty()?;
        let mut default = None;
        if self.is_sym("=") {
            self.sym("=")?;
            default = Some(self.value()?);
        }
        let since = self.since()?;
        Ok(Field { name, ty, default, since, doc, at })
    }

    fn params(&mut self) -> PResult<Vec<Field>> {
        self.sym("(")?;
        let mut out = Vec::new();
        while !self.is_sym(")") {
            let doc = self.docs();
            out.push(self.field(doc)?);
            if !self.is_sym(")") {
                self.sym(",")?;
            }
        }
        self.sym(")")?;
        Ok(out)
    }

    fn strictness(&mut self) -> PResult<bool> {
        match self.ident()?.as_str() {
            "strict" => Ok(true),
            "flexible" => Ok(false),
            o => self.err(format!("ocekavano strict nebo flexible, je {o}")),
        }
    }

    fn variants(&mut self, with_fields: bool) -> PResult<Vec<Variant>> {
        self.sym("{")?;
        let mut out = Vec::new();
        while !self.is_sym("}") {
            let doc = self.docs();
            let name = self.ident()?;
            self.sym("=")?;
            let value = self.num()?;
            let fields = if with_fields { self.params()? } else { Vec::new() };
            let since = self.since()?;
            self.sym(";")?;
            out.push(Variant { name, value, fields, since, doc });
        }
        self.sym("}")?;
        Ok(out)
    }
}

fn show(t: Option<&Tok>) -> String {
    match t {
        None => String::from("konec souboru"),
        Some(Tok::Ident(s)) => format!("'{s}'"),
        Some(Tok::Num(v)) => format!("{v}"),
        Some(Tok::Str(s)) => format!("\"{s}\""),
        Some(Tok::Doc(_)) => String::from("komentar ///"),
        Some(Tok::Sym(s)) => format!("'{s}'"),
    }
}

pub fn parse(t: &[Token]) -> PResult<Protocol> {
    let mut p = P { t, i: 0, consts: Vec::new() };
    let doc = p.docs();
    p.kw("protocol")?;
    let name = p.ident()?;
    p.sym("{")?;
    let mut pr = Protocol {
        name,
        doc,
        version: 0,
        min_version: 0,
        framing: Framing::LegacyTagged,
        unknown_reply: true,
        sides: Vec::new(),
        consts: Vec::new(),
        types: Vec::new(),
        error_message: None,
        methods: Vec::new(),
    };
    let mut framing_set = false;
    while !p.is_sym("}") {
        let doc = p.docs();
        if p.is_sym("}") {
            break;
        }
        let at = p.at();
        let kw = p.ident()?;
        match kw.as_str() {
            "version" => pr.version = p.u32n()?,
            "min_version" => pr.min_version = p.u32n()?,
            "framing" => {
                framing_set = true;
                pr.framing = match p.ident()?.as_str() {
                    "v1" => Framing::V1,
                    "legacy" => match p.ident()?.as_str() {
                        "status" => Framing::LegacyStatus,
                        "signed" => Framing::LegacySigned,
                        "tagged" => Framing::LegacyTagged,
                        o => return p.err(format!("legacy: status, signed nebo tagged, je {o}")),
                    },
                    o => return p.err(format!("framing: legacy nebo v1, je {o}")),
                }
            }
            "unknown_method" => {
                pr.unknown_reply = match p.ident()?.as_str() {
                    "reply" => true,
                    "close" => false,
                    o => return p.err(format!("unknown_method: reply nebo close, je {o}")),
                }
            }
            "side" => pr.sides.push(p.ident()?),
            "const" => {
                let n = p.ident()?;
                p.sym("=")?;
                let v = p.num()?;
                p.consts.push((n.clone(), v));
                pr.consts.push((n, v));
            }
            "enum" | "union" => {
                let n = p.ident()?;
                p.sym(":")?;
                let repr = p.ident()?;
                let strict = p.strictness()?;
                let variants = p.variants(kw == "union")?;
                pr.types.push(if kw == "enum" {
                    TypeDef::Enum { name: n, repr, strict, variants, doc, at }
                } else {
                    TypeDef::Union { name: n, repr, strict, variants, doc, at }
                });
                continue;
            }
            "struct" => {
                let n = p.ident()?;
                let strict = p.strictness()?;
                let sized = p.is_kw("sized");
                if sized {
                    p.i += 1;
                }
                p.sym("{")?;
                let mut fields = Vec::new();
                while !p.is_sym("}") {
                    let d = p.docs();
                    fields.push(p.field(d)?);
                    p.sym(";")?;
                }
                p.sym("}")?;
                pr.types.push(TypeDef::Struct { name: n, strict, sized, fields, doc, at });
                continue;
            }
            "error_message" => {
                p.sym("@")?;
                let op = p.u32n()?;
                let f = p.params()?;
                pr.error_message = Some((op, f));
            }
            "call" | "oneway" | "event" => {
                let kind = match kw.as_str() {
                    "call" => Kind::Call,
                    "oneway" => Kind::Oneway,
                    _ => Kind::Event,
                };
                let name = p.ident()?;
                p.sym("@")?;
                let op = p.u32n()?;
                p.kw("from")?;
                let from = p.ident()?;
                let params = p.params()?;
                let mut resp = None;
                if p.is_sym("->") {
                    p.sym("->")?;
                    let named = if p.is_sym("(") {
                        None
                    } else {
                        let rn = p.ident()?;
                        p.sym("@")?;
                        Some((rn, p.u32n()?))
                    };
                    resp = Some((named, p.params()?));
                }
                let mut error = None;
                if p.is_kw("error") {
                    p.i += 1;
                    error = Some(p.ident()?);
                }
                let since = p.since()?;
                pr.methods.push(Method { kind, name, op, from, params, resp, error, since, doc, at });
            }
            o => return Err((at.0, at.1, format!("neznama polozka protokolu '{o}'"))),
        }
        p.sym(";")?;
    }
    p.sym("}")?;
    if p.i != t.len() {
        return p.err("za koncem protokolu jeste neco je");
    }
    if !framing_set {
        return Err((1, 1, String::from("chybi 'framing' (legacy status|signed|tagged nebo v1)")));
    }
    Ok(pr)
}
