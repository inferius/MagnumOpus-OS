// Vygenerovano z `settingsproto.idl` (`cargo xtask idl`); rucne neupravovat.
// Zlate vektory: bajty pocita xtask nezavisle na generovanem kodu.
#![allow(unused_imports)]

use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;

use super::idl::*;

fn any(_: &u32, _: u32, _: u32) -> bool {
    true
}

#[test]
fn vector_client_list() {
    let m: FromClient = FromClient::List { start: 1007 };
    let (data, hs) = m.clone().encode::<u32>(VERSION).unwrap();
    assert_eq!(data.as_slice(), include_bytes!("../vectors/client_list.bin").as_slice(), "drat se zmenil");
    assert_eq!(hs.len(), 0);
    assert_eq!(FromClient::decode(&data, hs, VERSION, &any).unwrap(), m);
    // Kazdy zkraceny prefix: chyba, nikdy panika.
    for cut in 0..data.len() {
        let _ = FromClient::decode::<u32>(&data[..cut], Vec::new(), VERSION, &any);
    }
}

#[test]
fn vector_client_get() {
    let m: FromClient = FromClient::Get { key: String::from("abc") };
    let (data, hs) = m.clone().encode::<u32>(VERSION).unwrap();
    assert_eq!(data.as_slice(), include_bytes!("../vectors/client_get.bin").as_slice(), "drat se zmenil");
    assert_eq!(hs.len(), 0);
    assert_eq!(FromClient::decode(&data, hs, VERSION, &any).unwrap(), m);
    // Kazdy zkraceny prefix: chyba, nikdy panika.
    for cut in 0..data.len() {
        let _ = FromClient::decode::<u32>(&data[..cut], Vec::new(), VERSION, &any);
    }
}

#[test]
fn vector_client_set() {
    let m: FromClient = FromClient::Set { key: String::from("abc"), value: Value::Bool { v: true } };
    let (data, hs) = m.clone().encode::<u32>(VERSION).unwrap();
    assert_eq!(data.as_slice(), include_bytes!("../vectors/client_set.bin").as_slice(), "drat se zmenil");
    assert_eq!(hs.len(), 0);
    assert_eq!(FromClient::decode(&data, hs, VERSION, &any).unwrap(), m);
    // Kazdy zkraceny prefix: chyba, nikdy panika.
    for cut in 0..data.len() {
        let _ = FromClient::decode::<u32>(&data[..cut], Vec::new(), VERSION, &any);
    }
}

#[test]
fn vector_client_watch() {
    let m: FromClient = FromClient::Watch {  };
    let (data, hs) = m.clone().encode::<u32>(VERSION).unwrap();
    assert_eq!(data.as_slice(), include_bytes!("../vectors/client_watch.bin").as_slice(), "drat se zmenil");
    assert_eq!(hs.len(), 0);
    assert_eq!(FromClient::decode(&data, hs, VERSION, &any).unwrap(), m);
    // Kazdy zkraceny prefix: chyba, nikdy panika.
    for cut in 0..data.len() {
        let _ = FromClient::decode::<u32>(&data[..cut], Vec::new(), VERSION, &any);
    }
}

#[test]
fn vector_client_actions() {
    let m: FromClient = FromClient::Actions {  };
    let (data, hs) = m.clone().encode::<u32>(VERSION).unwrap();
    assert_eq!(data.as_slice(), include_bytes!("../vectors/client_actions.bin").as_slice(), "drat se zmenil");
    assert_eq!(hs.len(), 0);
    assert_eq!(FromClient::decode(&data, hs, VERSION, &any).unwrap(), m);
    // Kazdy zkraceny prefix: chyba, nikdy panika.
    for cut in 0..data.len() {
        let _ = FromClient::decode::<u32>(&data[..cut], Vec::new(), VERSION, &any);
    }
}

#[test]
fn vector_client_invoke() {
    let m: FromClient = FromClient::Invoke { action: String::from("abc"), target: String::from("abc") };
    let (data, hs) = m.clone().encode::<u32>(VERSION).unwrap();
    assert_eq!(data.as_slice(), include_bytes!("../vectors/client_invoke.bin").as_slice(), "drat se zmenil");
    assert_eq!(hs.len(), 0);
    assert_eq!(FromClient::decode(&data, hs, VERSION, &any).unwrap(), m);
    // Kazdy zkraceny prefix: chyba, nikdy panika.
    for cut in 0..data.len() {
        let _ = FromClient::decode::<u32>(&data[..cut], Vec::new(), VERSION, &any);
    }
}

