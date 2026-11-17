//! Dalsi vystupy generatoru: oddil dokumentace, vzorove hodnoty se zlatymi
//! vektory (bajty pocita xtask nezavisle na generovanem kodu - test pak
//! hlida obe strany), host testy a fuzz cil.

use std::fmt::Write as _;

use super::gen_rust::{Msg, camel, side_msgs};
use super::parse::{Field, Protocol, Ty, TypeDef};

/// Vzorova hodnota: bajty na drate, vyraz v Rustu, pocet handlu.
pub(super) struct Sample {
    pub bytes: Vec<u8>,
    pub expr: String,
    pub handles: usize,
}

fn sample(p: &Protocol, ty: &Ty, seed: &mut u64) -> Sample {
    *seed += 1;
    let s = *seed;
    let num = |b: Vec<u8>, e: String| Sample { bytes: b, expr: e, handles: 0 };
    match ty {
        Ty::U8 => num(vec![s as u8], format!("{}", s as u8)),
        Ty::U16 => num((s as u16).to_le_bytes().to_vec(), format!("{}", s as u16)),
        Ty::U32 => num((s as u32 * 1000 + 7).to_le_bytes().to_vec(), format!("{}", s as u32 * 1000 + 7)),
        Ty::U64 => num((s << 33 | 5).to_le_bytes().to_vec(), format!("{}", s << 33 | 5)),
        Ty::I32 => num((-(s as i32)).to_le_bytes().to_vec(), format!("{}", -(s as i32))),
        Ty::I64 => num((-(s as i64)).to_le_bytes().to_vec(), format!("{}", -(s as i64))),
        Ty::Bool => num(vec![1], String::from("true")),
        Ty::Str(max) => {
            let t: String = "abc".chars().take((*max as usize).min(3)).collect();
            let mut b = (t.len() as u16).to_le_bytes().to_vec();
            b.extend(t.as_bytes());
            num(b, format!("String::from({t:?})"))
        }
        Ty::Bytes(max) => {
            let n = max.map_or(2, |m| (m as usize).min(2));
            let data: Vec<u8> = (0..n).map(|i| (s as u8).wrapping_add(i as u8)).collect();
            let mut b = Vec::new();
            if max.is_some() {
                b.extend((n as u32).to_le_bytes());
            }
            b.extend(&data);
            num(b, format!("vec!{data:?}"))
        }
        Ty::List(e, max, w) => {
            let n = (*max as usize).min(2);
            let mut b = match w {
                1 => vec![n as u8],
                2 => (n as u16).to_le_bytes().to_vec(),
                _ => (n as u32).to_le_bytes().to_vec(),
            };
            let (mut ex, mut h) = (Vec::new(), 0);
            for _ in 0..n {
                let x = sample(p, e, seed);
                b.extend(x.bytes);
                ex.push(x.expr);
                h += x.handles;
            }
            Sample { bytes: b, expr: format!("vec![{}]", ex.join(", ")), handles: h }
        }
        Ty::Array(n) => {
            let data: Vec<u8> = (0..*n).map(|i| (s as u8).wrapping_mul(3).wrapping_add(i as u8)).collect();
            num(data.clone(), format!("{data:?}"))
        }
        Ty::Opt(e) => {
            let x = sample(p, e, seed);
            let mut b = vec![1];
            b.extend(x.bytes);
            Sample { bytes: b, expr: format!("Some({})", x.expr), handles: x.handles }
        }
        Ty::Handle(_, _, n) => {
            let exprs: Vec<String> = (0..*n).map(|i| format!("{}u32", 100 + s + i)).collect();
            let expr = if *n == 1 { exprs[0].clone() } else { format!("vec![{}]", exprs.join(", ")) };
            Sample { bytes: Vec::new(), expr, handles: *n as usize }
        }
        Ty::Named(n) => match p.types.iter().find(|t| t.name() == n) {
            Some(TypeDef::Enum { repr, variants, .. }) => {
                let v = &variants[0];
                num(repr_bytes(repr, v.value), format!("{}::{}", camel(n), camel(&v.name)))
            }
            Some(TypeDef::Struct { fields, .. }) => {
                let x = fields_sample(p, fields, seed);
                Sample { bytes: x.bytes, expr: format!("{} {{ {} }}", camel(n), x.expr), handles: x.handles }
            }
            Some(TypeDef::Union { repr, variants, .. }) => {
                let v = &variants[0];
                let x = fields_sample(p, &v.fields, seed);
                let mut b = repr_bytes(repr, v.value);
                b.extend(x.bytes);
                Sample { bytes: b, expr: format!("{}::{} {{ {} }}", camel(n), camel(&v.name), x.expr), handles: x.handles }
            }
            None => num(Vec::new(), String::new()),
        },
    }
}

