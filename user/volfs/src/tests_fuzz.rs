//! Regrese z fuzzu (`cargo xtask fuzz volfs-*`, docs/cs/fuzz.md):
//! minimalizovane vstupy, ktere driv shodily proces media.

use crate::Volume as _;
use crate::dev::MemDisk;

fn disk(data: Vec<u8>) -> MemDisk {
    MemDisk { data, ss: 512, writes: 0 }
}

fn ntfs_image() -> Vec<u8> {
    std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/../../third_party/test-images/ntfs/testfs1")).unwrap()
}

/// Prazdne a zkracene medium NTFS: crate ntfs menil I/O chybu uvnitr
/// struktury (binrw `Backtrace`) na `unreachable!` (nalez volfs-ntfs).
#[test]
fn ntfs_short_medium_is_error_not_panic() {
    assert!(crate::ntfs::NtfsVolume::new(disk(Vec::new())).is_err());
    let img = ntfs_image();
    for len in [512, 4096, 64 * 1024, 512 * 1024] {
        if let Ok(mut v) = crate::ntfs::NtfsVolume::new(disk(img[..len].to_vec())) {
            let _ = v.list("/");
            let _ = v.read("/1000-bytes-file", 0, 1000);
        }
    }
}

/// Prazdne medium FAT a exFAT: chyba pripojeni.
#[test]
fn empty_fat_and_exfat() {
    assert!(crate::fat::FatVolume::new(disk(Vec::new()), true).is_err());
    assert!(crate::exfat::ExFatVolume::new(disk(Vec::new()), true).is_err());
    assert!(crate::exfat::ExFatVolume::new(disk(vec![0; 512]), false).is_err());
}
