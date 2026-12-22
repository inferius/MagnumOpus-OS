//! Hlidani behu testu userspace podle postupu (ne pevny limit celeho
//! behu): init vypise `init: sada <x> zacatek` a `init: sada <x> konec
//! <ms> ms` (`user/init/src/tests/mod.rs`), xtask cte seriovou linku.
//!
//! - start QEMU -> prvni sada: [`BOOT_LIMIT`] (firmware hlida jeste
//!   `bootwatch.rs`, jadro a sluzby nabihaji);
//! - kazda sada: svuj limit (`testgroups::suite_limit`);
//! - mezi sadami a po posledni (stav po sade, uklid, konec behu):
//!   [`BETWEEN_LIMIT`];
//! - celkovy strop jako pojistka: start + soucet limitu vybranych sad.
//!
//! Pri vyprseni hlaska rekne, ktera sada bezela a posledni hotovy test.
//! Z konce sad vznikne tabulka casu (`report`, v souhrnu `xtask ci`).

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use std::time::{Duration, Instant};

use crate::testgroups::suite_limit;

/// Od startu QEMU k prvni sade (firmware, jadro, self-testy, sluzby).
pub const BOOT_LIMIT: Duration = Duration::from_secs(300);
/// Mezi sadami a po posledni (snimek stavu, uklid, vypnuti).
pub const BETWEEN_LIMIT: Duration = Duration::from_secs(120);
/// Znacky initu.
const MARK: &str = "init: sada ";
/// Radek casu sady ve vystupu xtask (cte `ci/summary.rs`).
pub const TIME_LINE: &str = "xtask: cas sady ";
const POLL: Duration = Duration::from_millis(500);

enum Phase {
    Boot,
    Suite(String),
    /// Po sade (jmeno posledni hotove).
    After(String),
}

pub struct SuiteWatch {
    phase: Phase,
    since: Instant,
    start: Instant,
    total: Duration,
    last_test: Option<String>,
    times: Vec<(String, u64)>,
    pos: u64,
    partial: String,
    last_poll: Option<Instant>,
}

impl SuiteWatch {
    /// Hlidani behu vybranych sad (`repeat` kol).
    pub fn new(suites: &[String], repeat: usize, now: Instant) -> Self {
        let per_round: Duration = suites.iter().map(|s| suite_limit(s) + BETWEEN_LIMIT).sum();
        Self {
            phase: Phase::Boot,
            since: now,
            start: now,
            total: BOOT_LIMIT + per_round * repeat.max(1) as u32,
            last_test: None,
            times: Vec::new(),
            pos: 0,
            partial: String::new(),
            last_poll: None,
        }
    }

    /// Celkovy strop behu.
    pub fn total(&self) -> Duration {
        self.total
    }

    /// Precte nove radky logu a zkontroluje limity; `Some(hlaska)` = beh
    /// je zaseknuty.
    pub fn poll(&mut self, serial_log: &Path, now: Instant) -> Option<String> {
        if self.last_poll.is_some_and(|t| now.duration_since(t) < POLL) {
            return None;
        }
        self.last_poll = Some(now);
        if let Ok(mut f) = File::open(serial_log)
            && f.seek(SeekFrom::Start(self.pos)).is_ok()
        {
            let mut buf = Vec::new();
            if f.read_to_end(&mut buf).is_ok() {
                self.pos += buf.len() as u64;
                self.partial.push_str(&String::from_utf8_lossy(&buf));
                if let Some(end) = self.partial.rfind('\n') {
                    let lines: String = self.partial.drain(..=end).collect();
                    self.feed(&lines, now);
                }
            }
        }
        self.check(now)
    }

    /// Zpracuje cele radky logu (host testy volaji primo).
    pub fn feed(&mut self, text: &str, now: Instant) {
        for line in text.lines() {
            if let Some(at) = line.find(MARK) {
                let rest = line[at + MARK.len()..].trim_end();
                if let Some(name) = rest.strip_suffix(" zacatek") {
                    self.phase = Phase::Suite(name.to_string());
                    self.since = now;
                } else if let Some((name, ms)) = rest.rsplit_once(" konec ")
                    && let Some(ms) = ms.strip_suffix(" ms").and_then(|m| m.trim().parse().ok())
                {
                    self.times.push((name.to_string(), ms));
                    self.phase = Phase::After(name.to_string());
                    self.since = now;
                }
            } else if let Some(at) = line.find("[ok] ").or_else(|| line.find("[SELHAL] ")) {
                self.last_test = Some(line[at..].chars().take(160).collect());
            }
        }
    }

    /// Kontrola limitu v okamziku `now`.
    pub fn check(&self, now: Instant) -> Option<String> {
        let in_phase = now.duration_since(self.since);
        let last = self.last_test.as_deref().unwrap_or("-");
        let (limit, what) = match &self.phase {
            Phase::Boot => (BOOT_LIMIT, String::from("start do prvni sady")),
            Phase::Suite(s) => (suite_limit(s), format!("sada '{s}'")),
            Phase::After(s) => (BETWEEN_LIMIT, format!("po sade '{s}' (stav, uklid, dalsi sada nebo konec)")),
        };
        if in_phase > limit {
            return Some(format!(
                "testy se zasekly: {what} bezi {} s (limit {} s); posledni hotovy test: {last}",
                in_phase.as_secs(),
                limit.as_secs()
            ));
        }
        let all = now.duration_since(self.start);
        if all > self.total {
            return Some(format!(
                "testy nedobehly do celkoveho stropu {} s (soucet limitu vybranych sad); prave: {what}; posledni hotovy test: {last}",
                self.total.as_secs()
            ));
        }
        None
    }

    /// Casy hotovych sad (jmeno, ms; opakovane sady scitane), od nejdelsi.
    pub fn times(&self) -> Vec<(String, u64)> {
        let mut out: Vec<(String, u64)> = Vec::new();
        for (n, ms) in &self.times {
            match out.iter_mut().find(|(x, _)| x == n) {
                Some((_, t)) => *t += ms,
                None => out.push((n.clone(), *ms)),
            }
        }
        out.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        out
    }

    /// Vypise casy sad (`xtask: cas sady <jmeno>: <ms> ms`).
    pub fn report(&self, arch: &str) {
        let t = self.times();
        if t.is_empty() {
            return;
        }
        let sum: u64 = t.iter().map(|(_, ms)| ms).sum();
        println!("xtask: casy sad ({arch}, soucet {} s, od nejdelsi):", sum / 1000);
        for (n, ms) in t {
            println!("{TIME_LINE}{n}: {ms} ms");
        }
    }
}

#[cfg(test)]
#[path = "testwatch_tests.rs"]
mod tests;
