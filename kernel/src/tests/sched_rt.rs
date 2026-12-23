//! Test Realtime: prijeti (kapacita CPU) a zpozdeni periodickeho vlakna
//! pod plnou zatezi Interactive.
//!
//! Zpozdeni probuzeni se rozklada na useky podle toho, kdo za ne odpovida
//! (`sched::last_wake`, `docs/cs/planovac.md`):
//! - jadro: casovac naprogramovany pozdeji nez termin a cas od preruseni
//!   do behu vlakna (zarazeni, preempce, prepnuti),
//! - platforma: doruceni preruseni od naprogramovaneho okamziku (hostitel
//!   nedal vCPU bezet, QEMU zastavilo cely stroj).
//!
//! Test hlida pevnou hranici jen pro podil jadra: ten na zatizenem
//! hostiteli neroste, takze trvale pozdni buzeni planovacem pozna i tam,
//! kde celkove zpozdeni meri hlavne hostitele. Celkove zpozdeni a cas,
//! kdy stal cely stroj, jen loguje.

use alloc::sync::Arc;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicU64, Ordering};
use core::time::Duration;

use super::join;
use super::sched_qos::{MS, US, load_watched, spawn_realtime, stats, wait_reset};
use crate::arch;
use crate::log;
use crate::object::Error;
use crate::object::event::Event;
use crate::object::wait;
use crate::sched::{self, Qos, Wake};
use crate::sync::SpinLock;

/// Hranice medianu podilu jadra na zpozdeni probuzeni. Pevna (nezavisi na
/// hostiteli). Mereni 2026-12-23 (aarch64, 13 behu): median 86-293 us,
/// i v behu, kde celkovy median byl 14 ms.
const KERNEL_LIMIT: u64 = 2 * MS;

/// Nejvys tolik promile probuzeni smi skoncit mimo Realtime frontu
/// (vycerpany rozpocet, beh jako Interactive). Trvale sesazeni = chyba.
const DEMOTED_MAX_PERMILLE: u64 = 200;

/// Mezera v behu smycek zateze, od ktere se pocita jako "CPU nebezelo".
/// Vetsi nez prepnuti mezi smyckami a prace Realtime vlakna (300 us).
const STALL_MIN: u64 = 500 * US;

