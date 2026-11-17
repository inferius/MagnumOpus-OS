//! Registr fuzz cilu a sestaveni prikazu pro WSL.

use super::*;

#[test]
fn targets_are_unique_and_exist() {
    let root = crate::workspace_root();
    for (i, t) in TARGETS.iter().enumerate() {
        assert!(TARGETS[..i].iter().all(|o| o.name != t.name), "dvakrat {}", t.name);
        let manifest = std::fs::read_to_string(root.join(t.dir).join("Cargo.toml")).unwrap();
        assert!(manifest.contains("cargo-fuzz = true"), "{}: neni workspace cargo-fuzz", t.dir);
        assert!(manifest.contains(&format!("name = \"{}\"", t.bin)), "{}: chybi bin {}", t.dir, t.bin);
    }
}

#[test]
fn args_and_script() {
    let a = parse(&["volfs-fat".into(), "--time".into(), "30".into()]).unwrap().unwrap();
    assert_eq!(a.targets.len(), 1);
    assert_eq!(a.time, 30);
    assert!(parse(&["--list".into()]).unwrap().is_none());
    assert!(parse(&["neni".into()]).is_err());
    assert!(parse(&[]).is_err());
    assert_eq!(parse(&["all".into()]).unwrap().unwrap().targets.len(), TARGETS.len());
    let s = script(find("volfs-fat").unwrap(), 30, "/s", "/a", "/l", "/d", None);
    assert!(s.contains("fuzz run fat") && s.contains("-max_total_time=30") && s.contains("-malloc_limit_mb=64"));
    assert!(s.contains("pipefail") && s.contains("fuzz-target"));
}

#[test]
fn summary_from_log() {
    let log = "#100 NEW cov: 512 ft: 900 corp: 12/40Kb\nDone 12345 runs in 30 second(s)\nstat::number_of_executed_units: 12345\n";
    assert_eq!(summary(log), "12345 behu za 30 s, pokryti 512 hran, korpus 12/40Kb");
}

#[test]
fn seeds_are_written() {
    let dir = std::env::temp_dir().join(format!("xtask-fuzz-seeds-{}", std::process::id()));
    for t in ["volfs-fat", "volfs-exfat", "volfs-ntfs", "httpc-h1", "gfx-png", "font", "initfs", "manifest", "fs-mount", "tls-x509", "tls-crl"] {
        let d = dir.join(t);
        std::fs::create_dir_all(&d).unwrap();
        (find(t).unwrap().seeds)(&d).unwrap();
        let n = std::fs::read_dir(&d).unwrap().count();
        assert!(n > 0, "{t}: bez semen");
        for e in std::fs::read_dir(&d).unwrap() {
            let len = e.unwrap().metadata().unwrap().len() as usize;
            assert!(len <= find(t).unwrap().max_len, "{t}: semeno nad max_len");
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}
