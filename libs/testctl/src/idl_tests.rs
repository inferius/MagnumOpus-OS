// Vygenerovano z `testctl.idl` (`cargo xtask idl`); rucne neupravovat.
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
fn vector_init_run() {
    let m: FromInit<u32> = FromInit::Run { suite: String::from("abc") };
    let (data, hs) = m.clone().encode(VERSION).unwrap();
    assert_eq!(data.as_slice(), include_bytes!("../vectors/init_run.bin").as_slice(), "drat se zmenil");
    assert_eq!(hs.len(), 0);
    assert_eq!(FromInit::decode(&data, hs, VERSION, &any).unwrap(), m);
    // Kazdy zkraceny prefix: chyba, nikdy panika.
    for cut in 0..data.len() {
        let _ = FromInit::decode(&data[..cut], Vec::new(), VERSION, &any);
    }
}

#[test]
fn vector_init_quit() {
    let m: FromInit<u32> = FromInit::Quit {  };
    let (data, hs) = m.clone().encode(VERSION).unwrap();
    assert_eq!(data.as_slice(), include_bytes!("../vectors/init_quit.bin").as_slice(), "drat se zmenil");
    assert_eq!(hs.len(), 0);
    assert_eq!(FromInit::decode(&data, hs, VERSION, &any).unwrap(), m);
    // Kazdy zkraceny prefix: chyba, nikdy panika.
    for cut in 0..data.len() {
        let _ = FromInit::decode(&data[..cut], Vec::new(), VERSION, &any);
    }
}

#[test]
fn vector_init_generation_ok() {
    let m: FromInit<u32> = FromInit::GenerationOk { state: Some(ServiceState { generation: 34359738373, running: true }) };
    let (data, hs) = m.clone().encode(VERSION).unwrap();
    assert_eq!(data.as_slice(), include_bytes!("../vectors/init_generation_ok.bin").as_slice(), "drat se zmenil");
    assert_eq!(hs.len(), 0);
    assert_eq!(FromInit::decode(&data, hs, VERSION, &any).unwrap(), m);
    // Kazdy zkraceny prefix: chyba, nikdy panika.
    for cut in 0..data.len() {
        let _ = FromInit::decode(&data[..cut], Vec::new(), VERSION, &any);
    }
}

#[test]
fn vector_init_kill_ok() {
    let m: FromInit<u32> = FromInit::KillOk { generation: 51539607557 };
    let (data, hs) = m.clone().encode(VERSION).unwrap();
    assert_eq!(data.as_slice(), include_bytes!("../vectors/init_kill_ok.bin").as_slice(), "drat se zmenil");
    assert_eq!(hs.len(), 0);
    assert_eq!(FromInit::decode(&data, hs, VERSION, &any).unwrap(), m);
    // Kazdy zkraceny prefix: chyba, nikdy panika.
    for cut in 0..data.len() {
        let _ = FromInit::decode(&data[..cut], Vec::new(), VERSION, &any);
    }
}

#[test]
fn vector_init_hold_ok() {
    let m: FromInit<u32> = FromInit::HoldOk {  };
    let (data, hs) = m.clone().encode(VERSION).unwrap();
    assert_eq!(data.as_slice(), include_bytes!("../vectors/init_hold_ok.bin").as_slice(), "drat se zmenil");
    assert_eq!(hs.len(), 0);
    assert_eq!(FromInit::decode(&data, hs, VERSION, &any).unwrap(), m);
    // Kazdy zkraceny prefix: chyba, nikdy panika.
    for cut in 0..data.len() {
        let _ = FromInit::decode(&data[..cut], Vec::new(), VERSION, &any);
    }
}

