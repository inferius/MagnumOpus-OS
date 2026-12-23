//! Spravce uloh a relace (sada `ulohy`): vlastnictvi uloh je relace
//! uzivatele, ne retezec identity. Spravce uloh relace A zrusi aplikaci sve
//! relace (init ukonci jeji job), ale ne aplikaci relace B, systemovou
//! ulohu ani nic, kdyz klient pravo rizeni nema (lista). Pomocny proces
//! relace (`files-copy`) cely zrusit nejde, jeho jednotlive ulohy ano.
//! Zavreny kanal producenta (konec taskd) se zahodi.

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use core::time::Duration;

use libos::initfs::Initfs;
use libos::job::Job;
use libos::{Channel, Error, Process, Signals, Startup, time};
use taskproto::{Origin, Produce, Request, State, actions};

use super::tasks::Watch;
use super::{TestResult, fail};
use crate::{check, check_eq, tasks};

/// Dve testovaci relace (nejsou v seznamu relaci initu).
const SESSION_A: u64 = 0x7a5_000a;
const SESSION_B: u64 = 0x7a5_000b;
const TIMEOUT: Duration = Duration::from_secs(20);

/// "Aplikace": proces `echo` ve vlastnim jobu (bezi, dokud je kanal
/// otevreny), uloha relace `session`.
fn app(s: &Startup, name: &str, session: u64) -> Result<(Job, Process, Channel), String> {
    spawn(s, name, session, tasks::AppKind::App)
}

fn spawn(s: &Startup, name: &str, session: u64, kind: tasks::AppKind) -> Result<(Job, Process, Channel), String> {
    let fs = Initfs::open(s).map_err(|e| fail("initfs", e))?;
    let image = fs.find("echo").ok_or("echo neni v initfs")?;
    let parent = libos::job::current().map_err(|e| fail("vlastni job", e))?;
    let job = Job::create(&parent).map_err(|e| fail("JOB_CREATE", e))?;
    let (p, ch) = libos::spawn_in(&job, name, image, Vec::new()).map_err(|e| fail("spusteni", e))?;
    tasks::app(name, &format!("org.test.{name}"), &job, session, kind);
    Ok((job, p, ch))
}

/// Pocka na `f` a mezitim obslouzi producenty relaci (v testu neni kolo
/// supervisoru).
fn until(w: &mut Watch, what: &str, f: impl Fn(&[taskproto::Task]) -> bool) -> TestResult {
    let end = time::deadline_after(TIMEOUT);
    loop {
        crate::tasks_apps::poll();
        w.pump();
        if f(w.tasks()) {
            return Ok(());
        }
        check!(time::now() < end, format!("{what}: ulohy {:?}", w.tasks().iter().map(|t| (t.name.clone(), t.actions)).collect::<Vec<_>>()));
        time::sleep(Duration::from_millis(50));
    }
}

fn id_of(w: &Watch, name: &str) -> Result<u64, String> {
    w.tasks().iter().find(|t| t.name == name && !t.state.finished()).map(|t| t.id).ok_or_else(|| format!("uloha {name} chybi"))
}

/// Zruseni `id` klientem `w`; vysledek od taskd.
fn cancel(w: &mut Watch, req: u32, id: u64) -> Result<taskproto::Result<()>, String> {
    w.send(&Request::Cancel { req, id })?;
    crate::tasks_apps::poll();
    w.result(req)
}

/// Pomocny proces relace (jako `files-copy`): uloha bez Zrusit, Spravce
/// uloh relace ho neukonci. Jednotlivou ulohu pomocneho procesu (kopii,
/// vlastni producent relace s CANCEL) zrusit jde: zadost dostane producent.
pub fn session_helper_not_cancellable(s: &Startup) -> TestResult {
    let (job, proc_h, ch) = spawn(s, "ulohy-pomoc", SESSION_A, tasks::AppKind::Helper)?;
    let r = (|| -> TestResult {
        let mut mgr = Watch::on(tasks::client_session(SESSION_A).map_err(|e| fail("Spravce uloh relace A", e))?)?;
        let name = "Aplikace ulohy-pomoc";
        until(&mut mgr, "uloha pomocneho procesu", |ts| ts.iter().any(|t| t.name == name))?;
        let h = id_of(&mgr, name)?;
        let acts = mgr.tasks().iter().find(|t| t.id == h).map(|t| t.actions).unwrap_or(0);
        check!(acts & actions::CANCEL == 0, format!("pomocny proces ma akce {acts:#x}"));
        check!(cancel(&mut mgr, 20, h)?.is_err(), "zruseni pomocneho procesu prijato");
        crate::tasks_apps::poll();
        check!(proc_h.wait_exit(Some(time::deadline_after(Duration::from_millis(300)))).is_err(), "pomocny proces skoncil");
        // Jednotliva kopie: uloha od producenta relace (cesta files-copy).
        let prod = tasks::producer_in("uzivatel", SESSION_A).map_err(|e| fail("producent kopii", e))?;
        let reg = Produce::Register {
            req: 1,
            parent: 0,
            name: String::from("Kopie testu"),
            origin: Origin::App,
            who: String::from("org.magnumopus.files.copy"),
            agent: false,
            job: None,
            attach: None,
            actions: actions::CANCEL,
        };
        prod.write(&reg.encode(), Vec::new()).map_err(|e| fail("registrace kopie", e))?;
        let m = prod.read(Some(time::deadline_after(TIMEOUT))).map_err(|e| fail("cislo kopie", e))?;
        let (_, copy) = taskproto::decode_registered(&m.data).map_err(|e| fail("odpoved registrace", e))?;
        until(&mut mgr, "kopie v prehledu", |ts| ts.iter().any(|t| t.id == copy))?;
        check_eq!(cancel(&mut mgr, 21, copy)?, Ok(()), "zruseni kopie");
        let m = prod.read(Some(time::deadline_after(TIMEOUT))).map_err(|e| fail("zadost o zruseni kopie", e))?;
        check_eq!(taskproto::Control::decode(&m.data).ok(), Some(taskproto::Control::Cancel(copy)), "producent dostal Zrusit");
        Ok(())
    })();
    drop(ch);
    let _ = job.kill(0);
    let _ = proc_h.wait_exit(Some(time::deadline_after(Duration::from_secs(5))));
    crate::tasks_apps::session_closed(SESSION_A);
    r
}

