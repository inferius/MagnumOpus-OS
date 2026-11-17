//! Uloziste: misto na systemovem svazku (klice jen pro cteni) a ukon
//! `media.eject` (odpojit vymenitelne medium).
//!
//! Ukony sluzby jsou pevna tabulka ([`actions`]); argument se overi proti
//! zivemu seznamu (`targets` = pripojena media). Odpojeni pouzije stejnou
//! operaci fsd jako Soubory (`FsClient::media_remove`, jedna implementace):
//! init ji vola svou relaci az po kontrole, ze relace kanalu je mistni
//! relace s plochou (media v `/media` vidi kazda mistni relace, Soubory
//! je take smi odpojit).

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

use fsproto::FsClient;
use fsproto::v2::MediaEntry;
use libos::{Error, println};
use settingsproto::{ActionInfo, ChoiceOpt, Failure, KeyInfo, Kind, Scope, SettingsError, Value};

pub const TOTAL: &str = "storage.system.total";
pub const FREE: &str = "storage.system.free";
pub const EJECT: &str = "media.eject";

fn fs() -> Option<&'static FsClient> {
    crate::system::devices().and_then(|d| d.fs.as_ref())
}

/// Velikost pro cloveka (`12,4 GB`).
pub fn size(bytes: u64) -> String {
    let gb = bytes as f64 / 1e9;
    if gb >= 10.0 {
        format!("{:.0} GB", gb)
    } else if gb >= 1.0 {
        format!("{:.1} GB", gb).replace('.', ",")
    } else {
        format!("{} MB", bytes / 1_000_000)
    }
}

/// (celkem, volno) systemoveho svazku v bajtech.
fn space() -> Option<(u64, u64)> {
    let i = fs()?.info().ok()?;
    let b = i.block_size as u64;
    Some((i.block_count * b, i.free_blocks * b))
}

pub fn list() -> Vec<KeyInfo> {
    if space().is_none() {
        return Vec::new();
    }
    let key = |key: &str, label: &str| KeyInfo {
        key: String::from(key),
        label: String::from(label),
        scope: Scope::System,
        writable: false,
        kind: Kind::Int { min: 0, max: i64::MAX, step: 1 },
    };
    alloc::vec![key(TOTAL, "Systémový disk: velikost (B)"), key(FREE, "Systémový disk: volno (B)")]
}

pub fn get(key: &str) -> Option<Result<Value, Failure>> {
    let pick = match key {
        TOTAL => |s: (u64, u64)| s.0,
        FREE => |s: (u64, u64)| s.1,
        _ => return None,
    };
    Some(space().map(|s| Value::Int { v: pick(s).min(i64::MAX as u64) as i64 }).ok_or(Failure::System(Error::NotFound)))
}

/// Pripojena media (bez tech, co se prave odpojuji).
fn media() -> Vec<MediaEntry> {
    fs().and_then(|f| f.media_list().ok()).unwrap_or_default()
}

/// Popis media pro cloveka (`exFAT, volno 12,4 GB z 29,8 GB`); jmeno je
/// id cile (titulek radku).
fn describe(m: &MediaEntry) -> String {
    let fs = match m.fs.as_str() {
        "exfat" => "exFAT",
        "ntfs" => "NTFS",
        "fat" => "FAT",
        other => other,
    };
    let ro = if m.read_only { ", jen pro čtení" } else { "" };
    format!("{fs}, volno {} z {}{ro}", size(m.free_bytes), size(m.total_bytes))
}

/// Tabulka ukonu sluzby (pevna; `targets` = platne argumenty ted).
pub fn actions() -> Vec<ActionInfo> {
    let targets = media().iter().take(settingsproto::MAX_CHOICES as usize).map(|m| ChoiceOpt { id: m.name.clone(), label: describe(m) }).collect();
    alloc::vec![ActionInfo { id: String::from(EJECT), label: String::from("Odpojit médium"), targets }]
}

/// Provede ukon za relaci `session`.
pub fn invoke(session: u64, action: &str, target: &str) -> Result<(), Failure> {
    if action != EJECT {
        return Err(SettingsError::UnknownAction.into());
    }
    // Opravneni ukonu: mistni relace s plochou (vidi `/media`); vzdalena
    // relace ani neznama relace ne.
    if crate::session::uid(session).is_none() && !test_session(session) {
        return Err(SettingsError::Refused.into());
    }
    if !media().iter().any(|m| m.name == target) {
        return Err(SettingsError::BadValue.into());
    }
    let fs = fs().ok_or(Failure::System(Error::ServiceUnavailable))?;
    fs.media_remove(target).map_err(|e| match e {
        Error::NotFound => Failure::Settings(SettingsError::BadValue),
        Error::Locked | Error::BadState => Failure::Settings(SettingsError::InUse),
        e => Failure::System(e),
    })?;
    println!("init: nastaveni: medium {target} odpojeno (relace {session})");
    super::keys_changed();
    Ok(())
}

/// (Testy) Relace testu sluzby nastaveni (neni v seznamu relaci initu).
#[cfg(feature = "tests")]
fn test_session(session: u64) -> bool {
    super::is_test_session(session)
}

#[cfg(not(feature = "tests"))]
fn test_session(_: u64) -> bool {
    false
}
