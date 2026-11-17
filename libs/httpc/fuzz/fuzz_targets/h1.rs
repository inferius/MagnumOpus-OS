//! Odpoved HTTP/1.1 ze site: stavovy radek, hlavicky, chunked, delka tela.
#![no_main]

mod common;

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let (req, limits) = common::request();
    let _ = httpc::h1::send(common::Stream::new(data), &req, &limits);
});
