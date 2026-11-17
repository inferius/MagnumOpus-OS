//! Generator Rustu pro `framing v1` (`docs/cs/idl.md`): hlavicka pozadavku
//! (op u32, id u32, termin u64), odpoved (id u32, stav i32), udalost
//! serveru (id 0, op u32), zruseni (`CANCEL`) a vyhrazena operace
//! `VERSION`. Odpovedi se paruji podle id; generovany kod nikdy nezakoduje
//! pozadavek s id 0 a `Ids` prideluje id jedinecna mezi rozpracovanymi.

use std::fmt::Write as _;

use super::check::MAX_DATA;
use super::gen_rust::{FAILURE, HELPERS, camel, doc, field_list, gen_type, get_fields, has_handles, prologue, put_fields, rty_g, upper};
use super::parse::{Field, Kind, Method, Protocol};

/// Vyhrazena cisla operaci ve v1.
pub const OP_CANCEL: u32 = 0xFFFF_FFFF;
pub const OP_VERSION: u32 = 0xFFFF_FFFE;

/// Strana, ktera posila pozadavky (`call`), a druha strana (odpovedi,
/// udalosti). Kontrola (`check.rs`) zajisti, ze je to jednoznacne.
pub fn client_server(p: &Protocol) -> (String, String) {
    let client = p.methods.iter().find(|m| m.kind == Kind::Call).map(|m| m.from.clone()).unwrap_or_else(|| p.sides[0].clone());
    let server = p.sides.iter().find(|s| **s != client).cloned().unwrap_or_default();
    (client, server)
}

/// Pozadavky klienta (call a oneway).
pub fn requests<'a>(p: &'a Protocol, client: &str) -> Vec<&'a Method> {
    p.methods.iter().filter(|m| m.from == client && m.kind != Kind::Event).collect()
}

/// Udalosti serveru.
pub fn events<'a>(p: &'a Protocol, server: &str) -> Vec<&'a Method> {
    p.methods.iter().filter(|m| m.from == server).collect()
}

/// Pole odpovedi metody (call).
pub fn reply_fields(m: &Method) -> &[Field] {
    m.resp.as_ref().map_or(&[], |(_, f)| f.as_slice())
}

pub fn reply_name(m: &Method) -> String {
    format!("{}Reply", camel(&m.name))
}

fn fields_generic(p: &Protocol, f: &[Field]) -> bool {
    f.iter().any(|f| has_handles(p, &f.ty))
}

pub fn generate(p: &Protocol, src_name: &str) -> String {
    let mut o = String::new();
    prologue(p, &mut o, src_name);
    let (client, server) = client_server(p);
    writeln!(o, "\n/// Cisla operaci (`CANCEL` a `VERSION` vyhrazene v kazdem protokolu v1).\npub mod op {{").unwrap();
    for m in &p.methods {
        writeln!(o, "    pub const {}: u32 = {};", upper(&m.name), m.op).unwrap();
    }
    writeln!(o, "    /// Zruseni rozpracovaneho pozadavku (id v hlavicce); vlastni odpoved nema.").unwrap();
    writeln!(o, "    pub const CANCEL: u32 = {OP_CANCEL:#X};").unwrap();
    writeln!(o, "    /// () -> (version: u32, min_version: u32); `NOT_SUPPORTED` = verze 1.").unwrap();
    writeln!(o, "    pub const VERSION: u32 = {OP_VERSION:#X};\n}}\n").unwrap();
    o.push_str(HELPERS);
    o.push_str(FRAMING);
    if p.methods.iter().any(|m| m.error.as_deref().is_some_and(|e| e != "abi")) {
        o.push_str(FAILURE);
    }
    for t in &p.types {
        gen_type(p, &mut o, t);
    }
    gen_requests(p, &mut o, &client);
    for m in requests(p, &client) {
        if m.kind == Kind::Call {
            gen_reply(p, &mut o, m);
        }
    }
    gen_events(p, &mut o, &server);
    o
}

/// Spolecny kod rameckovani v1.
const FRAMING: &str = r#"/// Termin "bez limitu".
pub const NO_DEADLINE: u64 = u64::MAX;
/// Termin "jen zkusit" (necekat).
pub const TRY: u64 = 0;
/// Velikost hlavicky pozadavku (op, id, termin).
pub const REQUEST_HEADER: usize = 16;
/// Velikost hlavicky odpovedi (id, stav).
pub const REPLY_HEADER: usize = 8;

/// Hlavicka pozadavku.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Header {
    pub op: u32,
    /// Cislo pozadavku: nenulove, jedinecne mezi rozpracovanymi.
    pub id: u32,
    /// Absolutni termin (monotonni ns), `NO_DEADLINE`, `TRY`.
    pub deadline: u64,
}

