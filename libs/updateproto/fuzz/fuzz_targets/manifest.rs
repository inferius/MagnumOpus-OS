//! Rozbor manifestu, seznamu klicu a overeni podpisu (vstup ze site).
#![no_main]

use libfuzzer_sys::fuzz_target;
use updateproto::keys::{Key, Keys};
use updateproto::manifest::{Context, Manifest, verify};

fuzz_target!(|data: &[u8]| {
    // Posledni 64 B = podpis, zbytek manifest.
    let (m, sig) = data.split_at(data.len().saturating_sub(64));
    let keys = Keys(vec![Key { id: "vyvoj".into(), public: [0x11; 32] }]);
    let _ = verify(m, sig, &keys);
    if let Ok(man) = Manifest::parse(data) {
        let cx = Context { arch: "x86_64", min_version: 0, loader_version: 2, slot_free: u64::MAX, cluster: 4096 };
        let _ = man.check(&cx);
        let _ = man.needed(0);
        // Text manifestu se musi znovu rozebrat na totez.
        assert_eq!(Manifest::parse(man.to_text().as_bytes()).ok(), Some(man));
    }
    let _ = Keys::parse(data);
});
