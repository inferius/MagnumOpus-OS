//! Testy `--extra` (`extra.rs`): tvar adresare, otisk, manifesty, kolize.

use std::path::{Path, PathBuf};

use crate::extra::{FINGERPRINT, load_dir};

const MANIFEST: &str = "[app]\nid = \"org.example.app\"\nname = \"Ukazka\"\n";

/// Minimalni ELF64 (jen hlavicka; `loadable_only` ji necha).
fn elf() -> Vec<u8> {
    let mut v = vec![0u8; 64];
    v[..4].copy_from_slice(b"\x7fELF");
    v[4] = 2;
    v
}

/// Docasny adresar testu (smaze se pri dropu).
struct Tmp(PathBuf);

impl Tmp {
    fn new(name: &str) -> Self {
        let p = std::env::temp_dir().join(format!("xtask-extra-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        Tmp(p)
    }
}

impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn write(p: &Path, data: &[u8]) {
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, data).unwrap();
}

fn dist(name: &str) -> Tmp {
    let t = Tmp::new(name);
    write(&t.0.join("x86_64/mob-app"), &elf());
    write(&t.0.join("x86_64").join(FINGERPRINT), b"abc123\n");
    write(&t.0.join("mob-app.manifest.toml"), MANIFEST.as_bytes());
    write(&t.0.join("data/stranka.html"), b"<p>ahoj</p>");
    write(&t.0.join("data/obr/a.png"), b"png");
    t
}

#[test]
fn loads_programs_manifests_and_data() {
    let t = dist("ok");
    let e = load_dir(&t.0, "x86_64", "abc123").unwrap();
    assert_eq!(e.programs, vec![String::from("mob-app")]);
    let names: Vec<&str> = e.files.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(names, vec!["mob-app", "mob-app.manifest.toml"]);
    let data: Vec<&str> = e.data.iter().map(|(p, _)| p.as_str()).collect();
    assert_eq!(data, vec!["obr/a.png", "stranka.html"]);
}

#[test]
fn fingerprint_mismatch_is_clear_error() {
    let t = dist("otisk");
    let e = load_dir(&t.0, "x86_64", "jiny").unwrap_err().to_string();
    assert!(e.contains("jinemu sysrootu") && e.contains("cargo xtask mo-build"), "{e}");
}

#[test]
fn missing_parts_are_errors() {
    let t = dist("chybi");
    // Jina architektura nema adresar.
    assert!(load_dir(&t.0, "aarch64", "abc123").unwrap_err().to_string().contains("aarch64"));
    // Program bez manifestu.
    write(&t.0.join("x86_64/druhy"), &elf());
    assert!(load_dir(&t.0, "x86_64", "abc123").unwrap_err().to_string().contains("druhy"));
    std::fs::remove_file(t.0.join("x86_64/druhy")).unwrap();
    // Neni ELF.
    write(&t.0.join("x86_64/mob-app"), b"#!/bin/sh");
    assert!(load_dir(&t.0, "x86_64", "abc123").unwrap_err().to_string().contains("ELF"));
    // Adresar bez programu.
    std::fs::remove_file(t.0.join("x86_64/mob-app")).unwrap();
    assert!(load_dir(&t.0, "x86_64", "abc123").unwrap_err().to_string().contains("zadny program"));
}

#[test]
fn bad_manifest_and_name_are_errors() {
    let t = dist("manifest");
    write(&t.0.join("mob-app.manifest.toml"), b"[app]\nname = \"bez id\"\n");
    assert!(load_dir(&t.0, "x86_64", "abc123").unwrap_err().to_string().contains("manifest"));
    let t2 = dist("jmeno");
    write(&t2.0.join("x86_64/Velke"), &elf());
    assert!(load_dir(&t2.0, "x86_64", "abc123").unwrap_err().to_string().contains("Velke"));
}

#[test]
fn data_goes_to_extra_on_data_disk() {
    let t = dist("disk");
    let e = load_dir(&t.0, "x86_64", "abc123").unwrap();
    let img = t.0.join("data.img");
    crate::datadisk::create_with(&img, None).unwrap();
    crate::datadisk::add_extra(&img, &e.data).unwrap();
    // Podruhe (jiny obsah) prepise.
    write(&t.0.join("data/stranka.html"), b"<p>znovu</p>");
    crate::datadisk::add_extra(&img, &e.data).unwrap();
    let dev = fs::FileDevice::open(&img).unwrap();
    let mut f = fs::Fs::mount(dev).unwrap();
    assert_eq!(f.read("/extra/stranka.html", 0, 64).unwrap(), b"<p>znovu</p>");
    assert_eq!(f.read("/extra/obr/a.png", 0, 64).unwrap(), b"png");
    // Bezny uzivatel (jako init: "/" s LIST | TRAVERSE pro lidi) data cte,
    // ale nezapise ani nesmaze.
    let users = 1_000_000;
    let root = fs::Acl { flags: 0, grants: vec![fs::Grant { who: users, rights: fs::rights::LIST | fs::rights::TRAVERSE, flags: fs::grant::THIS }] };
    f.set_acl("/", Some(root)).unwrap();
    f.set_principal(Some(fs::Principal::user(1000, &[users])));
    assert_eq!(f.read("/extra/stranka.html", 0, 64).unwrap(), b"<p>znovu</p>");
    assert_eq!(f.read("/extra/obr/a.png", 0, 64).unwrap(), b"png");
    assert!(f.write("/extra/stranka.html", 0, b"x").is_err(), "zapis jen pro system");
    assert!(f.remove("/extra/obr/a.png").is_err(), "mazani jen pro system");
}
