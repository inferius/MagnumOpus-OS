//! Obrazek PNG (ikony, tapety, nahledy souboru): dekodovani vcetne
//! deflate.
#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let _ = gfx::png::decode(data);
});
