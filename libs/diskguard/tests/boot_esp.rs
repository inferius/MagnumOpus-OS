//! Pohled na nasi ESP pro aktualizace (`diskguard::boot_esp`).

use diskguard::gpt::{self, NewPartition};
use diskguard::install::OUR_ESP_LABEL;
use diskguard::{ESP_TYPE, Kind, OUR_LABEL, OUR_TYPE, SECTOR, boot_esp, guid};

const DISK_SECTORS: u64 = 8192;
/// Typ "Microsoft basic data" (cizi data).
const BASIC: diskguard::Guid = guid(0xEBD0_A0A2, 0xB9E5, 0x4433, [0x87, 0xC0, 0x68, 0xB6, 0xB7, 0x26, 0x99, 0xC7]);

fn part(type_guid: diskguard::Guid, first: u64, last: u64, name: &str) -> NewPartition<'_> {
    NewPartition { type_guid, guid: [first as u8; 16], first, last, attrs: 0, name }
}

fn disk(parts: &[NewPartition]) -> Vec<u8> {
    let mut d = vec![0u8; DISK_SECTORS as usize * SECTOR];
    gpt::write(&mut d, SECTOR, [7; 16], parts).unwrap();
    d
}

fn view(d: &[u8]) -> Option<(diskguard::Decision, diskguard::Guid)> {
    boot_esp(DISK_SECTORS, SECTOR, |lba, buf| {
        let o = lba as usize * SECTOR;
        match d.get(o..o + buf.len()) {
            Some(s) => {
                buf.copy_from_slice(s);
                true
            }
            None => false,
        }
    })
}

#[test]
fn nase_esp_na_nasem_disku() {
    let d = disk(&[part(ESP_TYPE, 40, 2047, OUR_ESP_LABEL), part(OUR_TYPE, 2048, 8000, OUR_LABEL)]);
    let (v, g) = view(&d).expect("nase ESP");
    assert_eq!(v.kind, Kind::BootEsp { index: 0 });
    assert_eq!((v.start, v.sectors), (40, 2008));
    assert!(v.writable);
    assert_eq!(g, [40u8; 16], "jedinecny GUID oddilu pro vyber podle BootInfo");
}

#[test]
fn cizi_esp_nikdy() {
    // ESP Windows (jine jmeno) vedle nasi instalace: jen nase.
    let d = disk(&[
        part(ESP_TYPE, 40, 1023, "EFI system partition"),
        part(ESP_TYPE, 1024, 2047, OUR_ESP_LABEL),
        part(OUR_TYPE, 2048, 8000, OUR_LABEL),
    ]);
    assert_eq!(view(&d).unwrap().0.start, 1024);
    // Disk bez naseho oddilu (cizi, jen ESP s nasim jmenem): nic.
    let d = disk(&[part(ESP_TYPE, 40, 2047, OUR_ESP_LABEL), part(BASIC, 2048, 8000, "data")]);
    assert!(view(&d).is_none());
    // Jen cizi ESP: nic.
    let d = disk(&[part(ESP_TYPE, 40, 2047, "EFI system partition"), part(OUR_TYPE, 2048, 8000, OUR_LABEL)]);
    assert!(view(&d).is_none());
    // Spravne jmeno, spatny typ: nic.
    let d = disk(&[part(BASIC, 40, 2047, OUR_ESP_LABEL), part(OUR_TYPE, 2048, 8000, OUR_LABEL)]);
    assert!(view(&d).is_none());
}

#[test]
fn nejednoznacne_nebo_prekryte_nic() {
    let d = disk(&[
        part(ESP_TYPE, 40, 1023, OUR_ESP_LABEL),
        part(ESP_TYPE, 1024, 2047, OUR_ESP_LABEL),
        part(OUR_TYPE, 2048, 8000, OUR_LABEL),
    ]);
    assert!(view(&d).is_none(), "dve nase ESP");
    let d = disk(&[part(ESP_TYPE, 40, 3000, OUR_ESP_LABEL), part(OUR_TYPE, 2048, 8000, OUR_LABEL)]);
    assert!(view(&d).is_none(), "prekryv s nasim oddilem");
}
