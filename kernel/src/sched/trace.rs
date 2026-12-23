//! Stopa posledniho probuzeni vlakna: kdy vystrelil casovac (a na kdy byl
//! naprogramovany) a kdy a kam se vlakno zaradilo do fronty.
//!
//! Slouzi k rozlozeni latence probuzeni na useky, za ktere odpovida
//! nekdo jiny: jadro naprogramuje casovac (pozde = chyba jadra), platforma
//! doruci preruseni (pozde = hostitel nebo dlouho zakazane preruseni),
//! planovac vlakno spusti (pozde = chyba planovace). Test Realtime periody
//! podle toho hlida jen podil jadra (`docs/cs/planovac.md`).
//!
//! Zapis stoji par atomickych zapisu bez zamku; cteni je jen pro testy
//! a ladeni (hodnoty z ruznych probuzeni se mohou smichat, kdyz se cte
//! behem dalsiho probuzeni).

use core::sync::atomic::{AtomicU64, Ordering};

/// Atomicka stopa ulozena ve vlakne.
pub(super) struct WakeTrace {
    /// Termin casovace, ktery vlakno naposled probudil (ns, 0 = zadny).
    timer_deadline: AtomicU64,
    /// Na kdy bylo preruseni casovace CPU naprogramovane (ns).
    timer_armed: AtomicU64,
    /// Kdy preruseni prislo (ns).
    timer_irq: AtomicU64,
    /// Kdy se vlakno naposled zaradilo do fronty (ns).
    enq_ns: AtomicU64,
    /// Zabalene udaje zarazeni (`Enqueue::pack`).
    enq_info: AtomicU64,
}

impl WakeTrace {
    pub(super) const fn new() -> Self {
        Self {
            timer_deadline: AtomicU64::new(0),
            timer_armed: AtomicU64::new(0),
            timer_irq: AtomicU64::new(0),
            enq_ns: AtomicU64::new(0),
            enq_info: AtomicU64::new(0),
        }
    }

    /// Casovac s terminem `deadline` vlakno probouzi (z obsluhy preruseni).
    pub(super) fn timer(&self, deadline: u64, armed: u64, irq: u64) {
        self.timer_deadline.store(deadline, Ordering::Relaxed);
        self.timer_armed.store(armed, Ordering::Relaxed);
        self.timer_irq.store(irq, Ordering::Relaxed);
    }

    pub(super) fn enqueue(&self, e: &Enqueue) {
        self.enq_info.store(e.pack(), Ordering::Relaxed);
        self.enq_ns.store(e.ns, Ordering::Relaxed);
    }

    pub(super) fn read(&self) -> Wake {
        let deadline = self.timer_deadline.load(Ordering::Relaxed);
        Wake {
            timer: (deadline != 0).then(|| TimerFire {
                deadline,
                armed: self.timer_armed.load(Ordering::Relaxed),
                irq: self.timer_irq.load(Ordering::Relaxed),
            }),
            enq: Enqueue::unpack(
                self.enq_ns.load(Ordering::Relaxed),
                self.enq_info.load(Ordering::Relaxed),
            ),
        }
    }
}

/// Probuzeni casovacem.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TimerFire {
    /// Termin probuzeni (ns).
    pub deadline: u64,
    /// Na kdy jadro naprogramovalo preruseni CPU (ns). Pozdeji nez
    /// `deadline` = chyba jadra.
    pub armed: u64,
    /// Kdy preruseni prislo (ns). Rozdil proti `armed` je doruceni
    /// platformou (hostitel, zakazane preruseni).
    pub irq: u64,
}

/// Zarazeni vlakna do fronty.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Enqueue {
    pub ns: u64,
    /// Cilove CPU.
    pub target: usize,
    /// CPU, ze ktereho se zarazovalo (`None` = mimo planovac).
    pub from: Option<usize>,
    /// Realtime vlakno slo do Realtime fronty (s rozpoctem); `false` u
    /// Realtime = bezi s vycerpanym rozpoctem jako Interactive.
    pub rt_queued: bool,
    /// Ma predbehnout vlakno, ktere na cili bezi.
    pub preempt: bool,
    /// Cilove CPU dostalo IPI preplanovani.
    pub ipi: bool,
}

impl Enqueue {
    fn pack(&self) -> u64 {
        (self.target as u64 & 0xff)
            | (self.from.map_or(0xff, |c| c as u64 & 0xff) << 8)
            | (self.rt_queued as u64) << 16
            | (self.preempt as u64) << 17
            | (self.ipi as u64) << 18
    }

    fn unpack(ns: u64, v: u64) -> Self {
        let from = ((v >> 8) & 0xff) as usize;
        Self {
            ns,
            target: (v & 0xff) as usize,
            from: (from != 0xff).then_some(from),
            rt_queued: v & (1 << 16) != 0,
            preempt: v & (1 << 17) != 0,
            ipi: v & (1 << 18) != 0,
        }
    }
}

/// Posledni probuzeni vlakna (`sched::last_wake`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Wake {
    /// Casovac, ktery vlakno naposled probudil (i starsi nez `enq`, kdyz
    /// vlakno mezitim probudilo neco jineho).
    pub timer: Option<TimerFire>,
    pub enq: Enqueue,
}
