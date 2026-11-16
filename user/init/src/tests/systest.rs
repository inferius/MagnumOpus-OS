//! Sady v procesu `systest` (Pevny zaklad bod 2, varianta A;
//! `docs/cs/init.md`, kapitola Testy mimo init): init ho spusti a sadu mu preda pres testovaci kanal
//! (`libs/testctl`). Radky `[ok]` / `[SELHAL]` vypisuje systest sam.
//!
//! - Systest dostane vyslovne jen: bootstrap kanal (`testctl`), initfs
//!   (programy testu), ridici relaci FS (`testctl::tag::FS`), relaci site
//!   jen ke hostiteli slirp (`testctl::tag::NET`) a relaci libd
//!   jako kazdy spoustec (`Options::libd`); klientske kanaly launchd na
//!   pozadani (`hook launch`). Nic "pro jistotu" (zadny root resource,
//!   koren site, kanaly sluzeb).
//! - Behem sady init ridi supervisor (listky `NARROW`/`RECONNECT`, restart
//!   sluzeb), pokud systest nerekl `hook hold`, a obsluhuje hacky
//!   (`testctl::Hook`; zabit smi jen sluzby z [`KILLABLE`]).
//! - Hlidac casu: sada v systestu ma limit [`SUITE_LIMIT`]; zaseknuti nebo
//!   pad = `[SELHAL] <sada>: ...`, systest se ukonci a pro dalsi sadu
//!   spusti znovu. Zaseknuty test tak nezasekne cely beh.

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use core::time::Duration;

use libos::abi::bootstrap::kind;
use libos::initfs::Initfs;
use libos::spawn::StartHandle;
use libos::{Channel, Error, Process, Startup, println, time};
use testctl::{Hook, Reply, Request};

use crate::supervisor::SUPERVISOR;

/// Sluzby, ktere smi systest zabit (`hook kill`), s duvodem: `libd` -
/// testy obnovy po padu sluzby knihoven (sada `procesy`).
const KILLABLE: &[&str] = &["libd"];

/// Nejdel, kolik muze bezet jedna sada v systestu (nejpomalejsi sady pod
/// TCG trvaji jednotky minut).
const SUITE_LIMIT: Duration = Duration::from_secs(20 * 60);

pub struct Systest {
    process: Process,
    ch: Channel,
}

static RUNNING: spin::Mutex<Option<Systest>> = spin::Mutex::new(None);

fn spawn(startup: &Startup) -> Result<Systest, Error> {
    let image = Initfs::open(startup)?.find("systest").ok_or(Error::NotFound)?;
    let vmo = startup.initfs.as_ref().ok_or(Error::NotFound)?;
    let fs = super::devices().and_then(|d| d.fs.as_ref()).ok_or(Error::NotFound)?;
    let mut handles = alloc::vec![
        StartHandle::new(kind::INITFS, 0, vmo.handle().duplicate(None)?),
        // Korenova relace FS pro sady FS (duvod: `testctl::tag::FS`).
        StartHandle::tagged(testctl::tag::FS, fs.connect_control()?.into_channel().into_handle()),
    ];
    // Relace site jen ke hostiteli slirp (duvod: `testctl::tag::NET`).
    if let Some(n) = super::net_service() {
        use netproto::{Policy, Rule, Target, proto, rights};
        let host = Target::Net { addr: testkit::nettest::HOST, prefix: 32 };
        let policy = Policy::only(alloc::vec![Rule::any_port(proto::TCP | proto::UDP, host)]);
        match n.root.restrict(rights::CLIENT, &policy).map(|s| s.into_channel()) {
            Ok(Ok(ch)) => handles.push(StartHandle::tagged(testctl::tag::NET, ch.into_handle())),
            _ => println!("init: systest bez relace site"),
        }
    }
    // Relace libd jako kazdy spoustec (programy se zavadecem).
    let opts = libos::spawn::Options { libd: true, ..Default::default() };
    let (process, ch) = libos::spawn::spawn_with(&libos::job::current()?, "systest", image, handles, opts)?;
    Ok(Systest { process, ch })
}

/// Spusti systest predem (pred prvnim snimkem stavu sady), kdyz bezi
/// aspon jedna jeho sada.
pub fn start(startup: &Startup) {
    let mut r = RUNNING.lock();
    if r.is_none() {
        match spawn(startup) {
            Ok(s) => *r = Some(s),
            Err(e) => println!("init: systest nejde spustit: {e}"),
        }
    }
}