fn repr_bytes(repr: &str, v: i64) -> Vec<u8> {
    match repr {
        "u8" => vec![v as u8],
        "u16" => (v as u16).to_le_bytes().to_vec(),
        "i32" => (v as i32).to_le_bytes().to_vec(),
        _ => (v as u32).to_le_bytes().to_vec(),
    }
}

/// Pole za sebou (vyraz `jmeno: hodnota, ...`); pole se `since` jsou ve
/// vektoru (vektory jsou pro aktualni verzi).
pub(super) fn fields_sample(p: &Protocol, fields: &[Field], seed: &mut u64) -> Sample {
    let (mut b, mut ex, mut h) = (Vec::new(), Vec::new(), 0);
    for f in fields {
        let x = sample(p, &f.ty, seed);
        b.extend(x.bytes);
        ex.push(format!("{}: {}", f.name, x.expr));
        h += x.handles;
    }
    Sample { bytes: b, expr: ex.join(", "), handles: h }
}

fn side_generic(p: &Protocol, msgs: &[Msg]) -> bool {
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
    msgs.iter().any(|m| m.fields.iter().any(|f| hh(p, &f.ty)))
}

/// Vektory (jmeno souboru, bajty) a host testy (`src/gen_tests.rs`).
pub fn vectors_and_tests(p: &Protocol) -> (Vec<(String, Vec<u8>)>, String) {
    let mut vecs = Vec::new();
    let mut t = String::new();
    writeln!(t, "// Vygenerovano z `{}.idl` (`cargo xtask idl`); rucne neupravovat.", p.name).unwrap();
    writeln!(t, "// Zlate vektory: bajty pocita xtask nezavisle na generovanem kodu.\n#![allow(unused_imports)]\n").unwrap();
    writeln!(t, "use alloc::string::String;\nuse alloc::vec;\nuse alloc::vec::Vec;\n\nuse super::idl::*;\n").unwrap();
    writeln!(t, "fn any(_: &u32, _: u32, _: u32) -> bool {{\n    true\n}}\n").unwrap();
    let mut seed = 0;
    let mut all = Vec::new();
    for side in &p.sides {
        let msgs = side_msgs(p, side);
        let g = side_generic(p, &msgs);
        let en = format!("From{}", camel(side));
        let (ty, tf) = if g { (format!("{en}<u32>"), String::new()) } else { (en.clone(), String::from("::<u32>")) };
        for m in &msgs {
            let x = fields_sample(p, &m.fields, &mut seed);
            let mut bytes = m.op.to_le_bytes().to_vec();
            bytes.extend(&x.bytes);
            let file = format!("{}_{}.bin", side, m.name);
            writeln!(t, "#[test]\nfn vector_{}_{}() {{", side, m.name).unwrap();
            writeln!(t, "    let m: {ty} = {en}::{} {{ {} }};", camel(&m.name), x.expr).unwrap();
            writeln!(t, "    let (data, hs) = m.clone().encode{tf}(VERSION).unwrap();").unwrap();
            writeln!(t, "    assert_eq!(data.as_slice(), include_bytes!(\"../vectors/{file}\").as_slice(), \"drat se zmenil\");").unwrap();
            writeln!(t, "    assert_eq!(hs.len(), {});", x.handles).unwrap();
            writeln!(t, "    assert_eq!({en}::decode(&data, hs, VERSION, &any).unwrap(), m);").unwrap();
            writeln!(t, "    // Kazdy zkraceny prefix: chyba, nikdy panika.").unwrap();
            writeln!(t, "    for cut in 0..data.len() {{\n        let _ = {en}::decode{tf}(&data[..cut], Vec::new(), VERSION, &any);\n    }}\n}}\n").unwrap();
            all.push((en.clone(), tf.clone(), file.clone()));
            vecs.push((file, bytes));
        }
        writeln!(t, "#[test]\nfn {side}_unknown_op_and_garbage() {{").unwrap();
        writeln!(t, "    assert_eq!({en}::decode{tf}(&0xffff_fff0u32.to_le_bytes(), Vec::new(), VERSION, &any).err(), Some(abi::Error::NotSupported));").unwrap();
        writeln!(t, "    let mut x: u64 = 0x9e37_79b9_7f4a_7c15;\n    for len in 0..64usize {{\n        let mut d = Vec::new();\n        for _ in 0..len {{\n            x ^= x << 13;\n            x ^= x >> 7;\n            x ^= x << 17;\n            d.push(x as u8);\n        }}\n        let _ = {en}::decode{tf}(&d, Vec::new(), VERSION, &any);\n    }}\n}}\n").unwrap();
    }
    (vecs, t)
}

