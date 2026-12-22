use super::summary::*;
use super::*;

const LOG: &str = "\
xtask: testy knihoven na hostiteli prosly
[   12.5] cpu0 I syscall::misc: [init 120] [ok] zaklad: pamet
[   13.1] cpu0 I syscall::misc: [init 120] [SELHAL] sit: dns: cas vyprsel
[   14.0] cpu0 I syscall::misc: [init 120] [pomaly] gui: okno: 21000 ms
[   15.0] cpu0 I syscall::misc: [init 120] [SELHAL] sit: stav po sade: procesy fetch: 0 -> 1
[   16.0] cpu1 I syscall::misc: [init 120] [SELHAL] gui: okno: chybi
[   17.0] cpu0 I syscall::misc: [init 120] 459 testu userspace proslo, 3 selhalo
xtask: vystup seriove linky je v J:\\ci\\target\\serial-test-x86_64-42.log
xtask: chyba: testy selhaly (navratovy kod QEMU Some(35))
xtask: souhrn: !!! FIRMWARE/QEMU NENABEHL 1x (krok opakovan, neni to selhani testu)
xtask: souhrn:   firmware/QEMU nenabehl po restartu v QEMU: ...; log J:\\x.log
xtask: cas faze host testy: 200 s
xtask: cas faze check: 40 s
xtask: cas faze docs: 20 s
xtask: cas sady gui: 251900 ms
xtask: cas sady zaklad: 3400 ms
xtask: cas sady gui: 100 ms
xtask: krok skupina sit selhal: testy selhaly
xtask: krok skupina sit: SELHALO (85 s)
xtask: krok napajeni: proslo (40 s)
";

#[test]
fn phases_with_qemu_as_rest() {
    let st = Step { name: String::from("test x86_64"), ok: true, secs: 3000, log: PathBuf::from("x.log"), parsed: parse(LOG) };
    let ph = phases(&st);
    assert_eq!(ph, vec![(String::from("host testy"), 200), (String::from("check"), 40), (String::from("docs"), 20), (String::from("QEMU"), 2740)]);
    let md = markdown(&run_with(true, false));
    assert!(md.contains("host testy 0:03:20, check 0:00:40, docs 0:00:20, QEMU 0:45:40"), "{md}");
    assert!(json(&run_with(true, false)).contains("{\"name\":\"QEMU\",\"secs\":2740}"));
}

#[test]
fn parse_finds_failures_with_lines_and_everything_else() {
    let p = parse(LOG);
    assert_eq!(p.failures.len(), 3);
    assert_eq!(p.failures[0], Finding { line: 3, text: String::from("sit: dns: cas vyprsel") });
    assert_eq!(p.slow.len(), 1);
    assert_eq!(p.errors[0].line, 9);
    assert_eq!(p.counts, vec![String::from("459 testu userspace proslo, 3 selhalo")]);
    assert_eq!(p.serial_logs, vec![PathBuf::from("J:\\ci\\target\\serial-test-x86_64-42.log")]);
    assert_eq!(p.firmware.len(), 2);
    assert_eq!(failed_suites(&p), vec![String::from("sit"), String::from("gui")]);
}

fn run_with(ok: bool, flaky: bool) -> Run {
    Run {
        rev: String::from("0123456789abcdef"),
        describe: String::from("v0.4-12-g0123456"),
        subject: String::from("test \"uvozovky\""),
        started: String::from("2026-11-16 12:00:00"),
        secs: 3725,
        host: HostInfo { other_qemu: Some(2), cpu_load: Some(37) },
        disk_bytes: Some(3 << 30),
        steps: vec![Step { name: String::from("test x86_64"), ok, secs: 3000, log: PathBuf::from("runs/x/x86_64.log"), parsed: parse(LOG) }],
        repeats: vec![Repeat { step: String::from("test x86_64"), suite: String::from("sit"), passed: flaky, log: PathBuf::from("runs/x/x86_64-opakovani.log") }],
    }
}

#[test]
fn markdown_is_readable_without_logs() {
    let md = markdown(&run_with(false, true));
    assert!(md.starts_with("# CI 0123456789 - CERVENA"), "{md}");
    assert!(md.contains("doba 1:02:05"), "{md}");
    assert!(md.contains("cizich QEMU 2, zatez CPU 37 %"), "{md}");
    assert!(md.contains("varovani: bezela jina QEMU"), "{md}");
    assert!(md.contains("sit: dns: cas vyprsel (`runs/x/x86_64.log:3`)"), "{md}");
    assert!(md.contains("NESTABILNI"), "{md}");
    assert!(md.contains("Zaseknuti firmwaru (1x)"), "{md}");
    assert!(md.contains("3.0 GiB"), "{md}");
}

#[test]
fn flaky_is_never_green() {
    let r = run_with(false, true);
    assert!(!r.ok(), "nestabilni sada beh nezazeleni");
    assert!(run_with(true, false).ok());
}

#[test]
fn json_escapes_and_carries_counts() {
    let j = json(&run_with(false, true));
    assert!(j.contains("\"subject\":\"test \\\"uvozovky\\\"\""), "{j}");
    assert!(j.contains("\"ok\":false"), "{j}");
    assert!(j.contains("\"firmware_stuck\":1"), "{j}");
    assert!(j.contains("\"flaky\":true"), "{j}");
    assert!(j.contains("\"line\":3"), "{j}");
}

#[test]
fn suite_times_summed_and_reported() {
    let p = parse(LOG);
    assert_eq!(p.suite_times, vec![(String::from("gui"), 252_000), (String::from("zaklad"), 3400)]);
    let md = markdown(&run_with(true, false));
    assert!(md.contains("## Casy sad") && md.contains("gui 252.0 s, zaklad 3.4 s"), "{md}");
    assert!(json(&run_with(true, false)).contains("{\"suite\":\"gui\",\"ms\":252000}"));
}

#[test]
fn qemu_steps_listed_like_groups() {
    let p = parse(LOG);
    assert_eq!(p.test_steps, vec![(String::from("skupina sit"), false, 85), (String::from("napajeni"), true, 40)]);
    let md = markdown(&run_with(false, false));
    assert!(md.contains("skupina sit SELHALO 0:01:25, napajeni proslo 0:00:40"), "{md}");
    assert!(json(&run_with(false, false)).contains("{\"name\":\"napajeni\",\"ok\":true,\"secs\":40}"));
}

#[test]
fn utc_formats_known_dates() {
    assert_eq!(utc(0).0, "1970-01-01 00:00:00");
    // 2026-11-16 12:34:56 UTC
    assert_eq!(utc(1_794_832_496), (String::from("2026-11-16 12:34:56"), String::from("20261116-123456")));
}

#[test]
fn args_reject_repeat_until_green() {
    assert!(parse_args(&["--repeat-failed".into(), "2".into()]).is_err());
    let a = parse_args(&["--queue".into(), "--rev".into(), "abc".into(), "--arch".into(), "x86_64".into()]).unwrap();
    assert!(a.queue && a.rev == "abc" && a.archs == ["x86_64"]);
}

#[test]
fn prune_keeps_newest_runs() {
    let d = std::env::temp_dir().join(format!("ci-prune-{}", std::process::id()));
    for n in ["20261101-000000-a", "20261102-000000-b", "20261103-000000-c"] {
        std::fs::create_dir_all(d.join(n)).unwrap();
    }
    prune(&d, 2);
    let mut left: Vec<String> = std::fs::read_dir(&d).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    left.sort();
    assert_eq!(left, ["20261102-000000-b", "20261103-000000-c"]);
    let _ = std::fs::remove_dir_all(&d);
}
