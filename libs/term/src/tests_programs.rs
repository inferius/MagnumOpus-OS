//! Programy prostredi (`Env::programs`, sluzba exec initu -> launchd
//! `LIST`) ve zvyrazneni a doplnovani: znamy prikaz = to, co by se spustilo.

use crate::proto::{ClientMsg, ServerMsg};
use crate::tests_tasks::Rig;

fn rig() -> Rig {
    let mut r = Rig::new(true);
    r.env.programs = vec![String::from("mo-browser"), String::from("ping")];
    r.handle(ClientMsg::Hello { version: crate::proto::VERSION, cols: 80, rows: 24, flags: 0 });
    r
}

#[test]
fn completion_offers_programs() {
    let mut r = rig();
    let s = r.session;
    r.handle(ClientMsg::Complete { session: s, line: "mo-".into(), cursor: 3, seq: 1 });
    let items = r.link.sent.iter().rev().find_map(|m| match m {
        ServerMsg::Completions { seq: 1, items, .. } => Some(items.clone()),
        _ => None,
    });
    let items = items.expect("odpoved doplnovani");
    assert!(items.iter().any(|(t, _, _)| t == "mo-browser"), "{items:?}");
}

#[test]
fn highlight_knows_programs() {
    let mut r = rig();
    let s = r.session;
    let classes = |r: &mut Rig, line: &str, seq: u32| {
        r.handle(ClientMsg::Highlight { session: s, line: line.into(), seq });
        r.link.sent.iter().rev().find_map(|m| match m {
            ServerMsg::Highlighted { seq: q, spans, .. } if *q == seq => Some(spans.clone()),
            _ => None,
        })
    };
    let known = classes(&mut r, "mo-browser /extra/x.html", 1).expect("zvyrazneni");
    let unknown = classes(&mut r, "mob-content", 2).expect("zvyrazneni");
    let unk = shlang::highlight::Class::Unknown as u8;
    assert!(!known.iter().any(|sp| sp.2 == unk), "mo-browser je znamy: {known:?}");
    assert!(unknown.iter().any(|sp| sp.2 == unk), "skryty pomocny proces neni prikaz: {unknown:?}");
}
