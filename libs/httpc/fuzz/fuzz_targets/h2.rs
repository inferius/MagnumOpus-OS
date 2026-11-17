//! Odpoved HTTP/2 ze site: ramce, HPACK, okna, toky.
#![no_main]

mod common;

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let (req, limits) = common::request();
    let _ = httpc::h2::send(common::Stream::new(data), &req, &limits);
});
