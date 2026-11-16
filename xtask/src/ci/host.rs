//! Stav hostitele pro souhrn CI: kolik QEMU uz bezi (jina vlakna), zatez
//! CPU a velikost adresare CI. Chybejici udaj = `None` (souhrn napise `?`),
//! beh kvuli tomu neselze.

use std::path::Path;
use std::process::Command;

use super::summary::HostInfo;

pub fn info() -> HostInfo {
    HostInfo { other_qemu: qemu_count(), cpu_load: cpu_load() }
}

fn output(cmd: &mut Command) -> Option<String> {
    let o = cmd.output().ok()?;
    o.status.success().then(|| String::from_utf8_lossy(&o.stdout).into_owned())
}

/// Bezici procesy `qemu-system-*` (na Windows i QEMU spustene z WSL tu
/// nejsou videt; souhrn to bere jako dolni odhad).
fn qemu_count() -> Option<usize> {
    let text = if cfg!(windows) {
        output(Command::new("tasklist").args(["/FO", "CSV", "/NH"]))?
    } else {
        output(Command::new("ps").args(["-A", "-o", "comm="]))?
    };
    Some(text.lines().filter(|l| l.to_ascii_lowercase().contains("qemu-system")).count())
}

/// Prumerna zatez CPU v procentech (Windows: Win32_Processor; Linux:
/// load average za minutu vuci poctu jader).
fn cpu_load() -> Option<u32> {
    if cfg!(windows) {
        let t = output(Command::new("powershell").args([
            "-NoProfile",
            "-Command",
            "(Get-CimInstance Win32_Processor | Measure-Object LoadPercentage -Average).Average",
        ]))?;
        t.trim().split(['.', ',']).next()?.parse().ok()
    } else {
        let l: f64 = std::fs::read_to_string("/proc/loadavg").ok()?.split_whitespace().next()?.parse().ok()?;
        let n = std::thread::available_parallelism().map_or(1, |n| n.get()) as f64;
        Some((l / n * 100.0).round() as u32)
    }
}

/// Velikost stromu v bajtech (bez nasledovani odkazu).
pub fn dir_size(path: &Path) -> Option<u64> {
    let mut total = 0u64;
    let mut stack = vec![path.to_path_buf()];
    while let Some(p) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&p) else { continue };
        for e in rd.flatten() {
            let Ok(t) = e.file_type() else { continue };
            if t.is_dir() {
                stack.push(e.path());
            } else if t.is_file() {
                total += e.metadata().map_or(0, |m| m.len());
            }
        }
    }
    Some(total)
}
