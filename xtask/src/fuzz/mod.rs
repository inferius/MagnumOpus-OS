//! `cargo xtask fuzz`: fuzz cile parseru cizich dat jednotne ve WSL
//! (cargo-fuzz, libFuzzer, Rust nightly; docs/cs/fuzz.md).
//!
//! Kazdy cil je bin v samostatnem workspace `<crate>/fuzz` (vzor
//! `libs/ssh/fuzz`). xtask pripravi semena (maly korpus z nasich
//! testovacich obrazu, `seeds.rs`) do `target/fuzz/seeds/<cil>`, ve WSL
//! pusti `cargo fuzz run` s limity pameti a casu a vypise souhrn: pocet
//! behu, pokryti, nalezy (`target/fuzz/artifacts/<cil>/`). Prekladovy
//! adresar a rostouci korpus jsou ve WSL (`~/fuzz-target`,
//! `~/fuzz-corpus/<cil>`), ne v repozitari.

mod seeds;
#[cfg(test)]
mod tests;

use std::path::{Path, PathBuf};
use std::process::Command;

use crate::{Result, workspace_root};

/// Fuzz cil.
pub struct Target {
    /// Jmeno pro `cargo xtask fuzz <jmeno>`.
    pub name: &'static str,
    /// Workspace cargo-fuzz (relativne ke koreni repozitare).
    pub dir: &'static str,
    /// Bin v nem.
    pub bin: &'static str,
    /// Nejvetsi vstup (obraz disku je velky).
    pub max_len: usize,
    /// Limit jedne alokace a pameti procesu (MiB): jako job sluzby, ktera
    /// vstup cte (volfs 16 MiB), s rezervou pro libFuzzer.
    pub malloc_mb: usize,
    pub about: &'static str,
    /// Semena do slozky (prazdna funkce = bez semen).
    pub seeds: fn(&Path) -> Result<()>,
}

