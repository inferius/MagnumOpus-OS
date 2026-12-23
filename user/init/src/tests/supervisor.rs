//! Supervisor: restart spadle sluzby a vzdani po opakovanych padech.
//!
//! Hotplug zarizeni pres supervisor overuji testy USB (`usb.rs`), ktere
//! ho ridi pres [`Supervisor::step`].

use alloc::string::String;
use alloc::vec::Vec;
use core::time::Duration;

use libos::abi::process::EXIT_KILLED;
use libos::{Channel, Startup, time};

use super::{Test, TestResult, fail};
use crate::supervisor::{Happened, RESTART_MAX, Restart, SUPERVISOR, Started, Supervisor};
use crate::system::{TimeService, spawn_time};
use crate::{check, check_eq};

pub const TESTS: &[Test] = &[
    ("pad sluzby casu: restart a odpoved", restart_time),
    ("pasmo ze system.toml: lista, TZ a restart sluzby casu", zone_from_config),
    ("bez system.toml: vznikne s vychozimi, Nastaveni i inputd stejne", super::system_config::created_when_missing),
    ("existujici i poskozeny system.toml zustane beze zmeny", super::system_config::existing_untouched),
    ("opakovane pady: supervisor to vzda", give_up),
    ("restart bez potvrzeni: supervisor sluzbu ukonci", silent_restart),
    ("klidna kola: cekani neregistruje znovu", idle_rounds),
];

/// Kola bez udalosti nesmi pridavat registrace cekani: nezmeneny seznam
/// objektu = stejne handly. Duplikat v kazdem kole by hromadil registrace
/// v jadre az do `NO_MEMORY` a supervisor by se tocil naprazdno.
fn idle_rounds(s: &Startup) -> TestResult {
    const SESSION: u64 = 0x5afe_0001;
    let r = (|| {
        let _settings = crate::settings::connect_test(SESSION, 0).map_err(|e| fail("kanal nastaveni", e))?;
        crate::open::open_session(SESSION).map_err(|e| fail("kanal otevri cestu", e))?;
        let mut sup = Supervisor::for_tests(TIMEOUT);
        let mut rounds = |n: usize| {
            for _ in 0..n {
                sup.step(s, Some(time::deadline_after(Duration::from_millis(2))));
            }
            sup.registered()
        };
        // Prvni kola: zaregistruji se objekty a dobehnou stare udalosti.
        let before = rounds(20);
        let after = rounds(100);
        check!(before >= 3, alloc::format!("supervisor neceka na kanaly sluzeb ({before})"));
        check_eq!(after, before, "registrace cekani po 100 klidnych kolech");
        Ok(())
    })();
    crate::open::close_session(SESSION);
    crate::settings::close_session(SESSION);
    r
}

/// Jak dlouho cekat na reakci supervisoru (vcetne prodlevy restartu).
const TIMEOUT: Duration = Duration::from_secs(15);

/// Ukonci proces sluzby casu (jako pad).
fn kill_time() -> TestResult {
    let g = crate::system::TIME.lock();
    let t = g.as_ref().ok_or("sluzba casu nebezi")?;
    t.process.kill().map_err(|e| fail("ukonceni timed", e))
}

/// Ridi supervisor, dokud nenastane udalost splnujici `done`; vraci vse,
/// co se stalo.
fn step_until(s: &Startup, done: impl Fn(&Happened) -> bool) -> Result<Vec<Happened>, String> {
    let until = time::deadline_after(TIMEOUT);
    let mut all = Vec::new();
    loop {
        let h = SUPERVISOR
            .lock()
            .step(s, Some(time::deadline_after(Duration::from_millis(100))));
        let hit = h.iter().any(&done);
        all.extend(h);
        if hit {
            return Ok(all);
        }
        if time::now() > until {
            return Err(alloc::format!("supervisor nereagoval, stalo se: {all:?}"));
        }
    }
}

/// Sluzba casu odpovida (stejny pozadavek jako test nastaveni hodin).
fn time_answers() -> TestResult {
    let g = crate::system::TIME.lock();
    let t = g.as_ref().ok_or("sluzba casu nebezi")?;
    let now = time::wall().ok_or("realny cas neni znamy")?;
    t.channel
        .write(&super::time::set_request(now, false), Vec::new())
        .map_err(|e| fail("zapis", e))?;
    let reply = t
        .channel
        .read(Some(time::deadline_after(Duration::from_secs(5))))
        .map_err(|e| fail("odpoved nove sluzby", e))?;
    check!(reply.data.starts_with(b"ok"), "nova sluzba casu neodpovida ok");
    Ok(())
}

/// Stav sluzby casu (`status`): hledane `pasmo=<jmeno>`.
fn time_zone_reply() -> Result<String, String> {
    let g = crate::system::TIME.lock();
    let t = g.as_ref().ok_or("sluzba casu nebezi")?;
    t.channel.write(b"status", Vec::new()).map_err(|e| fail("status", e))?;
    let m = t.channel.read(Some(time::deadline_after(Duration::from_secs(5)))).map_err(|e| fail("odpoved status", e))?;
    Ok(String::from_utf8_lossy(&m.data).into_owned())
}

