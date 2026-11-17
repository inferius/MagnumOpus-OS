//! `cargo xtask idl [--check]`: generator protokolu z `libs/<proto>/<proto>.idl`
//! (jazyk a pravidla: `docs/cs/idl.md`).
//!
//! Vystupy (commituji se, rucne se nemeni):
//! - `libs/<proto>/src/idl.rs` - typy a zpravy (no_std + alloc, jen `wire`),
//! - `libs/<proto>/src/idl_tests.rs` - host testy (zlate vektory, prefixy,
//!   nahodne bajty),
//! - `libs/<proto>/vectors/*.bin` - zlate vektory (bajty pocita xtask
//!   nezavisle na generovanem kodu),
//! - `fuzz/<proto>/` - fuzz cil (cargo-fuzz ve WSL),
//! - oddil ve vlastnicke strance docs (`docs/cs/*.md`) mezi znackami
//!   `<!-- idl:<proto> -->` a `<!-- /idl:<proto> -->`.
//!
//! `--check` (soucast `cargo xtask test`): nic nezapise, rozdil = chyba.

mod check;
mod gen_extra;
mod gen_rust;
mod gen_v1;
mod gen_v1_extra;
mod lex;
mod parse;

use std::path::{Path, PathBuf};

use crate::Result;

/// Najde `libs/*/*.idl`.
fn sources(root: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    if let Ok(rd) = std::fs::read_dir(root.join("libs")) {
        for d in rd.flatten() {
            let name = d.file_name().to_string_lossy().into_owned();
            let f = d.path().join(format!("{name}.idl"));
            if f.is_file() {
                out.push(f);
            }
        }
    }
    out.sort();
    out
}

/// Prelozi jeden soubor: protokol nebo chyby `soubor:r:s: text`.
pub fn compile(path: &Path, src: &str) -> std::result::Result<parse::Protocol, Vec<String>> {
    let rel = path.display().to_string();
    let toks = lex::lex(src).map_err(|(l, c, m)| vec![format!("{rel}:{l}:{c}: {m}")])?;
    let p = parse::parse(&toks).map_err(|(l, c, m)| vec![format!("{rel}:{l}:{c}: {m}")])?;
    let errs = check::check(&p);
    if errs.is_empty() {
        Ok(p)
    } else {
        Err(errs.into_iter().map(|((l, c), m)| format!("{rel}:{l}:{c}: {m}")).collect())
    }
}

/// Soubor k zapisu (cesta, obsah).
type Out = (PathBuf, Vec<u8>);

fn outputs(root: &Path, idl: &Path, p: &parse::Protocol) -> std::result::Result<Vec<Out>, String> {
    let dir = idl.parent().ok_or("idl bez slozky")?;
    let crate_name = dir.file_name().ok_or("idl bez jmena slozky")?.to_string_lossy().into_owned();
    let src_name = format!("libs/{crate_name}/{}", idl.file_name().unwrap_or_default().to_string_lossy());
    let mut out: Vec<Out> = Vec::new();
    out.push((dir.join("src/idl.rs"), gen_rust::generate(p, &src_name).into_bytes()));
    let (vecs, tests) = if p.framing == parse::Framing::V1 { gen_v1_extra::vectors_and_tests(p) } else { gen_extra::vectors_and_tests(p) };
    out.push((dir.join("src/idl_tests.rs"), tests.into_bytes()));
    for (f, b) in vecs {
        out.push((dir.join("vectors").join(f), b));
    }
    let (cargo, fz) = gen_extra::fuzz(p, &crate_name);
    let fz = if p.framing == parse::Framing::V1 { gen_v1_extra::fuzz_target(p, &crate_name) } else { fz };
    out.push((root.join("fuzz").join(&p.name).join("Cargo.toml"), cargo.into_bytes()));
    out.push((root.join("fuzz").join(&p.name).join("fuzz_targets/decode.rs"), fz.into_bytes()));
    // Oddil ve vlastnicke strance.
    let (open, close) = (format!("<!-- idl:{} -->", p.name), format!("<!-- /idl:{} -->", p.name));
    let docs = root.join("docs/cs");
    let mut found = None;
    for e in std::fs::read_dir(&docs).map_err(|e| e.to_string())?.flatten() {
        let t = std::fs::read_to_string(e.path()).unwrap_or_default();
        if t.contains(&open) {
            found = Some((e.path(), t));
            break;
        }
    }
    let (page, text) = found.ok_or_else(|| format!("{src_name}: zadna stranka v docs/cs nema znacku {open} (vlastnicka stranka protokolu)"))?;
    let a = text.find(&open).unwrap_or(0) + open.len();
    let b = text[a..].find(&close).map(|i| a + i).ok_or_else(|| format!("{}: chybi {close}", page.display()))?;
    let new = format!("{}\n\n{}\n{}", &text[..a], gen_extra::docs(p, &src_name).trim_end(), &text[b..]);
    out.push((page, new.into_bytes()));
    Ok(out)
}

pub fn command(check_only: bool) -> Result<()> {
    let root = crate::workspace_root();
    let mut errors: Vec<String> = Vec::new();
    let mut changed: Vec<String> = Vec::new();
    for idl in sources(&root) {
        let src = std::fs::read_to_string(&idl)?;
        let p = match compile(idl.strip_prefix(&root).unwrap_or(&idl), &src) {
            Ok(p) => p,
            Err(e) => {
                errors.extend(e);
                continue;
            }
        };
        for (path, data) in outputs(&root, &idl, &p)? {
            let old = std::fs::read(&path).ok();
            if old.as_deref() == Some(data.as_slice()) {
                continue;
            }
            let rel = path.strip_prefix(&root).unwrap_or(&path).display().to_string();
            if check_only {
                changed.push(rel);
            } else {
                if let Some(d) = path.parent() {
                    std::fs::create_dir_all(d)?;
                }
                std::fs::write(&path, &data)?;
                println!("xtask: idl: {rel}");
            }
        }
    }
    if !errors.is_empty() {
        return Err(format!("chyby IDL:\n  {}", errors.join("\n  ")).into());
    }
    if !changed.is_empty() {
        return Err(format!("vygenerovane soubory neodpovidaji .idl (cargo xtask idl):\n  {}", changed.join("\n  ")).into());
    }
    Ok(())
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