fn request(op: u32, id: u32, deadline: u64) -> Writer {
    let mut w = Writer::new();
    w.u32(op).u32(id).u64(deadline);
    w
}

/// Hlavicka pozadavku (i pro neznamou operaci: server odpovi
/// `NOT_SUPPORTED` na jeji id). Id 0 = `INVALID_ARGS`.
pub fn request_header(data: &[u8]) -> Result<Header> {
    let mut r = Reader::new(data);
    let h = Header { op: r.u32()?, id: r.u32()?, deadline: r.u64()? };
    if h.id == 0 {
        return Err(Error::InvalidArgs);
    }
    Ok(h)
}

/// Id zpravy od serveru: 0 = udalost, jinak odpoved na pozadavek.
pub fn reply_id(data: &[u8]) -> Result<u32> {
    Reader::new(data).u32()
}

/// Odpoved s chybou (`code` < 0: `abi::Error` nebo chyba protokolu).
pub fn encode_error(id: u32, code: i32) -> Vec<u8> {
    let mut w = Writer::new();
    w.u32(id).i32(code);
    w.finish()
}

/// Odpoved na neznamou operaci a jine chyby `abi`.
pub fn encode_abi_error(id: u32, e: Error) -> Vec<u8> {
    encode_error(id, e.code())
}

/// Telo odpovedi: stav 0 = ctecka poli, jinak kod chyby.
fn reply_body<'a>(data: &'a [u8]) -> Result<core::result::Result<Reader<'a>, i32>> {
    let mut r = Reader::new(data);
    r.u32()?;
    let status = r.i32()?;
    if status != 0 {
        return Ok(Err(status));
    }
    Ok(Ok(r))
}

fn sys_error(code: i32) -> Error {
    Error::from_code(i64::from(code)).unwrap_or(Error::IoError)
}

/// Pridelovani cisel pozadavku: nikdy 0, nikdy id, ktere je jeste
/// rozpracovane (`busy`). Pri preteceni zacne znovu od 1.
#[derive(Clone, Debug)]
pub struct Ids {
    next: u32,
}

impl Ids {
    pub const fn new() -> Self {
        Self { next: 1 }
    }

    /// Zacit od `next` (0 = 1).
    pub const fn starting(next: u32) -> Self {
        Self { next: if next == 0 { 1 } else { next } }
    }

    /// Dalsi volne id; `NO_RESOURCES`, kdyz je rozpracovane vsechno.
    pub fn take(&mut self, busy: impl Fn(u32) -> bool) -> Result<u32> {
        for _ in 0..u32::MAX {
            let id = self.next;
            self.next = self.next.wrapping_add(1).max(1);
            if id != 0 && !busy(id) {
                return Ok(id);
            }
        }
        Err(Error::NoResources)
    }
}

impl Default for Ids {
    fn default() -> Self {
        Self::new()
    }
}

/// Odpoved na `VERSION`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VersionReply {
    pub version: u32,
    pub min_version: u32,
}

impl VersionReply {
    /// Verze tohoto kodu.
    pub const CURRENT: Self = Self { version: VERSION, min_version: MIN_VERSION };

    pub fn encode(self, id: u32) -> Vec<u8> {
        let mut w = Writer::new();
        w.u32(id).i32(0).u32(self.version).u32(self.min_version);
        w.finish()
    }

    /// `NOT_SUPPORTED` od serveru = verze 1 (protokol pred zavedenim
    /// `VERSION`).
    pub fn decode(data: &[u8]) -> Result<Self> {
        match reply_body(data)? {
            Ok(mut r) => Ok(Self { version: r.u32()?, min_version: r.u32()? }),
            Err(c) if sys_error(c) == Error::NotSupported => Ok(Self { version: 1, min_version: 1 }),
            Err(c) => Err(sys_error(c)),
        }
    }
}

"#;

