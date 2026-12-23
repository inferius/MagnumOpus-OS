//! Testy fronty jednoho CPU.

use crate::class::{Class, MIN_GRANULARITY_NS};
use crate::rt::Rt;
use crate::runqueue::{Ent, RunQueue};

const MS: u64 = 1_000_000;

fn rt_ent(budget: u64, period: u64) -> Ent {
    Ent {
        class: Class::Realtime,
        lag: 0,
        rt: Some(Rt::new(budget, period)),
    }
}

#[test]
fn realtime_first_while_budget_lasts() {
    let mut rq = RunQueue::new();
    rq.enqueue("n", Ent::new(Class::Normal), 0, false);
    rq.enqueue("rt", rt_ent(MS, 10 * MS), 0, false);
    let (t, slice) = rq.pick(0).unwrap();
    assert_eq!(t, "rt");
    assert_eq!(slice, MS);
    // Vycerpa rozpocet: bezi dal jako Interactive.
    rq.put_curr(t, MS);
    assert_eq!(rq.class_len(Class::Realtime), 0);
    assert_eq!(rq.class_len(Class::Interactive), 1);
    assert_eq!(rq.next_replenish(), Some(10 * MS));
    // Po konci periody se vrati mezi Realtime.
    let (t, _) = rq.pick(MS).unwrap();
    rq.put_curr(t, 2 * MS);
    let (t, _) = rq.pick(10 * MS).unwrap();
    assert_eq!(t, "rt");
    assert_eq!(rq.curr_class(), Some(Class::Realtime));
}

#[test]
fn interactive_wake_preempts_background() {
    let mut rq = RunQueue::new();
    rq.enqueue(1, Ent::new(Class::Background), 0, false);
    let (cur, _) = rq.pick(0).unwrap();
    assert_eq!(cur, 1);
    assert!(rq.enqueue(2, Ent::new(Class::Interactive), 5 * MS, true));
    rq.put_curr(cur, 5 * MS);
    assert_eq!(rq.pick(5 * MS).unwrap().0, 2);
}

#[test]
fn background_does_not_preempt_interactive() {
    let mut rq = RunQueue::new();
    rq.enqueue(1, Ent::new(Class::Interactive), 0, false);
    rq.pick(0).unwrap();
    assert!(!rq.enqueue(2, Ent::new(Class::Background), MS, true));
}

#[test]
fn realtime_wake_preempts_interactive() {
    let mut rq = RunQueue::new();
    rq.enqueue(1, Ent::new(Class::Interactive), 0, false);
    rq.pick(0).unwrap();
    assert!(rq.enqueue(2, rt_ent(MS, 5 * MS), MS, true));
}

#[test]
fn same_class_wake_respects_granularity() {
    let mut rq = RunQueue::new();
    rq.enqueue(1, Ent::new(Class::Normal), 0, false);
    rq.enqueue(9, Ent::new(Class::Normal), 0, false);
    rq.pick(0).unwrap();
    // Hned po vyberu se nepredbiha.
    assert!(!rq.enqueue(2, Ent::new(Class::Normal), MIN_GRANULARITY_NS / 2, true));
}

#[test]
fn take_curr_returns_class_and_lag() {
    let mut rq = RunQueue::new();
    rq.enqueue(1, Ent::new(Class::Normal), 0, false);
    rq.enqueue(2, Ent::new(Class::Normal), 0, false);
    rq.pick(0).unwrap();
    let ent = rq.take_curr(4 * MS).unwrap();
    assert_eq!(ent.class, Class::Normal);
    assert!(ent.lag < 0);
    assert_eq!(rq.len(), 1);
    assert_eq!(rq.curr_class(), None);
}

#[test]
fn steal_respects_filter_and_order() {
    let mut rq = RunQueue::new();
    rq.enqueue(1, Ent::new(Class::Background), 0, false);
    rq.enqueue(2, Ent::new(Class::Interactive), 0, false);
    let (t, ent) = rq.steal(|c, _| c != Class::Interactive, |_| true).unwrap();
    assert_eq!((t, ent.class), (1, Class::Background));
    assert!(rq.steal(|c, _| c != Class::Interactive, |_| true).is_none());
    assert_eq!(rq.steal(|_, _| true, |_| true).unwrap().0, 2);
}

#[test]
fn run_time_is_accounted_per_class() {
    let mut rq = RunQueue::new();
    rq.enqueue(1, Ent::new(Class::Background), 0, false);
    let (t, _) = rq.pick(0).unwrap();
    rq.put_curr(t, 3 * MS);
    assert_eq!(rq.run_ns()[Class::Background as usize], 3 * MS);
}

