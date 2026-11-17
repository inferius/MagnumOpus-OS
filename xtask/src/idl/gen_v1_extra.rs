//! Dalsi vystupy pro `framing v1`: zlate vektory a host testy (bajty
//! pocita xtask nezavisle na generovanem kodu), fuzz cil a tabulka docs.

use std::fmt::Write as _;

use super::gen_extra::{fields_md, fields_sample};
use super::gen_rust::{camel, upper};
use super::gen_v1::{OP_VERSION, client_server, events, reply_fields, reply_name, requests};
use super::parse::{Field, Kind, Protocol, Ty, TypeDef};

/// Id a termin ve vektorech pozadavku.
const ID: u32 = 7;
const DEADLINE: u64 = 0x0011_2233_4455_6677;

fn generic(p: &Protocol, f: &[Field]) -> bool {
    fn hh(p: &Protocol, t: &Ty) -> bool {
        match t {
            Ty::Handle(..) => true,
            Ty::List(e, _, _) | Ty::Opt(e) => hh(p, e),
            Ty::Named(n) => match p.types.iter().find(|x| x.name() == n) {
                Some(TypeDef::Struct { fields, .. }) => fields.iter().any(|f| hh(p, &f.ty)),
                Some(TypeDef::Union { variants, .. }) => variants.iter().any(|v| v.fields.iter().any(|f| hh(p, &f.ty))),
                _ => false,
            },
            _ => false,
        }
    }
    f.iter().any(|f| hh(p, &f.ty))
}

/// Typ s handly `u32` a turbofish metod (`::<u32>` u negenerickeho typu).
fn tyf(name: &str, g: bool) -> (String, String) {
    if g { (format!("{name}<u32>"), String::new()) } else { (name.to_string(), String::from("::<u32>")) }
}

