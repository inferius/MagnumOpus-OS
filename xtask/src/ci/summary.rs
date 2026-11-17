//! Souhrn behu CI z logu kroku: selhani s cestou a radkem, nestabilni
//! (z `--repeat-failed`) oddelene, zaseknuti firmwaru, pomale testy, casy,
//! zatez hostitele a misto na disku. `souhrn.md` pro cloveka, `souhrn.json`
//! pro nastroje; oboje se da precist bez logu.

use std::fmt::Write as _;
use std::path::PathBuf;

/// Radek logu s nalezem (cislo radku od 1, text bez casove znacky).
#[derive(Clone, Debug, PartialEq)]
pub struct Finding {
    pub line: usize,
    pub text: String,
}

/// Co se z logu jednoho kroku vycte.
#[derive(Default, Debug)]
pub struct Parsed {
    /// `[SELHAL] <sada>: ...` (testy userspace i stav po sade).
    pub failures: Vec<Finding>,
    /// `xtask: chyba: ...` (konec kroku s chybou, i mimo testy userspace).
    pub errors: Vec<Finding>,
    /// `[pomaly] ...`.
    pub slow: Vec<Finding>,
    /// `xtask: souhrn: ...` (zaseknuti firmwaru, `bootwatch.rs`).
    pub firmware: Vec<String>,
    /// Seriove logy behu QEMU (`xtask: vystup seriove linky je v ...`).
    pub serial_logs: Vec<PathBuf>,
    /// `N testu userspace proslo, M selhalo` (kazdy beh QEMU).
    pub counts: Vec<String>,
    /// Faze kroku s casem (`xtask: cas faze <jmeno>: <s> s`): host testy,
    /// check, docs; QEMU je zbytek doby kroku ([`phases`]).
    pub phases: Vec<(String, u64)>,
    /// Casy sad (`xtask: cas sady <jmeno>: <ms> ms`, `testwatch.rs`),
    /// soucet pres skupiny a opakovani.
    pub suite_times: Vec<(String, u64)>,
    /// Kroky QEMU (`xtask: krok <x>: proslo|SELHALO (<s> s)`, `testrun.rs`):
    /// skupiny sad i zvlastni behy (napajeni, release, ...).
    pub test_steps: Vec<(String, bool, u64)>,
}

const FAIL: &str = "[SELHAL] ";
const SLOW: &str = "[pomaly] ";
const ERROR: &str = "xtask: chyba: ";
const FIRMWARE: &str = "xtask: souhrn: ";
const SERIAL: &str = "xtask: vystup seriove linky je v ";
const COUNT: &str = "testu userspace proslo";
const PHASE: &str = "xtask: cas faze ";
const SUITE_TIME: &str = crate::testwatch::TIME_LINE;
const TEST_STEP: &str = crate::testrun::STEP_LINE;

/// Rozebere log kroku (stdout a stderr `cargo xtask test`).
pub fn parse(log: &str) -> Parsed {
    let mut p = Parsed::default();
    for (i, line) in log.lines().enumerate() {
        let f = |at: usize| Finding { line: i + 1, text: line[at..].trim().to_string() };
        if let Some(at) = line.find(FAIL) {
            p.failures.push(f(at + FAIL.len()));
        } else if let Some(at) = line.find(SLOW) {
            p.slow.push(f(at + SLOW.len()));
        } else if let Some(at) = line.find(ERROR) {
            p.errors.push(f(at + ERROR.len()));
        } else if let Some(rest) = line.strip_prefix(FIRMWARE) {
            p.firmware.push(rest.trim_end().to_string());
        } else if let Some(rest) = line.strip_prefix(PHASE)
            && let Some((name, secs)) = rest.rsplit_once(": ")
            && let Some(secs) = secs.trim().strip_suffix(" s").and_then(|n| n.parse().ok())
        {
            p.phases.push((name.to_string(), secs));
        } else if let Some(rest) = line.strip_prefix(TEST_STEP)
            && let Some((name, res)) = rest.rsplit_once(": ")
            && let Some((word, secs)) = res.trim().split_once(" (")
            && (word == "proslo" || word == "SELHALO")
            && let Some(secs) = secs.strip_suffix(" s)").and_then(|n| n.parse().ok())
        {
            p.test_steps.push((name.to_string(), word == "proslo", secs));
        } else if let Some(rest) = line.strip_prefix(SUITE_TIME)
            && let Some((name, ms)) = rest.rsplit_once(": ")
            && let Some(ms) = ms.trim().strip_suffix(" ms").and_then(|n| n.parse::<u64>().ok())
        {
            match p.suite_times.iter_mut().find(|(n, _)| n == name) {
                Some((_, t)) => *t += ms,
                None => p.suite_times.push((name.to_string(), ms)),
            }
        } else if let Some(rest) = line.strip_prefix(SERIAL) {
            p.serial_logs.push(PathBuf::from(rest.trim()));
        } else if let Some(start) = count_start(line) {
            p.counts.push(line[start..].trim().to_string());
        }
    }
    p
}

