//! Nase ESP pres pohled `block-bootesp` (jen oddil ESP, ze ktereho se
//! startovalo) a `libs/fatw`: stav slotu (prepis na miste), soubory slotu.

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

use blockproto::BlockClient;
use updateproto::manifest::Manifest;
use updateproto::state::{self, SIZE, Slot, SlotState};

/// Blokove zarizeni ESP pro `fatw` (sektor 0 = zacatek oddilu).
pub struct Dev(pub BlockClient);

impl fatw::Device for Dev {
    fn read(&mut self, lba: u64, buf: &mut [u8]) -> fatw::Result<()> {
        self.0.read(lba, buf).map_err(|_| fatw::Error::Io)
    }
    fn write(&mut self, lba: u64, data: &[u8]) -> fatw::Result<()> {
        self.0.write(lba, data).map_err(|_| fatw::Error::Io)
    }
    fn flush(&mut self) -> fatw::Result<()> {
        self.0.flush().map_err(|_| fatw::Error::Io)
    }
}

pub type Volume = fatw::Volume<Dev>;

pub const STATE: [&str; 2] = ["os/stav0.cfg", "os/stav1.cfg"];
/// Soubory slotu (jmena 8.3) v poradi manifestu.
pub const FILES: [&str; 2] = ["kernel.elf", "initfs.img"];
pub const MANIFEST: &str = "manifest";
pub const SIGNATURE: &str = "manifest.sig";

pub fn fat(e: fatw::Error) -> String {
    format!("oddil EFI: {e:?}")
}

pub fn path(slot: Slot, name: &str) -> String {
    format!("{}/{name}", slot.dir())
}

/// Platna kopie stavu: (index kopie, stav). Chybi-li soubory stavu
/// (stare rozlozeni), aktualizace nejde.
pub fn read_state(vol: &mut Volume) -> Result<(usize, SlotState), String> {
    let mut copies: [Option<Vec<u8>>; 2] = [None, None];
    for (c, p) in copies.iter_mut().zip(STATE) {
        *c = vol.read_file(p).map_err(fat)?;
    }
    if copies.iter().any(Option::is_none) {
        return Err(String::from("oddil EFI nema soubory stavu slotu (stare rozlozeni): je potreba preinstalace"));
    }
    state::current(copies[0].as_deref(), copies[1].as_deref())
        .ok_or_else(|| String::from("stav slotu na oddilu EFI je poskozeny (obe kopie)"))
}

/// Zapise novy stav do druhe kopie nez `current` (na miste).
pub fn write_state(vol: &mut Volume, current: usize, st: &SlotState) -> Result<(), String> {
    let data: [u8; SIZE] = st.encode().map_err(|e| format!("stav slotu: {e:?}"))?;
    let target = STATE.get(state::write_index(current)).ok_or("kopie stavu")?;
    vol.overwrite_in_place(target, &data).map_err(fat)
}

/// Manifest ulozeny ve slotu (bez overeni podpisu: jen pro vypis; slot
/// zapsal `updated` po overeni).
pub fn slot_manifest(vol: &mut Volume, slot: Slot) -> Option<Manifest> {
    let b = vol.read_file(&path(slot, MANIFEST)).ok()??;
    Manifest::parse(&b).ok()
}

/// Velikost souboru slotu (B).
pub fn slot_bytes(vol: &mut Volume, slot: Slot) -> u64 {
    FILES
        .iter()
        .chain([MANIFEST, SIGNATURE].iter())
        .filter_map(|f| vol.file_info(&path(slot, f)).ok().flatten())
        .map(|(size, _)| size as u64)
        .sum()
}

/// Smaze soubory slotu a uvolni unikle clustery.
pub fn clear_slot(vol: &mut Volume, slot: Slot) -> Result<(), String> {
    for f in FILES.iter().chain([MANIFEST, SIGNATURE].iter()) {
        vol.remove_file(&path(slot, f)).map_err(fat)?;
    }
    vol.reclaim().map_err(fat)?;
    Ok(())
}