pub fn vectors_and_tests(p: &Protocol) -> (Vec<(String, Vec<u8>)>, String) {
    let (client, server) = client_server(p);
    let mut vecs = Vec::new();
    let mut t = String::new();
    writeln!(t, "// Vygenerovano z `{}.idl` (`cargo xtask idl`); rucne neupravovat.", p.name).unwrap();
    writeln!(t, "// Zlate vektory: bajty pocita xtask nezavisle na generovanem kodu.\n#![allow(unused_imports)]\n").unwrap();
    writeln!(t, "use alloc::string::String;\nuse alloc::vec;\nuse alloc::vec::Vec;\n\nuse super::idl::*;\n").unwrap();
    writeln!(t, "fn any(_: &u32, _: u32, _: u32) -> bool {{\n    true\n}}\n").unwrap();
    writeln!(t, "const D: u64 = {DEADLINE:#x};\n").unwrap();
    let mut seed = 0;
    let reqs = requests(p, &client);
    let en = format!("From{}", camel(&client));
    let (ety, etf) = tyf(&en, reqs.iter().any(|m| generic(p, &m.params)));
    for m in &reqs {
        let x = fields_sample(p, &m.params, &mut seed);
        let mut bytes = Vec::new();
        bytes.extend(m.op.to_le_bytes());
        bytes.extend(ID.to_le_bytes());
        bytes.extend(DEADLINE.to_le_bytes());
        bytes.extend(&x.bytes);
        let file = format!("req_{}.bin", m.name);
        writeln!(t, "#[test]\nfn request_{}() {{", m.name).unwrap();
        writeln!(t, "    let m: {ety} = {en}::{} {{ {} }};", camel(&m.name), x.expr).unwrap();
        writeln!(t, "    let (data, hs) = m.clone().encode{etf}({ID}, D, VERSION).unwrap();").unwrap();
        writeln!(t, "    assert_eq!(data.as_slice(), include_bytes!(\"../vectors/{file}\").as_slice(), \"drat se zmenil\");").unwrap();
        writeln!(t, "    assert_eq!(hs.len(), {});", x.handles).unwrap();
        writeln!(t, "    let (h, back) = {en}::decode(&data, hs, VERSION, &any).unwrap();").unwrap();
        writeln!(t, "    assert_eq!(h, Header {{ op: op::{}, id: {ID}, deadline: D }});\n    assert_eq!(back, m);", upper(&m.name)).unwrap();
        writeln!(t, "    for cut in 0..data.len() {{\n        let _ = {en}::decode{etf}(&data[..cut], Vec::new(), VERSION, &any);\n    }}\n}}\n").unwrap();
        vecs.push((file, bytes));
        if m.kind != Kind::Call {
            continue;
        }
        let rf = reply_fields(m);
        let x = fields_sample(p, rf, &mut seed);
        let mut bytes = Vec::new();
        bytes.extend(ID.to_le_bytes());
        bytes.extend(0i32.to_le_bytes());
        bytes.extend(&x.bytes);
        let file = format!("reply_{}.bin", m.name);
        let rn = reply_name(m);
        let (rty, rtf) = tyf(&rn, generic(p, rf));
        writeln!(t, "#[test]\nfn reply_{}() {{", m.name).unwrap();
        writeln!(t, "    let m: {rty} = {rn} {{ {} }};", x.expr).unwrap();
        writeln!(t, "    let (data, hs) = m.clone().encode{rtf}({ID}, VERSION).unwrap();").unwrap();
        writeln!(t, "    assert_eq!(data.as_slice(), include_bytes!(\"../vectors/{file}\").as_slice(), \"drat se zmenil\");").unwrap();
        writeln!(t, "    assert_eq!(hs.len(), {});", x.handles).unwrap();
        writeln!(t, "    assert_eq!({rn}::decode(&data, hs, VERSION, &any).unwrap(), m);").unwrap();
        writeln!(t, "    assert!({rn}::decode{rtf}(&encode_error({ID}, -5), Vec::new(), VERSION, &any).is_err());").unwrap();
        writeln!(t, "    for cut in 0..data.len() {{\n        let _ = {rn}::decode{rtf}(&data[..cut], Vec::new(), VERSION, &any);\n    }}\n}}\n").unwrap();
        vecs.push((file, bytes));
    }
    let evs = events(p, &server);
    if !evs.is_empty() {
        let sn = format!("From{}", camel(&server));
        let (sty, stf) = tyf(&sn, evs.iter().any(|m| generic(p, &m.params)));
        for m in &evs {
            let x = fields_sample(p, &m.params, &mut seed);
            let mut bytes = 0u32.to_le_bytes().to_vec();
            bytes.extend(m.op.to_le_bytes());
            bytes.extend(&x.bytes);
            let file = format!("event_{}.bin", m.name);
            writeln!(t, "#[test]\nfn event_{}() {{", m.name).unwrap();
            writeln!(t, "    let m: {sty} = {sn}::{} {{ {} }};", camel(&m.name), x.expr).unwrap();
            writeln!(t, "    let (data, hs) = m.clone().encode{stf}(VERSION).unwrap();").unwrap();
            writeln!(t, "    assert_eq!(data.as_slice(), include_bytes!(\"../vectors/{file}\").as_slice(), \"drat se zmenil\");").unwrap();
            writeln!(t, "    assert_eq!(reply_id(&data), Ok(0));").unwrap();
            writeln!(t, "    assert_eq!({sn}::decode(&data, hs, VERSION, &any).unwrap(), m);").unwrap();
            writeln!(t, "    let mut bad = data.clone();\n    bad[0] = 1;\n    assert!({sn}::decode{stf}(&bad, Vec::new(), VERSION, &any).is_err());").unwrap();
            writeln!(t, "    for cut in 0..data.len() {{\n        let _ = {sn}::decode{stf}(&data[..cut], Vec::new(), VERSION, &any);\n    }}\n}}\n").unwrap();
            vecs.push((file, bytes));
        }
    }
    // Vyhrazene operace a obecna pravidla.
    let mut v = Vec::new();
    v.extend(ID.to_le_bytes());
    v.extend(0i32.to_le_bytes());
    v.extend(p.version.to_le_bytes());
    v.extend(p.min_version.to_le_bytes());
    vecs.push((String::from("reply_version.bin"), v));
    let mut v = Vec::new();
    v.extend(OP_VERSION.to_le_bytes());
    v.extend(ID.to_le_bytes());
    v.extend(DEADLINE.to_le_bytes());
    vecs.push((String::from("req_version.bin"), v));
    writeln!(t, "#[test]\nfn version() {{").unwrap();
    writeln!(t, "    let (data, _) = {en}::Version {{}}.encode{etf}({ID}, D, VERSION).unwrap();").unwrap();
    writeln!(t, "    assert_eq!(data.as_slice(), include_bytes!(\"../vectors/req_version.bin\").as_slice());").unwrap();
    writeln!(t, "    let r = VersionReply::CURRENT.encode({ID});").unwrap();
    writeln!(t, "    assert_eq!(r.as_slice(), include_bytes!(\"../vectors/reply_version.bin\").as_slice());").unwrap();
    writeln!(t, "    assert_eq!(VersionReply::decode(&r), Ok(VersionReply::CURRENT));").unwrap();
    writeln!(t, "    // Starsi server operaci nezna: verze 1.").unwrap();
    writeln!(t, "    let old = encode_abi_error({ID}, abi::Error::NotSupported);").unwrap();
    writeln!(t, "    assert_eq!(VersionReply::decode(&old), Ok(VersionReply {{ version: 1, min_version: 1 }}));\n}}\n").unwrap();
    writeln!(t, "#[test]\nfn id_zero_and_unknown_op() {{").unwrap();
    writeln!(t, "    assert_eq!({en}::Cancel {{}}.encode{etf}(0, D, VERSION).err(), Some(abi::Error::InvalidArgs));").unwrap();
    writeln!(t, "    let (c, _) = {en}::Cancel {{}}.encode{etf}(9, D, VERSION).unwrap();").unwrap();
    writeln!(t, "    let mut zero = c.clone();\n    zero[4..8].copy_from_slice(&0u32.to_le_bytes());").unwrap();
    writeln!(t, "    assert_eq!({en}::decode{etf}(&zero, Vec::new(), VERSION, &any).err(), Some(abi::Error::InvalidArgs));").unwrap();
    writeln!(t, "    let mut unknown = c.clone();\n    unknown[0..4].copy_from_slice(&0xffff_fff0u32.to_le_bytes());").unwrap();
    writeln!(t, "    assert_eq!({en}::decode{etf}(&unknown, Vec::new(), VERSION, &any).err(), Some(abi::Error::NotSupported));").unwrap();
    writeln!(t, "    assert_eq!(request_header(&unknown).map(|h| h.id), Ok(9));").unwrap();
    writeln!(t, "    let mut x: u64 = 0x9e37_79b9_7f4a_7c15;\n    for len in 0..64usize {{\n        let mut d = Vec::new();\n        for _ in 0..len {{\n            x ^= x << 13;\n            x ^= x >> 7;\n            x ^= x << 17;\n            d.push(x as u8);\n        }}\n        let _ = {en}::decode{etf}(&d, Vec::new(), VERSION, &any);\n    }}\n}}\n").unwrap();
    writeln!(t, "#[test]\nfn ids_never_zero_nor_busy() {{").unwrap();
    writeln!(t, "    let mut ids = Ids::new();\n    assert_eq!(ids.take(|_| false), Ok(1));\n    assert_eq!(ids.take(|i| i == 2 || i == 3), Ok(4));").unwrap();
    writeln!(t, "    // Po preteceni: 0 se preskoci, obsazena se preskoci.\n    let mut wrap = Ids::starting(u32::MAX);\n    assert_eq!(wrap.take(|_| false), Ok(u32::MAX));").unwrap();
    writeln!(t, "    assert_eq!(wrap.take(|i| i == 1), Ok(2));\n}}").unwrap();
    (vecs, t)
}

