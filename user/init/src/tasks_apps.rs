//! Ulohy aplikaci relace v prehledu uloh (`taskd`): kazda relace uzivatele
//! ma vlastniho producenta `system` vyrazeneho s jeji relaci (`producer
//! system <relace>`), takze ulohy jejich aplikaci patri relaci a ridit je
//! smi jen klient teze relace (Spravce uloh relace, `tasks::client_session`).
//! Systemove ulohy (sluzby, init za system) a ulohy cizich relaci ne
//! (`taskcore::Core::may_control`).
//!
//! Uloha aplikace umi jen Zrusit: init ukonci job aplikace (vlastni podjob
//! relace, ne cely job relace) a ulohu oznaci jako zrusenou. Zadost
//! prichazi od taskd na kanal producenta relace; supervisor na nej ceka
//! ([`wait_handles`], [`poll`]).

use alloc::collections::BTreeMap;
use alloc::sync::Arc;
use alloc::vec::Vec;

use libos::job::Job;
use libos::{Channel, Error, Result, Signals, println};
use taskproto::{Control, Origin, Produce, State, actions};

/// Producent ulohy aplikaci jedne relace.
struct Producer {
    session: u64,
    chan: Arc<Channel>,
    next_req: u32,
    /// Registrace cekajici na cislo ulohy (pozadavek -> job aplikace).
    pending: BTreeMap<u32, Job>,
}

#[derive(Default)]
struct Apps {
    producers: Vec<Producer>,
    /// Bezici ulohy aplikaci: cislo ulohy -> (relace, job).
    jobs: BTreeMap<u64, (u64, Job)>,
}

static APPS: spin::Mutex<Option<Apps>> = spin::Mutex::new(None);

fn with<T>(f: impl FnOnce(&mut Apps) -> T) -> T {
    let mut g = APPS.lock();
    f(g.get_or_insert_with(Apps::default))
}

/// Uloha aplikace `name` (identita `who` z manifestu) relace `session`
/// s jejim jobem; `Err` = producenta relace nejde vyrazit (taskd nebezi).
pub fn register(name: &str, who: &str, job: &Job, session: u64) -> Result<()> {
    let job = job.duplicate(None)?;
    // Producent relace (vyrazi ho taskd; drzi se do konce relace).
    let fresh = with(|a| !a.producers.iter().any(|p| p.session == session));
    if fresh {
        let chan = crate::tasks::producer_in("system", session)?;
        with(|a| a.producers.push(Producer { session, chan: Arc::new(chan), next_req: 1, pending: BTreeMap::new() }));
    }
    with(|a| {
        let p = a.producers.iter_mut().find(|p| p.session == session).ok_or(Error::NotFound)?;
        let req = p.next_req;
        p.next_req += 1;
        let m = Produce::Register {
            req,
            parent: 0,
            name: alloc::format!("Aplikace {name}"),
            origin: Origin::App,
            who: alloc::string::String::from(who),
            agent: false,
            job: job.info().map(|i| i.id).ok(),
            attach: None,
            actions: actions::CANCEL,
        };
        p.chan.write(&m.encode(), Vec::new())?;
        p.pending.insert(req, job);
        Ok(())
    })
}

/// Kanaly producentu relaci pro cekani supervisoru (zadost o zruseni).
pub fn wait_handles(items: &mut Vec<(Arc<Channel>, Signals)>) {
    with(|a| items.extend(a.producers.iter().map(|p| (p.chan.clone(), Signals::READABLE | Signals::PEER_CLOSED))));
}

/// Odpovedi a zadosti taskd na kanalech producentu relaci.
pub fn poll() {
    with(|a| {
        let mut acts = Vec::new();
        for p in a.producers.iter_mut() {
            while let Ok(m) = p.chan.try_read() {
                if let Ok((req, id)) = taskproto::decode_registered(&m.data) {
                    if let Some(job) = p.pending.remove(&req) {
                        acts.push(Act::Known(id, p.session, job));
                    }
                } else if let Ok(Control::Cancel(id)) = Control::decode(&m.data) {
                    acts.push(Act::Cancel(id, p.session));
                }
                // Pozastavit a pokracovat aplikace neumi (akce jen CANCEL,
                // taskd je nepusti).
            }
        }
        for act in acts {
            match act {
                Act::Known(id, session, job) => {
                    a.jobs.insert(id, (session, job));
                }
                Act::Cancel(id, session) => cancel_app(a, id, session),
            }
        }
        // Skoncene aplikace pryc (job bez procesu).
        a.jobs.retain(|_, (_, job)| job.processes().is_ok_and(|ps| ps.iter().any(|x| x.flags & libos::abi::job::proc_flags::FINISHED == 0)));
    });
}

enum Act {
    Known(u64, u64, Job),
    Cancel(u64, u64),
}

/// Zruseni ulohy `id` od producenta relace `session`: jen uloha teto
/// relace (taskd uz pravo overil; tady pojistka, aby kanal relace nezrusil
/// cizi aplikaci).
fn cancel_app(a: &mut Apps, id: u64, session: u64) {
    let Some((s, job)) = a.jobs.get(&id) else { return };
    if *s != session {
        println!("init: uloha {id}: zruseni z cizi relace odmitnuto");
        return;
    }
    if let Some(p) = a.producers.iter().find(|p| p.session == session) {
        let _ = p.chan.write(&Produce::Finish { id, state: State::Cancelled }.encode(), Vec::new());
    }
    match job.kill(Error::Canceled.code() as i64) {
        Ok(()) => println!("init: uloha {id}: aplikace ukoncena ze spravce uloh (relace {session})"),
        Err(e) => println!("init: uloha {id}: aplikaci nejde ukoncit: {e}"),
    }
    a.jobs.remove(&id);
}

/// Konec relace: jeji producent pryc (bezici ulohy relace taskd ukonci).
pub fn session_closed(session: u64) {
    with(|a| {
        a.producers.retain(|p| p.session != session);
        a.jobs.retain(|_, (s, _)| *s != session);
    });
}

/// (Testy) Cislo ulohy aplikace s jobem `job_id` (po [`poll`]).
#[cfg(feature = "tests")]
pub fn task_of_job(job_id: u64) -> Option<u64> {
    with(|a| a.jobs.iter().find(|(_, (_, j))| j.info().is_ok_and(|i| i.id == job_id)).map(|(id, _)| *id))
}
