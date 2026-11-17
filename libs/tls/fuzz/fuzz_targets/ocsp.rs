//! Odpoved OCSP ze site k certifikatu Let's Encrypt (podpis neprojde,
//! jde o cteni struktury pred nim).
#![no_main]

use libfuzzer_sys::fuzz_target;
use tls::x509::Cert;

const LEAF: &[u8] = include_bytes!("../../testdata/letsencrypt/nts-netnod-se.der");
const ISSUER: &[u8] = include_bytes!("../../testdata/letsencrypt/yr2.der");

fuzz_target!(|data: &[u8]| {
    let (Ok(leaf), Ok(issuer)) = (Cert::parse(LEAF), Cert::parse(ISSUER)) else { return };
    let _ = tls::ocsp::check(data, &leaf, &issuer.key(), 1_800_000_000);
});
