//! Supervisor: smycka udalosti initu po startu systemu.
//!
//! Hlida systemove sluzby a spravce zarizeni (protokol obnovy viz
//! `docs/cs/obnova-sluzeb.md`):
//!
//! - **Registr sluzeb** ([`Spec`]): jmeno, zavislosti ([`Dep`]) a adapter
//!   ([`Service`]), ktery umi spustit novou instanci a vytvorit na ni
//!   relaci podle receptu. Kazda instance ma generaci (prvni start = 1).
//! - **Pad sluzby** (`lifecycle.rs`): restart s rostouci prodlevou (100 ms,
//!   200 ms, ... nejvys 5 s) az po startu zavislosti. Potvrzeni nove
//!   instance je dalsi polozka smycky (neblokuje); kdyz do lhuty
//!   neprijde, instance se ukonci a pocita se to jako pad. Vic nez
//!   [`RESTART_MAX`] restartu za [`RESTART_WINDOW`] = vzdat. Sluzby
//!   s `Dep::restart` na spadle sluzbe se ukonci a spusti po ni.
//! - **Listky** (`leases.rs`): klient po padu pozada pres svuj listek
//!   o novou relaci se stejnym receptem; supervisor odpovi, az bezi nova
//!   instance (nebo chybou po lhute klienta).
//! - **Zarizeni pripojena za behu**: zpravy spravce zarizeni `input`
//!   preda sluzbe vstupu (`device`). Disky za behu (`block`) zatim jen
//!   zaloguje.
//!
//! - **Terminal**: kanaly pripojeni oken terminalu, registry relaci
//!   a procesy `termd` ([`crate::terminal`]); po padu kompozitoru spusti
//!   zalozni konzoli.
//!
//! Jedno kolo smycky je [`Supervisor::step`] (testy ji tak mohou ridit
//! a videt, co se stalo); [`Supervisor::run`] ho opakuje do nekonecna.

mod leases;
mod lifecycle;
mod service;

use alloc::boxed::Box;
use alloc::collections::BTreeMap;
use alloc::vec::Vec;
use core::time::Duration;

use libos::{Handle, Port, Signals, Startup, println, time};

pub use leases::{queue_lease, queue_session_lease};
// DepMode a Kept pouzivaji adaptery sluzeb (zapojuji vlakna sluzeb).
#[allow(unused_imports)]
pub use service::{Control, confirm_ok};
pub use service::{Dep, DepMode, Kept, Restart, Service, Spec, StartCtx, Started};
pub use svcclient::proto::State;

use crate::system;

/// Druha strana kanalu skoncila? Zdroj cekani supervisoru (kanal s
/// `PEER_CLOSED` v masce) musi zavreny kanal po precteni zprav zahodit,
/// jinak budi kazde kolo a supervisor se toci naprazdno. Jedine misto
/// teto kontroly pro vsechny zdroje (open, nastaveni, ulohy aplikaci,
/// napajeni); hlida test `ulohy: zavreny kanal producenta se zahodi`.
pub fn peer_closed(ch: &libos::Channel) -> bool {
    libos::wait_one(ch.handle(), Signals::PEER_CLOSED, Some(0)).is_ok()
}

/// Okno, ve kterem se pocitaji restarty jedne sluzby.
pub const RESTART_WINDOW: Duration = Duration::from_secs(60);
/// Nejvic restartu v okne; dalsi pad = sluzba se vzda.
pub const RESTART_MAX: usize = 5;
/// Prodleva pred prvnim restartem (pak dvojnasobna, nejvys 5 s).
const RESTART_DELAY: Duration = Duration::from_millis(100);
const RESTART_DELAY_MAX: Duration = Duration::from_secs(5);
/// Jak dlouho ma nova sluzba na potvrzeni startu.
pub const START_TIMEOUT: Duration = Duration::from_secs(5);

