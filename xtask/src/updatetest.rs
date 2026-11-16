//! Test aktualizaci od konce do konce (`cargo xtask test --only
//! aktualizace`, `docs/cs/aktualizace.md`).
//!
//! Spousteci disk jako po instalaci: GPT s nasi ESP (`MagnumOpus EFI`,
//! zavadec, slot A = verze 1, stav slotu) a nasim oddilem s FS; pomocny
//! server podava balicky (`good` = verze 2, `broken` = verze 3 s `echo`
//! misto `accountd`,
//! `badsig`, `old`, `badhash`). Klic je docasny (jen tento beh). Starty
//! nad stejnym diskem (sada `aktualizace`, `user/init/src/tests/update.rs`):
//!
//! 1. slot a: podvrzene balicky odmitnuty, verze 2 do slotu b,
//! 2. slot b zkusebne: init potvrdi start sam podle zdravi sluzeb
//!    (vychozi lhuta 30 s), nefunkcni verze 3 do slotu a,
//! 3. - 5. verze 3: accountd nenabehne, start se nepotvrdi (lhuta 10 s),
//! 6. zavadec se vratil na slot b; overi se i na hostiteli (stav na ESP),
//! 7. stejny disk na virtio-blk: `updated` hlasi srozumitelnou chybu.

use std::path::{Path, PathBuf};

use diskguard::gpt::{self, NewPartition};
use updateproto::state::{Slot, SlotState};

use crate::{Options, Result, build, qemu, target_dir, update};

/// Velikost ESP (jako instalator).
const ESP_MIB: u64 = installplan::ESP_BYTES >> 20;
const MIB: u64 = 1 << 20;

/// FAT32 nad casti obrazu v pameti.
struct Mem<'a>(&'a mut [u8]);

impl fatw::Device for Mem<'_> {
    fn read(&mut self, lba: u64, buf: &mut [u8]) -> fatw::Result<()> {
        let o = lba as usize * fatw::SECTOR;
        buf.copy_from_slice(self.0.get(o..o + buf.len()).ok_or(fatw::Error::Io)?);
        Ok(())
    }
    fn write(&mut self, lba: u64, data: &[u8]) -> fatw::Result<()> {
        let o = lba as usize * fatw::SECTOR;
        self.0.get_mut(o..o + data.len()).ok_or(fatw::Error::Io)?.copy_from_slice(data);
        Ok(())
    }
    fn flush(&mut self) -> fatw::Result<()> {
        Ok(())
    }
}

fn fat<E: std::fmt::Debug>(e: E) -> String {
    format!("ESP testu aktualizaci: {e:?}")
}

pub fn run(opts: &mut Options) -> Result<()> {
    let pid = std::process::id();
    let key = target_dir().join(format!("update-test-key-{pid}"));
    let root = target_dir().join(format!("update-test-{pid}"));
    let disk = target_dir().join(format!("update-test-{}-{pid}.img", opts.arch.name));
    let r = run_in(opts, &key, &root, &disk);
    if std::env::var_os("OS_KEEP_DATA").is_some() {
        eprintln!("xtask: disk testu aktualizaci zustava v {}", disk.display());
    } else {
        let _ = std::fs::remove_file(&disk);
    }
    let _ = std::fs::remove_file(&key);
    let _ = std::fs::remove_dir_all(&root);
    r
}

