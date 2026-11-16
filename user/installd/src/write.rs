//! Provedeni instalace podle planu (`installplan::Plan`): tabulka oddilu,
//! ESP se zavadecem a systemem, souborovy system s nastavenim a prvnim
//! uctem, overeni cteni zpet. Kazdy krok hlasi prubeh.
//!
//! Poradi zapisu GPT: nejdriv zalozni tabulka a hlavicka na konci disku,
//! pak primarni na zacatku (u pridani oddilu bez sektoru 0 - ochranny MBR
//! jineho systemu zustane). Preruseni mezi nimi = primarni je stara
//! a platna, zalozni nova; disk zustane citelny.

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

use blockproto::SECTOR;
use diskguard::ESP_TYPE;
use fs::{Algo, Fs, FormatOptions, Kind, MountOptions};
use installplan::config::{self, Settings};
use installplan::proto::AccountInput;
use installplan::{GptWrite, Plan};
use libos::{Error, Result, println};

use crate::disks::{Disk, FsPart, Part};

/// Soubory systemu z ESP zive flashky: (cesta na flashce, cesta na cili).
/// Instaluje se `os/instfs.img` (jmeno 8.3 kvuli fatw) (bez vyvojoveho
/// autoprihlaseni) do slotu A (`docs/cs/aktualizace.md`).
fn files() -> [(&'static str, &'static str); 3] {
    let boot = if cfg!(target_arch = "aarch64") { "EFI/BOOT/BOOTAA64.EFI" } else { "EFI/BOOT/BOOTX64.EFI" };
    [(boot, boot), ("os/kernel.elf", "os/a/kernel.elf"), ("os/instfs.img", "os/a/initfs.img")]
}

/// Podepsany manifest instalovane verze na flashce (`xtask usb`, jen s
/// klicem aktualizaci): jde do slotu A, jeho verze je nejvyssi znama.
const MANIFEST: (&str, &str) = ("os/instfs.man", "os/instfs.sig");

/// Manifest a podpis z flashky, overene klici instalovaneho initfs
/// (`update-keys`). `None` = neni, nebo neplatny (system pak aktualizace
/// pouzije az po instalaci s klicem; nejvyssi znama verze 0).
fn slot_manifest(live: &Disk, instfs: &[u8]) -> Option<(Vec<u8>, Vec<u8>, u64)> {
    let t = live.table()?;
    let esp = t.entries().find(|e| !e.is_empty() && e.type_guid == ESP_TYPE)?;
    let mut vol = fatw::Volume::open(Part { disk: live, first: esp.first, sectors: esp.last - esp.first + 1 }).ok()?;
    let m = vol.read_file(MANIFEST.0).ok()??;
    let sig = vol.read_file(MANIFEST.1).ok()??;
    let keys = initfs::Initfs::parse(instfs).ok().and_then(|f| f.find("update-keys").map(|x| x.data.to_vec())).unwrap_or_default();
    let keys = updateproto::keys::Keys::parse(&keys).ok()?;
    match updateproto::manifest::verify(&m, &sig, &keys) {
        Ok(man) => Some((m, sig, man.version)),
        Err(e) => {
            println!("installd: manifest instalovane verze odmitnut ({e}); slot A bez manifestu");
            None
        }
    }
}

/// Volby zavadece na cilove ESP (`os/boot.cfg`, jmeno 8.3, obsah ve stylu TOML; cte loader): vychozi
/// system a zda ma loader pri prvnim startu zapsat polozku do NVRAM.
fn boot_cfg(default_magnum: bool) -> String {
    format!(
        "# Zavadec MagnumOpus (zapsal instalator)\nnvram = \"zapsat\"\nvychozi = \"{}\"\n",
        if default_magnum { "magnumopus" } else { "jiny" }
    )
}

fn now_s() -> i64 {
    libos::time::wall().map(|t| t.secs).unwrap_or(0)
}

pub struct Ctx<'a> {
    pub target: &'a Disk,
    /// Disk zive flashky (zdroj systemu).
    pub live: &'a Disk,
    pub progress: &'a mut dyn FnMut(u32, &str),
    pub qemu_kdf: bool,
}

