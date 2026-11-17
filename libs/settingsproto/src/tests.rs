//! Testy protokolu nastaveni (na hostiteli: `cargo test -p settingsproto`).

use crate::*;

fn scheme() -> Kind {
    Kind::Choice(alloc::vec![
        Choice { id: "auto".into(), label: "Podle denní doby".into() },
        Choice { id: "light".into(), label: "Světlý".into() },
        Choice { id: "dark".into(), label: "Tmavý".into() },
    ])
}

#[test]
fn requests_roundtrip() {
    for r in [
        Request::List { req: 1 },
        Request::Get { req: 2, key: "appearance.scheme".into() },
        Request::Set { req: 3, key: "appearance.scheme".into(), value: Value::Choice("dark".into()) },
        Request::Set { req: 4, key: "x".into(), value: Value::Int(-5) },
        Request::Set { req: 5, key: "x".into(), value: Value::Text("modrá konvice".into()) },
        Request::Set { req: 6, key: "x".into(), value: Value::Bool(true) },
        Request::Watch { req: 7 },
    ] {
        assert_eq!(Request::decode(&r.encode()), Ok(r.clone()));
    }
}

#[test]
fn replies_roundtrip() {
    let keys = alloc::vec![
        KeyInfo { key: "appearance.scheme".into(), label: "Motiv".into(), scope: Scope::User, writable: true, kind: scheme() },
        KeyInfo { key: "system.version".into(), label: "Verze".into(), scope: Scope::System, writable: false, kind: Kind::Text { max: 80 } },
        KeyInfo { key: "x".into(), label: "Číslo".into(), scope: Scope::User, writable: true, kind: Kind::Int { min: -10, max: 10, step: 2 } },
    ];
    for r in [
        Reply::Keys { req: 1, keys },
        Reply::Value { req: 2, key: "appearance.contrast".into(), value: Value::Bool(false) },
        Reply::Result { req: 3, result: Ok(()) },
        Reply::Result { req: 4, result: Err(Error::AccessDenied) },
        Reply::Changed { key: "appearance.scheme".into(), value: Value::Choice("auto".into()) },
    ] {
        assert_eq!(Reply::decode(&r.encode()), Ok(r.clone()));
    }
}

#[test]
fn kind_accepts_only_matching_values() {
    assert!(scheme().accepts(&Value::Choice("dark".into())));
    assert!(!scheme().accepts(&Value::Choice("modry".into())), "neznama moznost");
    assert!(!scheme().accepts(&Value::Bool(true)), "jiny druh");
    let n = Kind::Int { min: 0, max: 10, step: 5 };
    assert!(n.accepts(&Value::Int(5)) && !n.accepts(&Value::Int(3)) && !n.accepts(&Value::Int(15)));
    let t = Kind::Text { max: 3 };
    assert!(t.accepts(&Value::Text("ábč".into())) && !t.accepts(&Value::Text("abcd".into())) && !t.accepts(&Value::Text("a\nb".into())));
}

#[test]
fn garbage_is_invalid_args() {
    assert_eq!(Request::decode(b""), Err(Error::InvalidArgs));
    assert_eq!(Request::decode(&99u32.to_le_bytes()), Err(Error::InvalidArgs));
    let long = "k".repeat(MAX_KEY + 1);
    assert_eq!(Request::decode(&Request::Get { req: 1, key: long }.encode()), Err(Error::InvalidArgs));
    // Neplatna hodnota bool.
    let mut bad = Request::Set { req: 1, key: "k".into(), value: Value::Bool(true) }.encode();
    *bad.last_mut().unwrap() = 7;
    assert_eq!(Request::decode(&bad), Err(Error::InvalidArgs));
}