pub const TARGETS: &[Target] = &[
    Target {
        name: "volfs-fat",
        dir: "user/volfs/fuzz",
        bin: "fat",
        max_len: 1 << 20,
        malloc_mb: 64,
        about: "FAT12/16/32 z flashky (fatfs pod volfs): cteni stromu a zapis",
        seeds: seeds::fat,
    },
    Target {
        name: "volfs-exfat",
        dir: "user/volfs/fuzz",
        bin: "exfat",
        max_len: 2 << 20,
        malloc_mb: 64,
        about: "exFAT z flashky (vlastni implementace): cteni stromu a zapis",
        seeds: seeds::exfat,
    },
    Target {
        name: "volfs-ntfs",
        dir: "user/volfs/fuzz",
        bin: "ntfs",
        max_len: 3 << 20,
        malloc_mb: 64,
        about: "NTFS jen pro cteni (crate ntfs pod volfs)",
        seeds: seeds::ntfs,
    },
    Target {
        name: "fs-mount",
        dir: "libs/fs/fuzz",
        bin: "mount",
        max_len: 2 << 20,
        malloc_mb: 256,
        about: "nas FS z ciziho disku: pripojeni, strom, kontrola, zapis s commitem",
        seeds: seeds::fs,
    },
    Target {
        name: "httpc-h1",
        dir: "libs/httpc/fuzz",
        bin: "h1",
        max_len: 64 * 1024,
        malloc_mb: 256,
        about: "odpoved HTTP/1.1 ze site (hlavicky, chunked, delka tela)",
        seeds: seeds::http1,
    },
    Target {
        name: "httpc-h2",
        dir: "libs/httpc/fuzz",
        bin: "h2",
        max_len: 64 * 1024,
        malloc_mb: 256,
        about: "odpoved HTTP/2 ze site (ramce, HPACK, okna)",
        seeds: seeds::none,
    },
    Target {
        name: "httpc-hpack",
        dir: "libs/httpc/fuzz",
        bin: "hpack",
        max_len: 16 * 1024,
        malloc_mb: 256,
        about: "dekoder HPACK a Huffman",
        seeds: seeds::none,
    },
    Target {
        name: "tls-x509",
        dir: "libs/tls/fuzz",
        bin: "x509",
        max_len: 64 * 1024,
        malloc_mb: 256,
        about: "certifikat X.509 a volny DER (kontrola odvolani)",
        seeds: seeds::x509,
    },
    Target {
        name: "tls-crl",
        dir: "libs/tls/fuzz",
        bin: "crl",
        max_len: 256 * 1024,
        malloc_mb: 256,
        about: "CRL ze site (jen certifikaty CA)",
        seeds: seeds::crl,
    },
    Target {
        name: "tls-ocsp",
        dir: "libs/tls/fuzz",
        bin: "ocsp",
        max_len: 64 * 1024,
        malloc_mb: 256,
        about: "odpoved OCSP ze site",
        seeds: seeds::none,
    },
    Target {
        name: "gfx-png",
        dir: "libs/gfx/fuzz",
        bin: "png",
        max_len: 256 * 1024,
        malloc_mb: 512,
        about: "obrazek PNG (ikony, tapety, nahledy) vcetne deflate",
        seeds: seeds::png,
    },
    Target {
        name: "font",
        dir: "libs/font/fuzz",
        bin: "font",
        max_len: 1 << 20,
        malloc_mb: 256,
        about: "pismo TTF/OTF: tabulky, kerning, obrysy, rasterizace",
        seeds: seeds::font,
    },
    Target {
        name: "elf",
        dir: "libs/elf/fuzz",
        bin: "elf",
        max_len: 4 << 20,
        malloc_mb: 256,
        about: "program a knihovna ELF: segmenty, dynamicka sekce, relokace, symboly",
        seeds: seeds::elf,
    },
    Target {
        name: "initfs",
        dir: "libs/initfs/fuzz",
        bin: "initfs",
        max_len: 1 << 20,
        malloc_mb: 256,
        about: "obraz initfs (ESP, balicek aktualizace)",
        seeds: seeds::initfs,
    },
    Target {
        name: "manifest",
        dir: "libs/manifest/fuzz",
        bin: "manifest",
        max_len: 64 * 1024,
        malloc_mb: 256,
        about: "manifest aplikace (TOML, site, limity, prikazy)",
        seeds: seeds::manifest,
    },
    Target {
        name: "ssh-server",
        dir: "libs/ssh/fuzz",
        bin: "server",
        max_len: 64 * 1024,
        malloc_mb: 256,
        about: "sshd pred prihlasenim (sunset + server.rs)",
        seeds: seeds::none,
    },
    Target {
        name: "ssh-sftp",
        dir: "libs/ssh/fuzz",
        bin: "sftp",
        max_len: 64 * 1024,
        malloc_mb: 256,
        about: "server SFTP: pakety po INIT",
        seeds: seeds::none,
    },
    Target {
        name: "ssh-keys",
        dir: "libs/ssh/fuzz",
        bin: "keys",
        max_len: 16 * 1024,
        malloc_mb: 256,
        about: "klice a podpisy SSH, soukromy klic OpenSSH",
        seeds: seeds::none,
    },
    Target {
        name: "update-manifest",
        dir: "libs/updateproto/fuzz",
        bin: "manifest",
        max_len: 64 * 1024,
        malloc_mb: 256,
        about: "manifest aktualizace a podpis (ze site)",
        seeds: seeds::none,
    },
    Target {
        name: "update-state",
        dir: "libs/updateproto/fuzz",
        bin: "state",
        max_len: 16 * 1024,
        malloc_mb: 256,
        about: "stav slotu aktualizace (z ESP)",
        seeds: seeds::none,
    },
];

pub fn find(name: &str) -> Option<&'static Target> {
    TARGETS.iter().find(|t| t.name == name)
}

const USAGE: &str = "\
pouziti: cargo xtask fuzz <cil|all> [--time <s>]
         cargo xtask fuzz --list
         cargo xtask fuzz <cil> --repro <soubor>

Ve WSL (WINE_WSL_DISTRO, vychozi Ubuntu) s Rust nightly a cargo-fuzz.
--time    delka behu jednoho cile v sekundach (vychozi 600)
--repro   jen spusti cil nad jednim vstupem (nalez, regrese)
Nalezy: target/fuzz/artifacts/<cil>/, log: target/fuzz/<cil>.log
";

pub struct Args {
    pub targets: Vec<&'static Target>,
    pub time: u64,
    pub repro: Option<PathBuf>,
}

pub fn parse(args: &[String]) -> Result<Option<Args>> {
    let mut targets = Vec::new();
    let mut time = 600;
    let mut repro = None;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--list" => return Ok(None),
            "--time" => time = it.next().and_then(|v| v.parse().ok()).ok_or("--time ocekava sekundy")?,
            "--repro" => repro = Some(PathBuf::from(it.next().ok_or("--repro ocekava soubor")?)),
            "all" => targets.extend(TARGETS.iter()),
            "-h" | "--help" => return Err(USAGE.into()),
            name => targets.push(find(name).ok_or_else(|| format!("neznamy fuzz cil {name:?} (seznam: --list)"))?),
        }
    }
    if targets.is_empty() {
        return Err(format!("chybi cil\n\n{USAGE}").into());
    }
    if repro.is_some() && targets.len() != 1 {
        return Err("--repro jen s jednim cilem".into());
    }
    Ok(Some(Args { targets, time, repro }))
}