/// Provede plan; vraci souhrn pro uzivatele.
pub fn install(cx: &mut Ctx, plan: &Plan, settings: &Settings, account: &AccountInput) -> Result<String> {
    // Zdroj nejdriv (chyba = nic se nezapsalo). Na flashce to trva
    // (zavadec, jadro, dva initfs): vlastni krok prubehu.
    (cx.progress)(0, "Čtu systém ze živého USB");
    let t0 = libos::time::now();
    let sources = read_sources(cx.live)?;
    // Otisk kazdeho souboru hned po precteni: overeni porovna zapsana data
    // s nim (zdroj se z pameti uvolni hned po zapisu).
    let sums: Vec<Sum> = sources.iter().map(|d| Sum::of(d)).collect();
    let manifest = sources.get(2).and_then(|instfs| slot_manifest(cx.live, instfs));
    let bytes: usize = sources.iter().map(Vec::len).sum();
    println!("installd: cteni zdroje {} MiB za {} ms", bytes >> 20, ms_since(t0));

    (cx.progress)(1, "Zapisuji tabulku oddílů");
    match &plan.gpt {
        GptWrite::New(e) | GptWrite::Add(e) => {
            let sectors = cx.target.sectors();
            let tail_at = sectors - (e.tail.len() / SECTOR) as u64;
            cx.target.write(tail_at, &e.tail)?;
            cx.target.client.flush()?;
            cx.target.write(e.head_lba, &e.head)?;
            cx.target.client.flush()?;
        }
        GptWrite::Keep => {}
    }

    (cx.progress)(2, "Formátuji oddíl EFI");
    let esp_sectors = plan.esp.1 - plan.esp.0 + 1;
    let mut esp = Part { disk: cx.target, first: plan.esp.0, sectors: esp_sectors };
    let mut id = [0u8; 4];
    crate::random(&mut id);
    fatw::format::format(&mut esp, esp_sectors, b"MAGNUMOS   ", plan.esp.0, u32::from_le_bytes(id)).map_err(fat_err)?;

    (cx.progress)(3, "Kopíruji zavaděč a systém");
    let t0 = libos::time::now();
    let mut vol = fatw::Volume::open(esp).map_err(fat_err)?;
    for ((_, to), data) in files().iter().zip(sources) {
        let (dir, name) = to.rsplit_once('/').unwrap_or(("", to));
        vol.write_file(dir, name, &data, fatw::Stamp::default()).map_err(fat_err)?;
    }
    vol.write_file("os", "boot.cfg", boot_cfg(settings.default_magnum).as_bytes(), fatw::Stamp::default())
        .map_err(fat_err)?;
    // Sloty aktualizaci: manifest slotu A a oba soubory stavu v plne
    // velikosti (zavadec a updated je pak jen prepisuji na miste).
    let min_version = match &manifest {
        Some((m, sig, v)) => {
            vol.write_file("os/a", "manifest", m, fatw::Stamp::default()).map_err(fat_err)?;
            vol.write_file("os/a", "manifest.sig", sig, fatw::Stamp::default()).map_err(fat_err)?;
            *v
        }
        None => 0,
    };
    let st = updateproto::state::SlotState::installed(min_version).encode().map_err(|_| Error::InvalidArgs)?;
    for name in ["stav0.cfg", "stav1.cfg"] {
        vol.write_file("os", name, &st, fatw::Stamp::default()).map_err(fat_err)?;
    }
    println!("installd: kopie na ESP za {} ms", ms_since(t0));

    let data_part = || Part { disk: cx.target, first: plan.data.0, sectors: plan.data.1 - plan.data.0 + 1 };
    let mut fs = if plan.format_data {
        (cx.progress)(4, "Vytvářím souborový systém");
        let mut uuid = [0u8; 16];
        crate::random(&mut uuid);
        let opts = FormatOptions {
            label: String::from(diskguard::OUR_LABEL),
            algo: Algo::Xxh3,
            ag_blocks: None,
            uuid: Some(uuid),
            time: fs::Timestamp::new(now_s(), 0),
        };
        let dev = Fs::format(FsPart(data_part()), &opts)?;
        Fs::mount(dev)?
    } else {
        (cx.progress)(4, "Připojuji existující souborový systém (data zůstanou)");
        Fs::mount(FsPart(data_part()))?
    };
    fs.set_time(fs::Timestamp::new(now_s(), 0));

    (cx.progress)(5, "Ukládám nastavení");
    for dir in ["/system"] {
        match fs.create(dir, Kind::Dir) {
            Ok(()) | Err(Error::AlreadyExists) => {}
            Err(e) => return Err(e),
        }
    }
    for ds in ["/system/config", "/system/log"] {
        match fs.create_dataset(ds) {
            Ok(_) | Err(Error::AlreadyExists) => {}
            Err(e) => return Err(e),
        }
    }
    let toml = settings.to_toml();
    match fs.create(config::PATH, Kind::File) {
        Ok(()) | Err(Error::AlreadyExists) => {}
        Err(e) => return Err(e),
    }
    fs.truncate(config::PATH, 0)?;
    fs.write(config::PATH, 0, toml.as_bytes())?;

    (cx.progress)(6, "Vytvářím účet");
    let created = crate::account::create_first(
        &mut fs,
        &account.name,
        &account.display,
        &account.password,
        &account.pin,
        cx.qemu_kdf,
        now_s(),
    )?;
    fs.commit()?;
    drop(fs);

    (cx.progress)(7, "Ověřuji instalaci");
    let t0 = libos::time::now();
    verify(cx, plan, &sums)?;
    println!("installd: overeni za {} ms", ms_since(t0));

    let mut s = String::from("Instalace je hotová.\n");
    match created {
        Some((uid, phrase)) => {
            s.push_str(&format!("Účet {} (číslo {uid}) je založený.\n", account.name));
            if !phrase.is_empty() {
                s.push_str(&format!("Bezpečnostní fráze: \"{phrase}\" - ukazují ji jen opravdové systémové dialogy.\n"));
            }
        }
        None => s.push_str("Účty z předchozí instalace zůstaly (nový účet se nezakládal).\n"),
    }
    s.push_str("Po restartu vyndej USB.\n");
    if plan.other_os {
        s.push_str(&format!(
            "Výchozí systém při startu: {}. Druhý vybereš v nabídce firmwaru (F12, F11 nebo Esc).\n",
            installplan::default_os_text(settings.default_magnum)
        ));
    }
    s.push_str("Secure Boot ve firmwaru musí být vypnutý.\n");
    println!("installd: instalace dokoncena na '{}'", cx.target.model);
    Ok(s)
}