fn run_in(opts: &mut Options, key: &Path, root: &Path, disk: &Path) -> Result<()> {
    // Docasny klic jen pro tento beh (verejna cast jde do initfs).
    let mut secret = [0u8; 32];
    ring::rand::SecureRandom::fill(&ring::rand::SystemRandom::new(), &mut secret).map_err(|_| "nahodna data")?;
    let hex: String = secret.iter().map(|b| format!("{b:02x}")).collect();
    std::fs::write(key, format!("secret = \"{hex}\"\n"))?;
    // SAFETY: xtask v tuto chvili nespousti zadna vlakna, ktera by cetla
    // prostredi (server aktualizaci startuje az pozdeji).
    unsafe { std::env::set_var("MO_UPDATE_KEY", key) };
    let listener = std::net::TcpListener::bind("127.0.0.1:0")?;
    let port = listener.local_addr()?.port();
    let saved = std::mem::take(&mut opts.extra_initfs);
    opts.extra_initfs = saved.iter().filter(|(n, _)| n != "test-filter").cloned().collect();
    opts.extra_initfs.push((String::from("test-filter"), b"suites = aktualizace\nrepeat = 1\n".to_vec()));
    opts.extra_initfs.push((String::from("update-test"), format!("port = {port}\n").into_bytes()));
    let r = (|| -> Result<()> {
        let arch = opts.arch.name;
        // Verze 1 (na disku) a 2 (balicek): lisi se jen znackou v initfs.
        opts.extra_initfs.push((String::from("update-marker"), b"1".to_vec()));
        let a1 = build(opts)?;
        let kernel = std::fs::read(&a1.kernel)?;
        let initfs1 = std::fs::read(&a1.initfs)?;
        let loader = std::fs::read(&a1.loader)?;
        opts.extra_initfs.retain(|(n, _)| n != "update-marker");
        opts.extra_initfs.push((String::from("update-marker"), b"2".to_vec()));
        let a2 = build(opts)?;
        let initfs2 = std::fs::read(&a2.initfs)?;
        // Verze 3: `accountd` nahrazen programem `echo` (na konfiguraci
        // neodpovi, zakladni sluzba nenabehne), kratsi lhuta zdravi.
        let parsed = initfs::Initfs::parse(&initfs2).map_err(|e| format!("initfs: {e:?}"))?;
        let echo = parsed.files().find(|f| f.name == "echo").ok_or("initfs bez echo")?.data;
        let test3 = format!("port = {port}\nzdravi = 10\n");
        let files: Vec<(&str, &[u8])> = parsed
            .files()
            .map(|f| match f.name {
                "accountd" => (f.name, echo),
                "update-marker" => (f.name, &b"3"[..]),
                "update-test" => (f.name, test3.as_bytes()),
                _ => (f.name, f.data),
            })
            .collect();
        let initfs3 = initfs::build(&files);
        let v1 = update::build_version();
        let pkg = |name: &str| root.join(name).join(arch);
        let m2 = update::manifest_for(arch, v1 + 10, &kernel, &initfs2)?;
        update::write_package(&pkg("good"), &m2, &kernel, &initfs2)?;
        let m3 = update::manifest_for(arch, v1 + 20, &kernel, &initfs3)?;
        update::write_package(&pkg("broken"), &m3, &kernel, &initfs3)?;
        // Podvrzeny podpis (spravne soubory a manifest).
        update::write_package(&pkg("badsig"), &m2, &kernel, &initfs2)?;
        std::fs::write(pkg("badsig").join("manifest.sig"), [0u8; 64])?;
        // Starsi verze (stejna jako na disku), spravne podepsana.
        let m_old = update::manifest_for(arch, v1, &kernel, &initfs2)?;
        update::write_package(&pkg("old"), &m_old, &kernel, &initfs2)?;
        // Spravne podepsany manifest, ale jiny obsah initfs (stejna delka).
        let m4 = update::manifest_for(arch, v1 + 30, &kernel, &initfs2)?;
        let mut changed = initfs2.clone();
        if let Some(b) = changed.last_mut() {
            *b ^= 0xff;
        }
        update::write_package(&pkg("badhash"), &m4, &kernel, &changed)?;
        // Spousteci disk se slotem A = verze 1.
        let m1 = update::manifest_for(arch, v1, &kernel, &initfs1)?;
        make_disk(disk, opts, &loader, &kernel, &initfs1, &m1)?;
        let srv_root = root.to_path_buf();
        std::thread::spawn(move || {
            let _ = update::serve(listener, srv_root);
        });
        // Spousteci disk na NVMe (virtio-blk pohled na ESP nenabizi).
        opts.boot_nvme = true;
        let r = boots(opts, disk, &a1);
        opts.boot_nvme = false;
        r?;
        verify(disk)
    })();
    opts.extra_initfs = saved;
    r?;
    println!("xtask: aktualizace od konce do konce prosly (verze 2 nainstalovana a potvrzena, podvrzene odmitnuty, navrat po 3 neuspesnych startech)");
    Ok(())
}

fn boots(opts: &mut Options, disk: &Path, a: &crate::Artifacts) -> Result<()> {
    let start = |n: u32, opts: &Options| {
        println!("xtask: test aktualizaci: start {n}");
        qemu::run(disk, a, opts)
    };
    start(1, opts).map_err(|e| format!("start 1 (slot a, instalace verze 2): {e}"))?;
    start(2, opts).map_err(|e| format!("start 2 (slot b zkusebne, potvrzeni): {e}"))?;
    for n in 3..=5 {
        start(n, opts).map_err(|e| format!("start {n} (verze 3 se nesmi potvrdit): {e}"))?;
    }
    start(6, opts).map_err(|e| format!("start 6 (navrat na slot b): {e}"))?;
    // Stejny disk na virtio-blk: ESP pohled neni, chyba musi rict proc.
    opts.boot_nvme = false;
    start(7, opts).map_err(|e| format!("start 7 (virtio-blk, hlaska bez ESP): {e}"))?;
    Ok(())
}

