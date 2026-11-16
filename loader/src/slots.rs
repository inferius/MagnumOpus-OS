//! Sloty A/B na ESP (`docs/cs/aktualizace.md`): vyber slotu podle stavu
//! (`\os\stav0.cfg`, `\os\stav1.cfg`, `updateproto::state`), zapis
//! spotrebovaneho pokusu **pred** nactenim a startem jadra.
//!
//! Soubory stavu vytvari instalator predem v plne velikosti; loader je jen
//! prepisuje na miste (otevreni bez vytvoreni, stejna delka), takze FAT
//! ani adresar se nemeni. Chybi-li platny stav, plati slot A (je-li),
//! jinak stare rozlozeni `\os\kernel.elf` (slot 0).

use alloc::boxed::Box;

use uefi::proto::media::file::{File, FileAttribute, FileInfo, FileMode};
use uefi::{CStr16, boot, cstr16};
use updateproto::state::{self, SIZE, Slot, SlotState};

/// Verze zavadece (`BootInfo::loader_version`, manifest `min_loader`).
pub const LOADER_VERSION: u32 = 2;
const _: () = assert!(LOADER_VERSION >= updateproto::LOADER_WITH_SLOTS);

const STATE: [&CStr16; 2] = [cstr16!("\\os\\stav0.cfg"), cstr16!("\\os\\stav1.cfg")];

/// Vybrany system ke startu.
pub struct Choice {
    pub kernel: &'static CStr16,
    pub initfs: &'static CStr16,
    /// 0 = stare rozlozeni, 1 = a, 2 = b (`BootInfo::boot_slot`).
    pub slot: u32,
    /// Zkusebni start nove verze.
    pub trial: bool,
}

fn kernel_path(s: Slot) -> &'static CStr16 {
    match s {
        Slot::A => cstr16!("\\os\\a\\kernel.elf"),
        Slot::B => cstr16!("\\os\\b\\kernel.elf"),
    }
}

fn initfs_path(s: Slot) -> &'static CStr16 {
    match s {
        Slot::A => cstr16!("\\os\\a\\initfs.img"),
        Slot::B => cstr16!("\\os\\b\\initfs.img"),
    }
}

fn of_slot(s: Slot, trial: bool) -> Choice {
    Choice { kernel: kernel_path(s), initfs: initfs_path(s), slot: s.number(), trial }
}

fn legacy() -> Choice {
    Choice { kernel: crate::KERNEL_PATH, initfs: crate::INITFS_PATH, slot: 0, trial: false }
}

/// Soubory slotu existuji a nejsou prazdne.
fn slot_ok(s: Slot) -> bool {
    let mut fs = crate::boot_fs();
    [kernel_path(s), initfs_path(s)].iter().all(|p| fs.metadata(*p).is_ok_and(|m| m.file_size() > 0))
}

/// Vyber slotu; pri zkusebnim startu nejdriv zapise odecteny pokus.
pub fn choose() -> Choice {
    // Protokol svazku se otevira vyhradne: kazde cteni zvlast a hned
    // uvolnit (slot_ok a zapis ho otviraji znovu).
    let copies = STATE.map(|p| crate::boot_fs().read(p).ok());
    let Some((idx, st)) = state::current(copies[0].as_deref(), copies[1].as_deref()) else {
        // Bez stavu: slot A z instalace, jinak stare rozlozeni.
        return if slot_ok(Slot::A) { of_slot(Slot::A, false) } else { legacy() };
    };
    let d = state::decide(&st, slot_ok);
    if let Some(w) = &d.write {
        let target = STATE[state::write_index(idx)];
        match w.encode().map_err(|_| "kodovani").and_then(|b| write_in_place(target, &b)) {
            Ok(()) => log::info!("sloty: zapsan stav gen {} ({})", w.generation, w.last),
            Err(e) => {
                // Pokus nejde odecist: zkusebni slot nespoustet (jinak by se
                // zkousel donekonecna), start potvrzeneho slotu.
                log::warn!("sloty: stav nejde zapsat ({e}), startuji potvrzeny slot {}", st.active.name());
                return of_slot(fallback(&st), false);
            }
        }
    }
    log::info!(
        "sloty: start slotu {}{} (aktivni {}, posledni udalost: {})",
        d.slot.name(),
        if d.trial { ", zkusebni" } else { "" },
        st.active.name(),
        d.write.as_ref().map_or(st.last.as_str(), |w| w.last.as_str())
    );
    of_slot(d.slot, d.trial)
}

fn fallback(st: &SlotState) -> Slot {
    if slot_ok(st.active) { st.active } else { st.active.other() }
}

/// Prepis existujiciho souboru stavu na miste (bez vytvoreni, stejna delka).
fn write_in_place(path: &CStr16, data: &[u8; SIZE]) -> Result<(), &'static str> {
    let mut sfs = boot::get_image_file_system(boot::image_handle()).map_err(|_| "svazek")?;
    let mut root = sfs.open_volume().map_err(|_| "koren svazku")?;
    let file = root.open(path, FileMode::ReadWrite, FileAttribute::empty()).map_err(|_| "soubor stavu chybi")?;
    let mut file = file.into_regular_file().ok_or("stav neni soubor")?;
    let info: Box<FileInfo> = file.get_boxed_info().map_err(|_| "informace o souboru")?;
    if info.file_size() != SIZE as u64 {
        return Err("soubor stavu ma jinou velikost");
    }
    file.set_position(0).map_err(|_| "pozice")?;
    file.write(data).map_err(|_| "zapis")?;
    file.flush().map_err(|_| "flush")?;
    Ok(())
}

/// Jedinecny GUID oddilu GPT, ze ktereho se zavadec spustil (uzel HD
/// cesty `LoadedImageDevicePath`); nuly = nezjisteno (napr. disk bez GPT).
pub fn esp_partition_guid() -> [u8; 16] {
    use uefi::proto::device_path::LoadedImageDevicePath;
    let Ok(path) = boot::open_protocol_exclusive::<LoadedImageDevicePath>(boot::image_handle()) else {
        return [0; 16];
    };
    hd_guid(path.as_bytes()).unwrap_or([0; 16])
}

/// GUID oddilu z uzlu Hard Drive (typ 4, podtyp 1, podpis typu 2 = GPT).
fn hd_guid(mut b: &[u8]) -> Option<[u8; 16]> {
    while b.len() >= 4 {
        let (ty, sub) = (*b.first()?, *b.get(1)?);
        let len = u16::from_le_bytes([*b.get(2)?, *b.get(3)?]) as usize;
        if len < 4 || len > b.len() {
            return None;
        }
        let node = b.get(..len)?;
        if ty == 4 && sub == 1 && len >= 42 && node.get(41) == Some(&2) {
            return node.get(24..40)?.try_into().ok();
        }
        if ty == 0x7f {
            return None;
        }
        b = b.get(len..)?;
    }
    None
}
