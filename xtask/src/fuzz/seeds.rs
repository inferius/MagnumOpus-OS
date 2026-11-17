//! Semena fuzz cilu: male platne vstupy z nasich formatovacu
//! a testovacich obrazu (libFuzzer z nich mutuje). Male obrazy = rychle
//! behy; vetsi struktury (FAT32) si fuzzer najde zmenou poli.

use std::io::{Cursor, Write};
use std::path::Path;

use crate::Result;

const KIB: usize = 1024;

pub fn none(_: &Path) -> Result<()> {
    Ok(())
}

/// FAT s par soubory a slozkou (jmena dlouha i s diakritikou).
fn fat_image(size: usize) -> Result<Vec<u8>> {
    let mut img = vec![0u8; size];
    crate::mediadisks::fat_format(&mut img, "FUZZ")?;
    {
        let fs = fatfs::FileSystem::new(Cursor::new(&mut img[..]), fatfs::FsOptions::new())?;
        let root = fs.root_dir();
        root.create_file("a.txt")?.write_all(b"ahoj\n")?;
        root.create_file("Dlouhé jméno souboru.txt")?.write_all(&[0x5a; 3000])?;
        let d = root.create_dir("Složka")?;
        d.create_file("b.bin")?.write_all(&[1, 2, 3])?;
        d.create_dir("vnořená")?;
        drop(d);
        drop(root);
        fs.unmount()?;
    }
    Ok(img)
}

pub fn fat(dir: &Path) -> Result<()> {
    for size in [64 * KIB, 256 * KIB, 1024 * KIB] {
        std::fs::write(dir.join(format!("fat-{}k", size / KIB)), fat_image(size)?)?;
    }
    Ok(())
}

/// Maly svazek exFAT (zarovnani 4 KiB misto vychoziho 1 MiB).
fn exfat_format(size: usize) -> Result<Vec<u8>> {
    use exfat_fs::format::{Exfat, FormatVolumeOptionsBuilder};
    let opts = FormatVolumeOptionsBuilder::default()
        .pack_bitmap(false)
        .full_format(false)
        .dev_size(size as u64)
        .boundary_align(4096)
        .label(exfat_fs::Label::new(String::from("FUZZ")).ok_or("jmenovka exFAT")?)
        .bytes_per_sector(512)
        .build()
        .map_err(|e| format!("exFAT: volby formatovani: {e}"))?;
    let mut f = Exfat::try_from::<std::time::SystemTime>(opts).map_err(|e| format!("exFAT: {e:?}"))?;
    let mut c = Cursor::new(vec![0u8; size]);
    f.write::<std::time::SystemTime, _>(&mut c).map_err(|e| format!("exFAT: zapis: {e:?}"))?;
    Ok(c.into_inner())
}

pub fn exfat(dir: &Path) -> Result<()> {
    use volfs::Volume;
    let size = 1024 * KIB;
    let part = exfat_format(size)?;
    std::fs::write(dir.join("exfat-prazdny"), &part)?;
    let dev = volfs::dev::MemDisk { data: part, ss: 512, writes: 0 };
    let mut v = volfs::exfat::ExFatVolume::new(dev, false).map_err(|e| format!("exFAT: {e}"))?;
    let e = |e: volproto::Error| format!("exFAT: semeno: {e}");
    v.create("/Složka", volproto::kind::DIR, true).map_err(e)?;
    v.create("/Složka/a.txt", volproto::kind::FILE, true).map_err(e)?;
    v.write("/Složka/a.txt", 0, b"ahoj\n").map_err(e)?;
    v.create("/velky.bin", volproto::kind::FILE, true).map_err(e)?;
    v.write("/velky.bin", 0, &[0x33; 70 * KIB]).map_err(e)?;
    v.unmount().map_err(e)?;
    let part = v.device().with_dev(|d| std::mem::take(&mut d.data));
    std::fs::write(dir.join("exfat-soubory"), &part)?;
    Ok(())
}

pub fn ntfs(dir: &Path) -> Result<()> {
    let img = std::fs::read(crate::workspace_root().join("third_party/test-images/ntfs/testfs1"))?;
    std::fs::write(dir.join("ntfs-testfs1"), img)?;
    Ok(())
}

/// Odpovedi HTTP/1.1: delka tela, chunked s rozsirenim a trailerem,
/// presmerovani, telo do konce spojeni.
pub fn http1(dir: &Path) -> Result<()> {
    let seeds: [&[u8]; 4] = [
        b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\nContent-Type: text/plain\r\n\r\nahoj\n",
        b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n4;x=y\r\nahoj\r\n1\r\n\n\r\n0\r\nTrailer: a\r\n\r\n",
        b"HTTP/1.1 302 Found\r\nLocation: /b\r\nContent-Length: 0\r\n\r\n",
        b"HTTP/1.0 200 OK\r\nConnection: close\r\n\r\ntelo do konce",
    ];
    for (i, s) in seeds.iter().enumerate() {
        std::fs::write(dir.join(format!("h1-{i}")), s)?;
    }
    Ok(())
}