/// Konec behu: systest skonci (zavreny kanal).
pub fn stop() {
    if let Some(s) = RUNNING.lock().take() {
        let _ = s.ch.write(&Request::Quit.encode(), Vec::new());
        let _ = s.process.wait_exit(Some(time::deadline_after(Duration::from_secs(5))));
        let _ = s.process.kill();
    }
}

/// Odpoved na hacek systestu (`testctl::Hook`) a handly k ni.
fn hook(startup: &Startup, h: Hook, held: &mut bool) -> (Request, Vec<libos::Handle>) {
    if let Hook::Launch = h {
        return match crate::launch::client() {
            Ok(ch) => (Request::HookOk(String::new()), alloc::vec![ch.into_handle()]),
            Err(e) => (Request::HookErr(String::from(e.name())), Vec::new()),
        };
    }
    let mut sup = SUPERVISOR.lock();
    let r = match h {
        Hook::Generation(name) => match sup.generation(&name) {
            Some(g) => Request::HookOk(format!("{g} {}", if sup.is_running(&name) { "running" } else { "stopped" })),
            None => Request::HookOk(String::from("none")),
        },
        Hook::Kill(name) if KILLABLE.contains(&name.as_str()) => match sup.kill_for_test(&name) {
            Ok(g) => Request::HookOk(format!("{g}")),
            Err(e) => Request::HookErr(String::from(e.name())),
        },
        Hook::Kill(name) => {
            println!("init: systest chtel zabit {name} (neni v KILLABLE)");
            Request::HookErr(String::from("ACCESS_DENIED"))
        }
        Hook::Hold => {
            *held = true;
            Request::HookOk(String::new())
        }
        Hook::Release => {
            *held = false;
            // Hned jeden krok (dotahnout, co se behem `hold` nahromadilo).
            sup.step(startup, Some(time::deadline_after(Duration::from_millis(2))));
            Request::HookOk(String::new())
        }
        // Vyrizeno vyse (odpoved s handlem).
        Hook::Launch => Request::HookErr(String::from("BAD_STATE")),
    };
    (r, Vec::new())
}

/// Pusti sadu v systestu; vraci (proslo, selhalo). Chyba systestu se
/// vypise jako `[SELHAL]` a pocita jako jeden selhany test.
pub fn run(startup: &Startup, suite: &str) -> (u32, u32) {
    start(startup);
    let mut guard = RUNNING.lock();
    let Some(s) = guard.as_ref() else {
        println!("[SELHAL] {suite}: systest nebezi");
        return (0, 1);
    };
    if let Err(e) = s.ch.write(&Request::Run(suite.into()).encode(), Vec::new()) {
        println!("[SELHAL] {suite}: systest neprijal sadu: {e}");
        *guard = None;
        return (0, 1);
    }
    let end = time::deadline_after(SUITE_LIMIT);
    let mut held = false;
    let failure = loop {
        match s.ch.try_read() {
            Ok(m) => match Reply::decode(&m.data) {
                Some(Reply::Done { passed, failed }) => return (passed, failed),
                Some(Reply::Unknown(_)) => break String::from("systest sadu nema"),
                Some(Reply::Hook(h)) => {
                    let (r, hs) = hook(startup, h, &mut held);
                    if let Err(e) = s.ch.write(&r.encode(), hs) {
                        break format!("odpoved na hacek: {e}");
                    }
                }
                None => break String::from("neplatna zprava systestu"),
            },
            Err(Error::ShouldWait) => {
                if time::now() > end {
                    break format!("systest se zasekl (limit {} s), ukoncen", SUITE_LIMIT.as_secs());
                }
                // Supervisor bezi jen v initu: ridit ho, dokud systest
                // nechce `hold` (listky deti systestu, restart sluzeb).
                if held {
                    let _ = libos::wait_one(s.ch.handle(), libos::Signals::READABLE | libos::Signals::PEER_CLOSED, Some(time::deadline_after(Duration::from_millis(20))));
                } else {
                    SUPERVISOR.lock().step(startup, Some(time::deadline_after(Duration::from_millis(20))));
                }
            }
            Err(_) => {
                let code = s.process.wait_exit(Some(time::deadline_after(Duration::from_secs(1))));
                break format!("systest spadl ({code:?})");
            }
        }
    };
    println!("[SELHAL] {suite}: {failure}");
    // Rozbity systest pryc; dalsi sada dostane novy.
    if let Some(s) = guard.take() {
        let _ = s.process.kill();
        let _ = s.process.wait_exit(Some(time::deadline_after(Duration::from_secs(5))));
    }
    (0, 1)
}
