//! Manifest aplikace (`<program>.manifest.toml`, z disku nebo balicku).
#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    if let Ok(text) = core::str::from_utf8(data) {
        let _ = manifest::Manifest::parse(text);
    }
});
