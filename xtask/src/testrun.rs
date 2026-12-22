//! Kroky `cargo xtask test` v QEMU a jejich souhrn.
//!
//! Testy userspace bezi po skupinach (`testgroups.rs`), kazda ve vlastnim
//! startu QEMU; `--only` vybere starty sam (sady rozdeli podle skupin).
//! Zvlastni kroky (napajeni, release, opakovany start, zaznam padu, zive
//! USB, instalace, ...) jsou kroky stejne jako skupiny: selhani jednoho
//! nezastavi dalsi, na konci je souhrn (`xtask: krok <x>: proslo|SELHALO
//! (<s> s)`, cte ho `ci/summary.rs`) a chyba s prikazem, ktery pusti jen
//! selhane.

use crate::testgroups::{GROUPS, ON_REQUEST};
use crate::{Options, Result, build, image_for, qemu};

/// Radek souhrnu kroku ve vystupu xtask.
pub const STEP_LINE: &str = "xtask: krok ";

/// Jak kroky po selhani pustit znovu.
#[derive(Clone, Debug, PartialEq)]
pub enum Rerun {
    /// Skupina sad (`--group`).
    Group(&'static str),
    /// Sady mimo skupiny (`--only`), napr. sady na vyzadani.
    Suites(Vec<String>),
    /// Zvlastni krok (`--only <jmeno>`).
    Only(&'static str),
}

struct Row {
    name: String,
    ok: bool,
    secs: u64,
    error: Option<String>,
    rerun: Rerun,
}

#[derive(Default)]
pub struct Steps {
    rows: Vec<Row>,
}

impl Steps {
    /// Pusti krok a zapise vysledek (chyba krok neukonci beh).
    pub fn run(&mut self, opts: &mut Options, name: &str, rerun: Rerun, f: impl FnOnce(&mut Options) -> Result<()>) {
        println!("xtask: === krok {name} ===");
        let t = std::time::Instant::now();
        let r = f(opts);
        let secs = t.elapsed().as_secs();
        if let Err(e) = &r {
            println!("xtask: krok {name} selhal: {e}");
        }
        self.rows.push(Row { name: name.to_string(), ok: r.is_ok(), secs, error: r.err().map(|e| e.to_string()), rerun });
    }

    /// Souhrn kroku; chyba, kdyz nektery selhal (s prikazem jen na ne).
    pub fn finish(self, arch: &str) -> Result<()> {
        if self.rows.is_empty() {
            return Ok(());
        }
        println!("xtask: souhrn kroku ({arch}):");
        for r in &self.rows {
            let res = if r.ok { "proslo" } else { "SELHALO" };
            println!("{STEP_LINE}{}: {res} ({} s)", r.name, r.secs);
        }
        let failed: Vec<&Row> = self.rows.iter().filter(|r| !r.ok).collect();
        if failed.is_empty() {
            return Ok(());
        }
        let names: Vec<&str> = failed.iter().map(|r| r.name.as_str()).collect();
        let first = failed.iter().filter_map(|r| r.error.as_deref()).next().unwrap_or("");
        Err(format!("selhaly kroky: {} (prvni chyba: {first}); znovu jen ty: {}", names.join(", "), rerun_commands(arch, &failed)).into())
    }
}

/// Prikazy, ktere pusti znovu jen selhane kroky.
fn rerun_commands(arch: &str, failed: &[&Row]) -> String {
    let mut groups: Vec<&str> = Vec::new();
    let mut suites: Vec<String> = Vec::new();
    let mut only: Vec<&str> = Vec::new();
    for r in failed {
        match &r.rerun {
            Rerun::Group(g) => groups.push(g),
            Rerun::Suites(s) => suites.extend(s.iter().cloned()),
            Rerun::Only(o) => only.push(o),
        }
    }
    let mut out = Vec::new();
    if !groups.is_empty() {
        out.push(format!("cargo xtask test --arch {arch} --group {}", groups.join(",")));
    }
    if !suites.is_empty() {
        out.push(format!("cargo xtask test --arch {arch} --only \"{}\"", suites.join(",")));
    }
    for o in only {
        out.push(format!("cargo xtask test --arch {arch} --only {o}"));
    }
    out.join("; ")
}

/// Starty QEMU pro vybrane sady: plny beh (prazdny vyber) = vsechny
/// skupiny; `--only` = jen skupiny, ve kterych vybrane sady jsou (jen ty
/// sady), sady mimo skupiny (na vyzadani) jako dalsi start. Nezname
/// jmeno = chyba.
pub fn plan(selected: &[String]) -> std::result::Result<Vec<(String, Vec<String>, Rerun)>, String> {
    if selected.is_empty() {
        return Ok(GROUPS
            .iter()
            .map(|g| (format!("skupina {}", g.name), g.suites.iter().map(|s| s.to_string()).collect(), Rerun::Group(g.name)))
            .collect());
    }
    let mut out = Vec::new();
    for g in GROUPS {
        let pick: Vec<String> = g.suites.iter().filter(|s| selected.iter().any(|x| x == *s)).map(|s| s.to_string()).collect();
        if pick.is_empty() {
            continue;
        }
        let whole = pick.len() == g.suites.len();
        let rerun = if whole { Rerun::Group(g.name) } else { Rerun::Suites(pick.clone()) };
        out.push((format!("skupina {}", g.name), pick, rerun));
    }
    let mut rest = Vec::new();
    for s in selected {
        if GROUPS.iter().any(|g| g.suites.contains(&s.as_str())) {
            continue;
        }
        if !ON_REQUEST.contains(&s.as_str()) {
            return Err(format!(
                "neznama sada '{s}' (jmena sad jsou SUITES v user/init/src/tests/mod.rs, skupiny: {})",
                GROUPS.iter().map(|g| g.name).collect::<Vec<_>>().join(", ")
            ));
        }
        if !rest.contains(s) {
            rest.push(s.clone());
        }
    }
    if !rest.is_empty() {
        out.push((String::from("na vyzadani"), rest.clone(), Rerun::Suites(rest)));
    }
    Ok(out)
}

/// Testy userspace: kazdy start jako krok.
pub fn userspace(opts: &mut Options, steps: &mut Steps, selected: &[String]) -> Result<()> {
    let plan = plan(selected)?;
    for (i, (name, suites, rerun)) in plan.into_iter().enumerate() {
        if i > 0 {
            // Port pro hostfwd drzel predchozi beh: novy, drzeny do startu.
            if let Some(h) = opts.net_helper.borrow_mut().as_mut() {
                opts.hostfwd = Some(h.rearm_forwarded_port()?);
            }
        }
        println!("xtask: {name}: {}", suites.join(", "));
        steps.run(opts, &name, rerun, |o| run_suites(o, &suites));
    }
    // Dalsi kroky (release, napajeni, ...) bez filtru sad.
    opts.extra_initfs.retain(|(n, _)| n != "test-filter");
    Ok(())
}

/// Jeden start QEMU se sadami `suites` (filtr `test-filter` v initfs).
fn run_suites(opts: &mut Options, suites: &[String]) -> Result<()> {
    opts.extra_initfs.retain(|(n, _)| n != "test-filter");
    let filter = format!("suites = {}\nrepeat = {}\n", suites.join(","), opts.test_repeat);
    opts.extra_initfs.push((String::from("test-filter"), filter.into_bytes()));
    opts.test_suites = suites.to_vec();
    let r = build(opts).and_then(|artifacts| {
        let image = image_for(&artifacts, opts)?;
        qemu::run(&image, &artifacts, opts)
    });
    opts.test_suites.clear();
    r
}

#[cfg(test)]
#[path = "testrun_tests.rs"]
mod tests;
