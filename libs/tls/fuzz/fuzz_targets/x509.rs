//! Certifikat X.509 (DER) ze site: nase cteni pro kontrolu odvolani
//! (`tls::x509`), klic, rozsireni, cas.
#![no_main]

use libfuzzer_sys::fuzz_target;
use tls::x509::{Cert, Der, spki_parts};

fuzz_target!(|data: &[u8]| {
    if let Ok(c) = Cert::parse(data) {
        let _ = c.key();
        let _ = spki_parts(c.spki);
    }
    // Volny pruchod DER (vnorene struktury do hloubky 8).
    walk(data, 0);
});

fn walk(data: &[u8], depth: u32) {
    let mut d = Der::new(data);
    for _ in 0..256 {
        let Ok(t) = d.any() else { return };
        let _ = tls::x509::time(&t);
        if depth < 8 && t.tag & 0x20 != 0 {
            walk(t.value, depth + 1);
        }
    }
}