#[test]
fn resume_restores_current() {
    let mut rq = RunQueue::new();
    rq.enqueue(1, Ent::new(Class::Normal), 0, false);
    rq.pick(0).unwrap();
    let ent = rq.take_curr(MS).unwrap();
    rq.resume(ent, MS);
    assert_eq!(rq.curr_class(), Some(Class::Normal));
    assert_eq!(rq.curr_requested_class(), Some(Class::Normal));
    rq.put_curr(1, 2 * MS);
    assert_eq!(rq.len(), 1);
    assert_eq!(rq.run_ns()[Class::Normal as usize], 2 * MS);
}

#[test]
fn yield_lets_others_run() {
    let mut rq = RunQueue::new();
    rq.enqueue(1, Ent::new(Class::Normal), 0, false);
    rq.enqueue(2, Ent::new(Class::Normal), 0, false);
    let (t, _) = rq.pick(0).unwrap();
    rq.yield_curr();
    rq.put_curr(t, 10_000);
    assert_ne!(rq.pick(10_000).unwrap().0, t);
}

#[test]
fn steal_skips_unmovable() {
    let mut rq = RunQueue::new();
    rq.enqueue(1, Ent::new(Class::Normal), 0, false);
    rq.enqueue(2, Ent::new(Class::Normal), 0, false);
    // Vlakno 2 jeste dobiha na svem CPU: kradouci ho nesmi vzit.
    assert_eq!(rq.steal(|_, _| true, |&t| t != 2).unwrap().0, 1);
    assert!(rq.steal(|_, _| true, |&t| t != 2).is_none());
    assert_eq!(rq.len(), 1);
}

/// Jedno CPU jako v jadre: bezici vlakno do konce sveho behu (`pick` vraci
/// delku), casovac na konci behu nebo pri obnove Realtime rozpoctu a pak
/// `tick` + preplanovani.
struct Cpu {
    rq: RunQueue<u32>,
    cur: u32,
    until: u64,
    now: u64,
}

impl Cpu {
    /// Dve smycky Interactive (1, 2), jedna bezi.
    fn with_interactive_load() -> Self {
        let mut rq = RunQueue::new();
        rq.enqueue(1, Ent::new(Class::Interactive), 0, false);
        rq.enqueue(2, Ent::new(Class::Interactive), 0, false);
        let (cur, run) = rq.pick(0).unwrap();
        Self {
            rq,
            cur,
            until: run,
            now: 0,
        }
    }

    fn switch(&mut self) {
        self.rq.put_curr(self.cur, self.now);
        let (t, run) = self.rq.pick(self.now).unwrap();
        self.cur = t;
        self.until = self.now + run;
    }

    fn next_event(&self) -> u64 {
        self.until.min(self.rq.next_replenish().unwrap_or(u64::MAX)).max(self.now)
    }

    /// Preruseni casovace v `next_event`.
    fn event(&mut self) {
        self.now = self.next_event();
        let tick = self.rq.tick(self.now);
        assert!(self.now >= self.until || tick, "casovac bez duvodu v {}", self.now);
        self.switch();
    }

    fn advance(&mut self, t: u64) {
        while self.next_event() <= t {
            self.event();
        }
        self.now = t;
    }
}

/// Periodicke Realtime vlakno jako v testu jadra (rozpocet 1 ms / 4 ms,
/// buzeni po 2 ms, prace 300 us) pod dvema smyckami Interactive. Kazde
/// nekterym behum navic "stoji hostitel", jadro to zuctuje do rozpoctu
/// a vlakno se sesadi do Interactive. Overuje, ze sesazeni trvale nezustane:
/// probuzeni s rozpoctem (po konci periody nebo podle pravidla CBS) jde do
/// Realtime fronty a hned predbehne smycku; probuzeni s vycerpanym
/// rozpoctem pobezi nejpozdeji pri obnove (konec periody), nikdy az za
/// kvanty smycek.
#[test]
fn periodic_realtime_recovers_after_budget_exhaustion() {
    let mut cpu = Cpu::with_interactive_load();
    let mut ent = rt_ent(MS, 4 * MS);
    let mut grid = 2 * MS;
    let (mut immediate, mut demoted, mut exhausted) = (0, 0, 0);
    for i in 0..1000 {
        while grid < cpu.now {
            grid += 2 * MS;
        }
        let wake = grid;
        cpu.advance(wake);
        let mut expect = ent.rt.unwrap();
        expect.wake(wake);
        let preempt = cpu.rq.enqueue(0, ent, wake, true);
        if expect.has_budget() {
            assert!(preempt, "probuzeni {i}: Realtime s rozpoctem nepredbehlo smycku");
            assert_eq!(cpu.rq.class_len(Class::Realtime), 1, "probuzeni {i}: mimo Realtime frontu");
            immediate += 1;
        } else {
            demoted += 1;
        }
        if preempt {
            cpu.switch();
        }
        while cpu.cur != 0 {
            cpu.event();
        }
        if expect.has_budget() {
            assert_eq!(cpu.now, wake, "probuzeni {i}: Realtime nebezelo hned");
        } else {
            assert!(
                cpu.now <= expect.period_end,
                "probuzeni {i} v {wake}: sesazene vlakno bezelo az v {}, obnova v {}",
                cpu.now,
                expect.period_end
            );
        }
        // Prace a zastaveni hostitele zuctovane jako beh: dlouhe (3 ms,
        // dalsi probuzeni az po obnove) a kratke (1,2 ms, dalsi probuzeni
        // jeste s vycerpanym rozpoctem).
        let stall = match i % 7 {
            0 => 3 * MS,
            3 => 1_200_000,
            _ => 0,
        };
        let mut left = 300_000 + stall;
        while left > 0 {
            let ev = cpu.next_event();
            if cpu.cur == 0 && cpu.now + left <= ev {
                cpu.now += left;
                left = 0;
            } else {
                if cpu.cur == 0 {
                    left -= ev - cpu.now;
                }
                cpu.event();
                if cpu.cur != 0 {
                    exhausted += 1;
                }
            }
        }
        // Usne (spanek do dalsiho terminu).
        ent = cpu.rq.take_curr(cpu.now).unwrap();
        assert_eq!(ent.class, Class::Realtime, "trida po spanku");
        let (t, run) = cpu.rq.pick(cpu.now).unwrap();
        cpu.cur = t;
        cpu.until = cpu.now + run;
        grid += 2 * MS;
    }
    // Zastaveni opravdu sesazovala. Sesazene vlakno dobehne praci nejpozdeji
    // po obnove rozpoctu, takze dalsi probuzeni uz rozpocet ma (probuzeni
    // s nulovym zbytkem pred obnovou kryje samostatny test nize).
    assert!(exhausted > 100, "scenar vycerpal rozpocet jen {exhausted}x");
    assert_eq!(immediate + demoted, 1000);
}

