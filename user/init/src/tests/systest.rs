//! Sady v procesu `systest` (Pevny zaklad bod 2, varianta A;
//! `docs/cs/init.md`, kapitola Testy mimo init): init ho spusti a sadu mu preda pres testovaci kanal
//! (`libs/testctl`). Radky `[ok]` / `[SELHAL]` vypisuje systest sam.
//!
//! - Systest dostane vyslovne jen: bootstrap kanal (`testctl`), initfs
//!   (programy testu) a ridici relaci FS (`testctl::tag::FS`). Nic "pro
//!   jistotu" (zadny root resource, sit, kanaly sluzeb).
//! - Hlidac casu: sada v systestu ma limit [`SUITE_LIMIT`]; zaseknuti nebo
//!   pad = `[SELHAL] <sada>: ...`, systest se ukonci a pro dalsi sadu
//!   spusti znovu. Zaseknuty test tak nezasekne cely beh.

use alloc::format;
use alloc::vec::Vec;
use core::time::Duration;

use libos::abi::bootstrap::kind;
use libos::initfs::Initfs;
use libos::spawn::StartHandle;
use libos::{Channel, Error, Process, Startup, println, time};
use testctl::{Reply, Request};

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
    let handles = alloc::vec![
        StartHandle::new(kind::INITFS, 0, vmo.handle().duplicate(None)?),
        // Korenova relace FS pro sady FS (duvod: `testctl::tag::FS`).
        StartHandle::tagged(testctl::tag::FS, fs.connect_control()?.into_channel().into_handle()),
    ];
    let (process, ch) = libos::spawn("systest", image, handles)?;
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
    let failure = match s.ch.read(Some(time::deadline_after(SUITE_LIMIT))) {
        Ok(m) => match Reply::decode(&m.data) {
            Some(Reply::Done { passed, failed }) => return (passed, failed),
            Some(Reply::Unknown(_)) => format!("systest sadu nema"),
            None => format!("neplatna odpoved systestu"),
        },
        Err(Error::TimedOut) => format!("systest se zasekl (limit {} s), ukoncen", SUITE_LIMIT.as_secs()),
        Err(_) => {
            let code = s.process.wait_exit(Some(time::deadline_after(Duration::from_secs(1))));
            format!("systest spadl ({code:?})")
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
