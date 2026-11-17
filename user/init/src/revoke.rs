//! Tvrde odvolani aplikace (docs/cs/odvolani.md, krok 0): jedna sluzba
//! initu, ktera aplikaci v relaci uzivatele odebere sit, okna a zvuk
//! a pri odvolani vseho ji po lhute ukonci.
//!
//! Volajici (vsichni pres tuto sluzbu, zadna druha cesta):
//! - prikaz shellu `app revoke` a aplikace Nastaveni (`powerproto`
//!   `APP_REVOKE`, [`from_shell`]): ve vlastni relaci bez ukonu spravy,
//!   cizi relace jen pres `ELEVATE` `APP_REVOKE`,
//! - odhlaseni a konec relace ([`session_ended`]): vse ve vsech aplikacich
//!   relace, pak ukonceni jobu relace po [`GRACE_LOGOUT`],
//! - zmena povoleni (`permissions revoke`, [`permission_revoked`]): zive
//!   relace aplikace se zuzi hned (nahravani).
//!
//! Sluzby z initfs ([`PROTECTED`]) odvolat nejde. Kazde odvolani jde do
//! logu (kdo, komu, co, vysledek).
//!
//! Listky (role `Gui` a `Audio` potomku) drzi supervisor: zadosti proto
//! provadi jeho kolo ([`run_pending`]); vlakna je jen zaradi do fronty.

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use core::time::Duration;

use accountproto::client::SelfService;
use accountproto::elevate::{AppRevoke, action, encode_check};
use libos::job::Job;
use libos::{Channel, Error, Result, println, time};
use powerproto::Reply;

/// Co odvolat (bity; stejna cisla jako `powerproto::revoke`, Nastaveni je
/// pouziva bez powerproto).
pub mod what {
    pub const NET: u8 = 1;
    pub const GUI: u8 = 2;
    pub const AUDIO: u8 = 4;
    /// Vse; po lhute se aplikace ukonci.
    pub const ALL: u8 = NET | GUI | AUDIO;
}
use what::{ALL, AUDIO, GUI, NET};
const _: () = assert!(ALL == powerproto::revoke::ALL && NET == powerproto::revoke::NET && GUI == powerproto::revoke::GUI);

use crate::supervisor::Supervisor;

/// Lhuta po odvolani vseho (`app revoke ... all`), nez se aplikace ukonci:
/// cas ulozit praci na disk (FS se neodvolava) a skoncit sama.
pub const GRACE_ALL: Duration = Duration::from_secs(5);
/// Lhuta pri odhlaseni: clovek odchazi, aplikace uz nemaji okna; kratka,
/// aby po odhlaseni nic dlouho nebezelo (kontrola stavu sad ceka 3 s).
pub const GRACE_LOGOUT: Duration = Duration::from_secs(1);

/// Programy systemu z initfs: jejich identitu (`initfs.<jmeno>` nebo id
/// z manifestu) odvolat nejde. Sluzby systemu nejsou aplikace uzivatele.
pub const PROTECTED: &[&str] = &[
    "init", "fsd", "compd", "netd", "audiod", "accountd", "launchd", "logd", "timed", "devmgr", "inputd", "termd", "shsess", "sshd",
    "sshd-conn", "gpud", "taskd", "notifyd", "fwd", "dnsd", "ntpd", "revocd", "mediad", "updated", "agentd", "files-copy", "fetch", "acpid",
    "libd", "volfs", "console",
];

/// Je identita sluzba systemu?
pub fn protected(app: &str) -> bool {
    if let Some(name) = app.strip_prefix("initfs.") {
        return PROTECTED.contains(&name);
    }
    let Some(fs) = crate::install::STARTUP_INITFS.get() else { return false };
    PROTECTED.iter().any(|p| crate::apps::manifest(fs, p).ok().flatten().is_some_and(|m| m.id == app))
}

/// Co se odvolanim zavrelo.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Report {
    pub leases: usize,
    pub windows: usize,
    pub audio: usize,
    pub net: usize,
}

/// Co se odebira, cesky.
pub fn what_text(what: u8) -> String {
    let mut v = Vec::new();
    if what & NET != 0 {
        v.push("síť");
    }
    if what & GUI != 0 {
        v.push("okna");
    }
    if what & AUDIO != 0 {
        v.push("zvuk");
    }
    v.join(", ")
}