fn ms_since(t0: u64) -> u64 {
    libos::time::now().saturating_sub(t0) / 1_000_000
}

/// Otisk souboru systemu: delka a XXH3-128 (odhali chybu zapisu nebo
/// cteni, ne zamerne podvrzeni - zdroj i cil jsou v rukou instalatoru).
#[derive(Clone, Copy, PartialEq, Eq)]
struct Sum {
    len: usize,
    hash: u128,
}

impl Sum {
    fn of(data: &[u8]) -> Self {
        Self { len: data.len(), hash: xxhash_rust::xxh3::xxh3_128(data) }
    }
}

fn fat_err(e: fatw::Error) -> Error {
    match e {
        fatw::Error::Io => Error::IoError,
        fatw::Error::Full => Error::NoSpace,
        fatw::Error::BadName => Error::InvalidArgs,
        fatw::Error::NotFat32 | fatw::Error::Corrupted => Error::Corrupted,
    }
}

/// ESP zive flashky: soubory systemu.
fn read_sources(live: &Disk) -> Result<Vec<Vec<u8>>> {
    let t = live.table().ok_or(Error::NotFound)?;
    let esp = t.entries().find(|e| !e.is_empty() && e.type_guid == ESP_TYPE).ok_or(Error::NotFound)?;
    let part = Part { disk: live, first: esp.first, sectors: esp.last - esp.first + 1 };
    let mut vol = fatw::Volume::open(part).map_err(fat_err)?;
    let mut out = Vec::new();
    for (from, _) in files() {
        match vol.read_file(from).map_err(fat_err)? {
            Some(d) => out.push(d),
            None => {
                println!("installd: na flashce chybi {from}");
                return Err(Error::NotFound);
            }
        }
    }
    Ok(out)
}

/// Overeni: GPT ukazuje nas oddil, soubory na ESP prectene zpet z disku
/// maji otisk zdroje, FS jde pripojit (jen pro cteni) a ma nastaveni.
fn verify(cx: &Ctx, plan: &Plan, sums: &[Sum]) -> Result<()> {
    let sectors = cx.target.sectors();
    let d = diskguard::decide(sectors, SECTOR, |lba, buf| cx.target.read(lba, buf).is_ok());
    if !d.kind.is_ours() || d.start != plan.data.0 {
        println!("installd: overeni: ochrana disku nevidi nas oddil ({:?})", d.kind);
        return Err(Error::Corrupted);
    }
    let esp = Part { disk: cx.target, first: plan.esp.0, sectors: plan.esp.1 - plan.esp.0 + 1 };
    let mut vol = fatw::Volume::open(esp).map_err(fat_err)?;
    for ((_, to), sum) in files().iter().zip(sums) {
        if vol.read_file(to).map_err(fat_err)?.map(|d| Sum::of(&d)) != Some(*sum) {
            println!("installd: overeni: {to} na ESP nesouhlasi");
            return Err(Error::Corrupted);
        }
    }
    let part = Part { disk: cx.target, first: plan.data.0, sectors: plan.data.1 - plan.data.0 + 1 };
    let mut fs = Fs::mount_with(FsPart(part), MountOptions { read_only: true, ..MountOptions::default() })?;
    fs.stat(config::PATH)?;
    Ok(())
}