pub fn command(args: Vec<String>) -> Result<()> {
    let Some(a) = parse(&args)? else {
        for t in TARGETS {
            println!("{:<18} {}", t.name, t.about);
        }
        return Ok(());
    };
    let mut bad = Vec::new();
    for t in &a.targets {
        match run(t, a.time, a.repro.as_deref()) {
            Ok(s) => println!("xtask: fuzz {}: {s}", t.name),
            Err(e) => {
                println!("xtask: fuzz {}: {e}", t.name);
                bad.push(t.name);
            }
        }
    }
    if !bad.is_empty() {
        return Err(format!("fuzz: nalezy nebo chyba u {}", bad.join(", ")).into());
    }
    Ok(())
}

fn wsl_path(p: &Path) -> String {
    crate::qemu::to_wsl_paths(&p.display().to_string())
}

/// Prikaz pro bash ve WSL (hodnoty v apostrofech).
pub fn script(t: &Target, time: u64, seeds: &str, art: &str, log: &str, dir: &str, repro: Option<&str>) -> String {
    let limits = format!("-rss_limit_mb=4096 -malloc_limit_mb={} -timeout=10 -max_len={}", t.malloc_mb, t.max_len);
    let run = match repro {
        Some(f) => format!("cargo +nightly fuzz run {} '{f}' -- {limits} -runs=1", t.bin),
        None => format!(
            "mkdir -p \"$HOME/fuzz-corpus/{n}\" '{art}' && cargo +nightly fuzz run {b} \"$HOME/fuzz-corpus/{n}\" '{seeds}' -- {limits} -max_total_time={time} -artifact_prefix='{art}/' -print_final_stats=1",
            n = t.name,
            b = t.bin
        ),
    };
    format!("set -o pipefail; export CARGO_TARGET_DIR=\"$HOME/fuzz-target\"; cd '{dir}' && {run} 2>&1 | tee '{log}'")
}

/// Souhrn z logu libFuzzeru: behy, pokryti, korpus.
pub fn summary(log: &str) -> String {
    let stat = |k: &str| log.lines().find_map(|l| l.strip_prefix(&format!("stat::{k}:")).map(|v| v.trim().to_string()));
    let cov = log.lines().rev().find_map(|l| l.split_whitespace().skip_while(|w| *w != "cov:").nth(1).map(String::from));
    let corp = log.lines().rev().find_map(|l| l.split_whitespace().skip_while(|w| *w != "corp:").nth(1).map(String::from));
    format!(
        "{} behu za {} s, pokryti {} hran, korpus {}",
        stat("number_of_executed_units").unwrap_or_else(|| "?".into()),
        log.lines()
            .rev()
            .find_map(|l| l.strip_prefix("Done ").and_then(|r| r.split(" in ").nth(1)).and_then(|r| r.split_whitespace().next()).map(String::from))
            .unwrap_or_else(|| "?".into()),
        cov.unwrap_or_else(|| "?".into()),
        corp.unwrap_or_else(|| "?".into())
    )
}

fn run(t: &Target, time: u64, repro: Option<&Path>) -> Result<String> {
    let start = std::time::SystemTime::now();
    let root = workspace_root();
    let base = root.join("target").join("fuzz");
    let seeds = base.join("seeds").join(t.name);
    let art = base.join("artifacts").join(t.name);
    std::fs::create_dir_all(&seeds)?;
    std::fs::create_dir_all(&art)?;
    if std::fs::read_dir(&seeds)?.next().is_none() {
        (t.seeds)(&seeds)?;
    }
    let log = base.join(format!("{}.log", t.name));
    let repro_wsl = repro.map(|p| wsl_path(&std::path::absolute(p).unwrap_or_else(|_| p.to_path_buf())));
    let line = script(t, time, &wsl_path(&seeds), &wsl_path(&art), &wsl_path(&log), &wsl_path(&root.join(t.dir)), repro_wsl.as_deref());
    let distro = crate::wine::wsl::distro();
    let st = Command::new("wsl.exe").args(["-d", &distro, "--", "bash", "-lc", &line]).status()?;
    let text = std::fs::read_to_string(&log).unwrap_or_default();
    // Jen nalezy tohoto behu (starsi zustavaji ke studiu).
    let found: Vec<String> = std::fs::read_dir(&art)?
        .filter_map(|e| e.ok())
        .filter(|e| e.metadata().and_then(|m| m.modified()).is_ok_and(|m| m >= start))
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    if repro.is_some() {
        return if st.success() { Ok(String::from("vstup projde")) } else { Err(format!("vstup selhal ({st})").into()) };
    }
    if !st.success() || !found.is_empty() {
        return Err(format!("{}; nalezy {:?} v {} ({st})", summary(&text), found, art.display()).into());
    }
    Ok(summary(&text))
}