impl Report {
    pub fn text(&self, app: &str, what: u8) -> String {
        format!(
            "Aplikaci {app} odebráno: {}. Zavřeno oken {}, zvukových relací {}, síťových kanálů {}, lístků {}.{}",
            what_text(what),
            self.windows,
            self.audio,
            self.net,
            self.leases,
            if what == ALL { " Pokud do 5 s neskončí, systém ji ukončí." } else { "" }
        )
    }
}

/// Sluzba, ktera nebezi, nema co odvolat (0), jina chyba se vrati.
fn absent_ok(r: Result<usize>) -> Result<usize> {
    match r {
        Err(Error::ServiceUnavailable | Error::NotFound) => Ok(0),
        r => r,
    }
}

fn check(app: &str, session: u64, what: u8) -> Result<()> {
    if app.is_empty() || what == 0 || what & !ALL != 0 || (app == "*" && session == 0) {
        return Err(Error::InvalidArgs);
    }
    if app != "*" && protected(app) {
        return Err(Error::AccessDenied);
    }
    Ok(())
}

/// Odvolani ve sluzbach bez listku (okna, zvuk, sit). `app` `*` = vsechny
/// aplikace relace (jen s relaci).
fn services(gui: Option<&crate::gui::Gui>, app: &str, session: u64, what: u8, r: &mut Report) -> Result<()> {
    if what & GUI != 0 {
        if let Some(gui) = gui {
            let cmd = format!("{} {app} {session}", guiproto::control::REVOKE);
            r.windows = absent_ok(gui.command(cmd.as_bytes(), Vec::new()).map(|(t, _)| t.parse().unwrap_or(0)))?;
        }
    }
    if what & AUDIO != 0 {
        r.audio = absent_ok(crate::audio::revoke_service(app, session))?;
    }
    if what & NET != 0 {
        r.net = absent_ok(crate::system::revoke_net(app, session))?;
    }
    Ok(())
}

/// Jadro odvolani v kole supervisoru (`sup`, kompozitor `gui`): listky
/// i sluzby. Vola fronta ([`run_pending`] s globalnim kompozitorem)
/// a testy (vlastni instance).
pub fn run_in(sup: &mut Supervisor, gui: Option<&crate::gui::Gui>, app: &str, session: u64, what: u8, who: &str) -> Result<Report> {
    let r = (|| {
        check(app, session, what)?;
        let mut r = Report::default();
        // Listky driv nez sluzby: obnova spojeni uz neprojde.
        if what & GUI != 0 {
            r.leases += crate::gui::revoke_leases(sup, app, session);
        }
        if what & AUDIO != 0 {
            r.leases += crate::audio::revoke_leases(sup, app, session);
        }
        services(gui, app, session, what, &mut r)?;
        Ok(r)
    })();
    audit(who, app, session, what, &r);
    r
}

/// Zaznam do logu (kdo, komu, co, vysledek).
fn audit(who: &str, app: &str, session: u64, what: u8, r: &Result<Report>) {
    match r {
        Ok(r) => println!(
            "init: odvolani: {who} -> {app} v relaci {session} ({}): listky {}, okna {}, zvuk {}, sit {}",
            what_text(what),
            r.leases,
            r.windows,
            r.audio,
            r.net
        ),
        Err(e) => println!("init: odvolani: {who} -> {app} v relaci {session} ({}): odmitnuto ({e})", what_text(what)),
    }
}

/// Eskalace: po lhute ukoncit aplikaci (okna initu i programy ze shellu)
/// v relaci; `job` = cely job relace (odhlaseni).
fn escalate(app: String, session: u64, grace: Duration, job: Option<Job>) {
    let r = libos::thread::spawn("odvolani", move || {
        time::sleep(grace);
        let mut n = crate::exec::kill_programs(session, &app);
        if let Some(g) = crate::gui::GUI.lock().as_mut() {
            n += g.kill_app(session, &app);
        }
        if let Some(j) = job {
            if let Err(e) = j.kill(libos::abi::process::EXIT_KILLED) {
                println!("init: odvolani: job relace {session}: {e}");
            }
            println!("init: odvolani: relace {session} ukoncena po lhute {} ms", grace.as_millis());
        } else {
            println!("init: odvolani: {app} v relaci {session} po lhute {} ms ukonceno ({n} jobu)", grace.as_millis());
        }
    });
    if let Err(e) = r {
        println!("init: odvolani: vlakno eskalace: {e}");
    }
}