#[test]
fn vector_client_error_message() {
    let m: FromClient = FromClient::ErrorMessage { code: -8 };
    let (data, hs) = m.clone().encode::<u32>(VERSION).unwrap();
    assert_eq!(data.as_slice(), include_bytes!("../vectors/client_error_message.bin").as_slice(), "drat se zmenil");
    assert_eq!(hs.len(), 0);
    assert_eq!(FromClient::decode(&data, hs, VERSION, &any).unwrap(), m);
    // Kazdy zkraceny prefix: chyba, nikdy panika.
    for cut in 0..data.len() {
        let _ = FromClient::decode::<u32>(&data[..cut], Vec::new(), VERSION, &any);
    }
}

#[test]
fn client_unknown_op_and_garbage() {
    assert_eq!(FromClient::decode::<u32>(&0xffff_fff0u32.to_le_bytes(), Vec::new(), VERSION, &any).err(), Some(abi::Error::NotSupported));
    let mut x: u64 = 0x9e37_79b9_7f4a_7c15;
    for len in 0..64usize {
        let mut d = Vec::new();
        for _ in 0..len {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            d.push(x as u8);
        }
        let _ = FromClient::decode::<u32>(&d, Vec::new(), VERSION, &any);
    }
}

#[test]
fn vector_service_changed() {
    let m: FromService = FromService::Changed { key: String::from("abc"), value: Value::Bool { v: true } };
    let (data, hs) = m.clone().encode::<u32>(VERSION).unwrap();
    assert_eq!(data.as_slice(), include_bytes!("../vectors/service_changed.bin").as_slice(), "drat se zmenil");
    assert_eq!(hs.len(), 0);
    assert_eq!(FromService::decode(&data, hs, VERSION, &any).unwrap(), m);
    // Kazdy zkraceny prefix: chyba, nikdy panika.
    for cut in 0..data.len() {
        let _ = FromService::decode::<u32>(&data[..cut], Vec::new(), VERSION, &any);
    }
}

#[test]
fn vector_service_keys_changed() {
    let m: FromService = FromService::KeysChanged {  };
    let (data, hs) = m.clone().encode::<u32>(VERSION).unwrap();
    assert_eq!(data.as_slice(), include_bytes!("../vectors/service_keys_changed.bin").as_slice(), "drat se zmenil");
    assert_eq!(hs.len(), 0);
    assert_eq!(FromService::decode(&data, hs, VERSION, &any).unwrap(), m);
    // Kazdy zkraceny prefix: chyba, nikdy panika.
    for cut in 0..data.len() {
        let _ = FromService::decode::<u32>(&data[..cut], Vec::new(), VERSION, &any);
    }
}

#[test]
fn vector_service_keys() {
    let m: FromService = FromService::Keys { keys: vec![KeyInfo { key: String::from("abc"), label: String::from("abc"), scope: Scope::User, writable: true, kind: Kind::Bool {  } }, KeyInfo { key: String::from("abc"), label: String::from("abc"), scope: Scope::User, writable: true, kind: Kind::Bool {  } }], more: true };
    let (data, hs) = m.clone().encode::<u32>(VERSION).unwrap();
    assert_eq!(data.as_slice(), include_bytes!("../vectors/service_keys.bin").as_slice(), "drat se zmenil");
    assert_eq!(hs.len(), 0);
    assert_eq!(FromService::decode(&data, hs, VERSION, &any).unwrap(), m);
    // Kazdy zkraceny prefix: chyba, nikdy panika.
    for cut in 0..data.len() {
        let _ = FromService::decode::<u32>(&data[..cut], Vec::new(), VERSION, &any);
    }
}

#[test]
fn vector_service_value() {
    let m: FromService = FromService::Value { value: Value::Bool { v: true } };
    let (data, hs) = m.clone().encode::<u32>(VERSION).unwrap();
    assert_eq!(data.as_slice(), include_bytes!("../vectors/service_value.bin").as_slice(), "drat se zmenil");
    assert_eq!(hs.len(), 0);
    assert_eq!(FromService::decode(&data, hs, VERSION, &any).unwrap(), m);
    // Kazdy zkraceny prefix: chyba, nikdy panika.
    for cut in 0..data.len() {
        let _ = FromService::decode::<u32>(&data[..cut], Vec::new(), VERSION, &any);
    }
}

