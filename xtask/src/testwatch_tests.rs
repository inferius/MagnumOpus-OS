use super::*;
use crate::testgroups::SUITE_LIMIT;

fn s(names: &[&str]) -> Vec<String> {
    names.iter().map(|n| n.to_string()).collect()
}

const P: &str = "[  10.000000] cpu0 I syscall::misc: [init 120] ";

#[test]
fn boot_limit_until_first_suite() {
    let t0 = Instant::now();
    let w = SuiteWatch::new(&s(&["zaklad"]), 1, t0);
    assert!(w.check(t0 + BOOT_LIMIT).is_none());
    let e = w.check(t0 + BOOT_LIMIT + Duration::from_secs(1)).unwrap();
    assert!(e.contains("start do prvni sady"), "{e}");
}

#[test]
fn suite_limit_names_suite_and_last_test() {
    let t0 = Instant::now();
    let mut w = SuiteWatch::new(&s(&["zaklad", "ssh"]), 1, t0);
    w.feed(&format!("{P}init: sada zaklad zacatek\n{P}[ok] zaklad: a\n{P}init: sada zaklad konec 1500 ms\n"), t0);
    let t1 = t0 + Duration::from_secs(5);
    w.feed(&format!("{P}init: sada ssh zacatek\n{P}[ok] ssh: prihlaseni klicem\n"), t1);
    assert!(w.check(t1 + SUITE_LIMIT).is_none());
    let e = w.check(t1 + SUITE_LIMIT + Duration::from_secs(2)).unwrap();
    assert!(e.contains("sada 'ssh' bezi") && e.contains("limit 300 s") && e.contains("ssh: prihlaseni klicem"), "{e}");
}

#[test]
fn between_suites_and_after_last() {
    let t0 = Instant::now();
    let mut w = SuiteWatch::new(&s(&["gui"]), 1, t0);
    w.feed(&format!("{P}init: sada gui zacatek\n"), t0);
    // Dlouha sada s vlastnim limitem.
    assert!(w.check(t0 + Duration::from_secs(900)).is_none());
    let t1 = t0 + Duration::from_secs(1000);
    w.feed(&format!("{P}init: sada gui konec 1000000 ms\n"), t1);
    assert!(w.check(t1 + BETWEEN_LIMIT).is_none());
    let e = w.check(t1 + BETWEEN_LIMIT + Duration::from_secs(1)).unwrap();
    assert!(e.contains("po sade 'gui'"), "{e}");
}

#[test]
fn total_cap_is_sum_of_limits() {
    let t0 = Instant::now();
    let w = SuiteWatch::new(&s(&["zaklad", "gui"]), 2, t0);
    let want = BOOT_LIMIT + (SUITE_LIMIT + Duration::from_secs(1200) + BETWEEN_LIMIT * 2) * 2;
    assert_eq!(w.total(), want);
}

#[test]
fn times_sum_repeats_and_sort() {
    let t0 = Instant::now();
    let mut w = SuiteWatch::new(&s(&["a", "b"]), 2, t0);
    w.feed(&format!("{P}init: sada a konec 100 ms\n{P}init: sada b konec 900 ms\n{P}init: sada a konec 50 ms\n"), t0);
    assert_eq!(w.times(), vec![(String::from("b"), 900), (String::from("a"), 150)]);
}

#[test]
fn poll_reads_incrementally() {
    let dir = std::env::temp_dir().join(format!("testwatch-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let log = dir.join("serial.log");
    std::fs::write(&log, format!("{P}init: sada x zacatek\n{P}init: sada x kon")).unwrap();
    let t0 = Instant::now();
    let mut w = SuiteWatch::new(&s(&["x"]), 1, t0);
    assert!(w.poll(&log, t0).is_none());
    // Nedopsany radek se nezpracuje; dopsani ho dokonci.
    assert!(w.times().is_empty());
    let mut f = std::fs::OpenOptions::new().append(true).open(&log).unwrap();
    std::io::Write::write_all(&mut f, b"ec 7 ms\n").unwrap();
    drop(f);
    assert!(w.poll(&log, t0 + Duration::from_secs(1)).is_none());
    assert_eq!(w.times(), vec![(String::from("x"), 7)]);
    let _ = std::fs::remove_dir_all(&dir);
}
