//! FAT12/16/32 (crate fatfs pod nasi vrstvou `volfs::fat`): obraz
//! flashky, cteni stromu a zmeny.
#![no_main]

mod common;

use libfuzzer_sys::fuzz_target;
use volfs::fat::FatVolume;

fuzz_target!(|data: &[u8]| {
    if let Ok(mut v) = FatVolume::new(common::disk(data), true) {
        common::exercise(&mut v, false);
    }
    if let Ok(mut v) = FatVolume::new(common::disk(data), false) {
        common::exercise(&mut v, true);
    }
});
