//! Testy rucni casti protokolu nastaveni (na hostiteli: `cargo test -p
//! settingsproto`). Round-trip zprav a zlate vektory jsou vygenerovane
//! v `idl_tests.rs`.

use crate::*;
use alloc::string::String;

fn scheme() -> Kind {
    Kind::Choice {
        options: alloc::vec![
            ChoiceOpt::new("auto", "Podle denní doby"),
            ChoiceOpt::new("light", "Světlý"),
            ChoiceOpt::new("dark", "Tmavý"),
        ],
    }
}

#[test]
fn kind_accepts_only_matching_values() {
    assert!(scheme().accepts(&Value::choice("dark")));
    assert!(!scheme().accepts(&Value::choice("modry")), "neznama moznost");
    assert!(!scheme().accepts(&Value::bool(true)), "jiny druh");
    let n = Kind::Int { min: 0, max: 10, step: 5 };
    assert!(n.accepts(&Value::Int { v: 5 }) && !n.accepts(&Value::Int { v: 3 }) && !n.accepts(&Value::Int { v: 15 }));
    // Limit textu je v bajtech (jako `str(max N)` v .idl).
    let t = Kind::Text { max: 4 };
    assert!(t.accepts(&Value::Text { v: "áb".into() }));
    assert!(!t.accepts(&Value::Text { v: "ábčd".into() }), "6 bajtu");
    assert!(!t.accepts(&Value::Text { v: "a\nb".into() }), "ridici znak");
}

#[test]
fn failure_code_roundtrip() {
    for f in [
        Failure::Settings(SettingsError::UnknownKey),
        Failure::Settings(SettingsError::BadValue),
        Failure::Settings(SettingsError::ReadOnly),
        Failure::Settings(SettingsError::Refused),
        Failure::Settings(SettingsError::UnknownAction),
        Failure::Settings(SettingsError::InUse),
        Failure::System(Error::NoResources),
    ] {
        assert_eq!(Failure::from_code(f.code()), f);
    }
    // Neznamy kod (novejsi sluzba) = IO_ERROR, ne panika.
    assert_eq!(Failure::from_code(-1999), Failure::System(Error::IoError));
    assert_eq!(Failure::from_code(5), Failure::System(Error::IoError));
}

/// Nejvetsi stranka `list` (16 klicu s plnymi texty a 16 moznostmi) se
/// vejde do zpravy; o klic vic generovany kod odmitne.
#[test]
fn full_list_page_fits() {
    let long = |n: i64| String::from("x").repeat(n as usize);
    let info = KeyInfo {
        key: long(MAX_KEY),
        label: long(MAX_LABEL),
        scope: Scope::System,
        writable: true,
        kind: Kind::Choice { options: (0..MAX_CHOICES).map(|_| ChoiceOpt { id: long(MAX_CHOICE), label: long(MAX_LABEL) }).collect() },
    };
    let keys: alloc::vec::Vec<_> = (0..MAX_PAGE).map(|_| info.clone()).collect();
    let page = FromService::Keys { keys: keys.clone(), more: true };
    let data = page.clone().to_bytes().expect("stranka se vejde");
    assert_eq!(FromService::from_bytes(&data), Ok(page));
    let mut over = keys;
    over.push(info);
    assert_eq!(FromService::Keys { keys: over, more: false }.to_bytes(), Err(Error::InvalidArgs));
}

#[test]
fn garbage_is_rejected() {
    assert_eq!(FromClient::from_bytes(b""), Err(Error::InvalidArgs));
    assert_eq!(FromClient::from_bytes(&99u32.to_le_bytes()), Err(Error::NotSupported));
    // Neplatna varianta unie Value.
    let mut set = FromClient::Set { key: "k".into(), value: Value::bool(true) }.to_bytes().unwrap();
    let n = set.len();
    set[n - 2] = 9;
    assert_eq!(FromClient::from_bytes(&set), Err(Error::InvalidArgs));
}