/// Fuzz cil (cargo-fuzz, ve WSL): vsechny dekodery s libovolnymi bajty.
pub fn fuzz(p: &Protocol, crate_name: &str) -> (String, String) {
    let cargo = format!(
        "# Vygenerovano (`cargo xtask idl`): fuzz cil dekoderu protokolu {name}.\n# Spusteni ve WSL z korene repozitare: cargo fuzz run --fuzz-dir fuzz/{name} decode\n[package]\nname = \"{name}-fuzz\"\nversion = \"0.0.0\"\npublish = false\nedition = \"2024\"\n\n[package.metadata]\ncargo-fuzz = true\n\n[dependencies]\nlibfuzzer-sys = \"0.4\"\n{crate_name} = {{ path = \"../../libs/{crate_name}\" }}\n\n[[bin]]\nname = \"decode\"\npath = \"fuzz_targets/decode.rs\"\ntest = false\ndoc = false\nbench = false\n\n[workspace]\nmembers = [\".\"]\n",
        name = p.name
    );
    let mut d = String::from("// Vygenerovano (`cargo xtask idl`); rucne neupravovat.\n#![no_main]\n\nuse libfuzzer_sys::fuzz_target;\n\nfuzz_target!(|data: &[u8]| {\n    let n = data.first().map_or(0, |b| usize::from(*b % 4));\n    let rest = data.get(1..).unwrap_or(&[]);\n");
    for side in &p.sides {
        let en = format!("From{}", camel(side));
        let msgs = side_msgs(p, side);
        let call = if side_generic(p, &msgs) { format!("{en}::<u32>::decode") } else { format!("{en}::decode::<u32>") };
        writeln!(d, "    let _ = {crate_name}::idl::{call}(rest, vec![0u32; n], {crate_name}::idl::VERSION, &|_, _, _| true);").unwrap();
    }
    d.push_str("});\n");
    (cargo, d)
}