#[test]
fn vector_init_release_ok() {
    let m: FromInit<u32> = FromInit::ReleaseOk {  };
    let (data, hs) = m.clone().encode(VERSION).unwrap();
    assert_eq!(data.as_slice(), include_bytes!("../vectors/init_release_ok.bin").as_slice(), "drat se zmenil");
    assert_eq!(hs.len(), 0);
    assert_eq!(FromInit::decode(&data, hs, VERSION, &any).unwrap(), m);
    // Kazdy zkraceny prefix: chyba, nikdy panika.
    for cut in 0..data.len() {
        let _ = FromInit::decode(&data[..cut], Vec::new(), VERSION, &any);
    }
}

#[test]
fn vector_init_launch_ok() {
    let m: FromInit<u32> = FromInit::LaunchOk { client: 107u32 };
    let (data, hs) = m.clone().encode(VERSION).unwrap();
    assert_eq!(data.as_slice(), include_bytes!("../vectors/init_launch_ok.bin").as_slice(), "drat se zmenil");
    assert_eq!(hs.len(), 1);
    assert_eq!(FromInit::decode(&data, hs, VERSION, &any).unwrap(), m);
    // Kazdy zkraceny prefix: chyba, nikdy panika.
    for cut in 0..data.len() {
        let _ = FromInit::decode(&data[..cut], Vec::new(), VERSION, &any);
    }
}

#[test]
fn vector_init_error_message() {
    let m: FromInit<u32> = FromInit::ErrorMessage { code: -8 };
    let (data, hs) = m.clone().encode(VERSION).unwrap();
    assert_eq!(data.as_slice(), include_bytes!("../vectors/init_error_message.bin").as_slice(), "drat se zmenil");
    assert_eq!(hs.len(), 0);
    assert_eq!(FromInit::decode(&data, hs, VERSION, &any).unwrap(), m);
    // Kazdy zkraceny prefix: chyba, nikdy panika.
    for cut in 0..data.len() {
        let _ = FromInit::decode(&data[..cut], Vec::new(), VERSION, &any);
    }
}

#[test]
fn init_unknown_op_and_garbage() {
    assert_eq!(FromInit::decode(&0xffff_fff0u32.to_le_bytes(), Vec::new(), VERSION, &any).err(), Some(abi::Error::NotSupported));
    let mut x: u64 = 0x9e37_79b9_7f4a_7c15;
    for len in 0..64usize {
        let mut d = Vec::new();
        for _ in 0..len {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            d.push(x as u8);
        }
        let _ = FromInit::decode(&d, Vec::new(), VERSION, &any);
    }
}

#[test]
fn vector_systest_generation() {
    let m: FromSystest = FromSystest::Generation { service: String::from("abc") };
    let (data, hs) = m.clone().encode::<u32>(VERSION).unwrap();
    assert_eq!(data.as_slice(), include_bytes!("../vectors/systest_generation.bin").as_slice(), "drat se zmenil");
    assert_eq!(hs.len(), 0);
    assert_eq!(FromSystest::decode(&data, hs, VERSION, &any).unwrap(), m);
    // Kazdy zkraceny prefix: chyba, nikdy panika.
    for cut in 0..data.len() {
        let _ = FromSystest::decode::<u32>(&data[..cut], Vec::new(), VERSION, &any);
    }
}

#[test]
fn vector_systest_kill() {
    let m: FromSystest = FromSystest::Kill { service: String::from("abc") };
    let (data, hs) = m.clone().encode::<u32>(VERSION).unwrap();
    assert_eq!(data.as_slice(), include_bytes!("../vectors/systest_kill.bin").as_slice(), "drat se zmenil");
    assert_eq!(hs.len(), 0);
    assert_eq!(FromSystest::decode(&data, hs, VERSION, &any).unwrap(), m);
    // Kazdy zkraceny prefix: chyba, nikdy panika.
    for cut in 0..data.len() {
        let _ = FromSystest::decode::<u32>(&data[..cut], Vec::new(), VERSION, &any);
    }
}

