//! Mereni posunu citace cyklu noveho CPU proti BSP, s terminy na obou
//! stranach.
//!
//! Kolo: BSP si poznamena t0, da signal `go`, AP odpovi svou hodnotou
//! citace a `done`, BSP si poznamena t1. Posun = hodnota AP - (t0 + t1) / 2,
//! s nejistotou t1 - t0; z nekolika kol se bere to s nejmensi nejistotou.
//! Korekci BSP nabidne (`handoff` = OFFERED) a AP ji prevezme CASem na
//! TAKEN; BSP po terminu CASem na DROPPED. Kdo vyhraje, plati: AP korekci
//! bud pouzije a BSP to vi, nebo ji zahodi.

use core::sync::atomic::{AtomicI64, AtomicU64, Ordering};

const OFFERED: u64 = u32::MAX as u64 - 2;
const TAKEN: u64 = u32::MAX as u64 - 1;
const DROPPED: u64 = u32::MAX as u64;

/// Zprava pro CPU `index` (horni polovina) v kole `round` (dolni).
fn tag(index: u64, round: u64) -> u64 {
    debug_assert!(index >= 1 && index <= u32::MAX as u64 && round <= DROPPED);
    index << 32 | round
}

/// Vysledek mereni na strane BSP.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Measure {
    /// Zmereno: posun AP proti BSP (tiky) a nejistota.
    Offset { offset: i64, window: u64 },
    /// AP mereni vzdal (jeho termin vyprsel drive, nez BSP zacal).
    ApGaveUp,
    /// AP neodpovedel do terminu BSP; mereni zruseno.
    TimedOut,
}

/// Vysledek na strane AP.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    /// Korekce prevzata (0 = neni treba); BSP o tom vi.
    Fix(i64),
    /// Termin AP vyprsel; pokracuje bez korekce.
    TimedOut,
    /// BSP mereni zrusil (jeho termin); pokracuje bez korekce.
    Abandoned,
}

/// Sdileny stav mereni (jedna instance pro cely start, CPU se meri po
/// jednom; zpravy nesou index CPU).
pub struct ClockSync {
    go: AtomicU64,
    done: AtomicU64,
    value: AtomicU64,
    fix: AtomicI64,
    handoff: AtomicU64,
    /// Index CPU, jehoz mereni nekdo vzdal.
    abandoned: AtomicU64,
}

impl ClockSync {
    pub const fn new() -> Self {
        Self {
            go: AtomicU64::new(0),
            done: AtomicU64::new(0),
            value: AtomicU64::new(0),
            fix: AtomicI64::new(0),
            handoff: AtomicU64::new(0),
            abandoned: AtomicU64::new(0),
        }
    }

    fn gave_up(&self, index: u64) -> bool {
        self.abandoned.load(Ordering::Acquire) == index
    }

    /// BSP: `rounds` kol mereni CPU `index`. `now` = cas v ns (termin
    /// `deadline`), `cycles` = citac cyklu BSP.
    pub fn measure(
        &self,
        index: u64,
        rounds: u64,
        deadline: u64,
        now: impl Fn() -> u64,
        cycles: impl Fn() -> u64,
    ) -> Measure {
        let mut best_window = u64::MAX;
        let mut best_offset = 0i64;
        for round in 1..=rounds {
            let want = tag(index, round);
            let t0 = cycles();
            self.go.store(want, Ordering::Release);
            while self.done.load(Ordering::Acquire) != want {
                if self.gave_up(index) {
                    return Measure::ApGaveUp;
                }
                if now() > deadline {
                    self.abandoned.store(index, Ordering::Release);
                    return Measure::TimedOut;
                }
                core::hint::spin_loop();
            }
            let t1 = cycles();
            let window = t1.wrapping_sub(t0);
            if window < best_window {
                best_window = window;
                let mid = t0.wrapping_add(window / 2);
                best_offset = self.value.load(Ordering::Acquire).wrapping_sub(mid) as i64;
            }
        }
        Measure::Offset { offset: best_offset, window: best_window }
    }

    /// BSP: preda korekci `fix` CPU `index` a pocka (do `deadline`), az ji
    /// AP prevezme. `true` = AP ji ma; `false` = AP ji nikdy nepouzije.
    pub fn publish(&self, index: u64, fix: i64, deadline: u64, now: impl Fn() -> u64) -> bool {
        self.fix.store(fix, Ordering::Relaxed);
        self.handoff.store(tag(index, OFFERED), Ordering::Release);
        loop {
            let h = self.handoff.load(Ordering::Acquire);
            if h == tag(index, TAKEN) {
                return true;
            }
            if self.gave_up(index) || now() > deadline {
                // AP at neceka do sveho terminu.
                self.abandoned.store(index, Ordering::Release);
                // AP mohl korekci prave prevzit: rozhodne CAS.
                return self
                    .handoff
                    .compare_exchange(tag(index, OFFERED), tag(index, DROPPED), Ordering::AcqRel, Ordering::Acquire)
                    .is_err();
            }
            core::hint::spin_loop();
        }
    }

    /// AP `index`: odpovida na `rounds` kol a prevezme korekci; vse do
    /// `deadline` (pak mereni vzda a BSP to pozna).
    pub fn answer(
        &self,
        index: u64,
        rounds: u64,
        deadline: u64,
        now: impl Fn() -> u64,
        cycles: impl Fn() -> u64,
    ) -> Answer {
        let wait = |want: u64, cell: &AtomicU64| -> Option<Answer> {
            while cell.load(Ordering::Acquire) != want {
                if self.gave_up(index) {
                    return Some(Answer::Abandoned);
                }
                if now() > deadline {
                    self.abandoned.store(index, Ordering::Release);
                    return Some(Answer::TimedOut);
                }
                core::hint::spin_loop();
            }
            None
        };
        for round in 1..=rounds {
            let want = tag(index, round);
            if let Some(a) = wait(want, &self.go) {
                return a;
            }
            self.value.store(cycles(), Ordering::Release);
            self.done.store(want, Ordering::Release);
        }
        if let Some(a) = wait(tag(index, OFFERED), &self.handoff) {
            return a;
        }
        // `fix` se nezmeni, dokud BSP nema rozhodnuto (OFFERED -> TAKEN/DROPPED).
        let fix = self.fix.load(Ordering::Relaxed);
        match self.handoff.compare_exchange(
            tag(index, OFFERED),
            tag(index, TAKEN),
            Ordering::AcqRel,
            Ordering::Acquire,
        ) {
            Ok(_) => Answer::Fix(fix),
            Err(_) => Answer::Abandoned,
        }
    }
}

impl Default for ClockSync {
    fn default() -> Self {
        Self::new()
    }
}
