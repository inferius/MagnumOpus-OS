//! Obraz initfs (zavadec ho cte z ESP; aktualizace ho prinasi ze site).
#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let Ok(fs) = initfs::Initfs::parse(data) else { return };
    let _ = fs.len();
    for f in fs.files().take(4096) {
        let _ = f;
    }
    let _ = fs.find("init");
    let _ = fs.find("lib/ld.so");
});
