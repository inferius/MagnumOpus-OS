//! Program nebo knihovna ELF (zavadec, ld.so, launchd): hlavicky,
//! segmenty, dynamicka sekce, relokace, symboly.
#![no_main]

use elf::{ElfFile, Machine};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let _ = ElfFile::parse(data);
    for m in [Machine::X86_64, Machine::Aarch64] {
        let Ok(e) = ElfFile::parse_object(data, m) else { continue };
        let _ = e.phdr_vaddr();
        for p in e.program_headers().take(256) {
            let _ = p;
        }
        for s in e.load_segments().take(256).flatten() {
            let _ = e.segment_data(&s);
        }
        let _ = e.interp();
        if let Ok(Some(t)) = e.tls() {
            let _ = e.tls_data(&t);
        }
        let _ = e.relro();
        let Ok(Some(d)) = e.dynamic() else { continue };
        let _ = e.strtab(&d);
        for &n in d.needed().iter().take(64) {
            let _ = e.dyn_str(&d, n);
        }
        if let Ok(r) = e.relas(&d) {
            for x in r.take(4096).flatten() {
                let _ = x.value(0x10000, 0x2000);
            }
        }
        if let Ok(r) = e.relrs(&d) {
            for _ in r.take(4096) {}
        }
        if let Ok(t) = e.symbols(&d) {
            for i in 0..t.len().min(1024) {
                let _ = t.get(i);
                let _ = t.version(i);
            }
            let _ = t.lookup("malloc");
            let _ = t.lookup("_start");
        }
    }
});