/// Pasmo z instalace (`/system/config/system.toml`) jine nez vychozi:
/// sluzba casu, hodiny v liste a `TZ` aplikaci ho maji vsechny, i po
/// restartu sluzby casu (drive ji init poslal pevne vychozi pasmo).
fn zone_from_config(s: &Startup) -> TestResult {
    use installplan::config;
    const ZONE: &str = "America/New_York";
    let d = super::devices().ok_or("zarizeni")?;
    let fs = d.fs.as_ref().ok_or("sluzba fsd nebezi")?;
    let old = fs.stat(config::PATH).ok().and_then(|st| fs.read(config::PATH, 0, st.size as usize).ok());
    let before = crate::system::time_settings();
    let r = (|| -> TestResult {
        let _ = fs.create("/system/config", fsproto::kind::DIR);
        let cfg = config::Settings { zone: String::from(ZONE), ..Default::default() };
        let _ = fs.remove(config::PATH);
        fs.create(config::PATH, fsproto::kind::FILE).map_err(|e| fail("system.toml", e))?;
        fs.write(config::PATH, 0, cfg.to_toml().as_bytes()).map_err(|e| fail("zapis system.toml", e))?;
        crate::install::apply_settings(d);
        // Hodiny v liste (`DISPLAY <pasmo>`) a `TZ` aplikaci berou `zone_name`.
        check_eq!(crate::system::zone_name(), ZONE, "pasmo pro listu a TZ");
        let st = time_zone_reply()?;
        if !st.contains(&alloc::format!("pasmo={ZONE}")) {
            return Err(alloc::format!("sluzba casu ma pasmo z konfigurace: odpoved {st:?}"));
        }
        // Restart sluzby casu: dostane pasmo z konfigurace, ne vychozi.
        kill_time()?;
        step_until(s, |h| *h == Happened::Restarted("timed"))?;
        let st = time_zone_reply()?;
        if !st.contains(&alloc::format!("pasmo={ZONE}")) {
            return Err(alloc::format!("po restartu sluzby casu pasmo z konfigurace: odpoved {st:?}"));
        }
        Ok(())
    })();
    // Zpet: soubor, pamet initu i sluzba casu (stav po sade beze zmeny).
    let _ = fs.remove(config::PATH);
    if let Some(data) = old {
        let _ = fs.create(config::PATH, fsproto::kind::FILE);
        let _ = fs.write(config::PATH, 0, &data);
    }
    crate::system::set_time_settings(before.clone());
    if let Some(t) = crate::system::TIME.lock().as_ref() {
        let _ = t.channel.write(alloc::format!("settings {before}").as_bytes(), Vec::new());
        let _ = t.channel.read(Some(time::deadline_after(Duration::from_secs(5))));
    }
    r
}

fn restart_time(s: &Startup) -> TestResult {
    check!(SUPERVISOR.lock().is_running("timed"), "supervisor sluzbu casu nehlida");
    kill_time()?;
    let got = step_until(s, |h| *h == Happened::Restarted("timed"))?;
    check!(
        got.iter()
            .any(|h| matches!(h, Happened::Exited { name: "timed", .. })),
        "supervisor nezaznamenal konec sluzby"
    );
    time_answers()
}

fn give_up(s: &Startup) -> TestResult {
    // Restart z minuleho testu se pocita do okna; po RESTART_MAX restartech
    // dalsi pad = vzdat.
    let mut gave_up = false;
    for _ in 0..RESTART_MAX + 2 {
        kill_time()?;
        let got = step_until(s, |h| {
            matches!(h, Happened::Restarted("timed") | Happened::GaveUp("timed"))
        })?;
        if got.contains(&Happened::GaveUp("timed")) {
            gave_up = true;
            break;
        }
    }
    check!(gave_up, "supervisor restartuje porad dokola");
    check!(!SUPERVISOR.lock().is_running("timed"), "vzdana sluzba bezi");
    // Rucni obnova: sluzba bezi a odpovida.
    check_eq!(SUPERVISOR.lock().revive("timed"), true, "obnova sluzby");
    step_until(s, |h| *h == Happened::Restarted("timed"))?;
    time_answers()
}

/// Procesy a kanaly testu `silent_restart` (drzet, dokud test bezi).
static HELD: spin::Mutex<Vec<(TimeService, Channel)>> = spin::Mutex::new(Vec::new());

/// Restart, ktery start nikdy nepotvrdi: bezici sluzba casu, ale kanal
/// potvrzeni je cizi a nikdo do nej nepise.
fn silent_start(s: &Startup) -> libos::Result<Started> {
    let t = spawn_time(s)?;
    let (ready, peer) = Channel::create()?;
    let process = t.process.handle().duplicate(None)?;
    HELD.lock().push((t, peer));
    Ok(Started {
        process,
        ready: Some(ready.into_handle()),
    })
}

fn silent_restart(s: &Startup) -> TestResult {
    let mut sup = Supervisor::for_tests(Duration::from_millis(300));
    let t = spawn_time(s).map_err(|e| fail("start timed", e))?;
    sup.watch(
        "tichy",
        &t.process,
        Some(Restart {
            start: silent_start,
            ready: Some(|| Ok(())),
        }),
    );
    t.process.kill().map_err(|e| fail("ukonceni", e))?;
    let result = (|| -> TestResult {
        let until = time::deadline_after(TIMEOUT);
        let mut exits = Vec::new();
        let mut was_starting = false;
        while exits.len() < 2 {
            let h = sup.step(s, Some(time::deadline_after(Duration::from_millis(50))));
            was_starting |= sup.is_starting("tichy");
            for e in h {
                match e {
                    Happened::Exited { code, .. } => exits.push(code),
                    other => {
                        return Err(alloc::format!("necekana udalost {other:?}"));
                    }
                }
            }
            if time::now() > until {
                return Err(alloc::format!("supervisor tichou sluzbu neukoncil: {exits:?}"));
            }
        }
        check!(was_starting, "supervisor na potvrzeni necekal");
        // Prvni konec = nase ukonceni, druhy = supervisor po lhute.
        check_eq!(exits[1], EXIT_KILLED, "kod ukoncene sluzby");
        check!(!sup.is_starting("tichy"), "sluzba po ukonceni dal ceka");
        Ok(())
    })();
    for (t, _) in HELD.lock().drain(..) {
        let _ = t.process.kill();
    }
    result
}
