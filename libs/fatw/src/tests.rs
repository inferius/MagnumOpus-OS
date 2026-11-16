//! Testy zapisu FAT32: vysledek cte crate `fatfs` (nezavisla implementace).

use std::io::{Cursor, Read, Write};

use super::*;

struct Mem(Vec<u8>);

impl Device for Mem {
    fn read(&mut self, lba: u64, buf: &mut [u8]) -> Result<()> {
        let o = lba as usize * SECTOR;
        buf.copy_from_slice(self.0.get(o..o + buf.len()).ok_or(Error::Io)?);
        Ok(())
    }
    fn write(&mut self, lba: u64, data: &[u8]) -> Result<()> {
        let o = lba as usize * SECTOR;
        self.0.get_mut(o..o + data.len()).ok_or(Error::Io)?.copy_from_slice(data);
        Ok(())
    }
    fn flush(&mut self) -> Result<()> {
        Ok(())
    }
}

/// FAT32 64 MiB s cizim souborem v korenu.
fn image() -> Vec<u8> {
    let mut img = vec![0u8; 64 << 20];
    let opts = fatfs::FormatVolumeOptions::new().fat_type(fatfs::FatType::Fat32).volume_label(*b"MO-LOGY    ");
    fatfs::format_volume(Cursor::new(&mut img[..]), opts).unwrap();
    {
        let fs = fatfs::FileSystem::new(Cursor::new(&mut img[..]), fatfs::FsOptions::new()).unwrap();
        let mut f = fs.root_dir().create_file("cizi.txt").unwrap();
        f.write_all(b"cizi data").unwrap();
    }
    img
}

fn read(img: &mut [u8], path: &str) -> Vec<u8> {
    let fs = fatfs::FileSystem::new(Cursor::new(img), fatfs::FsOptions::new()).unwrap();
    let mut f = fs.root_dir().open_file(path).unwrap();
    let mut v = Vec::new();
    f.read_to_end(&mut v).unwrap();
    v
}

#[test]
fn names() {
    assert_eq!(&short_name("boot42.log").unwrap(), b"BOOT42  LOG");
    assert_eq!(&short_name("MAGNUMOS").unwrap(), b"MAGNUMOS   ");
    assert!(short_name("prilisdlouhe.txt").is_err());
    assert!(short_name("a b.txt").is_err());
    assert!(short_name("x.toolong").is_err());
}

#[test]
fn create_overwrite_and_keep_foreign() {
    let t = Stamp::new(2026, 11, 8, 12, 30, 10);
    let mut v = Volume::open(Mem(image())).unwrap();
    let big: Vec<u8> = (0..200_000u32).map(|i| (i % 251) as u8).collect();
    v.write_file("MAGNUMOS", "REPORT.TXT", &big, t).unwrap();
    v.write_file("MAGNUMOS", "BOOT1.LOG", b"log 1\n", t).unwrap();
    // Prepis kratsim obsahem (stary retez se uvolni).
    v.write_file("MAGNUMOS", "REPORT.TXT", b"kratsi", t).unwrap();
    v.write_file("MAGNUMOS", "EMPTY.TXT", b"", t).unwrap();
    let mut img = v.into_device().0;
    assert_eq!(read(&mut img, "MAGNUMOS/REPORT.TXT"), b"kratsi");
    assert_eq!(read(&mut img, "MAGNUMOS/BOOT1.LOG"), b"log 1\n");
    assert_eq!(read(&mut img, "MAGNUMOS/EMPTY.TXT"), b"");
    assert_eq!(read(&mut img, "cizi.txt"), b"cizi data");
    // Uvolnene misto: fatfs spocita volne clustery a zadny nechybi navic.
    let fs = fatfs::FileSystem::new(Cursor::new(&mut img[..]), fatfs::FsOptions::new()).unwrap();
    let st = fs.stats().unwrap();
    // Obsazeno: koren, cizi soubor, slozka, 2 male soubory = 5 clusteru.
    assert_eq!(st.total_clusters() - st.free_clusters(), 5);
}

#[test]
fn many_files_extend_directory() {
    let t = Stamp::default();
    let mut v = Volume::open(Mem(image())).unwrap();
    for i in 0..300 {
        v.write_file("MAGNUMOS", &format!("F{i}.TXT"), format!("soubor {i}").as_bytes(), t).unwrap();
    }
    let mut img = v.into_device().0;
    for i in [0, 150, 299] {
        assert_eq!(read(&mut img, &format!("MAGNUMOS/F{i}.TXT")), format!("soubor {i}").as_bytes());
    }
}