/// Kanal producenta relace zavreny (taskd skoncil): po `poll` ho supervisor
/// uz neceka, takze kola nejsou naprazdno.
pub fn closed_producer_dropped(_: &Startup) -> TestResult {
    const S: u64 = 0x7a5_00cc;
    let (mine, theirs) = Channel::create().map_err(|e| fail("kanal", e))?;
    crate::tasks_apps::add_producer_for_test(S, mine);
    check!(crate::tasks_apps::producer_sessions().contains(&S), "producent pridan");
    drop(theirs);
    crate::tasks_apps::poll();
    check!(!crate::tasks_apps::producer_sessions().contains(&S), "zavreny producent zustal");
    let mut hs = Vec::new();
    crate::tasks_apps::wait_handles(&mut hs);
    // Zadny zbyvajici kanal nesmi byt zavreny (budil by kazde kolo).
    for (c, _) in &hs {
        check!(libos::wait_one(c.handle(), Signals::PEER_CLOSED, Some(0)).is_err(), "cekani na zavreny kanal");
    }
    Ok(())
}

pub fn session_owns_app_tasks(s: &Startup) -> TestResult {
    let (job_a, proc_a, ch_a) = app(s, "ulohy-a", SESSION_A)?;
    let (job_b, proc_b, ch_b) = app(s, "ulohy-b", SESSION_B)?;
    let r = (|| -> TestResult {
        let mut mgr = Watch::on(tasks::client_session(SESSION_A).map_err(|e| fail("Spravce uloh relace A", e))?)?;
        let mut bar = Watch::on(tasks::client_view_only("lista").map_err(|e| fail("lista", e))?)?;
        let (na, nb) = ("Aplikace ulohy-a", "Aplikace ulohy-b");
        until(&mut mgr, "ulohy obou aplikaci", |ts| ts.iter().any(|t| t.name == na) && ts.iter().any(|t| t.name == nb))?;
        let (a, b) = (id_of(&mgr, na)?, id_of(&mgr, nb)?);
        // Pohled: Zrusit jen u aplikace sve relace, systemove ulohy bez rizeni.
        for t in mgr.tasks() {
            let own = t.id == a;
            check!(own == (t.actions & actions::CANCEL != 0), format!("akce {}: {:#x}", t.name, t.actions));
        }
        let service = mgr.tasks().iter().find(|t| t.origin == Origin::Service || t.origin == Origin::Unknown).map(|t| t.id);
        // Zakazane: aplikace cizi relace, systemova uloha, klient bez prava
        // rizeni (lista).
        check_eq!(cancel(&mut mgr, 10, b)?, Err(Error::AccessDenied), "aplikace cizi relace");
        if let Some(id) = service {
            check_eq!(cancel(&mut mgr, 11, id)?, Err(Error::AccessDenied), "systemova uloha");
        }
        until(&mut bar, "lista vidi ulohy", |ts| ts.iter().any(|t| t.id == a))?;
        check_eq!(cancel(&mut bar, 12, a)?, Err(Error::AccessDenied), "lista bez prava rizeni");
        check!(proc_a.wait_exit(Some(0)).is_err() && proc_b.wait_exit(Some(0)).is_err(), "zakazane zruseni nic neukoncilo");
        // Povolene: aplikace sve relace; init ukonci jeji job.
        check_eq!(cancel(&mut mgr, 13, a)?, Ok(()), "aplikace sve relace");
        let end = time::deadline_after(TIMEOUT);
        while proc_a.wait_exit(Some(0)).is_err() {
            crate::tasks_apps::poll();
            check!(time::now() < end, "aplikace sve relace neskoncila");
            time::sleep(Duration::from_millis(20));
        }
        until(&mut mgr, "uloha zrusena", |ts| ts.iter().any(|t| t.id == a && t.state == State::Cancelled))?;
        check!(proc_b.wait_exit(Some(0)).is_err(), "aplikace cizi relace bezi dal");
        Ok(())
    })();
    drop((ch_a, ch_b));
    let _ = job_a.kill(0);
    let _ = job_b.kill(0);
    let _ = proc_b.wait_exit(Some(time::deadline_after(Duration::from_secs(5))));
    crate::tasks_apps::session_closed(SESSION_A);
    crate::tasks_apps::session_closed(SESSION_B);
    r
}