/// Soubory z repozitare podle pripony (nejvys `max` bajtu, `n` souboru).
fn repo_files(dir: &Path, sub: &str, ext: &str, max: u64, n: usize) -> Result<()> {
    let root = crate::workspace_root().join(sub);
    let mut found = Vec::new();
    let mut stack = vec![root];
    while let Some(d) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else { continue };
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
            } else if p.extension().is_some_and(|x| x == ext) && e.metadata().is_ok_and(|m| m.len() <= max) {
                found.push(p);
            }
        }
    }
    found.sort();
    for (i, p) in found.iter().take(n).enumerate() {
        std::fs::copy(p, dir.join(format!("{i}-{}", p.file_name().unwrap_or_default().to_string_lossy())))?;
    }
    Ok(())
}

pub fn png(dir: &Path) -> Result<()> {
    repo_files(dir, "libs/comp/tests/shots", "png", 16 * KIB as u64, 8)
}

pub fn font(dir: &Path) -> Result<()> {
    repo_files(dir, "libs/font/fonts", "ttf", 300 * KIB as u64, 2)
}

pub fn manifest(dir: &Path) -> Result<()> {
    let root = crate::workspace_root();
    let mut n = 0;
    for sub in ["user", "drivers", "third_party/wine"] {
        let mut stack = vec![root.join(sub)];
        while let Some(d) = stack.pop() {
            let Ok(rd) = std::fs::read_dir(&d) else { continue };
            for e in rd.flatten() {
                let p = e.path();
                let name = p.file_name().unwrap_or_default().to_string_lossy().into_owned();
                if p.is_dir() && name != "target" && name != "src" {
                    stack.push(p);
                } else if name.ends_with(".manifest.toml") {
                    std::fs::copy(&p, dir.join(format!("{n}-{name}")))?;
                    n += 1;
                }
            }
        }
    }
    Ok(())
}

/// Maly initfs (stejny zapis jako obraz systemu).
pub fn initfs(dir: &Path) -> Result<()> {
    let img = initfs::build(&[("init", b"\x7fELF obsah"), ("lib/ld.so", &[1u8; 300]), ("a.manifest.toml", b"[app]\nid = \"a\"\n")]);
    std::fs::write(dir.join("initfs-maly"), img)?;
    Ok(())
}

/// Programy ELF z posledniho sestaveni (`cargo xtask build`), kdyz jsou.
pub fn elf(dir: &Path) -> Result<()> {
    let base = crate::workspace_root().join("target");
    let mut n = 0;
    for (rel, name) in [
        ("x86_64-unknown-magnumopus/debug/echo", "echo-x86_64"),
        ("aarch64-unknown-magnumopus/debug/echo", "echo-aarch64"),
        ("x86_64-unknown-magnumopus/debug/ld.so", "ld-x86_64"),
    ] {
        let p = base.join("user").join(rel);
        // Jen nahravane segmenty (jako v initfs): debug binarka ma MiB ladicich dat.
        if let Ok(data) = std::fs::read(&p) {
            let small = crate::loadable_only(&data);
            if small.len() <= 4 << 20 {
                std::fs::write(dir.join(name), small)?;
                n += 1;
            }
        }
    }
    if n == 0 {
        println!("xtask: fuzz elf: bez semen (nejdriv cargo xtask build)");
    }
    Ok(())
}

pub fn x509(dir: &Path) -> Result<()> {
    repo_files(dir, "libs/tls/testdata/letsencrypt", "der", 64 * KIB as u64, 8)
}

pub fn crl(dir: &Path) -> Result<()> {
    repo_files(dir, "libs/tls/testdata/letsencrypt", "crl", 256 * KIB as u64, 4)
}

/// Maly svazek naseho FS s par soubory a slozkou (zapis knihovnou fs).
pub fn fs(dir: &Path) -> Result<()> {
    use fs::{Fs, Kind, MemDevice};
    let e = |e: fs::Error| format!("fs: semeno: {e:?}");
    let dev = Fs::format(MemDevice::new(256), &fs::FormatOptions::default()).map_err(e)?;
    std::fs::write(dir.join("fs-prazdny"), &dev.data)?;
    let mut f = Fs::mount(dev).map_err(e)?;
    f.create("/a.txt", Kind::File).map_err(e)?;
    f.write("/a.txt", 0, b"ahoj\n").map_err(e)?;
    f.create("/Složka", Kind::Dir).map_err(e)?;
    f.create("/Složka/velky.bin", Kind::File).map_err(e)?;
    f.write("/Složka/velky.bin", 0, &[0x44; 20 * KIB]).map_err(e)?;
    f.commit().map_err(e)?;
    std::fs::write(dir.join("fs-soubory"), &f.into_device().data)?;
    Ok(())
}
