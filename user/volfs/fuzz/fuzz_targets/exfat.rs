//! exFAT (vlastni implementace `volfs::exfat`): obraz flashky, cteni
//! stromu a zmeny.
#![no_main]

mod common;

use libfuzzer_sys::fuzz_target;
use volfs::exfat::ExFatVolume;

fuzz_target!(|data: &[u8]| {
    if let Ok(mut v) = ExFatVolume::new(common::disk(data), true) {
        common::exercise(&mut v, false);
    }
    if let Ok(mut v) = ExFatVolume::new(common::disk(data), false) {
        common::exercise(&mut v, true);
    }
});