#[test]
fn rejects_non_fat32() {
    assert_eq!(Volume::open(Mem(vec![0u8; 1 << 20])).err(), Some(Error::NotFat32));
}

#[test]
fn format_nested_and_read_back() {
    let mut dev = Mem(vec![0u8; 128 << 20]);
    super::format::format(&mut dev, (128 << 20) / 512, b"MAGNUMOPUS ", 2048, 0x1234_5678).unwrap();
    // fatfs nas FAT32 precte a zapise do nej.
    {
        let fs = fatfs::FileSystem::new(Cursor::new(&mut dev.0[..]), fatfs::FsOptions::new()).unwrap();
        assert_eq!(fs.fat_type(), fatfs::FatType::Fat32);
        let mut f = fs.root_dir().create_file("ZFATFS.TXT").unwrap();
        f.write_all(b"od fatfs").unwrap();
    }
    let t = Stamp::default();
    let mut v = Volume::open(dev).unwrap();
    let kernel: Vec<u8> = (0..300_000u32).map(|i| (i % 253) as u8).collect();
    v.write_file("EFI/BOOT", "BOOTX64.EFI", b"zavadec", t).unwrap();
    v.write_file("os", "kernel.elf", &kernel, t).unwrap();
    assert_eq!(v.read_file("EFI/BOOT/BOOTX64.EFI").unwrap().as_deref(), Some(&b"zavadec"[..]));
    assert_eq!(v.read_file("os/kernel.elf").unwrap(), Some(kernel.clone()));
    assert_eq!(v.read_file("ZFATFS.TXT").unwrap().as_deref(), Some(&b"od fatfs"[..]));
    assert_eq!(v.read_file("os/chybi.txt").unwrap(), None);
    assert_eq!(v.read_file("nic/x.txt").unwrap(), None);
    let mut img = v.into_device().0;
    assert_eq!(read(&mut img, "EFI/BOOT/BOOTX64.EFI"), b"zavadec");
    assert_eq!(read(&mut img, "os/kernel.elf"), kernel);
    // Prilis maly oddil pro FAT32.
    let mut small = Mem(vec![0u8; 16 << 20]);
    assert_eq!(super::format::format(&mut small, (16 << 20) / 512, b"X          ", 0, 1).err(), Some(Error::NotFat32));
}

/// Zarizeni s pocitadlem operaci (velky soubor nesmi cist a zapisovat
/// FAT po jednom clusteru).
struct Counted(Mem, usize);

impl Device for Counted {
    fn read(&mut self, lba: u64, buf: &mut [u8]) -> Result<()> {
        self.1 += 1;
        self.0.read(lba, buf)
    }
    fn write(&mut self, lba: u64, data: &[u8]) -> Result<()> {
        self.1 += 1;
        self.0.write(lba, data)
    }
    fn flush(&mut self) -> Result<()> {
        Ok(())
    }
}

#[test]
fn big_file_in_runs_and_overwrite() {
    let mut dev = Mem(vec![0u8; 128 << 20]);
    super::format::format(&mut dev, (128 << 20) / 512, b"MAGNUMOPUS ", 0, 7).unwrap();
    let t = Stamp::default();
    let mut v = Volume::open(Counted(dev, 0)).unwrap();
    // 3 MiB + kus: retez pres nekolik sektoru FAT a vic behu.
    let big: Vec<u8> = (0..3 * 1024 * 1024 + 1234u32).map(|i| (i * 7 % 251) as u8).collect();
    v.write_file("os", "initfs.img", b"stary", t).unwrap();
    v.dev.1 = 0;
    v.write_file("os", "initfs.img", &big, t).unwrap();
    let writes = v.dev.1;
    // Po clusterech by to bylo pres 3000 operaci.
    assert!(writes < 200, "zapis 3 MiB: {writes} operaci");
    v.dev.1 = 0;
    assert_eq!(v.read_file("os/initfs.img").unwrap(), Some(big.clone()));
    assert!(v.dev.1 < 100, "cteni 3 MiB: {} operaci", v.dev.1);
    let mut img = v.into_device().0.0;
    assert_eq!(read(&mut img, "os/initfs.img"), big);
    // fatfs po nas zapise dalsi soubor (FAT a volne misto sedi).
    let fs = fatfs::FileSystem::new(Cursor::new(&mut img[..]), fatfs::FsOptions::new()).unwrap();
    let mut f = fs.root_dir().create_file("DALSI.TXT").unwrap();
    f.write_all(&[5u8; 100_000]).unwrap();
}

