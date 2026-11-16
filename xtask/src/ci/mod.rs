//! `cargo xtask ci`: automaticky beh plne sady nad cistou revizi
//! (Pevny zaklad, bod 3; `docs/cs/sestaveni.md`, kapitola Automaticky beh).
//!
//! - Adresar CI `MO_CI_DIR` (vychozi `<hlavni checkout>-ci` vedle repa):
//!   `target/` (vlastni CARGO_TARGET_DIR, trvaly kvuli rychlosti), `wt`
//!   (cisty worktree revize, pevna cesta, po behu se smaze), `runs/<datum>-<rev>/`
//!   (souhrn a logy), `ci.lock` (jeden beh naraz), `bin/` (kopie xtask).
//! - Prikaz se hned prenese do kopie xtask v `bin/` a bezi na pozadi
//!   (`--wait` = v popredi): hodinovy beh nezamkne `xtask.exe` hlavniho
//!   checkoutu.
//! - Kroky: plna sada `cargo xtask test` pro kazdou architekturu. Zadne
//!   opakovani "do zelena"; `--repeat-failed 1` jen pro rozbor (vysledek
//!   oddelene jako nestabilni, beh zustane cerveny).
//! - Navratovy kod 0 jen pro zeleny beh.

mod host;
pub mod summary;

use std::fs::{File, OpenOptions};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use summary::{Repeat, Run, Step};

use crate::Result;

/// Kolik poslednich souhrnu drzet (`--keep`, `MO_CI_KEEP`).
const KEEP: usize = 20;
/// Promenna, kterou si nese kopie xtask spustena na pozadi.
const RELOCATED: &str = "MO_CI_RELOCATED";

struct Args {
    rev: String,
    queue: bool,
    wait: bool,
    repeat_failed: u32,
    keep: usize,
    archs: Vec<String>,
    force: bool,
    install_hook: bool,
    /// `--only` pro kroky (rozbor, overeni CI); plny beh = prazdne.
    only: Option<String>,
}

const HELP: &str = "\
pouziti: cargo xtask ci [--rev <revize>] [--queue] [--wait] [--repeat-failed 1]
                         [--keep <n>] [--arch x86_64,aarch64] [--force]
       cargo xtask ci --install-hook

  --rev <revize>     revize (vychozi HEAD); bezi v cistem worktree
  --queue            CI uz bezi -> pockat ve fronte (bez nej konec s chybou)
  --wait             v popredi (bez prenosu do kopie xtask na pozadi)
  --repeat-failed 1  selhane sady jednou znovu samostatne (jen rozbor;
                     prosla = nestabilni, beh zustane cerveny)
  --keep <n>         drzet poslednich n souhrnu (vychozi 20, MO_CI_KEEP)
  --arch <seznam>    architektury (vychozi x86_64,aarch64)
  --force            spustit i revizi, ktera uz souhrn ma
  --only <sady>      jen vybrane sady (rozbor; souhrn to uvede)
  --install-hook     nainstaluje git hooky post-merge a post-commit
                     (tools/git-hooks): po zmene main spusti ci --queue

promenne: MO_CI_DIR (adresar CI, vychozi <hlavni checkout>-ci), MO_CI_KEEP,
          MO_CI_TARGET (CARGO_TARGET_DIR kroku, vychozi MO_CI_DIR/target;
          nesdilet s targetem jineho checkoutu: build skripty si pamatuji
          absolutni cesty, napr. linker skript jadra)
";

fn parse_args(args: &[String]) -> Result<Args> {
    let keep = std::env::var("MO_CI_KEEP").ok().and_then(|v| v.parse().ok()).unwrap_or(KEEP);
    let mut a = Args {
        rev: String::from("HEAD"),
        queue: false,
        wait: false,
        repeat_failed: 0,
        keep,
        archs: vec![String::from("x86_64"), String::from("aarch64")],
        force: false,
        install_hook: false,
        only: None,
    };
    let mut it = args.iter();
    while let Some(x) = it.next() {
        let mut val = |name: &str| it.next().cloned().ok_or_else(|| format!("{name} potrebuje hodnotu"));
        match x.as_str() {
            "--rev" => a.rev = val("--rev")?,
            "--queue" => a.queue = true,
            "--wait" => a.wait = true,
            "--repeat-failed" => a.repeat_failed = val("--repeat-failed")?.parse().map_err(|_| "--repeat-failed: cislo")?,
            "--keep" => a.keep = val("--keep")?.parse().map_err(|_| "--keep: cislo")?,
            "--arch" => a.archs = val("--arch")?.split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect(),
            "--force" => a.force = true,
            "--install-hook" => a.install_hook = true,
            "--only" => a.only = Some(val("--only")?),
            "-h" | "--help" => {
                print!("{HELP}");
                std::process::exit(0);
            }
            other => return Err(format!("ci: neznamy prepinac {other}\n{HELP}").into()),
        }
    }
    if a.repeat_failed > 1 {
        return Err("ci: --repeat-failed jen 0 nebo 1 (vic opakovani = hledani do zelena)".into());
    }
    Ok(a)
}