fn gen_requests(p: &Protocol, o: &mut String, client: &str) {
    let reqs = requests(p, client);
    let g = reqs.iter().any(|m| fields_generic(p, &m.params));
    let (tp, hp) = if g { ("<H>", "") } else { ("", "<H>") };
    let en = format!("From{}", camel(client));
    writeln!(o, "/// Pozadavky strany `{client}` (hlavicka: op, id, termin).").unwrap();
    writeln!(o, "#[derive(Clone, Debug, PartialEq, Eq)]\npub enum {en}{tp} {{").unwrap();
    for m in &reqs {
        doc(o, &m.doc, "    ");
        let fs: Vec<String> = m.params.iter().map(|f| format!("{}: {}", f.name, rty_g(p, &f.ty))).collect();
        writeln!(o, "    {} {{ {} }},", camel(&m.name), fs.join(", ")).unwrap();
    }
    writeln!(o, "    /// Verze protokolu druhe strany (vyhrazena operace).\n    Version {{}},").unwrap();
    writeln!(o, "    /// Zruseni pozadavku s id z hlavicky (vyhrazena operace).\n    Cancel {{}},\n}}\n").unwrap();
    writeln!(o, "impl{tp} {en}{tp} {{").unwrap();
    writeln!(o, "    /// Kodovani s hlavickou; id 0 = `INVALID_ARGS` (0 patri udalostem).").unwrap();
    writeln!(o, "    pub fn encode{hp}(self, id: u32, deadline: u64, ver: u32) -> Result<(Vec<u8>, Vec<H>)> {{").unwrap();
    writeln!(o, "        if id == 0 {{\n            return Err(Error::InvalidArgs);\n        }}\n        let mut hs = Vec::new();\n        let hs = &mut hs;\n        let w = match self {{").unwrap();
    for m in &reqs {
        writeln!(o, "            Self::{} {{ {} }} => {{\n                let mut wr = request(op::{}, id, deadline);\n                let w = &mut wr;", camel(&m.name), field_list(&m.params), upper(&m.name)).unwrap();
        put_fields(p, o, &m.params, "", "                ");
        writeln!(o, "                wr\n            }}").unwrap();
    }
    writeln!(o, "            Self::Version {{}} => request(op::VERSION, id, deadline),\n            Self::Cancel {{}} => request(op::CANCEL, id, deadline),\n        }};").unwrap();
    writeln!(o, "        let data = w.finish();\n        if data.len() > {MAX_DATA} {{\n            return Err(Error::InvalidArgs);\n        }}\n        Ok((data, core::mem::take(hs)))\n    }}\n").unwrap();
    writeln!(o, "    /// Dekodovani pozadavku; neznama operace = `NOT_SUPPORTED` (id vrati").unwrap();
    writeln!(o, "    /// `request_header`), poskozena zprava = `INVALID_ARGS`. Nikdy nepanikari.").unwrap();
    writeln!(o, "    pub fn decode{hp}(data: &[u8], handles: Vec<H>, ver: u32, check: &dyn Fn(&H, u32, u32) -> bool) -> Result<(Header, Self)> {{").unwrap();
    writeln!(o, "        let h = request_header(data)?;\n        let mut r = Reader::new(&data[REQUEST_HEADER..]);\n        let r = &mut r;\n        let mut it = handles.into_iter();\n        let hs = &mut it;").unwrap();
    writeln!(o, "        let msg = match h.op {{").unwrap();
    for m in &reqs {
        writeln!(o, "            op::{} => {{", upper(&m.name)).unwrap();
        get_fields(p, o, &m.params, "                ");
        writeln!(o, "                Self::{} {{ {} }}\n            }}", camel(&m.name), field_list(&m.params)).unwrap();
    }
    writeln!(o, "            op::VERSION => Self::Version {{}},\n            op::CANCEL => Self::Cancel {{}},").unwrap();
    writeln!(o, "            _ => return Err(Error::NotSupported),\n        }};").unwrap();
    writeln!(o, "        if hs.next().is_some() {{\n            return Err(Error::InvalidArgs);\n        }}\n        Ok((h, msg))\n    }}\n}}\n").unwrap();
}