/// Oddil dokumentace (cs) pro vlastnickou stranku mezi znackami
/// `<!-- idl:<protokol> -->` a `<!-- /idl:<protokol> -->`.
pub fn docs(p: &Protocol, src: &str) -> String {
    let mut o = String::new();
    writeln!(o, "*Vygenerováno z `{src}` (`cargo xtask idl`); neupravovat ručně.*\n").unwrap();
    if !p.doc.is_empty() {
        writeln!(o, "{}\n", p.doc).unwrap();
    }
    writeln!(o, "Verze {} (nejstarší přijatá {}), rámování `{}`, neznámá operace: {}.\n", p.version, p.min_version, framing_name(p), if p.unknown_reply { "odpověď `NOT_SUPPORTED`" } else { "zavření kanálu" }).unwrap();
    if p.framing == super::parse::Framing::V1 {
        super::gen_v1_extra::docs_table(p, &mut o);
    } else {
        writeln!(o, "| Zpráva | Číslo | Posílá | Pole | Popis |\n|---|---|---|---|---|").unwrap();
        for side in &p.sides {
            for m in side_msgs(p, side) {
                writeln!(o, "| `{}` | {} | {} | {} | {} |", m.name, m.op, side, fields_md(&m.fields), m.doc).unwrap();
            }
        }
    }
    for t in &p.types {
        match t {
            TypeDef::Enum { name, repr, strict, variants, doc, .. } | TypeDef::Union { name, repr, strict, variants, doc, .. } => {
                writeln!(o, "\n**`{name}`** ({}, `{repr}`, {}) {doc}\n\n| Hodnota | Jméno | Pole | Popis |\n|---|---|---|---|", if matches!(t, TypeDef::Enum { .. }) { "výčet" } else { "unie" }, if *strict { "strict" } else { "flexible" }).unwrap();
                for v in variants {
                    writeln!(o, "| {} | `{}` | {} | {} |", v.value, v.name, fields_md(&v.fields), v.doc).unwrap();
                }
            }
            TypeDef::Struct { name, strict, fields, doc, .. } => {
                writeln!(o, "\n**`{name}`** (struktura, {}) {doc}\n\n| Pole | Typ | Popis |\n|---|---|---|", if *strict { "strict" } else { "flexible" }).unwrap();
                for f in fields {
                    writeln!(o, "| `{}` | `{}` | {} |", f.name, ty_md(&f.ty), f.doc).unwrap();
                }
            }
        }
    }
    o
}

fn framing_name(p: &Protocol) -> &'static str {
    use super::parse::Framing::*;
    match p.framing {
        LegacyStatus => "legacy status",
        LegacySigned => "legacy signed",
        LegacyTagged => "legacy tagged",
        V1 => "v1",
    }
}

pub(super) fn fields_md(f: &[Field]) -> String {
    if f.is_empty() {
        return String::from("-");
    }
    f.iter()
        .map(|f| format!("`{}: {}`{}", f.name, ty_md(&f.ty), f.since.map_or(String::new(), |s| format!(" (od {s})"))))
        .collect::<Vec<_>>()
        .join(", ")
}

fn ty_md(t: &Ty) -> String {
    match t {
        Ty::U8 => "u8".into(),
        Ty::U16 => "u16".into(),
        Ty::U32 => "u32".into(),
        Ty::U64 => "u64".into(),
        Ty::I32 => "i32".into(),
        Ty::I64 => "i64".into(),
        Ty::Bool => "bool".into(),
        Ty::Str(m) => format!("str(max {m})"),
        Ty::Bytes(Some(m)) => format!("bytes(max {m})"),
        Ty::Bytes(None) => "bytes(rest)".into(),
        Ty::List(e, m, _) => format!("list<{}>(max {m})", ty_md(e)),
        Ty::Array(n) => format!("array<u8, {n}>"),
        Ty::Opt(e) => format!("opt<{}>", ty_md(e)),
        Ty::Named(n) => n.clone(),
        Ty::Handle(k, r, n) => format!("handle<{k}{}>{}", if r.is_empty() { String::new() } else { format!(", {}", r.join("\\|")) }, if *n == 1 { String::new() } else { format!("({n})") }),
    }
}
