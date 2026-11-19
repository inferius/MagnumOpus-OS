//! Testy pravidla "stejna aplikace" a zprav `netgrant`.

use alloc::string::String;

use crate::Source;
use crate::netgrant::*;

fn initfs(p: &str) -> Source {
    Source::Initfs(String::from(p))
}

#[test]
fn prefix_by_dots() {
    assert!(same_app("org.magnumopus.browser", "org.magnumopus.browser.net"));
    assert!(same_app("org.x", "org.x.a.b"));
    assert!(!same_app("org.magnumopus.browser", "org.magnumopus.browserx"));
    assert!(!same_app("org.magnumopus.browser", "org.magnumopus.browser"));
    assert!(!same_app("org.magnumopus.browser", "org.magnumopus.browser."));
    assert!(!same_app("", "org.x"));
    assert!(!same_app("org.x.app", "org.x"));
}

#[test]
fn installed_together() {
    let app = Source::App { id: String::from("org.x"), path: String::from("/apps/org.x/bin/ui") };
    assert!(same_install("org.x", &initfs("ui"), &initfs("net")));
    assert!(same_install("org.x", &app, &Source::Path(String::from("/apps/org.x/bin/net"))));
    // Program mimo adresar aplikace, cesta s `..`, cizi aplikace, mix zdroju.
    assert!(!same_install("org.x", &app, &Source::Path(String::from("/apps/org.y/net"))));
    assert!(!same_install("org.x", &app, &Source::Path(String::from("/apps/org.x/../org.y/net"))));
    assert!(!same_install("org.x", &app, &Source::Path(String::from("/home/u/net"))));
    assert!(!same_install("org.x", &app, &initfs("net")));
    assert!(!same_install("org.x", &initfs("ui"), &Source::Path(String::from("/apps/org.x/net"))));
    assert!(!same_install("org.y", &app, &Source::Path(String::from("/apps/org.x/net"))));
}

#[test]
fn grant_roundtrip_and_check() {
    let g = Grant { parent_app: String::from("org.x"), parent: initfs("ui"), parent_job: 42, child: initfs("ui-net") };
    assert_eq!(Grant::decode(&g.encode()).unwrap(), g);
    assert!(check(&g, "org.x.net").is_ok());
    assert!(check(&g, "org.cizi").unwrap_err().contains("neni soucast"));
    let mut b = g.encode();
    b.push(0);
    assert!(Grant::decode(&b).is_err());
    assert_eq!(decode_reply(&encode_reply(Ok(()))).unwrap(), Ok(()));
    let r = decode_reply(&encode_reply(Err((abi::Error::AccessDenied, "ne")))).unwrap();
    assert_eq!(r, Err((abi::Error::AccessDenied, String::from("ne"))));
}

#[test]
fn names_roundtrip_and_exec_list() {
    let names = alloc::vec![String::from("mo-browser"), String::from("ping")];
    assert_eq!(crate::decode_names(&crate::encode_names(&names)).unwrap(), names);
    let mut bad = crate::encode_names(&names);
    bad.push(0);
    assert!(crate::decode_names(&bad).is_err());
    assert!(crate::exec::is_list(&crate::exec::encode_list()));
    // Odpoved sluzby exec: status, popis, seznam.
    let r = crate::exec::list_reply(&crate::encode_names(&names));
    let mut rd = crate::Reader::new(&r);
    assert_eq!(rd.i32().unwrap(), 0);
    assert_eq!(rd.str().unwrap(), "");
    assert_eq!(crate::decode_names(rd.rest()).unwrap(), names);
}