#[test]
fn vector_service_stored() {
    let m: FromService = FromService::Stored { value: Value::Bool { v: true } };
    let (data, hs) = m.clone().encode::<u32>(VERSION).unwrap();
    assert_eq!(data.as_slice(), include_bytes!("../vectors/service_stored.bin").as_slice(), "drat se zmenil");
    assert_eq!(hs.len(), 0);
    assert_eq!(FromService::decode(&data, hs, VERSION, &any).unwrap(), m);
    // Kazdy zkraceny prefix: chyba, nikdy panika.
    for cut in 0..data.len() {
        let _ = FromService::decode::<u32>(&data[..cut], Vec::new(), VERSION, &any);
    }
}

#[test]
fn vector_service_watching() {
    let m: FromService = FromService::Watching {  };
    let (data, hs) = m.clone().encode::<u32>(VERSION).unwrap();
    assert_eq!(data.as_slice(), include_bytes!("../vectors/service_watching.bin").as_slice(), "drat se zmenil");
    assert_eq!(hs.len(), 0);
    assert_eq!(FromService::decode(&data, hs, VERSION, &any).unwrap(), m);
    // Kazdy zkraceny prefix: chyba, nikdy panika.
    for cut in 0..data.len() {
        let _ = FromService::decode::<u32>(&data[..cut], Vec::new(), VERSION, &any);
    }
}

#[test]
fn vector_service_action_list() {
    let m: FromService = FromService::ActionList { actions: vec![ActionInfo { id: String::from("abc"), label: String::from("abc"), targets: vec![ChoiceOpt { id: String::from("abc"), label: String::from("abc") }, ChoiceOpt { id: String::from("abc"), label: String::from("abc") }] }, ActionInfo { id: String::from("abc"), label: String::from("abc"), targets: vec![ChoiceOpt { id: String::from("abc"), label: String::from("abc") }, ChoiceOpt { id: String::from("abc"), label: String::from("abc") }] }] };
    let (data, hs) = m.clone().encode::<u32>(VERSION).unwrap();
    assert_eq!(data.as_slice(), include_bytes!("../vectors/service_action_list.bin").as_slice(), "drat se zmenil");
    assert_eq!(hs.len(), 0);
    assert_eq!(FromService::decode(&data, hs, VERSION, &any).unwrap(), m);
    // Kazdy zkraceny prefix: chyba, nikdy panika.
    for cut in 0..data.len() {
        let _ = FromService::decode::<u32>(&data[..cut], Vec::new(), VERSION, &any);
    }
}

#[test]
fn vector_service_done() {
    let m: FromService = FromService::Done {  };
    let (data, hs) = m.clone().encode::<u32>(VERSION).unwrap();
    assert_eq!(data.as_slice(), include_bytes!("../vectors/service_done.bin").as_slice(), "drat se zmenil");
    assert_eq!(hs.len(), 0);
    assert_eq!(FromService::decode(&data, hs, VERSION, &any).unwrap(), m);
    // Kazdy zkraceny prefix: chyba, nikdy panika.
    for cut in 0..data.len() {
        let _ = FromService::decode::<u32>(&data[..cut], Vec::new(), VERSION, &any);
    }
}

#[test]
fn vector_service_error_message() {
    let m: FromService = FromService::ErrorMessage { code: -51 };
    let (data, hs) = m.clone().encode::<u32>(VERSION).unwrap();
    assert_eq!(data.as_slice(), include_bytes!("../vectors/service_error_message.bin").as_slice(), "drat se zmenil");
    assert_eq!(hs.len(), 0);
    assert_eq!(FromService::decode(&data, hs, VERSION, &any).unwrap(), m);
    // Kazdy zkraceny prefix: chyba, nikdy panika.
    for cut in 0..data.len() {
        let _ = FromService::decode::<u32>(&data[..cut], Vec::new(), VERSION, &any);
    }
}

#[test]
fn service_unknown_op_and_garbage() {
    assert_eq!(FromService::decode::<u32>(&0xffff_fff0u32.to_le_bytes(), Vec::new(), VERSION, &any).err(), Some(abi::Error::NotSupported));
    let mut x: u64 = 0x9e37_79b9_7f4a_7c15;
    for len in 0..64usize {
        let mut d = Vec::new();
        for _ in 0..len {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            d.push(x as u8);
        }
        let _ = FromService::decode::<u32>(&d, Vec::new(), VERSION, &any);
    }
}