/// Vycerpany rozpocet, beh jako Interactive, spanek pres konec periody:
/// probuzeni po obnove je zase Realtime a predbehne bezici vlakno.
#[test]
fn exhausted_realtime_sleeping_past_period_end_wakes_as_realtime() {
    let mut rq = RunQueue::new();
    rq.enqueue(1, Ent::new(Class::Interactive), 0, false);
    rq.enqueue(0, rt_ent(MS, 4 * MS), 0, false);
    let (t, run) = rq.pick(0).unwrap();
    assert_eq!((t, run), (0, MS));
    // Rozpocet dosel: dobiha jako Interactive a usne pred koncem periody.
    rq.put_curr(0, MS);
    let (t, _) = rq.pick(MS).unwrap();
    assert_eq!(t, 1);
    rq.put_curr(1, 2 * MS);
    let (t, _) = rq.pick(2 * MS).unwrap();
    assert_eq!(t, 0, "sesazene vlakno se mezi Interactive dostane na radu");
    let ent = rq.take_curr(2 * MS + 100_000).unwrap();
    assert_eq!(ent.class, Class::Realtime);
    assert_eq!(ent.rt.unwrap().remaining, 0);
    let (t, _) = rq.pick(2 * MS + 100_000).unwrap();
    assert_eq!(t, 1);
    // Probuzeni po konci periody (4 ms).
    assert!(rq.enqueue(0, ent, 5 * MS, true), "nepredbehlo Interactive");
    assert_eq!(rq.class_len(Class::Realtime), 1);
    rq.put_curr(1, 5 * MS);
    let (t, run) = rq.pick(5 * MS).unwrap();
    assert_eq!((t, run), (0, MS));
    assert_eq!(rq.curr_class(), Some(Class::Realtime));
}

/// Probuzeni s vycerpanym rozpoctem pred koncem periody: do obnovy jako
/// Interactive, casovac obnovy (`next_replenish`) a `tick` ho v obnove
/// vrati mezi Realtime pred bezici smycku.
#[test]
fn exhausted_realtime_woken_before_period_end_runs_at_replenish() {
    let mut rq = RunQueue::new();
    rq.enqueue(1, Ent::new(Class::Interactive), 0, false);
    rq.enqueue(0, rt_ent(MS, 4 * MS), 0, false);
    rq.pick(0).unwrap();
    let ent = rq.take_curr(MS).unwrap();
    assert_eq!(ent.rt.unwrap().remaining, 0);
    let (t, _) = rq.pick(MS).unwrap();
    assert_eq!(t, 1);
    // Probuzeni ve 2 ms: perioda konci ve 4 ms, rozpocet neni.
    rq.enqueue(0, ent, 2 * MS, true);
    assert_eq!(rq.class_len(Class::Realtime), 0);
    assert_eq!(rq.next_replenish(), Some(4 * MS));
    assert!(!rq.tick(3 * MS), "pred obnovou bez duvodu");
    assert!(rq.tick(4 * MS), "obnova nepreplanovala");
    rq.put_curr(1, 4 * MS);
    let (t, run) = rq.pick(4 * MS).unwrap();
    assert_eq!((t, run), (0, MS));
    assert_eq!(rq.curr_class(), Some(Class::Realtime));
}
