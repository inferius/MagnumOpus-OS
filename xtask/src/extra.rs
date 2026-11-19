//! `--extra <adresar>`: hotove vnejsi std programy do obrazu (prohlizec,
//! `docs/cs/rust-std.md`, kapitola Vnejsi programy v obrazu).
//!
//! Adresar ma tvar
//!
//! ```text
//! <arch>/<program>              ELF (staticky, std pro MagnumOpus)
//! <arch>/sysroot-fingerprint    otisk sysrootu, proti kteremu se linkovalo
//! <program>.manifest.toml       manifest (povinny pro kazdy program)
//! data/...                      data programu (volitelne)
//! ```
//!
//! Pro architekturu obrazu jdou programy do initfs jako `STD_PROGRAMS`
//! (jmeno = jmeno souboru, jen nahravane segmenty) a manifest vedle nich.
//! Seznam programu dostane init v souboru [`LIST`] (spoustec, `hidden`).
//! Neshoda otisku sysrootu, chybejici manifest, adresar bez programu pro
//! architekturu nebo kolize jmena s programem systemu je chyba, nikdy tichy
//! obraz bez programu.

use std::path::{Path, PathBuf};

use crate::Result;
use crate::arch::Arch;

/// Soubor initfs se jmeny vnejsich programu (jedno na radek).
pub const LIST: &str = "extra-apps";
/// Soubor s otiskem sysrootu v `<arch>/`.
pub const FINGERPRINT: &str = "sysroot-fingerprint";

/// Obsah adresaru `--extra` pro jednu architekturu.
#[derive(Default, Debug)]
pub struct Extra {
    /// Soubory do initfs (programy a manifesty).
    pub files: Vec<(String, Vec<u8>)>,
    /// Jmena programu (poradi z adresaru).
    pub programs: Vec<String>,
    /// Data: (cesta uvnitr `data/` s `/`, soubor na hostiteli).
    pub data: Vec<(String, PathBuf)>,
}

/// Je to ELF64 (prvni bajty)?
fn is_elf(data: &[u8]) -> bool {
    data.len() >= 5 && &data[..4] == b"\x7fELF" && data[4] == 2
}

/// Otisk sysrootu std pro architekturu (`lib/rustlib/<cil>/lib/fingerprint`).
pub fn current_fingerprint(arch: &Arch) -> Result<String> {
    let path = crate::stdsys::sysroot_dir()?.join("lib/rustlib").join(crate::stdsys::target_name(arch)).join("lib/fingerprint");
    let text = std::fs::read_to_string(&path).map_err(|e| format!("--extra: chybi otisk sysrootu {} ({e}); nejdriv `cargo xtask std`", path.display()))?;
    Ok(text.trim().to_string())
}

/// Soubory pod `dir` rekurzivne: (relativni cesta s `/`, cesta).
fn walk(base: &Path, dir: &Path, out: &mut Vec<(String, PathBuf)>) -> Result<()> {
    let mut entries: Vec<_> = std::fs::read_dir(dir)?.collect::<std::io::Result<_>>()?;
    entries.sort_by_key(|e| e.file_name());
    for e in entries {
        let p = e.path();
        if e.file_type()?.is_dir() {
            walk(base, &p, out)?;
        } else {
            let rel = p.strip_prefix(base).map_err(|e| e.to_string())?;
            let rel: Vec<String> = rel.components().map(|c| c.as_os_str().to_string_lossy().into_owned()).collect();
            out.push((rel.join("/"), p));
        }
    }
    Ok(())
}

/// Nacte jeden adresar `--extra` pro architekturu `arch` s otiskem
/// sysrootu `fingerprint`.
pub fn load_dir(dir: &Path, arch_name: &str, fingerprint: &str) -> Result<Extra> {
    let shown = dir.display();
    if !dir.is_dir() {
        return Err(format!("--extra: {shown} neni adresar").into());
    }
    let arch_dir = dir.join(arch_name);
    if !arch_dir.is_dir() {
        return Err(format!("--extra: {shown} nema programy pro {arch_name} (chybi {arch_name}/)").into());
    }
    let fp_path = arch_dir.join(FINGERPRINT);
    let theirs = std::fs::read_to_string(&fp_path).map_err(|e| format!("--extra: chybi {} ({e})", fp_path.display()))?;
    if theirs.trim() != fingerprint {
        return Err(format!(
            "--extra {shown}: program sestaven proti jinemu sysrootu (otisk {}, aktualni {fingerprint}), \
             v prohlizeci spustte znovu `cargo xtask mo-build`",
            theirs.trim()
        )
        .into());
    }
    let mut out = Extra::default();
    let mut names: Vec<_> = std::fs::read_dir(&arch_dir)?.collect::<std::io::Result<_>>()?;
    names.sort_by_key(|e| e.file_name());
    for e in names {
        let name = e.file_name().to_string_lossy().into_owned();
        if name == FINGERPRINT || !e.file_type()?.is_file() {
            continue;
        }
        if !valid_name(&name) {
            return Err(format!("--extra {shown}: {arch_name}/{name}: jmeno programu jen z [a-z0-9._-]").into());
        }
        let data = std::fs::read(e.path())?;
        if !is_elf(&data) {
            return Err(format!("--extra {shown}: {arch_name}/{name} neni ELF64").into());
        }
        let mpath = dir.join(format!("{name}.manifest.toml"));
        let text = std::fs::read_to_string(&mpath).map_err(|e| format!("--extra {shown}: k programu {name} chybi {} ({e})", mpath.display()))?;
        manifest::Manifest::parse(&text).map_err(|e| format!("--extra {shown}: {name}.manifest.toml: {}", e.0))?;
        out.files.push((name.clone(), crate::loadable_only(&data)));
        out.files.push((format!("{name}.manifest.toml"), text.into_bytes()));
        out.programs.push(name);
    }
    if out.programs.is_empty() {
        return Err(format!("--extra: {shown}/{arch_name} neobsahuje zadny program").into());
    }
    let data = dir.join("data");
    if data.is_dir() {
        walk(&data, &data, &mut out.data)?;
    }
    Ok(out)
}

/// Jmeno programu v initfs: male ASCII, cislice, `.`, `_`, `-`.
fn valid_name(n: &str) -> bool {
    !n.is_empty() && !n.starts_with('.') && n.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'.' | b'_' | b'-'))
}

/// Vsechny adresare `--extra` pro architekturu; `taken` = jmena souboru
/// initfs systemu (kolize = chyba). Bez adresaru prazdne.
pub fn load(dirs: &[PathBuf], arch: &Arch, taken: &[&str]) -> Result<Extra> {
    let mut all = Extra::default();
    if dirs.is_empty() {
        return Ok(all);
    }
    let fp = current_fingerprint(arch)?;
    for d in dirs {
        let one = load_dir(d, arch.name, &fp)?;
        for (n, _) in &one.files {
            if taken.contains(&n.as_str()) || all.files.iter().any(|(m, _)| m == n) {
                return Err(format!("--extra {}: {n} uz v obrazu je (program nebo manifest systemu, nebo jiny --extra)", d.display()).into());
            }
        }
        for (p, _) in &one.data {
            if all.data.iter().any(|(q, _)| q == p) {
                return Err(format!("--extra {}: data/{p} je i v jinem adresari --extra", d.display()).into());
            }
        }
        all.files.extend(one.files);
        all.programs.extend(one.programs);
        all.data.extend(one.data);
    }
    let list = all.programs.join("\n") + "\n";
    all.files.push((String::from(LIST), list.into_bytes()));
    Ok(all)
}