/// Fuzz cil: dekoder pozadavku, udalosti a vsech odpovedi.
pub fn fuzz_target(p: &Protocol, crate_name: &str) -> String {
    let (client, server) = client_server(p);
    let mut d = String::from("// Vygenerovano (`cargo xtask idl`); rucne neupravovat.\n#![no_main]\n\nuse libfuzzer_sys::fuzz_target;\n\n");
    writeln!(d, "use {crate_name}::idl::*;\n\nfuzz_target!(|data: &[u8]| {{\n    let n = data.first().map_or(0, |b| usize::from(*b % 4));\n    let rest = data.get(1..).unwrap_or(&[]);\n    let any = |_: &u32, _: u32, _: u32| true;").unwrap();
    let reqs = requests(p, &client);
    let en = format!("From{}", camel(&client));
    let call = if reqs.iter().any(|m| generic(p, &m.params)) { format!("{en}::<u32>::decode") } else { format!("{en}::decode::<u32>") };
    writeln!(d, "    let _ = {call}(rest, vec![0u32; n], VERSION, &any);").unwrap();
    let evs = events(p, &server);
    if !evs.is_empty() {
        let sn = format!("From{}", camel(&server));
        let call = if evs.iter().any(|m| generic(p, &m.params)) { format!("{sn}::<u32>::decode") } else { format!("{sn}::decode::<u32>") };
        writeln!(d, "    let _ = {call}(rest, vec![0u32; n], VERSION, &any);").unwrap();
    }
    for m in reqs.iter().filter(|m| m.kind == Kind::Call) {
        let rn = reply_name(m);
        let call = if generic(p, reply_fields(m)) { format!("{rn}::<u32>::decode") } else { format!("{rn}::decode::<u32>") };
        writeln!(d, "    let _ = {call}(rest, vec![0u32; n], VERSION, &any);").unwrap();
    }
    writeln!(d, "    let _ = VersionReply::decode(rest);\n}});").unwrap();
    d
}

/// Tabulka operaci ve v1: pozadavek, odpoved, chyba.
pub fn docs_table(p: &Protocol, o: &mut String) {
    let (client, server) = client_server(p);
    writeln!(o, "Hlavička požadavku `op u32, id u32, termín u64`, odpovědi `id u32, stav i32` (pole jen při stavu 0), události serveru `id = 0, op u32`. Vyhrazené operace: `CANCEL` (0xFFFFFFFF, id rušeného požadavku) a `VERSION` (0xFFFFFFFE, `→ version: u32, min_version: u32`).\n").unwrap();
    writeln!(o, "| Operace | Číslo | Posílá | Pole | Odpověď | Popis |\n|---|---|---|---|---|---|").unwrap();
    for m in requests(p, &client) {
        let resp = match m.kind {
            Kind::Call => {
                let e = match m.error.as_deref() {
                    Some(e) if e != "abi" => format!(", chyba `{e}`"),
                    _ => String::new(),
                };
                format!("{}{e}", fields_md(reply_fields(m)))
            }
            _ => String::from("(bez odpovědi)"),
        };
        let since = m.since.map_or(String::new(), |s| format!(" (od verze {s})"));
        writeln!(o, "| `{}` | {} | {} | {} | {} | {}{since} |", m.name, m.op, client, fields_md(&m.params), resp, m.doc).unwrap();
    }
    for m in events(p, &server) {
        writeln!(o, "| `{}` | {} | {} (událost) | {} | - | {} |", m.name, m.op, server, fields_md(&m.params), m.doc).unwrap();
    }
}