// --- upravy pro aktualizace (edit.rs) ---

#[test]
fn prepis_na_miste_nemeni_velikost_ani_cluster() {
    let t = Stamp::new(2026, 11, 16, 10, 0, 0);
    let mut v = Volume::open(Mem(image())).unwrap();
    v.write_file("os", "STAV0.CFG", &[b'a'; 512], t).unwrap();
    let before = v.file_info("os/STAV0.CFG").unwrap().unwrap();
    let mut img_before = v.into_device().0;
    let mut v = Volume::open(Mem(img_before.clone())).unwrap();
    v.overwrite_in_place("os/stav0.cfg", &[b'b'; 512]).unwrap();
    assert_eq!(v.file_info("os/STAV0.CFG").unwrap().unwrap(), before, "velikost a prvni cluster");
    // Jina delka = chyba, nic se nezapise.
    assert_eq!(v.overwrite_in_place("os/stav0.cfg", &[b'c'; 100]), Err(Error::Corrupted));
    assert_eq!(v.overwrite_in_place("os/neni.cfg", &[b'c'; 512]), Err(Error::BadName));
    let mut img = v.into_device().0;
    assert_eq!(read(&mut img, "os/STAV0.CFG"), vec![b'b'; 512]);
    // Mimo data souboru se nezmenil ani bajt (FAT, adresar, ostatni).
    let changed: Vec<usize> = (0..img.len()).filter(|&i| img[i] != img_before[i]).collect();
    assert_eq!(changed.len(), 512, "jen 512 B dat souboru");
    assert_eq!(read(&mut img_before, "os/STAV0.CFG"), vec![b'a'; 512]);
}

#[test]
fn smazani_proud_volne_misto_a_unikle_clustery() {
    let t = Stamp::new(2026, 11, 16, 10, 0, 0);
    let mut v = Volume::open(Mem(image())).unwrap();
    let free0 = v.free_bytes().unwrap();
    // Zapis proudem po usecich (data se generuji, v pameti cely soubor neni).
    let size = 3_000_123u64;
    let mut pos = 0u64;
    let mut fill = |b: &mut [u8]| {
        for x in b.iter_mut() {
            *x = (pos % 241) as u8;
            pos += 1;
        }
        Ok(())
    };
    v.write_file_stream("os/b", "INITFS.IMG", size, t, &mut fill).unwrap();
    assert!(v.free_bytes().unwrap() < free0 - size);
    // Cteni po usecich da totez.
    let mut n = 0u64;
    let mut ok = true;
    assert!(v.read_file_with("os/b/initfs.img", &mut |b| {
        ok &= b.iter().all(|&x| { let e = (n % 241) as u8; n += 1; x == e });
        Ok(())
    }).unwrap());
    assert!(ok && n == size);
    assert!(!v.read_file_with("os/b/neni.img", &mut |_| Ok(())).unwrap());
    assert!(v.total_bytes() > free0);
    let mut img = v.into_device().0;
    let got = read(&mut img, "os/b/INITFS.IMG");
    assert_eq!(got.len() as u64, size);
    assert!(got.iter().enumerate().all(|(i, &x)| x == (i as u64 % 241) as u8));
    // Smazani vrati misto (az na slozky os a os/b).
    let mut v = Volume::open(Mem(img)).unwrap();
    assert!(v.remove_file("os/b/initfs.img").unwrap());
    assert!(!v.remove_file("os/b/initfs.img").unwrap());
    assert!(v.free_bytes().unwrap() >= free0 - 2 * v.cluster_size());
    assert_eq!(v.reclaim().unwrap(), 0, "po cistem smazani nic neuniklo");
    // Preruseny zapis: clustery obsazene ve FAT bez polozky -> reclaim.
    let free1 = v.free_bytes().unwrap();
    let cs = v.find_free(5).unwrap();
    v.link(&cs).unwrap();
    assert_eq!(v.free_bytes().unwrap(), free1 - 5 * v.cluster_size());
    assert_eq!(v.reclaim().unwrap(), 5);
    assert_eq!(v.free_bytes().unwrap(), free1);
    // Cizi soubor prezil vsechno.
    let mut img = v.into_device().0;
    assert_eq!(read(&mut img, "cizi.txt"), b"cizi data");
}
