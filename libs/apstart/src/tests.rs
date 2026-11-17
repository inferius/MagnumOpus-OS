//! Testy na hostiteli: vlakna hraji BSP a AP, zdrzeni simuluje pomale nebo
//! nenabehle CPU (a pretizeneho hostitele QEMU).

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use super::*;

const MS: u64 = 1_000_000;

/// Spolecny cas v ns pro obe strany.
fn clock() -> impl Fn() -> u64 + Clone + Send + 'static {
    let start = Instant::now();
    move || start.elapsed().as_nanos() as u64
}

/// Citac cyklu AP posunuty o `shift` proti BSP.
fn cycles(now: impl Fn() -> u64, shift: u64) -> impl Fn() -> u64 {
    move || now().wrapping_add(shift)
}

#[test]
fn claim_poradi() {
    let c = Claim::new();
    c.expect(1);
    assert!(!c.started(1));
    assert!(c.arrive(1));
    assert!(c.started(1));
    // CPU se ohlasilo tesne pred terminem: bezi.
    assert!(!c.give_up(1));
    // Dalsi CPU: nikdo nedorazil, start zrusen, pozdni AP se zastavi.
    c.expect(2);
    assert!(c.give_up(2));
    assert!(!c.arrive(2));
    assert!(!c.started(2));
}

#[test]
fn claim_pozdni_ap_neprevezme_dalsi_start() {
    let c = Claim::new();
    c.expect(1);
    assert!(c.give_up(1));
    // BSP startuje dalsi CPU se stejnym indexem: stary AP 1 by se mohl
    // prihlasit - proto ho architektura zastavi (x86 INIT) a da novemu CPU
    // cista data. Jiny index se prihlasit nesmi nikdy.
    c.expect(2);
    assert!(!c.arrive(1));
    assert!(!c.arrive(3));
    assert!(c.arrive(2));
}

#[test]
fn claim_zavod_vzdy_jednoznacny() {
    for i in 0..300u64 {
        let c = Arc::new(Claim::new());
        c.expect(1);
        let ap = {
            let c = c.clone();
            thread::spawn(move || c.arrive(1))
        };
        if i % 2 == 0 {
            thread::yield_now();
        }
        let abandoned = c.give_up(1);
        let arrived = ap.join().unwrap();
        assert_eq!(abandoned, !arrived, "kolo {i}");
        assert_eq!(c.started(1), arrived);
    }
}

fn run_ap(s: &Arc<ClockSync>, index: u64, delay_ms: u64, timeout_ms: u64, shift: u64) -> thread::JoinHandle<Answer> {
    let s = s.clone();
    let now = clock();
    thread::spawn(move || {
        thread::sleep(Duration::from_millis(delay_ms));
        let deadline = now() + timeout_ms * MS;
        s.answer(index, 8, deadline, now.clone(), cycles(now, shift))
    })
}

#[test]
fn mereni_a_korekce() {
    let s = Arc::new(ClockSync::new());
    let now = clock();
    let ap = run_ap(&s, 1, 0, 5_000, 1_000_000_000);
    let m = s.measure(1, 8, now() + 5_000 * MS, now.clone(), now.clone());
    let Measure::Offset { offset, window } = m else { panic!("{m:?}") };
    // Posun 1e9 ns v ramci nejistoty (vlakna maji ruzne starty hodin).
    assert!((offset - 1_000_000_000).unsigned_abs() <= window + 50 * MS, "{offset} {window}");
    assert!(s.publish(1, -offset, now() + 5_000 * MS, now.clone()));
    assert_eq!(ap.join().unwrap(), Answer::Fix(-offset));
}

/// Nalez z plne sady: hostitel pretizeny, BSP se k mereni dostal az po
/// terminu AP. Driv BSP cekal na odpoved navzdy (start se zasekl).
#[test]
fn ap_vzdal_bsp_se_nezasekne() {
    let s = Arc::new(ClockSync::new());
    let now = clock();
    let ap = run_ap(&s, 1, 0, 20, 0);
    assert_eq!(ap.join().unwrap(), Answer::TimedOut);
    let t = now();
    // Termin BSP dlouhy: musi skoncit hned podle priznaku AP, ne terminem.
    assert_eq!(s.measure(1, 8, t + 60_000 * MS, now.clone(), now.clone()), Measure::ApGaveUp);
    assert!(now() - t < 1_000 * MS);
}

