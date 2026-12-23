//! Jeden `cargo xtask` na jeden adresar `target`.
//!
//! Dva behy nad stejnym `target` si prepisuji vystupy: `check` druheho
//! behu nahradil jadro s `qemu-test` produkcnim a prvni beh pak v QEMU
//! skoncil na limitu sady (2026-12-23). Prikazy, ktere v `target` stavi
//! nebo spousteji QEMU, proto drzi zamek `target/xtask.lock` (zamek
//! souboru v OS, po konci procesu ho OS uvolni i po pade). Druhy beh
//! skonci hned s hlaskou, kdo zamek drzi. Behy v jinem `target`
//! (`xtask ci` ma vlastni, jiny worktree) se neblokuji.

use std::fs::{File, OpenOptions, TryLockError};
use std::io::Write;
use std::path::Path;

/// Prikazy, ktere zamek nepotrebuji (necti ani nezapisuji vystupy
/// sestaveni v `target`, nebo maji vlastni `target`).
const FREE: &[&str] = &["help", "-h", "--help", "ci", "idl", "symbolize", "update-key", "unicode-tables", "new-driver"];

/// Drzeny zamek (uvolni se s koncem procesu).
pub struct RunLock {
    _file: File,
}

/// Potrebuje prikaz zamek?
pub fn needed(command: Option<&str>) -> bool {
    command.is_some_and(|c| !FREE.contains(&c))
}

/// Vezme zamek v adresari `dir`; drzi-li ho jiny beh, chyba s jeho
/// popisem (pid, prikaz, zacatek).
pub fn acquire(dir: &Path, what: &str) -> Result<RunLock, String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let lock = dir.join("xtask.lock");
    let info = dir.join("xtask.lock.info");
    let file = OpenOptions::new().create(true).truncate(false).write(true).open(&lock).map_err(|e| format!("{}: {e}", lock.display()))?;
    match file.try_lock() {
        Ok(()) => {}
        Err(TryLockError::WouldBlock) => {
            let who = std::fs::read_to_string(&info).unwrap_or_default();
            return Err(format!(
                "v {} uz bezi jiny cargo xtask ({}); dva behy nad jednim target si prepisuji jadro a obrazy - pockej na nej, nebo pouzij jiny worktree / CARGO_TARGET_DIR",
                dir.display(),
                if who.trim().is_empty() { String::from("neznamy") } else { who.trim().to_string() }
            ));
        }
        Err(TryLockError::Error(e)) => return Err(format!("zamek {}: {e}", lock.display())),
    }
    // Popis drzitele pro hlasku druheho behu (zamceny soubor by na
    // Windows cist neslo).
    if let Ok(mut f) = File::create(&info) {
        let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
        let _ = write!(f, "pid {}, prikaz {what}, od {secs} s unix", std::process::id());
    }
    Ok(RunLock { _file: file })
}

#[cfg(test)]
#[path = "runlock_tests.rs"]
mod tests;