/// Co se v kole stalo (pro testy a log).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Happened {
    /// Zarizeni pripojene za behu predane sluzbe vstupu.
    DeviceAdded,
    /// Sluzba skoncila s kodem.
    Exited { name: &'static str, code: i64 },
    Restarted(&'static str),
    /// Prilis mnoho padu (nebo to vzdala zavislost): sluzba zustane
    /// zastavena.
    GaveUp(&'static str),
    /// Sluzba ukoncena, protoze spadla jeji zavislost (`Dep::restart`).
    Stopped { name: &'static str, because: &'static str },
    /// Sluzba dostala zpravu, ze zavislost (`Dep::notify`) bezi znovu.
    Notified { name: &'static str, dep: &'static str },
    /// Klient dostal pres listek novou relaci na generaci `generation`.
    Reconnected { name: &'static str, generation: u64 },
    /// Spravce zarizeni zavrel kanal.
    DevmgrGone,
}

/// Faze sluzby v registru.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    Running,
    /// Nova instance ceka na potvrzeni startu do `deadline`.
    Starting { deadline: u64 },
    /// Po padu ceka na prodlevu.
    Backoff { at: u64 },
    /// Ceka, az pobezi zavislosti (`Dep::restart`).
    WaitingDeps,
    GaveUp,
    /// Hlidana sluzba bez restartu skoncila.
    Stopped,
}

/// Stav sluzby pro prehled uloh a testy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServiceStatus {
    pub name: &'static str,
    pub state: State,
    pub generation: u64,
    /// Restartu od startu systemu.
    pub restarts: u32,
    /// Kod posledniho konce instance.
    pub last_exit: Option<i64>,
    /// Proc to supervisor vzdal (nebo proc sluzba ceka).
    pub reason: Option<&'static str>,
}

struct Entry {
    name: &'static str,
    deps: &'static [Dep],
    service: Option<Box<dyn Service>>,
    /// Proces bezici instance (`None` = nebezi).
    process: Option<Handle>,
    /// Kanal potvrzeni startu (ve fazi `Starting`).
    ready: Option<Handle>,
    generation: u64,
    phase: Phase,
    /// Casy restartu v okne [`RESTART_WINDOW`].
    history: Vec<u64>,
    restarts: u32,
    last_exit: Option<i64>,
    reason: Option<&'static str>,
    /// Instance se ukoncuje kvuli padu zavislosti (konec se nepocita jako
    /// pad sluzby).
    stopping_for: Option<&'static str>,
    /// Instanci ukoncil test zamerne ([`Supervisor::kill_for_test`]):
    /// restart probehne normalne, ale nepocita se do limitu padu (jinak by
    /// `--repeat` po nekolika kolech sluzbu vzdal).
    test_kill: bool,
}

impl Entry {
    fn kill(&self) {
        if let Some(p) = &self.process {
            let _ = libos::sys::process_kill(p.raw());
        }
    }

    fn state(&self) -> State {
        match self.phase {
            Phase::Running => State::Running,
            Phase::Starting { .. } | Phase::Backoff { .. } | Phase::WaitingDeps => State::Restarting,
            Phase::GaveUp => State::GaveUp,
            Phase::Stopped => State::Stopped,
        }
    }
}

pub struct Supervisor {
    entries: Vec<Entry>,
    devmgr_open: bool,
    start_timeout: Duration,
    /// Port listku: duplikat portu `waits` (vytvori se s prvnim listkem),
    /// klice listku jsou pod `libos::FOREIGN_KEYS`.
    port: Option<Port>,
    /// Cekani kola pres port (vytvori se v prvnim kole; `new` je `const`).
    /// Sluzeb, terminalu a kanalu "otevri cestu" je promenny pocet, `wait_many`
    /// ma limit 64 objektu.
    waits: Option<libos::WaitSet>,
    leases: BTreeMap<u64, leases::Lease>,
    next_lease: u64,
}

/// Supervisor initu (testy ho ridi pres [`Supervisor::step`]).
pub static SUPERVISOR: spin::Mutex<Supervisor> = spin::Mutex::new(Supervisor::new());

enum Item {
    Devmgr,
    Service(usize),
    /// Kanal sluzby, ktera ceka na potvrzeni startu.
    Starting(usize),
    Terminal(crate::terminal::Wait),
    /// Kanal sluzby napajeni (udalosti tlacitek, `crate::power`).
    Power,
    /// Zadosti kompozitoru o spusteni aplikace (`crate::gui::LAUNCHER`).
    Launcher,
    /// Udalosti relaci prihlasenych uzivatelu (`crate::session::EVENTS`).
    Sessions,
    /// Sluzba "otevri cestu" (`crate::open`).
    Open,
    /// Zadosti o tvrde odvolani (`crate::revoke`).
    Revoke,
    /// Sluzba nastaveni (`crate::settings`).
    Settings,
    /// Producenti uloh aplikaci relaci (zadost o zruseni, `crate::tasks_apps`).
    TaskApps,
}

impl Default for Supervisor {
    fn default() -> Self {
        Self::new()
    }
}

impl Supervisor {
    pub const fn new() -> Self {
        Self {
            entries: Vec::new(),
            devmgr_open: true,
            start_timeout: START_TIMEOUT,
            port: None,
            waits: None,
            leases: BTreeMap::new(),
            next_lease: 1,
        }
    }

    /// Port kola (s cizimi pakety pro listky); bez nej se ceka postaru.
    fn ensure_waits(&mut self) {
        if self.waits.is_none() {
            self.waits = libos::WaitSet::new().ok().map(|mut w| {
                w.keep_foreign();
                w
            });
        }
    }

    /// Kolik polozek uz cekani zaregistrovalo ([`libos::WaitSet::registered`]).
    #[cfg(feature = "tests")]
    pub fn registered(&self) -> u64 {
        self.waits.as_ref().map_or(0, |w| w.registered())
    }

    /// Samostatny supervisor pro testy: jina lhuta na potvrzeni startu
    /// a bez spravce zarizeni (zpravy devmgr zustanou hlavnimu).
    #[cfg(feature = "tests")]
    pub const fn for_tests(start_timeout: Duration) -> Self {
        let mut s = Self::new();
        s.devmgr_open = false;
        s.start_timeout = start_timeout;
        s
    }

    /// Hlidat bezici proces `process` sluzby `name`; `restart` = jak ji
    /// spustit znovu (`None` = jen logovat pad). Bez zavislosti a relaci.
    pub fn watch(&mut self, name: &'static str, process: &libos::Process, restart: Option<Restart>) {
        let service = restart.map(|r| Box::new(r) as Box<dyn Service>);
        self.register(
            Spec {
                name,
                deps: &[],
                service,
            },
            Some(process),
        );
    }

    /// Prida sluzbu do registru. `process` = uz bezici instance (generace
    /// 1, start systemu); `None` = supervisor ji spusti sam v pristim kole
    /// (az pobezi zavislosti).
    pub fn register(&mut self, spec: Spec, process: Option<&libos::Process>) {
        if self.find(spec.name).is_some() {
            println!("init: sluzba {} uz je v registru", spec.name);
            return;
        }
        let (process, phase, generation) = match process {
            Some(p) => match p.handle().duplicate(None) {
                Ok(h) => (Some(h), Phase::Running, 1),
                Err(e) => {
                    println!("init: sluzbu {} nelze hlidat: {e}", spec.name);
                    return;
                }
            },
            None => (None, Phase::WaitingDeps, 0),
        };
        self.entries.push(Entry {
            name: spec.name,
            deps: spec.deps,
            service: spec.service,
            process,
            ready: None,
            generation,
            phase,
            history: Vec::new(),
            restarts: 0,
            last_exit: None,
            reason: None,
            stopping_for: None,
            test_kill: false,
        });
    }

    fn find(&self, name: &str) -> Option<usize> {
        self.entries.iter().position(|e| e.name == name)
    }

    /// Smycka do nekonecna (system po startu).
    pub fn run(&mut self, startup: &Startup) -> ! {
        println!("init: supervisor bezi");
        loop {
            // Kolo nejdyl 2 s: prehled uloh (stav sluzeb, ikona v liste).
            let happened = self.step(startup, Some(time::deadline_after(core::time::Duration::from_secs(2))));
            crate::tasks::sync(self);
            // Potvrzeni zkusebniho startu po aktualizaci.
            crate::update::health(self);
            // Snimek stavu pro systemove nastroje agenta (jen cteni).
            crate::agent::publish(&self.status(), &happened);
        }
    }

    /// Jedno kolo: pocka na udalost (nejdyl do `deadline`, nebo do
    /// naplanovaneho restartu, lhuty potvrzeni ci listku) a zpracuje vse,
    /// co prislo.
    pub fn step(&mut self, startup: &Startup, deadline: Option<u64>) -> Vec<Happened> {
        let mut out = Vec::new();
        self.ensure_waits();
        self.adopt_pending();
        // Sluzby, ktere uz mohou startovat (zavislosti bezi), nebo nove
        // registrovane bez procesu.
        self.restart_due(startup, &mut out);
        let devices = system::devices();
        // Kanaly sluzby "otevri cestu" (sdilene: zamek sluzby se nedrzi
        // a handl je v kazdem kole tentyz, viz `libos::WaitSet`).
        let mut open_hs = Vec::new();
        crate::open::wait_handles(&mut open_hs);
        // Kanaly sluzby nastaveni (stejne).
        let mut settings_hs = Vec::new();
        crate::settings::wait_handles(&mut settings_hs);
        // Producenti uloh aplikaci relaci (Spravce uloh: Zrusit).
        let mut task_hs = Vec::new();
        crate::tasks_apps::wait_handles(&mut task_hs);
        let mut items = Vec::new();
        let mut what = Vec::new();
        if self.devmgr_open
            && let Some(d) = devices
        {
            items.push((d.control.handle(), Signals::READABLE | Signals::PEER_CLOSED));
            what.push(Item::Devmgr);
        }
        for (i, e) in self.entries.iter().enumerate() {
            if let Some(h) = &e.process {
                items.push((h, Signals::TERMINATED));
                what.push(Item::Service(i));
            }
        }
        for (i, e) in self.entries.iter().enumerate() {
            if let Some(h) = &e.ready {
                items.push((h, Signals::READABLE | Signals::PEER_CLOSED));
                what.push(Item::Starting(i));
            }
        }
        let terminals = crate::terminal::TERMINALS.lock();
        let mut term_what = Vec::new();
        terminals.wait_items(&mut items, &mut term_what);
        what.extend(term_what.into_iter().map(Item::Terminal));
        let power = crate::power::POWER.lock();
        if let Some(h) = power.as_ref().map(|p| p.channel().handle()) {
            items.push((h, Signals::READABLE | Signals::PEER_CLOSED));
            what.push(Item::Power);
        }
        let launcher = crate::gui::LAUNCHER.lock();
        if let Some(l) = launcher.as_ref() {
            items.push((l.handle(), Signals::READABLE | Signals::PEER_CLOSED));
            what.push(Item::Launcher);
        }
        if let Some(ev) = crate::session::events() {
            items.push((ev.handle(), Signals::READABLE));
            what.push(Item::Sessions);
        }
        for (c, m) in &open_hs {
            items.push((c.handle(), *m));
            what.push(Item::Open);
        }
        if let Some(h) = crate::revoke::wait_handle() {
            items.push((h, Signals::READABLE));
            what.push(Item::Revoke);
        }
        for (c, m) in &settings_hs {
            items.push((c.handle(), *m));
            what.push(Item::Settings);
        }
        for (c, m) in &task_hs {
            items.push((c.handle(), *m));
            what.push(Item::TaskApps);
        }
        let wake = [deadline, self.next_due(), self.leases_due(), crate::settings::next_wake()]
            .into_iter()
            .flatten()
            .min();
        let observed = match self.waits.as_mut().map(|w| w.wait(&items, wake)) {
            Some(Ok((_, o))) => o,
            // Termin vyprsel: bezny konec kola (testy ridi kola s kratkym
            // terminem), ne chyba.
            Some(Err(libos::Error::TimedOut)) => Vec::new(),
            Some(Err(e)) => {
                println!("init: cekani supervisoru: {e}");
                Vec::new()
            }
            // Bez portu (nedostatek pameti pri prvnim kole): stare cekani.
            None => libos::wait_many(&items, wake).map(|(_, o)| o).unwrap_or_default(),
        };
        drop(items);
        drop(power);
        drop(launcher);
        let mut power_ready = false;
        let mut launch_ready = false;
        let mut sessions_ready = false;
        let mut open_ready = false;
        let mut settings_ready = false;
        let mut task_apps_ready = false;
        let mut terminals = terminals;
        for (k, item) in what.iter().enumerate() {
            let Some(sig) = observed.get(k).copied() else { break };
            match *item {
                Item::Devmgr => {
                    if sig.intersects(Signals::READABLE) {
                        self.devmgr_messages(&mut out);
                    } else if sig.intersects(Signals::PEER_CLOSED) {
                        println!("init: spravce zarizeni skoncil, hotplug nefunguje");
                        self.devmgr_open = false;
                        out.push(Happened::DevmgrGone);
                    }
                }
                Item::Service(i) if sig.intersects(Signals::TERMINATED) => self.exited(i, &mut out),
                Item::Starting(i) if sig.intersects(Signals::READABLE | Signals::PEER_CLOSED) => {
                    self.started(i, &mut out)
                }
                Item::Terminal(w) => terminals.on_signal(startup, w, sig, &mut || self.session("audiod", Vec::new()).ok()),
                Item::Power => power_ready = true,
                Item::Launcher => launch_ready = sig.intersects(Signals::READABLE | Signals::PEER_CLOSED),
                Item::Sessions => sessions_ready = sig.intersects(Signals::READABLE),
                Item::Open => open_ready |= sig.intersects(Signals::READABLE | Signals::PEER_CLOSED),
                Item::Revoke => {}
                Item::Settings => settings_ready |= sig.intersects(Signals::READABLE | Signals::PEER_CLOSED),
                Item::TaskApps => task_apps_ready |= sig.intersects(Signals::READABLE | Signals::PEER_CLOSED),
                Item::Service(_) | Item::Starting(_) => {}
            }
        }
        // Pakety listku (cizi klice na portu kola).
        self.lease_packets();
        terminals.cleanup();
        // Kompozitor se nepodarilo obnovit: terminal v zalozni konzoli.
        if out.iter().any(|h| matches!(h, Happened::GaveUp("compd")))
            && !terminals.console_running()
            && let Err(e) = terminals.start_console(startup)
        {
            println!("init: zalozni konzoli nelze spustit: {e}");
        }
        drop(terminals);
        if power_ready {
            crate::power::on_events(self);
        }
        if launch_ready {
            crate::gui::launch_requests(startup, self);
        }
        // Az bez zamku terminalu (konec relace ukoncuje jeji termd).
        if sessions_ready {
            crate::desktop::on_events(startup, self);
        }
        if open_ready {
            crate::open::poll(startup, self);
        }
        if settings_ready {
            crate::settings::poll();
        }
        if task_apps_ready {
            crate::tasks_apps::poll();
        }
        crate::power::run_pending(self);
        crate::revoke::run_pending(self);
        self.start_timeouts();
        self.restart_due(startup, &mut out);
        self.serve_pending(&mut out);
        out
    }

    /// Zpravy spravce zarizeni po startu: zarizeni pripojena za behu.
    fn devmgr_messages(&mut self, out: &mut Vec<Happened>) {
        let Some(d) = system::devices() else { return };
        while let Ok(m) = d.control.try_read() {
            for _ in 0..system::devmgr_message(d, m) {
                out.push(Happened::DeviceAdded);
            }
        }
    }

    /// Ukonci vsechny sluzby pred vypnutim: nejdriv vse krome FS, disku
    /// a casu (v opacnem poradi registrace: klienti pred sluzbami), pak
    /// `fsd`, nakonec spravce zarizeni (ovladace disku) a sluzbu casu.
    /// Na kazdou instanci ceka nejvys `wait`. Restarty se uz nedelaji.
    /// Sluzba napajeni (`acpid`) bezi dal: ta pocitac nakonec vypne.
    pub fn stop_all(&mut self, wait: Duration) {
        const LAST: [&str; 3] = ["fsd", "devmgr", "timed"];
        const KEEP: &str = "acpid";
        let mut order: Vec<usize> = (0..self.entries.len())
            .rev()
            .filter(|&i| !LAST.contains(&self.entries[i].name) && self.entries[i].name != KEEP)
            .collect();
        for name in LAST {
            if let Some(i) = self.find(name) {
                order.push(i);
            }
        }
        for i in order {
            let e = &mut self.entries[i];
            e.phase = Phase::Stopped;
            e.service = None;
            if let Some(p) = e.process.take() {
                let _ = libos::sys::process_kill(p.raw());
                let deadline = libos::time::deadline_after(wait);
                if libos::wait_one(&p, Signals::TERMINATED, Some(deadline)).is_err() {
                    println!("init: sluzba {} neskoncila do {} ms", e.name, wait.as_millis());
                } else {
                    println!("init: sluzba {} ukoncena", e.name);
                }
            }
        }
    }

    /// Ceka sluzba po restartu na potvrzeni startu?
    #[cfg(feature = "tests")]
    pub fn is_starting(&self, name: &str) -> bool {
        self.entries
            .iter()
            .any(|e| e.name == name && matches!(e.phase, Phase::Starting { .. }))
    }

    /// Bezi sluzba (proces existuje: bezi, nebo ceka na potvrzeni)?
    pub fn is_running(&self, name: &str) -> bool {
        self.entries
            .iter()
            .any(|e| e.name == name && e.process.is_some())
    }

    /// Generace bezici (nebo posledni) instance sluzby.
    #[cfg(feature = "tests")]
    pub fn generation(&self, name: &str) -> Option<u64> {
        self.find(name).map(|i| self.entries[i].generation)
    }

    /// Handle procesu bezici instance (testy: ukonceni sluzby).
    #[cfg(feature = "tests")]
    pub fn process(&self, name: &str) -> Option<&Handle> {
        self.find(name).and_then(|i| self.entries[i].process.as_ref())
    }

    /// Zamerne ukonci bezici instanci sluzby (testy obnovy): restart jako
    /// po padu, ale bez zapoctu do limitu [`RESTART_MAX`] za
    /// [`RESTART_WINDOW`]. Vraci generaci ukoncene instance.
    #[cfg(feature = "tests")]
    pub fn kill_for_test(&mut self, name: &str) -> Result<u64, libos::Error> {
        let i = self.find(name).ok_or(libos::Error::NotFound)?;
        let e = &mut self.entries[i];
        let p = e.process.as_ref().ok_or(libos::Error::BadState)?;
        libos::sys::process_kill(p.raw())?;
        e.test_kill = true;
        Ok(e.generation)
    }

    /// Stav vsech sluzeb (prehled uloh, testy).
    pub fn status(&self) -> Vec<ServiceStatus> {
        self.entries
            .iter()
            .map(|e| ServiceStatus {
                name: e.name,
                state: e.state(),
                generation: e.generation,
                restarts: e.restarts,
                last_exit: e.last_exit,
                reason: e.reason,
            })
            .collect()
    }

    /// Stav jedne sluzby.
    pub fn status_of(&self, name: &str) -> Option<ServiceStatus> {
        self.status().into_iter().find(|s| s.name == name)
    }
}