fn gen_reply(p: &Protocol, o: &mut String, m: &Method) {
    let f = reply_fields(m);
    let g = fields_generic(p, f);
    let (tp, hp) = if g { ("<H>", "") } else { ("", "<H>") };
    let n = reply_name(m);
    let custom = m.error.as_deref().filter(|e| *e != "abi").map(camel);
    let ret = match &custom {
        Some(e) => format!("core::result::Result<Self, Failure<{e}>>"),
        None => String::from("Result<Self>"),
    };
    writeln!(o, "/// Odpoved na `{}`.", m.name).unwrap();
    writeln!(o, "#[derive(Clone, Debug, PartialEq, Eq)]\npub struct {n}{tp} {{").unwrap();
    for x in f {
        doc(o, &x.doc, "    ");
        writeln!(o, "    pub {}: {},", x.name, rty_g(p, &x.ty)).unwrap();
    }
    writeln!(o, "}}\n\nimpl{tp} {n}{tp} {{").unwrap();
    writeln!(o, "    pub fn encode{hp}(self, id: u32, ver: u32) -> Result<(Vec<u8>, Vec<H>)> {{").unwrap();
    writeln!(o, "        let mut hs = Vec::new();\n        let hs = &mut hs;\n        let mut wr = Writer::new();\n        let w = &mut wr;\n        w.u32(id).i32(0);").unwrap();
    put_fields(p, o, f, "self.", "        ");
    writeln!(o, "        let data = wr.finish();\n        if data.len() > {MAX_DATA} {{\n            return Err(Error::InvalidArgs);\n        }}\n        Ok((data, core::mem::take(hs)))\n    }}\n").unwrap();
    writeln!(o, "    /// Odpoved (stav 0) nebo chyba ze stavu; poskozena zprava = `INVALID_ARGS`.").unwrap();
    writeln!(o, "    pub fn decode{hp}(data: &[u8], handles: Vec<H>, ver: u32, check: &dyn Fn(&H, u32, u32) -> bool) -> {ret} {{").unwrap();
    match &custom {
        Some(e) => {
            writeln!(o, "        let mut r = match reply_body(data).map_err(Failure::Sys)? {{\n            Ok(r) => r,\n            Err(c) => return Err(Failure::from_code(c, |c| {e}::from_raw(c).ok())),\n        }};").unwrap();
            writeln!(o, "        Self::fields(&mut r, handles, ver, check).map_err(Failure::Sys)\n    }}\n").unwrap();
        }
        None => {
            writeln!(o, "        let mut r = match reply_body(data)? {{\n            Ok(r) => r,\n            Err(c) => return Err(sys_error(c)),\n        }};").unwrap();
            writeln!(o, "        Self::fields(&mut r, handles, ver, check)\n    }}\n").unwrap();
        }
    }
    writeln!(o, "    fn fields{hp}(r: &mut Reader, handles: Vec<H>, ver: u32, check: &dyn Fn(&H, u32, u32) -> bool) -> Result<Self> {{").unwrap();
    writeln!(o, "        let mut it = handles.into_iter();\n        let hs = &mut it;").unwrap();
    get_fields(p, o, f, "        ");
    writeln!(o, "        if hs.next().is_some() {{\n            return Err(Error::InvalidArgs);\n        }}\n        Ok(Self {{ {} }})\n    }}\n}}\n", field_list(f)).unwrap();
}

fn gen_events(p: &Protocol, o: &mut String, server: &str) {
    let ev = events(p, server);
    if ev.is_empty() {
        return;
    }
    let g = ev.iter().any(|m| fields_generic(p, &m.params));
    let (tp, hp) = if g { ("<H>", "") } else { ("", "<H>") };
    let en = format!("From{}", camel(server));
    writeln!(o, "/// Udalosti strany `{server}` (id 0, op, pole).").unwrap();
    writeln!(o, "#[derive(Clone, Debug, PartialEq, Eq)]\npub enum {en}{tp} {{").unwrap();
    for m in &ev {
        doc(o, &m.doc, "    ");
        let fs: Vec<String> = m.params.iter().map(|f| format!("{}: {}", f.name, rty_g(p, &f.ty))).collect();
        writeln!(o, "    {} {{ {} }},", camel(&m.name), fs.join(", ")).unwrap();
    }
    writeln!(o, "}}\n\nimpl{tp} {en}{tp} {{").unwrap();
    writeln!(o, "    pub fn encode{hp}(self, ver: u32) -> Result<(Vec<u8>, Vec<H>)> {{\n        let mut hs = Vec::new();\n        let hs = &mut hs;\n        let w = match self {{").unwrap();
    for m in &ev {
        writeln!(o, "            Self::{} {{ {} }} => {{\n                let mut wr = Writer::new();\n                let w = &mut wr;\n                w.u32(0).u32(op::{});", camel(&m.name), field_list(&m.params), upper(&m.name)).unwrap();
        put_fields(p, o, &m.params, "", "                ");
        writeln!(o, "                wr\n            }}").unwrap();
    }
    writeln!(o, "        }};\n        let data = w.finish();\n        if data.len() > {MAX_DATA} {{\n            return Err(Error::InvalidArgs);\n        }}\n        Ok((data, core::mem::take(hs)))\n    }}\n").unwrap();
    writeln!(o, "    /// Dekodovani udalosti (id musi byt 0); neznama = `NOT_SUPPORTED`.").unwrap();
    writeln!(o, "    pub fn decode{hp}(data: &[u8], handles: Vec<H>, ver: u32, check: &dyn Fn(&H, u32, u32) -> bool) -> Result<Self> {{").unwrap();
    writeln!(o, "        let mut r = Reader::new(data);\n        let r = &mut r;\n        if r.u32()? != 0 {{\n            return Err(Error::InvalidArgs);\n        }}\n        let mut it = handles.into_iter();\n        let hs = &mut it;\n        let msg = match r.u32()? {{").unwrap();
    for m in &ev {
        writeln!(o, "            op::{} => {{", upper(&m.name)).unwrap();
        get_fields(p, o, &m.params, "                ");
        writeln!(o, "                Self::{} {{ {} }}\n            }}", camel(&m.name), field_list(&m.params)).unwrap();
    }
    writeln!(o, "            _ => return Err(Error::NotSupported),\n        }};\n        if hs.next().is_some() {{\n            return Err(Error::InvalidArgs);\n        }}\n        Ok(msg)\n    }}\n}}\n").unwrap();
}