/// Prijeti: kazde CPU unese nejvys 50 % Realtime. Periodicke Realtime
/// vlakno se pod plnou zatezi Interactive budi vcas.
pub(super) fn realtime() {
    let n = sched::cpu_count();
    admission(n);

    // Perioda 2 ms pod zatezi Interactive na vsech CPU; smycky zateze
    // zaroven zapisuji, kdy jejich CPU nebezelo.
    let stalls = Arc::new(Stalls::new(n));
    let inter = load_watched(Qos::Interactive, 2 * n, Some(stalls.clone()));
    let samples = Arc::new(SpinLock::new(Vec::with_capacity(100)));
    // Kontrolni mereni hostitele: v praci (300 us) Realtime vlakno nikdo
    // v hostu nepredbehne (ma prednost a rozpocet), takze delsi mezery
    // mezi ctenimi hodin jsou cas, kdy hostitel nedal vCPU bezet.
    let busy_ns = Arc::new(AtomicU64::new(0));
    let stolen_ns = Arc::new(AtomicU64::new(0));
    let missed = Arc::new(AtomicU64::new(0));
    let (smp, b, s, m) = (samples.clone(), busy_ns.clone(), stolen_ns.clone(), missed.clone());
    let audio = spawn_realtime("zvuk", MS, 4 * MS, move || {
        let me = sched::current();
        let mut next = arch::now_ns() + 2 * MS;
        for _ in 0..100 {
            // Presny termin (ne `sleep`): stopa casovace se podle nej paruje.
            let _ = wait::wait_many(&[], Some(next));
            let woke = arch::now_ns();
            smp.lock().push(Sample::new(next, woke, sched::last_wake(&me)));
            let (wall, stolen) = busy_watch(300 * US);
            b.fetch_add(wall, Ordering::Relaxed);
            s.fetch_add(stolen, Ordering::Relaxed);
            next += 2 * MS;
            // Zmeskane periody preskocit (jako vlakno zvuku: buffer, ktery
            // uz nestihne, zahodi). Jinak se jedno zastaveni stroje propise
            // do desitek dalsich vzorku (dohaneni mrizky).
            let now = arch::now_ns();
            while next <= now {
                next += 2 * MS;
                m.fetch_add(1, Ordering::Relaxed);
            }
        }
    })
    .expect("Realtime vlakno neprijato");
    join(&audio, Duration::from_secs(20), "zvuk");
    inter.finish();

    let samples = core::mem::take(&mut *samples.lock());
    let missed = missed.load(Ordering::Relaxed);
    let stolen_permille = stolen_ns.load(Ordering::Relaxed) * 1000 / busy_ns.load(Ordering::Relaxed).max(1);
    let (median, max) = stats(&mut samples.iter().map(|s| s.late).collect::<Vec<_>>());
    let (kernel_median, kernel_max) = stats(&mut samples.iter().map(|s| s.kernel).collect::<Vec<_>>());
    let (platform_median, _) = stats(&mut samples.iter().map(|s| s.platform()).collect::<Vec<_>>());
    let frozen: u64 = samples.iter().map(|s| stalls.all_stopped(s.next, s.woke)).sum();
    let late_sum: u64 = samples.iter().map(|s| s.late).sum();
    let demoted = samples.iter().filter(|s| s.rt_queued == Some(false)).count() as u64;
    log::info!(
        "planovac: zpozdeni Realtime periody pod zatezi: median {} us, max {} us, zmeskanych period {missed} (hostitel vzal {stolen_permille} promile prace)",
        median / US,
        max / US
    );
    log::info!(
        "planovac: z toho jadro median {} us, max {} us; doruceni preruseni median {} us; cely stroj stal {} z {} us zpozdeni; mimo Realtime frontu {demoted} ze {} probuzeni",
        kernel_median / US,
        kernel_max / US,
        platform_median / US,
        frozen / US,
        late_sum / US,
        samples.len()
    );
    // Prubeh pri velkem zpozdeni: kdo za nim je (jadro, platforma).
    if max >= 10 * MS || kernel_median >= KERNEL_LIMIT {
        for s in samples.iter().filter(|s| s.late >= 5 * MS) {
            log::warn!(
                "planovac: probuzeni pozde {} us: jadro {} us, platforma {} us (cely stroj stal {} us), Realtime fronta {:?}",
                s.late / US,
                s.kernel / US,
                s.platform() / US,
                stalls.all_stopped(s.next, s.woke) / US,
                s.rt_queued
            );
        }
    }
    assert!(
        kernel_median < KERNEL_LIMIT,
        "median podilu jadra na zpozdeni periody {kernel_median} ns, limit {KERNEL_LIMIT} ns (celkem median {median} ns)"
    );
    assert!(
        demoted * 1000 <= DEMOTED_MAX_PERMILLE * samples.len() as u64,
        "Realtime vlakno se budilo mimo Realtime frontu {demoted}x ze {}",
        samples.len()
    );
}

/// Prijeti: vlakna s 50 % (5 ms / 10 ms) se vejdou presne `n`, konec
/// vlakna kapacitu vrati.
fn admission(n: usize) {
    let base = sched::rt_admitted();
    let gate = Arc::new(Event::new());
    let mut held = Vec::new();
    let mut refused = None;
    for _ in 0..=n {
        let g = gate.clone();
        match spawn_realtime("rt-kapacita", 5 * MS, 10 * MS, move || wait_reset(&g)) {
            Ok(t) => held.push(t),
            Err(e) => {
                refused = Some(e);
                break;
            }
        }
    }
    if base == 0 {
        assert_eq!(held.len(), n, "prijato {} vlaken po 50 % na {n} CPU", held.len());
        assert_eq!(refused, Some(Error::NoResources));
    }
    for _ in &held {
        gate.signal();
        wait::sleep(Duration::from_millis(5));
    }
    for t in &held {
        join(t, Duration::from_secs(5), "rt-kapacita");
    }
    assert_eq!(sched::rt_admitted(), base, "konec vlakna nevratil kapacitu");
}

/// Jedno probuzeni periodickeho vlakna.
struct Sample {
    /// Termin a skutecny okamzik behu po probuzeni (ns).
    next: u64,
    woke: u64,
    /// Celkove zpozdeni.
    late: u64,
    /// Podil jadra: casovac naprogramovany po terminu a cas od preruseni
    /// do behu. Bez stopy casovace (termin uz minul pred usnutim) cele
    /// zpozdeni.
    kernel: u64,
    /// Zarazeni do Realtime fronty (`None` = vlakno neusnulo).
    rt_queued: Option<bool>,
}

