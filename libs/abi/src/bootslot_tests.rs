//! Udaje o spustenem slotu (`bootslot`).

use crate::bootslot::{SIZE, SlotInfo, VERSION, flags};

#[test]
fn slot_tam_a_zpet_a_rozsireni() {
    let s = SlotInfo { version: VERSION, slot: 2, flags: flags::TRIAL, loader_version: 2, esp_part_guid: [9; 16] };
    let b = s.encode();
    assert_eq!(b.len(), SIZE);
    assert_eq!(SlotInfo::decode(&b), Some(s));
    assert!(s.trial());
    // Novejsi verze s polem v rezerve: starsi ctenar ho ignoruje.
    let mut newer = b;
    newer[0..4].copy_from_slice(&2u32.to_le_bytes());
    newer[40] = 7;
    assert_eq!(SlotInfo::decode(&newer).map(|x| x.slot), Some(2));
    assert_eq!(SlotInfo::decode(&b[..20]), None);
    assert_eq!(SlotInfo::decode(&[0u8; SIZE]), None);
}