/// GPT: nase ESP se zavadecem a slotem A, nas oddil s FS (jako instalator).
fn make_disk(path: &Path, opts: &Options, loader: &[u8], kernel: &[u8], initfs: &[u8], m1: &updateproto::manifest::Manifest) -> Result<()> {
    let fs_img = target_dir().join(format!("update-test-fs-{}.img", std::process::id()));
    let fs_path: PathBuf = crate::datadisk::create_with(&fs_img, None)?;
    let fs_bytes = std::fs::read(&fs_path)?;
    let _ = std::fs::remove_file(&fs_path);
    let ss = fatw::SECTOR;
    let esp_first = MIB / ss as u64;
    let esp_sectors = ESP_MIB * MIB / ss as u64;
    let fs_first = esp_first + esp_sectors;
    let fs_sectors = fs_bytes.len() as u64 / ss as u64;
    let total = (fs_first + fs_sectors) * ss as u64 + MIB;
    let mut d = vec![0u8; total as usize];
    let parts = [
        NewPartition { type_guid: diskguard::ESP_TYPE, guid: [0xE5; 16], first: esp_first, last: esp_first + esp_sectors - 1, attrs: 0, name: diskguard::install::OUR_ESP_LABEL },
        NewPartition { type_guid: diskguard::OUR_TYPE, guid: [0x0A; 16], first: fs_first, last: fs_first + fs_sectors - 1, attrs: 0, name: diskguard::OUR_LABEL },
    ];
    gpt::write(&mut d, ss, [0x42; 16], &parts).map_err(fat)?;
    let at = fs_first as usize * ss;
    d[at..at + fs_bytes.len()].copy_from_slice(&fs_bytes);
    {
        let esp = &mut d[esp_first as usize * ss..(esp_first + esp_sectors) as usize * ss];
        fatw::format::format(&mut Mem(esp), esp_sectors, b"MAGNUMOS   ", esp_first, 0x1234_5678).map_err(fat)?;
        let mut v = fatw::Volume::open(Mem(esp)).map_err(fat)?;
        let t = fatw::Stamp::default();
        let (dir, name) = opts.arch.boot_file.rsplit_once('/').ok_or("boot_file")?;
        v.write_file(dir, name, loader, t).map_err(fat)?;
        v.write_file("os/a", "kernel.elf", kernel, t).map_err(fat)?;
        v.write_file("os/a", "initfs.img", initfs, t).map_err(fat)?;
        let (text, sig) = update::signed(m1)?;
        v.write_file("os/a", "manifest", text.as_bytes(), t).map_err(fat)?;
        v.write_file("os/a", "manifest.sig", &sig, t).map_err(fat)?;
        let st = SlotState::installed(m1.version).encode().map_err(fat)?;
        v.write_file("os", "stav0.cfg", &st, t).map_err(fat)?;
        v.write_file("os", "stav1.cfg", &st, t).map_err(fat)?;
    }
    std::fs::write(path, &d)?;
    Ok(())
}

/// Stav na ESP po poslednim startu (na hostiteli): aktivni b, navrat
/// zapsany zavadecem, soubory stavu porad 512 B v puvodnich clusterech.
fn verify(path: &Path) -> Result<()> {
    let mut d = std::fs::read(path)?;
    let t = gpt::read_table((d.len() / fatw::SECTOR) as u64, fatw::SECTOR, &mut |lba, buf| {
        let o = lba as usize * fatw::SECTOR;
        d.get(o..o + buf.len()).map(|s| buf.copy_from_slice(s)).is_some()
    });
    let gpt::Read::Table(t) = t else { return Err("disk testu aktualizaci bez GPT".into()) };
    let e = t.entries().find(|e| e.type_guid == diskguard::ESP_TYPE).ok_or("ESP")?;
    let esp = &mut d[e.first as usize * fatw::SECTOR..(e.last as usize + 1) * fatw::SECTOR];
    let mut v = fatw::Volume::open(Mem(esp)).map_err(fat)?;
    let c0 = v.read_file("os/stav0.cfg").map_err(fat)?;
    let c1 = v.read_file("os/stav1.cfg").map_err(fat)?;
    let (_, st) = updateproto::state::current(c0.as_deref(), c1.as_deref()).ok_or("stav slotu na ESP je poskozeny")?;
    if st.active != Slot::B || st.trial.is_some() || st.last != "navrat b" {
        return Err(format!("stav slotu po testu: {st:?} (cekano aktivni b, navrat b)").into());
    }
    for p in ["os/stav0.cfg", "os/stav1.cfg"] {
        let (size, _) = v.file_info(p).map_err(fat)?.ok_or("soubor stavu chybi")?;
        if size != updateproto::state::SIZE as u32 {
            return Err(format!("{p}: velikost {size}").into());
        }
    }
    println!("xtask: stav slotu na ESP: aktivni b, posledni udalost '{}', gen {}", st.last, st.generation);
    Ok(())
}