fn git(repo: &Path, args: &[&str]) -> Result<String> {
    let o = Command::new("git").arg("-C").arg(repo).args(args).output()?;
    if !o.status.success() {
        return Err(format!("git {}: {}", args.join(" "), String::from_utf8_lossy(&o.stderr).trim()).into());
    }
    Ok(String::from_utf8_lossy(&o.stdout).trim().to_string())
}

/// Hlavni checkout (ne worktree vlakna): rodic spolecneho `.git`.
fn main_checkout(repo: &Path) -> Result<PathBuf> {
    let common = PathBuf::from(git(repo, &["rev-parse", "--path-format=absolute", "--git-common-dir"])?);
    Ok(common.parent().ok_or("git-common-dir bez rodice")?.to_path_buf())
}

/// `MO_CI_DIR`, jinak `<hlavni checkout>-ci` vedle repa (mimo repozitar).
fn ci_dir(repo: &Path) -> Result<PathBuf> {
    if let Some(d) = std::env::var_os("MO_CI_DIR") {
        return Ok(PathBuf::from(d));
    }
    let main = main_checkout(repo)?;
    let name = main.file_name().ok_or("hlavni checkout bez jmena")?.to_string_lossy().into_owned();
    Ok(main.with_file_name(format!("{name}-ci")))
}

pub fn command(raw: Vec<String>) -> Result<()> {
    let args = parse_args(&raw)?;
    let repo = crate::workspace_root();
    if args.install_hook {
        return install_hook(&repo);
    }
    let dir = ci_dir(&repo)?;
    std::fs::create_dir_all(&dir)?;
    if !args.wait && std::env::var_os(RELOCATED).is_none() {
        return relocate(&dir, &raw);
    }
    let code = run(&repo, &dir, &args)?;
    if code != 0 {
        return Err(format!("ci: beh je cerveny (souhrn v {})", dir.join("runs").display()).into());
    }
    Ok(())
}

/// Kopie xtask do `bin/` a spusteni na pozadi s vystupem do `ci.log`.
fn relocate(dir: &Path, raw: &[String]) -> Result<()> {
    let bin = dir.join("bin");
    std::fs::create_dir_all(&bin)?;
    // Stare kopie (bezici beh ma svou zamcenou, ta se nesmaze).
    if let Ok(rd) = std::fs::read_dir(&bin) {
        for e in rd.flatten() {
            let _ = std::fs::remove_file(e.path());
        }
    }
    let me = std::env::current_exe()?;
    let ext = me.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
    let copy = bin.join(format!("xtask-ci-{}{ext}", std::process::id()));
    std::fs::copy(&me, &copy)?;
    let log = OpenOptions::new().create(true).append(true).open(dir.join("ci.log"))?;
    let mut cmd = Command::new(&copy);
    cmd.arg("ci").args(raw).env(RELOCATED, "1").stdin(Stdio::null()).stdout(log.try_clone()?).stderr(log);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP: prezije konec
        // terminalu i hooku gitu.
        cmd.creation_flags(0x0000_0008 | 0x0000_0200);
    }
    let child = cmd.spawn()?;
    println!("xtask: ci bezi na pozadi (pid {}), prubeh {}, souhrny {}", child.id(), dir.join("ci.log").display(), dir.join("runs").display());
    Ok(())
}

/// Vylucny zamek CI; `queue` = cekat, jinak chyba s popisem bezici revize.
fn lock(dir: &Path, queue: bool, rev: &str) -> Result<File> {
    let f = OpenOptions::new().create(true).truncate(false).write(true).open(dir.join("ci.lock"))?;
    let info = dir.join("ci.info");
    match f.try_lock() {
        Ok(()) => {}
        Err(_) if queue => {
            println!("xtask: ci: jiny beh bezi ({}), cekam ve fronte", std::fs::read_to_string(&info).unwrap_or_default().trim());
            f.lock()?;
        }
        Err(_) => {
            return Err(format!("ci uz bezi ({}); --queue = pockat", std::fs::read_to_string(&info).unwrap_or_default().trim()).into());
        }
    }
    std::fs::write(&info, format!("pid {} rev {rev}\n", std::process::id()))?;
    Ok(f)
}