impl Sample {
    fn new(next: u64, woke: u64, w: Wake) -> Self {
        let late = woke.saturating_sub(next);
        let (kernel, rt_queued) = match w.timer {
            Some(t) if t.deadline == next && w.enq.ns >= t.irq => {
                let k = t.armed.saturating_sub(next) + woke.saturating_sub(t.irq);
                (k.min(late), Some(w.enq.rt_queued))
            }
            _ => (late, None),
        };
        Self {
            next,
            woke,
            late,
            kernel,
            rt_queued,
        }
    }

    /// Doruceni preruseni platformou.
    fn platform(&self) -> u64 {
        self.late - self.kernel
    }
}

/// Kdy ktere CPU nebezelo: mezery delsi nez `STALL_MIN` mezi ctenimi
/// hodin smycek zateze na tom CPU. Soubezna mezera na vsech CPU znamena,
/// ze stal cely stroj (QEMU zastavilo vsechna vCPU, hostitel), ne hostovany
/// kod - ten by nekde bezel.
pub(super) struct Stalls {
    last: Vec<AtomicU64>,
    gaps: SpinLock<Vec<(usize, u64, u64)>>,
}

impl Stalls {
    fn new(n: usize) -> Self {
        Self {
            last: (0..n).map(|_| AtomicU64::new(0)).collect(),
            gaps: SpinLock::new(Vec::with_capacity(4096)),
        }
    }

    /// Smycka zateze precetla hodiny `t`. CPU se cte bez zakazani
    /// preruseni: presun vlakna mezi ctenim a zapisem muze priradit jednu
    /// mezeru vedlejsimu CPU (jen diagnostika).
    pub(super) fn tick(&self, t: u64) {
        let Some(c) = sched::try_current_cpu_index() else { return };
        let Some(last) = self.last.get(c) else { return };
        let prev = last.swap(t, Ordering::Relaxed);
        if prev != 0 && t > prev + STALL_MIN {
            let mut g = self.gaps.lock();
            // Bez alokace pod zamkem: plny seznam dalsi mezery zahodi.
            if g.len() < g.capacity() {
                g.push((c, prev, t));
            }
        }
    }

    /// Cas v `[from, to)`, kdy nebezelo zadne CPU.
    fn all_stopped(&self, from: u64, to: u64) -> u64 {
        let gaps = self.gaps.lock();
        let mut common: Option<Vec<(u64, u64)>> = None;
        for c in 0..self.last.len() {
            let mut iv: Vec<(u64, u64)> = gaps
                .iter()
                .filter(|g| g.0 == c && g.2 > from && g.1 < to)
                .map(|g| (g.1.max(from), g.2.min(to)))
                .collect();
            iv.sort_unstable();
            let iv = merge(iv);
            common = Some(match common {
                None => iv,
                Some(prev) => intersect(&prev, &iv),
            });
        }
        common.unwrap_or_default().iter().map(|(a, b)| b - a).sum()
    }
}

/// Slouci serazene intervaly, ktere se prekryvaji.
fn merge(iv: Vec<(u64, u64)>) -> Vec<(u64, u64)> {
    let mut out: Vec<(u64, u64)> = Vec::with_capacity(iv.len());
    for (a, b) in iv {
        match out.last_mut() {
            Some(last) if a <= last.1 => last.1 = last.1.max(b),
            _ => out.push((a, b)),
        }
    }
    out
}

/// Prunik dvou serazenych seznamu disjunktnich intervalu.
fn intersect(x: &[(u64, u64)], y: &[(u64, u64)]) -> Vec<(u64, u64)> {
    let (mut i, mut j) = (0, 0);
    let mut out = Vec::new();
    while i < x.len() && j < y.len() {
        let (a, b) = (x[i].0.max(y[j].0), x[i].1.min(y[j].1));
        if a < b {
            out.push((a, b));
        }
        if x[i].1 < y[j].1 {
            i += 1;
        } else {
            j += 1;
        }
    }
    out
}

/// Jako `busy`, ale vraci (cely cas, cas mezer nad 50 us mezi ctenimi
/// hodin). Vlakno s nejvyssi prioritou mezeru v behu zpusobi jen
/// hostitel (vCPU nebezelo) nebo dlouhe preruseni.
fn busy_watch(ns: u64) -> (u64, u64) {
    let start = arch::now_ns();
    let end = start + ns;
    let mut last = start;
    let mut stolen = 0;
    loop {
        let t = arch::now_ns();
        if t - last > 50 * US {
            stolen += t - last;
        }
        last = t;
        if t >= end {
            return (t - start, stolen);
        }
        core::hint::spin_loop();
    }
}