/// Konec relace (odhlaseni, konec vzdalene relace): okna, zvuk a sit
/// vsech aplikaci relace hned, job relace po [`GRACE_LOGOUT`]. Listky
/// zaniknou s procesy. Bez supervisoru (vola vlakno uctu).
pub fn session_ended(session: u64, job: Job) {
    let mut r = Report::default();
    let res = {
        let g = crate::gui::GUI.lock();
        services(g.as_ref(), "*", session, ALL, &mut r).map(|_| r)
    };
    audit("konec relace", "*", session, ALL, &res);
    escalate(String::from("*"), session, GRACE_LOGOUT, Some(job));
}

/// Odebrane povoleni aplikace (`permissions revoke`): zive relace aplikace
/// uzivatele `uid` se zuzi hned. Dnes jediny druh povoleni je nahravani.
pub fn permission_revoked(uid: u64, app: &str, perm: accountproto::perm::Perm) {
    let r = match perm {
        accountproto::perm::Perm::Microphone => absent_ok(crate::audio::capture_off(app, uid)),
    };
    match r {
        Ok(n) => println!("init: odvolani: povoleni {} -> {app} (uzivatel {uid}): zavreno nahravani {n}", perm.name()),
        Err(e) => println!("init: odvolani: povoleni {} -> {app} (uzivatel {uid}): {e}", perm.name()),
    }
}

/// Zadost pro kolo supervisoru.
struct Pending {
    app: String,
    session: u64,
    what: u8,
    who: String,
    reply: Channel,
}

/// Fronta zadosti a kanal, na kterem supervisor ceka (zapis = probuzeni).
static QUEUE: spin::Mutex<Vec<Pending>> = spin::Mutex::new(Vec::new());
static WAKE: spin::Once<(Channel, Channel)> = spin::Once::new();

fn wake() -> Option<&'static (Channel, Channel)> {
    if WAKE.get().is_none()
        && let Ok(p) = Channel::create()
    {
        WAKE.call_once(|| p);
    }
    WAKE.get()
}

/// Handle, na ktery supervisor ceka (citelny = jsou zadosti).
pub fn wait_handle() -> Option<&'static libos::Handle> {
    wake().map(|(_, rx)| rx.handle())
}

fn post(p: Pending) {
    QUEUE.lock().push(p);
    if let Some((tx, _)) = wake() {
        let _ = tx.write(b"r", Vec::new());
    }
}

/// Provede zadosti ve fronte (kolo supervisoru; testy po zadosti).
pub fn run_pending(sup: &mut Supervisor) {
    if let Some((_, rx)) = WAKE.get() {
        while rx.try_read().is_ok() {}
    }
    let list = core::mem::take(&mut *QUEUE.lock());
    for p in list {
        // Poradi zamku jako jinde v initu: supervisor (drzi kolo), pak GUI.
        let r = {
            let g = crate::gui::GUI.lock();
            run_in(sup, g.as_ref(), &p.app, p.session, p.what, &p.who)
        };
        let reply = match r {
            Ok(r) => {
                if p.what == ALL {
                    escalate(p.app.clone(), p.session, GRACE_ALL, None);
                }
                Reply::Text(r.text(&p.app, p.what))
            }
            Err(e) => Reply::Failed(e),
        };
        let _ = p.reply.write(&reply.encode(), Vec::new());
    }
}

/// Zadost z relace shellu nebo Nastaveni (`powerproto` `APP_REVOKE`).
/// `Ok(kanal)`: vysledek prijde na kanal (po kole supervisoru, u cizi
/// relace po potvrzeni v dialogu); spatny vstup hned `Err`.
pub fn from_shell(session: Option<u64>, app: &str, what: u8, target: u64) -> core::result::Result<Channel, Reply> {
    let own = session.ok_or(Reply::Failed(Error::AccessDenied))?;
    submit(own, app, what, target).map_err(Reply::Failed)
}

/// Odvolani aplikace `app` (`what` = [`what`]) v relaci `target` (0 =
/// vlastni) za uzivatele relace `own`; cizi relace po ukonu spravy.
/// Vraci text, co se zavrelo. Blokuje do konce (kolo supervisoru, dialog):
/// nevolat z vlakna supervisoru. Volaji sluzba nastaveni (Nastaveni,
/// `settingsproto` `invoke`) a testy; shell jde pres [`from_shell`].
// Produkcniho volajiciho prida sluzba nastaveni (vlakno GUI, davka D3).
#[cfg_attr(not(feature = "tests"), allow(dead_code))]
pub(crate) fn run(own: u64, app: &str, what: u8, target: u64) -> Result<String> {
    let ch = submit(own, app, what, target)?;
    let m = ch.read(Some(time::deadline_after(Duration::from_secs(150))))?;
    match Reply::decode(&m.data)? {
        Reply::Text(t) => Ok(t),
        Reply::Failed(e) => Err(e),
        _ => Err(Error::Corrupted),
    }
}