/// AP vzda mereni uprostred (BSP po prvnim kole stoji).
#[test]
fn ap_vzdal_mezi_koly() {
    let s = Arc::new(ClockSync::new());
    let now = clock();
    let ap = run_ap(&s, 1, 0, 50, 0);
    // Jedno kolo projde, pak BSP "zamrzne" (pretizeny hostitel).
    assert!(matches!(s.measure(1, 1, now() + 5_000 * MS, now.clone(), now.clone()), Measure::Offset { .. }));
    assert_eq!(ap.join().unwrap(), Answer::TimedOut);
    assert_eq!(s.measure(1, 8, now() + 60_000 * MS, now.clone(), now.clone()), Measure::ApGaveUp);
}

#[test]
fn ap_neodpovida_bsp_po_terminu_pokracuje() {
    let s = ClockSync::new();
    let now = clock();
    let t = now();
    assert_eq!(s.measure(1, 8, t + 30 * MS, now.clone(), now.clone()), Measure::TimedOut);
    // Pozdni AP mereni hned vzda (nececka na svuj termin).
    let t = now();
    assert_eq!(s.answer(1, 8, t + 60_000 * MS, now.clone(), now.clone()), Answer::Abandoned);
    assert!(now() - t < 1_000 * MS);
}

#[test]
fn ap_neprevezme_korekci_do_terminu() {
    let s = Arc::new(ClockSync::new());
    let now = clock();
    // AP odpovi na kola, ale k prevzeti korekce se nedostane (1 kolo navic
    // = ceka na kolo, ktere BSP nikdy neposle, misto na korekci).
    let ap = {
        let s = s.clone();
        let now = now.clone();
        thread::spawn(move || s.answer(1, 9, now() + 60_000 * MS, now.clone(), now.clone()))
    };
    assert!(matches!(s.measure(1, 8, now() + 5_000 * MS, now.clone(), now.clone()), Measure::Offset { .. }));
    assert!(!s.publish(1, 42, now() + 30 * MS, now.clone()));
    assert_eq!(ap.join().unwrap(), Answer::Abandoned);
}

/// Opozdeny AP 1 (mereni zruseno) neodpovida na mereni AP 2.
#[test]
fn stary_ap_nerusi_dalsi_mereni() {
    let s = Arc::new(ClockSync::new());
    let now = clock();
    assert_eq!(s.measure(1, 8, now() + 10 * MS, now.clone(), now.clone()), Measure::TimedOut);
    // AP 1 dorazi az ted a s posunem 7e9; nesmi ovlivnit mereni AP 2.
    let stale = run_ap(&s, 1, 0, 200, 7_000_000_000);
    let ap2 = run_ap(&s, 2, 5, 5_000, 0);
    let m = s.measure(2, 8, now() + 5_000 * MS, now.clone(), now.clone());
    let Measure::Offset { offset, window } = m else { panic!("{m:?}") };
    assert!(offset.unsigned_abs() <= window + 50 * MS, "{offset} {window}");
    assert!(s.publish(2, 0, now() + 5_000 * MS, now.clone()));
    assert_eq!(ap2.join().unwrap(), Answer::Fix(0));
    assert_eq!(stale.join().unwrap(), Answer::Abandoned);
}

/// Prevzeti korekce na hrane terminu: obe strany se vzdy shodnou.
#[test]
fn predani_korekce_zavod() {
    let agreed = Arc::new(AtomicU64::new(0));
    for i in 0..300u64 {
        let s = Arc::new(ClockSync::new());
        let now = clock();
        let ap = {
            let s = s.clone();
            let now = now.clone();
            thread::spawn(move || s.answer(1, 1, now() + 5_000 * MS, now.clone(), now.clone()))
        };
        assert!(matches!(s.measure(1, 1, now() + 5_000 * MS, now.clone(), now.clone()), Measure::Offset { .. }));
        // Termin publikace uz vyprsel nebo vyprsi behem par mikrosekund.
        let taken = s.publish(1, 5, now() + (i % 3) * 1_000, now.clone());
        let a = ap.join().unwrap();
        assert_eq!(taken, a == Answer::Fix(5), "kolo {i}: {a:?}");
        if taken {
            agreed.fetch_add(1, Ordering::Relaxed);
        }
    }
}