#[test]
fn vector_systest_hold() {
    let m: FromSystest = FromSystest::Hold {  };
    let (data, hs) = m.clone().encode::<u32>(VERSION).unwrap();
    assert_eq!(data.as_slice(), include_bytes!("../vectors/systest_hold.bin").as_slice(), "drat se zmenil");
    assert_eq!(hs.len(), 0);
    assert_eq!(FromSystest::decode(&data, hs, VERSION, &any).unwrap(), m);
    // Kazdy zkraceny prefix: chyba, nikdy panika.
    for cut in 0..data.len() {
        let _ = FromSystest::decode::<u32>(&data[..cut], Vec::new(), VERSION, &any);
    }
}

#[test]
fn vector_systest_release() {
    let m: FromSystest = FromSystest::Release {  };
    let (data, hs) = m.clone().encode::<u32>(VERSION).unwrap();
    assert_eq!(data.as_slice(), include_bytes!("../vectors/systest_release.bin").as_slice(), "drat se zmenil");
    assert_eq!(hs.len(), 0);
    assert_eq!(FromSystest::decode(&data, hs, VERSION, &any).unwrap(), m);
    // Kazdy zkraceny prefix: chyba, nikdy panika.
    for cut in 0..data.len() {
        let _ = FromSystest::decode::<u32>(&data[..cut], Vec::new(), VERSION, &any);
    }
}

#[test]
fn vector_systest_launch() {
    let m: FromSystest = FromSystest::Launch {  };
    let (data, hs) = m.clone().encode::<u32>(VERSION).unwrap();
    assert_eq!(data.as_slice(), include_bytes!("../vectors/systest_launch.bin").as_slice(), "drat se zmenil");
    assert_eq!(hs.len(), 0);
    assert_eq!(FromSystest::decode(&data, hs, VERSION, &any).unwrap(), m);
    // Kazdy zkraceny prefix: chyba, nikdy panika.
    for cut in 0..data.len() {
        let _ = FromSystest::decode::<u32>(&data[..cut], Vec::new(), VERSION, &any);
    }
}

#[test]
fn vector_systest_done() {
    let m: FromSystest = FromSystest::Done { passed: 11007, failed: 12007 };
    let (data, hs) = m.clone().encode::<u32>(VERSION).unwrap();
    assert_eq!(data.as_slice(), include_bytes!("../vectors/systest_done.bin").as_slice(), "drat se zmenil");
    assert_eq!(hs.len(), 0);
    assert_eq!(FromSystest::decode(&data, hs, VERSION, &any).unwrap(), m);
    // Kazdy zkraceny prefix: chyba, nikdy panika.
    for cut in 0..data.len() {
        let _ = FromSystest::decode::<u32>(&data[..cut], Vec::new(), VERSION, &any);
    }
}

#[test]
fn vector_systest_error_message() {
    let m: FromSystest = FromSystest::ErrorMessage { code: -13 };
    let (data, hs) = m.clone().encode::<u32>(VERSION).unwrap();
    assert_eq!(data.as_slice(), include_bytes!("../vectors/systest_error_message.bin").as_slice(), "drat se zmenil");
    assert_eq!(hs.len(), 0);
    assert_eq!(FromSystest::decode(&data, hs, VERSION, &any).unwrap(), m);
    // Kazdy zkraceny prefix: chyba, nikdy panika.
    for cut in 0..data.len() {
        let _ = FromSystest::decode::<u32>(&data[..cut], Vec::new(), VERSION, &any);
    }
}

#[test]
fn systest_unknown_op_and_garbage() {
    assert_eq!(FromSystest::decode::<u32>(&0xffff_fff0u32.to_le_bytes(), Vec::new(), VERSION, &any).err(), Some(abi::Error::NotSupported));
    let mut x: u64 = 0x9e37_79b9_7f4a_7c15;
    for len in 0..64usize {
        let mut d = Vec::new();
        for _ in 0..len {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            d.push(x as u8);
        }
        let _ = FromSystest::decode::<u32>(&d, Vec::new(), VERSION, &any);
    }
}

