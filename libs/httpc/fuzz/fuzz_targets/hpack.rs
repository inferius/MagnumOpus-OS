//! Dekoder HPACK (blok hlavicek, Huffman, dynamicka tabulka).
#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let mut d = httpc::h2::hpack::Decoder::new(4096);
    let (a, b) = data.split_at(data.len() / 2);
    let _ = d.decode(a, 64 * 1024, 128);
    let _ = d.decode(b, 64 * 1024, 128);
    let _ = httpc::h2::hpack::huffman_decode(data);
});