fn now_secs() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// Cely beh; vraci navratovy kod (0 = zelena).
fn run(repo: &Path, dir: &Path, args: &Args) -> Result<i32> {
    let rev = git(repo, &["rev-parse", "--verify", &format!("{}^{{commit}}", args.rev)])?;
    let _lock = lock(dir, args.queue, &rev)?;
    let runs = dir.join("runs");
    std::fs::create_dir_all(&runs)?;
    if !args.force && args.only.is_none() && let Some(done) = existing(&runs, &rev) {
        println!("xtask: ci: revize {} uz ma souhrn {} (--force = znovu)", summary::short(&rev), done.display());
        return Ok(0);
    }
    let start = Instant::now();
    let (started, stamp) = summary::utc(now_secs());
    let host = host::info();
    let describe = git(repo, &["describe", "--always", "--tags", &rev]).unwrap_or_else(|_| summary::short(&rev).to_string());
    let subject = git(repo, &["log", "-1", "--format=%s", &rev]).unwrap_or_default();
    // Beh s --only neni plny: jine jmeno, aby ho `existing` nepovazoval
    // za hotovou revizi.
    let partial = if args.only.is_some() { "-only" } else { "" };
    let run_dir = runs.join(format!("{stamp}-{}{partial}", summary::short(&rev)));
    std::fs::create_dir_all(&run_dir)?;
    println!("xtask: ci: {} ({describe}) -> {}", summary::short(&rev), run_dir.display());

    // Pevna cesta worktree: build skripty (jadro: linker skript) si v
    // targetu pamatuji absolutni cesty; jina cesta pro kazdou revizi by
    // v trvalem targetu nechala odkazy na smazany worktree.
    let wt = dir.join("wt");
    remove_worktree(repo, &wt);
    git(repo, &["worktree", "add", "--detach", &wt.to_string_lossy(), &rev])?;
    let target = std::env::var_os("MO_CI_TARGET").map_or_else(|| dir.join("target"), PathBuf::from);
    let mut steps = Vec::new();
    let mut repeats = Vec::new();
    for (i, arch) in args.archs.iter().enumerate() {
        let mut name = format!("test {arch}");
        let log = run_dir.join(format!("{arch}.log"));
        let mut xargs = vec!["test", "--arch", arch.as_str()];
        // Host testy, check a docs jen v prvnim kroku (nezavisle na arch).
        if i > 0 {
            xargs.push("--no-host");
        }
        if let Some(only) = &args.only {
            xargs.extend(["--only", only.as_str()]);
            name.push_str(&format!(" --only {only}"));
        }
        let step = step(&wt, &target, &name, &xargs, &log)?;
        keep_serial_logs(&step, &run_dir);
        if !step.ok && args.repeat_failed > 0 {
            repeats.extend(repeat(&wt, &target, arch, &step, &run_dir)?);
        }
        steps.push(step);
    }
    remove_worktree(repo, &wt);

    let mut r = Run { rev: rev.clone(), describe, subject, started, secs: start.elapsed().as_secs(), host, disk_bytes: None, steps, repeats };
    // Zeleny beh: logy pryc (zustane souhrn); cerveny: logy zustanou.
    if r.ok() {
        for st in &r.steps {
            let _ = std::fs::remove_file(&st.log);
        }
        remove_serial_copies(&run_dir);
    }
    prune(&runs, args.keep);
    r.disk_bytes = host::dir_size(dir);
    std::fs::write(run_dir.join("souhrn.md"), summary::markdown(&r))?;
    std::fs::write(run_dir.join("souhrn.json"), summary::json(&r))?;
    println!("{}", summary::markdown(&r));
    println!("xtask: ci: souhrn {}", run_dir.join("souhrn.md").display());
    Ok(if r.ok() { 0 } else { 1 })
}

/// Souhrn uz hotove revize (`runs/*-<rev>/souhrn.json`).
fn existing(runs: &Path, rev: &str) -> Option<PathBuf> {
    let suffix = format!("-{}", summary::short(rev));
    std::fs::read_dir(runs).ok()?.flatten().map(|e| e.path()).find(|p| {
        p.file_name().is_some_and(|n| n.to_string_lossy().ends_with(&suffix)) && p.join("souhrn.json").exists()
    })
}

