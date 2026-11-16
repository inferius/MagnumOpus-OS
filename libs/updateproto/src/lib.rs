//! Aktualizace systemu pres sit do slotu A/B na ESP (`docs/cs/aktualizace.md`).
//!
//! - [`state`]: stav slotu (dve kopie po 512 B na ESP, CRC32, `gen`),
//!   rozhodnuti zavadece. Bez zavislosti - pouziva ho i zavadec.
//! - [`manifest`]: podepsany manifest verze (text ve tvaru podmnoziny
//!   TOML), overeni podpisu Ed25519 a kontroly pred stazenim.
//! - [`keys`]: seznam verejnych klicu v initfs (`update-keys`).
//! - [`control`]: zpravy init <-> sluzba `updated`.
//!
//! Manifest a podpis prichazeji ze site: zadny `unwrap` ani indexace nad
//! daty, pevne limity ([`limits`]); fuzz cil `fuzz/`.

#![cfg_attr(not(test), no_std)]

extern crate alloc;

pub mod control;
#[cfg(feature = "verify")]
pub mod keys;
#[cfg(feature = "verify")]
pub mod manifest;
pub mod state;
#[cfg(feature = "verify")]
mod text;

#[cfg(test)]
mod tests;

/// Limity vstupu ze site a z ESP.
pub mod limits {
    /// Nejvetsi manifest (B).
    pub const MANIFEST_MAX: usize = 16 * 1024;
    /// Nejdelsi radek manifestu nebo seznamu klicu (B).
    pub const LINE_MAX: usize = 512;
    /// Nejvic souboru v manifestu.
    pub const FILES_MAX: usize = 8;
    /// Nejvic klicu v `update-keys`.
    pub const KEYS_MAX: usize = 16;
    /// Nejdelsi text (label, id klice, system, ...).
    pub const TEXT_MAX: usize = 64;
    /// Kolik mista ma jeden slot na ESP 1 GiB (`installplan::ESP_BYTES`):
    /// polovina bez zavadece, stavu a rezervy FAT (16 MiB).
    pub const SLOT_BYTES: u64 = 504 << 20;
    /// Nejvetsi soubor ve slotu; soucet souboru manifestu nejvic
    /// [`SLOT_BYTES`].
    pub const FILE_SIZE_MAX: u64 = SLOT_BYTES;
    /// Velikost podpisu Ed25519.
    pub const SIGNATURE_LEN: usize = 64;
}

/// Domenovy prefix podepsane zpravy (podpis z jineho pouziti klice tu
/// neplati).
pub const DOMAIN: &[u8] = b"MagnumOpus aktualizace v1\0";

/// Verze zavadece, ktery umi sloty (manifest `min_loader`).
pub const LOADER_WITH_SLOTS: u32 = 2;

/// Duvod odmitnuti aktualizace (hlaska pro cloveka v [`Reject::text`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reject {
    /// Manifest nebo podpis je vetsi nez limit.
    TooBig,
    /// Spatny tvar manifestu (radek, hodnota, chybejici pole).
    Syntax,
    /// Podpis nesedi (zmeneny manifest, jiny klic).
    BadSignature,
    /// Klic `key` system nezna (nebo nema zadny klic).
    UnknownKey,
    /// Neznamy `format` nebo `system`.
    Format,
    /// Manifest pro jinou architekturu.
    WrongArch,
    /// Stejna nebo starsi verze, nez je nejvyssi znama.
    OldVersion,
    /// Zavadec je starsi, nez verze vyzaduje.
    LoaderTooOld,
    /// Seznam souboru neodpovida (chybi, navic, velikost).
    Files,
    /// Na ESP neni misto pro slot.
    NoSpace,
    /// Soubor nema otisk z manifestu.
    Hash,
}

impl Reject {
    pub fn text(self) -> &'static str {
        match self {
            Reject::TooBig => "manifest nebo podpis je příliš velký",
            Reject::Syntax => "manifest má špatný tvar",
            Reject::BadSignature => "podpis manifestu nesedí",
            Reject::UnknownKey => "manifest je podepsaný klíčem, který systém nezná",
            Reject::Format => "neznámý formát manifestu",
            Reject::WrongArch => "aktualizace je pro jinou architekturu",
            Reject::OldVersion => "verze není novější než nainstalovaná",
            Reject::LoaderTooOld => "zavaděč je příliš starý, je potřeba přeinstalace",
            Reject::Files => "seznam souborů v manifestu nesedí",
            Reject::NoSpace => "na oddílu EFI není místo pro novou verzi",
            Reject::Hash => "stažený soubor nemá otisk z manifestu",
        }
    }
}

impl core::fmt::Display for Reject {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(self.text())
    }
}
