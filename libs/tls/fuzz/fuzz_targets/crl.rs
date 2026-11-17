//! CRL ze site (adresa z certifikatu): `tls::crl::parse_ca_only`.
#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let _ = tls::crl::parse_ca_only(data);
});