fn remove_worktree(repo: &Path, wt: &Path) {
    if wt.exists() {
        let _ = git(repo, &["worktree", "remove", "--force", &wt.to_string_lossy()]);
        let _ = std::fs::remove_dir_all(wt);
    }
    let _ = git(repo, &["worktree", "prune"]);
}

/// Jeden krok: `cargo xtask <args>` ve worktree, vystup do `log`.
fn step(wt: &Path, target: &Path, name: &str, xargs: &[&str], log: &Path) -> Result<Step> {
    println!("xtask: ci: krok {name}");
    let out = File::create(log)?;
    let t = Instant::now();
    let status = Command::new("cargo")
        .arg("xtask")
        .args(xargs)
        .current_dir(wt)
        .env("CARGO_TARGET_DIR", target)
        .env_remove(RELOCATED)
        .stdin(Stdio::null())
        .stdout(out.try_clone()?)
        .stderr(out)
        .status()?;
    let text = std::fs::read(log).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
    let parsed = summary::parse(&text);
    println!("xtask: ci: krok {name}: {}", if status.success() { "proslo" } else { "SELHALO" });
    Ok(Step { name: name.to_string(), ok: status.success(), secs: t.elapsed().as_secs(), log: log.to_path_buf(), parsed })
}

/// Selhane sady jednou znovu samostatne (`--only`); jen rozbor.
fn repeat(wt: &Path, target: &Path, arch: &str, st: &Step, run_dir: &Path) -> Result<Vec<Repeat>> {
    let suites = summary::failed_suites(&st.parsed);
    if suites.is_empty() {
        return Ok(Vec::new());
    }
    let log = run_dir.join(format!("{arch}-opakovani.log"));
    let only = suites.join(",");
    let again = step(wt, target, &format!("opakovani {arch}"), &["test", "--arch", arch, "--only", &only, "--no-power"], &log)?;
    keep_serial_logs(&again, run_dir);
    let still = summary::failed_suites(&again.parsed);
    // Prosla = testy v QEMU dobehly (je souhrn poctu) a sada mezi
    // selhanymi neni; chyba sestaveni opakovani nic nedokazuje.
    let ran = !again.parsed.counts.is_empty();
    Ok(suites
        .into_iter()
        .map(|s| Repeat { step: st.name.clone(), passed: ran && !still.contains(&s), suite: s, log: log.clone() })
        .collect())
}

/// Seriove logy kroku se presunou z `target/` CI do adresare behu
/// (jinak by se v targetu hromadily).
fn keep_serial_logs(st: &Step, run_dir: &Path) {
    let dest = run_dir.join("serial");
    for p in &st.parsed.serial_logs {
        let Some(name) = p.file_name() else { continue };
        if std::fs::create_dir_all(&dest).is_ok() && std::fs::copy(p, dest.join(name)).is_ok() {
            let _ = std::fs::remove_file(p);
        }
    }
}

fn remove_serial_copies(run_dir: &Path) {
    let _ = std::fs::remove_dir_all(run_dir.join("serial"));
}

/// Drzi poslednich `keep` behu (jmena `YYYYMMDD-HHMMSS-<rev>` se radi
/// podle casu).
fn prune(runs: &Path, keep: usize) {
    let Ok(rd) = std::fs::read_dir(runs) else { return };
    let mut dirs: Vec<PathBuf> = rd.flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect();
    dirs.sort();
    let n = dirs.len().saturating_sub(keep.max(1));
    for d in &dirs[..n] {
        let _ = std::fs::remove_dir_all(d);
    }
}

/// Hooky z `tools/git-hooks` do adresare hooku repozitare; cizi hook se
/// neprepise.
fn install_hook(repo: &Path) -> Result<()> {
    let hooks = PathBuf::from(git(repo, &["rev-parse", "--path-format=absolute", "--git-path", "hooks"])?);
    std::fs::create_dir_all(&hooks)?;
    for name in ["post-merge", "post-commit"] {
        let src = std::fs::read(repo.join("tools/git-hooks").join(name))?;
        let dst = hooks.join(name);
        if let Ok(old) = std::fs::read(&dst)
            && old != src
        {
            return Err(format!("{}: jiny hook uz existuje, neprepisuji (sluc rucne)", dst.display()).into());
        }
        let mut f = File::create(&dst)?;
        f.write_all(&src)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&dst, std::fs::Permissions::from_mode(0o755))?;
        }
        println!("xtask: hook {}", dst.display());
    }
    Ok(())
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
