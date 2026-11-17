//! Kontroly protokolu pred generovanim (pravidla `docs/cs/idl.md`).

use super::parse::{Field, Framing, Kind, Protocol, Ty, TypeDef, Value};

/// Limity kanalu (`abi::syscall::CHANNEL_MAX_DATA`, `CHANNEL_MAX_HANDLES`).
pub const MAX_DATA: u64 = 64 * 1024;
pub const MAX_HANDLES: u64 = 64;

pub const HANDLE_KINDS: &[(&str, u32)] = &[
    ("event", 1),
    ("thread", 2),
    ("process", 3),
    ("channel", 4),
    ("vmo", 5),
    ("resource", 6),
    ("interrupt", 7),
    ("port", 8),
    ("job", 9),
    ("fence", 12),
    ("any", 0),
];
pub const RIGHTS: &[(&str, u32)] = &[
    ("read", 1 << 0),
    ("write", 1 << 1),
    ("execute", 1 << 2),
    ("map", 1 << 3),
    ("duplicate", 1 << 4),
    ("transfer", 1 << 5),
    ("wait", 1 << 6),
    ("signal", 1 << 7),
    ("manage", 1 << 8),
];
/// Vlastni chyby protokolu (`abi::Error` je -1..-999).
pub const ERR_RANGE: core::ops::RangeInclusive<i64> = -1999..=-1000;

/// Nejvetsi velikost (bajty, handly) hodnoty typu.
pub fn max_size(p: &Protocol, ty: &Ty) -> (u64, u64) {
    match ty {
        Ty::U8 | Ty::Bool => (1, 0),
        Ty::U16 => (2, 0),
        Ty::U32 | Ty::I32 => (4, 0),
        Ty::U64 | Ty::I64 => (8, 0),
        Ty::Str(n) => (2 + n, 0),
        Ty::Bytes(Some(n)) => (4 + n, 0),
        Ty::Bytes(None) => (0, 0),
        Ty::Array(n) => (*n, 0),
        Ty::List(e, n, w) => {
            let (b, h) = max_size(p, e);
            (u64::from(*w) + n * b, n * h)
        }
        Ty::Opt(e) => {
            let (b, h) = max_size(p, e);
            (1 + b, h)
        }
        Ty::Handle(_, _, n) => (0, *n),
        Ty::Named(n) => match p.types.iter().find(|t| t.name() == n) {
            Some(TypeDef::Enum { repr, .. }) => (repr_size(repr), 0),
            Some(TypeDef::Struct { fields, .. }) => fields_size(p, fields),
            Some(TypeDef::Union { repr, variants, .. }) => {
                let (mut b, mut h) = (0, 0);
                for v in variants {
                    let (vb, vh) = fields_size(p, &v.fields);
                    b = b.max(vb);
                    h = h.max(vh);
                }
                (repr_size(repr) + b, h)
            }
            None => (0, 0),
        },
    }
}

pub fn fields_size(p: &Protocol, f: &[Field]) -> (u64, u64) {
    f.iter().map(|f| max_size(p, &f.ty)).fold((0, 0), |a, b| (a.0 + b.0, a.1 + b.1))
}

pub fn repr_size(r: &str) -> u64 {
    match r {
        "u8" => 1,
        "u16" => 2,
        "i32" | "u32" => 4,
        _ => 8,
    }
}

