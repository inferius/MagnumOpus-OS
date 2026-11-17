//! NTFS jen pro cteni (crate ntfs pod nasi vrstvou `volfs::ntfs`):
//! pripojeni, strom, cteni souboru.
#![no_main]

mod common;

use libfuzzer_sys::fuzz_target;
use volfs::ntfs::NtfsVolume;

fuzz_target!(|data: &[u8]| {
    if let Ok(mut v) = NtfsVolume::new(common::disk(data)) {
        common::exercise(&mut v, false);
    }
});