/// Zaradi zadost; vysledek (`powerproto::Reply`) prijde na vraceny kanal.
fn submit(own: u64, app: &str, what: u8, target: u64) -> Result<Channel> {
    let target = if target == 0 { own } else { target };
    check(app, target, what)?;
    crate::session::uid(target).ok_or(Error::NotFound)?;
    let (mine, theirs) = Channel::create()?;
    let by = crate::session::name(own).unwrap_or_default();
    if target == own {
        // Vlastni relace: sva povoleni odebira uzivatel sam.
        post(Pending { app: String::from(app), session: target, what, who: format!("{by} (relace {own})"), reply: mine });
        return Ok(theirs);
    }
    // Cizi relace: ukon spravy ve vlakne (dialog), pak fronta.
    let app = String::from(app);
    libos::thread::spawn("odvolani-sprava", move || match elevate(own, &app, target, what) {
        Ok(()) => post(Pending { app, session: target, what, who: format!("{by} (relace {own}, sprava)"), reply: mine }),
        Err(e) => {
            println!("init: odvolani: {by} -> {app} v relaci {target}: sprava nepotvrdila ({e})");
            let _ = mine.write(&Reply::Failed(e).encode(), Vec::new());
        }
    })?;
    Ok(theirs)
}

/// Co aplikace v relaci drzi (seznam aplikaci).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Holds {
    /// Aplikace s okny (spustil ji init z plochy).
    Windows,
    /// Program ze shellu (sluzba exec).
    Program,
}

/// Aplikace v relaci.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppEntry {
    pub app: String,
    pub holds: Holds,
}

/// Aplikace bezici v relaci `target` (0 = vlastni) pro uzivatele relace
/// `own`; cizi relaci jen tentyz uzivatel. Vola i Nastaveni.
pub(crate) fn apps(own: u64, target: u64) -> Result<Vec<AppEntry>> {
    let target = if target == 0 { own } else { target };
    if crate::session::uid(target).is_none() || crate::session::uid(target) != crate::session::uid(own) {
        return Err(Error::AccessDenied);
    }
    let mut v = Vec::new();
    if let Some(g) = crate::gui::GUI.lock().as_ref() {
        v.extend(g.apps_in(target).into_iter().map(|app| AppEntry { app, holds: Holds::Windows }));
    }
    v.extend(crate::exec::programs_in(target).into_iter().map(|app| AppEntry { app, holds: Holds::Program }));
    v.sort_by(|a, b| a.app.cmp(&b.app));
    Ok(v)
}

/// Ukon spravy `APP_REVOKE` za relaci `own`: dialog, grant overit
/// a spotrebovat (jako `sysfiles::elevate`).
fn elevate(own: u64, app: &str, target: u64, what: u8) -> Result<()> {
    let p = AppRevoke {
        app: String::from(app),
        app_name: String::from(app),
        session: target,
        owner: crate::session::name(target).unwrap_or_default(),
        what,
    }
    .encode();
    let me = SelfService(crate::session::take_self(own).ok_or(Error::BadState)?);
    let r = me.elevate(action::APP_REVOKE, p.clone());
    crate::session::put_self(own, me.0);
    let token = r?;
    let grants = crate::accounts::channel("grants")?;
    grants.write(&encode_check(&token, action::APP_REVOKE, &p), Vec::new())?;
    let m = grants.read(Some(time::deadline_after(Duration::from_secs(5))))?;
    accountproto::parse_reply(&m.data)?;
    Ok(())
}

/// Aplikace relace (`powerproto` `APP_LIST`): radek `identita\tco drzi`.
pub fn list(session: Option<u64>, target: u64) -> Result<String> {
    let own = session.ok_or(Error::AccessDenied)?;
    Ok(apps(own, target)?
        .into_iter()
        .map(|e| format!("{}\t{}\n", e.app, if e.holds == Holds::Windows { "okna" } else { "program" }))
        .collect())
}
