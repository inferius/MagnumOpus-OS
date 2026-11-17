//! Regrese z fuzzu (`cargo xtask fuzz tls-*`, docs/cs/fuzz.md).

use crate::x509::{Cert, Tlv, tag, time};

/// Cas s vicebajtovym znakem UTF-8 na miste cislice: rez podle bajtu
/// panikaril (certifikat i CRL ze site shodily klienta TLS).
#[test]
fn time_with_multibyte_char_is_error() {
    let utc = "0\u{43c}010100000Z";
    assert_eq!(utc.len() - 1, 12);
    assert!(time(&Tlv { tag: tag::UTC_TIME, value: utc.as_bytes(), raw: &[] }).is_err());
    // Ctrnact bajtu i s dvoubajtovym znakem uvnitr roku.
    let gen_ = "20\u{1ac}01010000Z";
    assert!(time(&Tlv { tag: tag::GENERALIZED_TIME, value: gen_.as_bytes(), raw: &[] }).is_err());
    assert_eq!(time(&Tlv { tag: tag::UTC_TIME, value: b"700101000000Z", raw: &[] }), Ok(0));
}

/// Cele vstupy, ktere fuzzer nasel.
#[test]
fn fuzz_inputs_do_not_panic() {
    let _ = Cert::parse(include_bytes!("../../testdata/fuzz/x509-time-utf8.der"));
    let _ = crate::crl::parse_ca_only(include_bytes!("../../testdata/fuzz/crl-time-utf8.der"));
}