pub fn check(p: &Protocol) -> Vec<((usize, usize), String)> {
    let mut e: Vec<((usize, usize), String)> = Vec::new();
    let top = (1, 1);
    if p.version == 0 {
        e.push((top, String::from("chybi 'version N' (od 1)")));
    }
    if p.min_version == 0 || p.min_version > p.version {
        e.push((top, String::from("min_version musi byt 1..=version")));
    }
    if p.sides.is_empty() {
        e.push((top, String::from("chybi strany kanalu ('side jmeno;')")));
    }
    if !matches!(p.framing, Framing::LegacyTagged | Framing::V1) {
        e.push((top, String::from("generator zatim umi jen 'framing legacy tagged' a 'v1' (status a signed jsou v jazyce, generovani prijde s prvnim protokolem, ktery je potrebuje)")));
    }
    if p.framing == Framing::V1 {
        check_v1(p, &mut e);
    }
    // Typy.
    for t in &p.types {
        match t {
            TypeDef::Enum { repr, variants, at, name, .. } | TypeDef::Union { repr, variants, at, name, .. } => {
                if !["u8", "u16", "u32", "i32"].contains(&repr.as_str()) {
                    e.push((*at, format!("{name}: typ hodnoty u8, u16, u32 nebo i32")));
                }
                let mut seen = Vec::new();
                for v in variants {
                    if seen.contains(&v.value) {
                        e.push((*at, format!("{name}: hodnota {} dvakrat", v.value)));
                    }
                    seen.push(v.value);
                    check_since(p, v.since, *at, &format!("{name}.{}", v.name), &mut e);
                    for f in &v.fields {
                        check_field(p, f, &mut e);
                    }
                }
            }
            TypeDef::Struct { fields, .. } => {
                for f in fields {
                    check_field(p, f, &mut e);
                }
            }
        }
        // Vnorene flexible struktury a unie nesou delku: v legacy to neni
        // dnesni drat, ve v1 to generator zatim neumi (prijde s prvnim
        // protokolem, ktery to potrebuje).
        {
            let rule = if p.framing == Framing::V1 {
                "v1: vnorena flexible struktura/unie (s delkou) generator zatim neumi; strict"
            } else {
                "v legacy smi byt flexible jen zprava a enum; vnorena struktura/unie je strict (nebo 'sized', kdyz dnesni kod delku nese)"
            };
            match t {
                TypeDef::Struct { strict: false, sized: false, name, at, .. } | TypeDef::Union { strict: false, name, at, .. } => {
                    e.push((*at, format!("{name}: {rule}")));
                }
                _ => {}
            }
        }
        if let TypeDef::Struct { sized: true, at, name, .. } = t {
            e.push((*at, format!("{name}: 'sized' generator zatim neumi")));
        }
    }
    // Operace a metody.
    let mut ops: Vec<u32> = Vec::new();
    let mut add_op = |op: u32, at: (usize, usize), e: &mut Vec<((usize, usize), String)>| {
        if ops.contains(&op) {
            e.push((at, format!("cislo operace @{op} dvakrat")));
        }
        ops.push(op);
    };
    if let Some((op, f)) = &p.error_message {
        add_op(*op, top, &mut e);
        if !(f.len() == 1 && f[0].ty == Ty::I32) {
            e.push((top, String::from("error_message musi mit jedno pole i32 (kod chyby)")));
        }
    }
    for m in &p.methods {
        add_op(m.op, m.at, &mut e);
        if !p.sides.contains(&m.from) {
            e.push((m.at, format!("{}: neznama strana '{}'", m.name, m.from)));
        }
        check_since(p, m.since, m.at, &m.name, &mut e);
        for f in &m.params {
            check_field(p, f, &mut e);
        }
        match (m.kind, &m.resp) {
            (Kind::Call, None) => e.push((m.at, format!("{}: call bez odpovedi (-> ...)", m.name))),
            (Kind::Oneway | Kind::Event, Some(_)) => e.push((m.at, format!("{}: oneway/event nema odpoved", m.name))),
            _ => {}
        }
        if let Some((named, fields)) = &m.resp {
            match (p.framing, named) {
                (Framing::LegacyTagged, Some((_, op))) => add_op(*op, m.at, &mut e),
                (Framing::LegacyTagged, None) => e.push((m.at, format!("{}: v legacy tagged ma odpoved vlastni cislo (-> jmeno @N (...))", m.name))),
                (_, Some(_)) => e.push((m.at, format!("{}: cislo odpovedi jen v legacy tagged", m.name))),
                _ => {}
            }
            for f in fields {
                check_field(p, f, &mut e);
            }
        }
        if let Some(err) = &m.error {
            if p.framing == Framing::LegacyTagged && p.error_message.is_none() {
                e.push((m.at, format!("{}: chyba v legacy tagged potrebuje 'error_message @N (code: i32);'", m.name)));
            }
            if err != "abi" {
                match p.types.iter().find(|t| t.name() == err) {
                    Some(TypeDef::Enum { repr, variants, .. }) => {
                        if repr != "i32" {
                            e.push((m.at, format!("{}: enum chyb musi byt i32", m.name)));
                        }
                        for v in variants {
                            if !ERR_RANGE.contains(&v.value) {
                                e.push((m.at, format!("{err}.{}: kod chyby protokolu jen -1000..-1999", v.name)));
                            }
                        }
                    }
                    _ => e.push((m.at, format!("{}: chyba 'abi' nebo enum, je '{err}'", m.name))),
                }
            }
        }
        // Velikost zprav.
        let mut msgs = vec![(m.name.clone(), &m.params)];
        if let Some((_, f)) = &m.resp {
            msgs.push((format!("{} (odpoved)", m.name), f));
        }
        for (n, f) in msgs {
            let (b, h) = fields_size(p, f);
            let head = if p.framing == Framing::V1 { 16 } else { 4 };
            if head + b > MAX_DATA {
                e.push((m.at, format!("{n}: nejvetsi zprava {} B > limit kanalu {MAX_DATA} B (strankovani nebo handle<vmo>)", head + b)));
            }
            if h > MAX_HANDLES {
                e.push((m.at, format!("{n}: az {h} handlu > limit {MAX_HANDLES}")));
            }
        }
    }
    e
}

