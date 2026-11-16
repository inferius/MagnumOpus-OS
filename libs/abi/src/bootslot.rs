//! Spusteny slot aktualizaci od jadra pro init (polozka bootstrapu
//! [`crate::bootstrap::kind::BOOT_SLOT`], `docs/cs/aktualizace.md`).
//!
//! Jadro ho vyplni z `BootInfo` zavadece; init podle nej loguje spusteny
//! slot, potvrzuje zkusebni start a vybira ESP pro sluzbu aktualizaci.
//!
//! Format objektu pameti (little endian, pevnych [`SIZE`] B; nove pole jen
//! na konec do rezervy se zvysenim [`VERSION`], starsi ctenar novejsi
//! verzi precte, nove pole ignoruje):
//!
//! | offset | delka | obsah |
//! |--------|-------|-------|
//! | 0      | 4     | verze ([`VERSION`]) |
//! | 4      | 4     | slot: 0 = stare rozlozeni bez slotu, 1 = a, 2 = b |
//! | 8      | 4     | priznaky ([`flags`]) |
//! | 12     | 4     | verze zavadece |
//! | 16     | 16    | jedinecny GUID oddilu ESP, ze ktereho se startovalo (nuly = neznamy) |
//! | 32     | 32    | rezerva (nuly) |

/// Velikost objektu (pevna).
pub const SIZE: usize = 64;
pub const VERSION: u32 = 1;

/// Priznaky slotu.
pub mod flags {
    /// Zkusebni start nove verze (pokus uz je odecteny ve stavu na ESP).
    pub const TRIAL: u32 = 1 << 0;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SlotInfo {
    pub version: u32,
    pub slot: u32,
    pub flags: u32,
    pub loader_version: u32,
    pub esp_part_guid: [u8; 16],
}

impl SlotInfo {
    pub fn encode(&self) -> [u8; SIZE] {
        let mut b = [0u8; SIZE];
        b[0..4].copy_from_slice(&self.version.to_le_bytes());
        b[4..8].copy_from_slice(&self.slot.to_le_bytes());
        b[8..12].copy_from_slice(&self.flags.to_le_bytes());
        b[12..16].copy_from_slice(&self.loader_version.to_le_bytes());
        b[16..32].copy_from_slice(&self.esp_part_guid);
        b
    }

    /// Rozbor; kratsi data nebo verze 0 = `None`.
    pub fn decode(b: &[u8]) -> Option<Self> {
        let u = |o: usize| Some(u32::from_le_bytes(b.get(o..o + 4)?.try_into().ok()?));
        let version = u(0)?;
        if version == 0 {
            return None;
        }
        Some(Self { version, slot: u(4)?, flags: u(8)?, loader_version: u(12)?, esp_part_guid: b.get(16..32)?.try_into().ok()? })
    }

    pub fn trial(&self) -> bool {
        self.flags & flags::TRIAL != 0
    }
}