/// Zacatek "N testu userspace proslo, ..." v radku s prefixem jadra.
fn count_start(line: &str) -> Option<usize> {
    let end = line.find(COUNT)?;
    let digits = line[..end].trim_end();
    let start = digits.rfind(|c: char| !c.is_ascii_digit()).map_or(0, |i| i + 1);
    (start < digits.len()).then_some(start)
}

/// Faze kroku vcetne QEMU (zbytek doby kroku po ostatnich fazich).
pub fn phases(st: &Step) -> Vec<(String, u64)> {
    let mut out = st.parsed.phases.clone();
    let rest = st.secs.saturating_sub(out.iter().map(|(_, s)| s).sum());
    out.push((String::from("QEMU"), rest));
    out
}

/// Sady ze selhani (`<sada>: ...`), bez duplicit, v poradi logu.
pub fn failed_suites(p: &Parsed) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for f in &p.failures {
        if let Some((suite, _)) = f.text.split_once(": ")
            && !out.iter().any(|s| s == suite)
        {
            out.push(suite.to_string());
        }
    }
    out
}

/// Jeden krok behu.
pub struct Step {
    pub name: String,
    pub ok: bool,
    pub secs: u64,
    /// Log kroku (v adresari behu; u zeleneho behu se po souhrnu smaze).
    pub log: PathBuf,
    pub parsed: Parsed,
}

/// Opakovani selhane sady (`--repeat-failed`).
pub struct Repeat {
    pub step: String,
    pub suite: String,
    /// Prosla v opakovani = nestabilni (beh je presto cerveny).
    pub passed: bool,
    pub log: PathBuf,
}

pub struct HostInfo {
    /// Bezicich QEMU mimo tento beh (na zacatku).
    pub other_qemu: Option<usize>,
    /// Zatez CPU v procentech na zacatku.
    pub cpu_load: Option<u32>,
}

pub struct Run {
    pub rev: String,
    pub describe: String,
    pub subject: String,
    /// Zacatek (UTC, `YYYY-MM-DD HH:MM:SS`).
    pub started: String,
    pub secs: u64,
    pub host: HostInfo,
    /// Velikost `MO_CI_DIR` po behu.
    pub disk_bytes: Option<u64>,
    pub steps: Vec<Step>,
    pub repeats: Vec<Repeat>,
}

impl Run {
    /// Zelena = vsechny kroky prosly. Nestabilni (prosla az v opakovani)
    /// zelena neni.
    pub fn ok(&self) -> bool {
        self.steps.iter().all(|s| s.ok)
    }

    /// Pocet zaseknuti firmwaru ze zahlavi souhrnu kroku
    /// (`!!! FIRMWARE/QEMU NENABEHL <n>x ...`).
    pub fn firmware_stuck(&self) -> usize {
        self.steps.iter().flat_map(|s| s.parsed.firmware.iter()).filter_map(|l| stuck_count(l)).sum()
    }
}

pub fn duration(secs: u64) -> String {
    format!("{}:{:02}:{:02}", secs / 3600, secs / 60 % 60, secs % 60)
}

fn gib(b: u64) -> String {
    format!("{:.1} GiB", b as f64 / (1u64 << 30) as f64)
}