/// Pravidla `framing v1`: dve strany, pozadavky (call, oneway) posila jen
/// klient, udalosti jen server; chyby jsou ve stavu odpovedi.
fn check_v1(p: &Protocol, e: &mut Vec<((usize, usize), String)>) {
    if p.sides.len() != 2 {
        e.push(((1, 1), String::from("v1: prave dve strany (klient a server)")));
    }
    if p.error_message.is_some() {
        e.push(((1, 1), String::from("v1: error_message nema (chyba je stav v hlavicce odpovedi)")));
    }
    let client = p.methods.iter().find(|m| m.kind == Kind::Call).map(|m| m.from.as_str());
    for m in &p.methods {
        if m.op >= 0xFFFF_FFF0 {
            e.push((m.at, format!("{}: cisla 0xFFFF_FFF0.. jsou vyhrazena (CANCEL, VERSION)", m.name)));
        }
        if m.name == "version" || m.name == "cancel" {
            e.push((m.at, format!("{}: jmeno vyhrazene operace", m.name)));
        }
        let from_client = Some(m.from.as_str()) == client;
        match m.kind {
            Kind::Call | Kind::Oneway if !from_client => e.push((m.at, format!("{}: v1 posila pozadavky jen jedna strana ({})", m.name, client.unwrap_or("?")))),
            Kind::Event if from_client => e.push((m.at, format!("{}: udalost posila server, ne klient", m.name))),
            _ => {}
        }
    }
}

fn check_since(p: &Protocol, s: Option<u32>, at: (usize, usize), what: &str, e: &mut Vec<((usize, usize), String)>) {
    if let Some(s) = s
        && (s < 1 || s > p.version)
    {
        e.push((at, format!("{what}: since {s} mimo 1..={}", p.version)));
    }
}

fn check_field(p: &Protocol, f: &Field, e: &mut Vec<((usize, usize), String)>) {
    check_since(p, f.since, f.at, &f.name, e);
    if f.since.is_some() && f.default.is_none() {
        e.push((f.at, format!("{}: pole se 'since' musi mit vychozi hodnotu (= ...)", f.name)));
    }
    if let Some(d) = &f.default {
        let ok = matches!(
            (&f.ty, d),
            (Ty::U8 | Ty::U16 | Ty::U32 | Ty::U64 | Ty::I32 | Ty::I64, Value::Num(_))
                | (Ty::Bool, Value::Bool(_))
                | (Ty::Str(_), Value::Str(_))
                | (Ty::Opt(_), Value::None)
                | (Ty::Named(_), Value::Variant(..))
        );
        if !ok {
            e.push((f.at, format!("{}: vychozi hodnota neodpovida typu", f.name)));
        }
    }
    check_ty(p, &f.ty, f.at, &f.name, e);
}

fn check_ty(p: &Protocol, ty: &Ty, at: (usize, usize), what: &str, e: &mut Vec<((usize, usize), String)>) {
    match ty {
        Ty::Str(n) if *n > u64::from(u16::MAX) => e.push((at, format!("{what}: str nejvys 65535 B (delka u16)"))),
        Ty::List(_, n, w) if (*w == 1 && *n > 255) || (*w == 2 && *n > 65535) => {
            e.push((at, format!("{what}: limit {n} se nevejde do sirky poctu")));
        }
        Ty::List(el, _, _) | Ty::Opt(el) => check_ty(p, el, at, what, e),
        Ty::Named(n) if !p.types.iter().any(|t| t.name() == n) => e.push((at, format!("{what}: neznamy typ {n}"))),
        Ty::Handle(k, rights, _) => {
            if !HANDLE_KINDS.iter().any(|(n, _)| n == k) {
                e.push((at, format!("{what}: neznamy druh handlu {k}")));
            }
            for r in rights {
                if !RIGHTS.iter().any(|(n, _)| n == r) {
                    e.push((at, format!("{what}: nezname pravo {r}")));
                }
            }
        }
        _ => {}
    }
}