/// `souhrn.md`.
pub fn markdown(r: &Run) -> String {
    let mut s = String::new();
    let state = if r.ok() { "ZELENA" } else { "CERVENA" };
    let _ = writeln!(s, "# CI {} - {state}\n", short(&r.rev));
    let _ = writeln!(s, "- revize: `{}` ({}) {}", r.rev, r.describe, r.subject);
    let _ = writeln!(s, "- zacatek: {} UTC, doba {}", r.started, duration(r.secs));
    let qemu = r.host.other_qemu.map_or(String::from("?"), |n| n.to_string());
    let cpu = r.host.cpu_load.map_or(String::from("?"), |n| format!("{n} %"));
    let _ = writeln!(s, "- hostitel na zacatku: cizich QEMU {qemu}, zatez CPU {cpu}");
    if r.host.other_qemu.is_some_and(|n| n > 0) {
        let _ = writeln!(s, "- **varovani: bezela jina QEMU - casy a nestabilita jsou mene prukazne**");
    }
    if let Some(b) = r.disk_bytes {
        let _ = writeln!(s, "- MO_CI_DIR: {}", gib(b));
    }
    let _ = writeln!(s, "\n## Kroky\n\n| krok | vysledek | doba | faze | testy |\n|---|---|---|---|---|");
    for st in &r.steps {
        let res = if st.ok { "proslo" } else { "SELHALO" };
        let ph: Vec<String> = phases(st).iter().map(|(n, t)| format!("{n} {}", duration(*t))).collect();
        let _ = writeln!(s, "| {} | {res} | {} | {} | {} |", st.name, duration(st.secs), ph.join(", "), st.parsed.counts.join("; "));
    }
    let fails: Vec<(&Step, &Finding)> = r.steps.iter().flat_map(|st| st.parsed.failures.iter().chain(&st.parsed.errors).map(move |f| (st, f))).collect();
    if !fails.is_empty() {
        let _ = writeln!(s, "\n## Selhani\n");
        for (st, f) in fails {
            let _ = writeln!(s, "- [{}] {} (`{}:{}`)", st.name, f.text, st.log.display(), f.line);
        }
    }
    if !r.repeats.is_empty() {
        let _ = writeln!(s, "\n## Opakovani selhanych sad (--repeat-failed; nestabilni neni zelena)\n");
        for rp in &r.repeats {
            let what = if rp.passed { "NESTABILNI (prosla az v opakovani)" } else { "selhala i v opakovani" };
            let _ = writeln!(s, "- [{}] {}: {what} (`{}`)", rp.step, rp.suite, rp.log.display());
        }
    }
    let fw: Vec<(&Step, &String)> = r.steps.iter().flat_map(|st| st.parsed.firmware.iter().map(move |l| (st, l))).collect();
    if !fw.is_empty() {
        let _ = writeln!(s, "\n## Zaseknuti firmwaru ({}x)\n", r.firmware_stuck());
        for (st, l) in fw {
            let _ = writeln!(s, "- [{}] {}", st.name, l.trim());
        }
    }
    let stepped: Vec<&Step> = r.steps.iter().filter(|st| !st.parsed.test_steps.is_empty()).collect();
    if !stepped.is_empty() {
        let _ = writeln!(s, "
## Behy QEMU (skupiny a zvlastni kroky)
");
        for st in stepped {
            let list: Vec<String> = st
                .parsed
                .test_steps
                .iter()
                .map(|(n, ok, secs)| format!("{n} {} {}", if *ok { "proslo" } else { "SELHALO" }, duration(*secs)))
                .collect();
            let _ = writeln!(s, "- [{}] {}", st.name, list.join(", "));
        }
    }
    let timed: Vec<&Step> = r.steps.iter().filter(|st| !st.parsed.suite_times.is_empty()).collect();
    if !timed.is_empty() {
        let _ = writeln!(s, "\n## Casy sad (nejdelsi; kde mizi cas)\n");
        for st in timed {
            let mut t = st.parsed.suite_times.clone();
            t.sort_by(|a, b| b.1.cmp(&a.1));
            let sum: u64 = t.iter().map(|(_, ms)| ms).sum();
            let top: Vec<String> = t.iter().take(12).map(|(n, ms)| format!("{n} {:.1} s", *ms as f64 / 1000.0)).collect();
            let _ = writeln!(s, "- [{}] soucet {} s: {}", st.name, sum / 1000, top.join(", "));
        }
    }
    let slow: Vec<(&Step, &Finding)> = r.steps.iter().flat_map(|st| st.parsed.slow.iter().map(move |f| (st, f))).collect();
    if !slow.is_empty() {
        let _ = writeln!(s, "\n## Pomale testy\n");
        for (st, f) in slow {
            let _ = writeln!(s, "- [{}] {}", st.name, f.text);
        }
    }
    s
}

fn esc(t: &str) -> String {
    let mut o = String::with_capacity(t.len() + 2);
    o.push('"');
    for c in t.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            '\n' => o.push_str("\\n"),
            '\r' => o.push_str("\\r"),
            '\t' => o.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                let _ = write!(o, "\\u{:04x}", c as u32);
            }
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

fn opt<T: ToString>(v: Option<T>) -> String {
    v.map_or(String::from("null"), |x| x.to_string())
}

fn findings(list: &[Finding], log: &std::path::Path) -> String {
    let items: Vec<String> = list
        .iter()
        .map(|f| format!("{{\"text\":{},\"log\":{},\"line\":{}}}", esc(&f.text), esc(&log.display().to_string()), f.line))
        .collect();
    format!("[{}]", items.join(","))
}

/// `souhrn.json`.
pub fn json(r: &Run) -> String {
    let steps: Vec<String> = r
        .steps
        .iter()
        .map(|st| {
            format!(
                "{{\"name\":{},\"ok\":{},\"secs\":{},\"phases\":[{}],\"log\":{},\"failures\":{},\"errors\":{},\"slow\":{},\"firmware\":[{}],\"counts\":[{}],\"suite_times\":[{}],\"test_steps\":[{}]}}",
                esc(&st.name),
                st.ok,
                st.secs,
                phases(st).iter().map(|(n, t)| format!("{{\"name\":{},\"secs\":{t}}}", esc(n))).collect::<Vec<_>>().join(","),
                esc(&st.log.display().to_string()),
                findings(&st.parsed.failures, &st.log),
                findings(&st.parsed.errors, &st.log),
                findings(&st.parsed.slow, &st.log),
                st.parsed.firmware.iter().map(|l| esc(l.trim())).collect::<Vec<_>>().join(","),
                st.parsed.counts.iter().map(|l| esc(l)).collect::<Vec<_>>().join(","),
                st.parsed.suite_times.iter().map(|(n, ms)| format!("{{\"suite\":{},\"ms\":{ms}}}", esc(n))).collect::<Vec<_>>().join(","),
                st.parsed.test_steps.iter().map(|(n, ok, secs)| format!("{{\"name\":{},\"ok\":{ok},\"secs\":{secs}}}", esc(n))).collect::<Vec<_>>().join(","),
            )
        })
        .collect();
    let repeats: Vec<String> = r
        .repeats
        .iter()
        .map(|rp| format!("{{\"step\":{},\"suite\":{},\"flaky\":{},\"log\":{}}}", esc(&rp.step), esc(&rp.suite), rp.passed, esc(&rp.log.display().to_string())))
        .collect();
    format!(
        "{{\"rev\":{},\"describe\":{},\"subject\":{},\"started\":{},\"secs\":{},\"ok\":{},\"other_qemu\":{},\"cpu_load\":{},\"disk_bytes\":{},\"firmware_stuck\":{},\"steps\":[{}],\"repeats\":[{}]}}\n",
        esc(&r.rev),
        esc(&r.describe),
        esc(&r.subject),
        esc(&r.started),
        r.secs,
        r.ok(),
        opt(r.host.other_qemu),
        opt(r.host.cpu_load),
        opt(r.disk_bytes),
        r.firmware_stuck(),
        steps.join(","),
        repeats.join(","),
    )
}

pub fn short(rev: &str) -> &str {
    &rev[..rev.len().min(10)]
}

/// Cas UTC `YYYY-MM-DD HH:MM:SS` a `YYYYMMDD-HHMMSS` ze sekund od 1970.
pub fn utc(secs: u64) -> (String, String) {
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    // Prevod dnu na datum (H. Hinnant, civil_from_days).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    let (h, mi, s) = (rem / 3600, rem / 60 % 60, rem % 60);
    (format!("{y:04}-{m:02}-{d:02} {h:02}:{mi:02}:{s:02}"), format!("{y:04}{m:02}{d:02}-{h:02}{mi:02}{s:02}"))
}

/// `<n>` ze zahlavi `... NENABEHL <n>x ...`.
pub fn stuck_count(line: &str) -> Option<usize> {
    let rest = &line[line.find("NENABEHL ")? + "NENABEHL ".len()..];
    let n = rest.split('x').next()?;
    n.parse().ok()
}
