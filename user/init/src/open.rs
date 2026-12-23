//! Sluzba "otevri cestu" (asociace typu, `libs/openwith`): spravce
//! souboru a shell posilaji `open <cesta>` a dostanou odpoved, ktera
//! aplikace cestu otevrela.
//!
//! - Kazda relace ma vlastni kanal; init z nej vi, cim identitou cestu
//!   overit (relace FS uzivatele) a do ktere relace pripadne spustit
//!   aplikaci. Aplikace relace dostanou duplikat koncu (`endpoint`).
//! - Asociace jsou `[open]` v manifestech aplikaci plochy
//!   (`gui::DESKTOP_APPS`).
//! - Aplikace se vola akci z manifestu pres kompozitor (kanal volajiciho
//!   `actions system`); kdyz nebezi, init ji spusti v relaci a volani
//!   zopakuje.
//! - Asociace `[[run]]` (aplikace z disku, napr. Wine pro `.exe`):
//!   aplikace se spusti s cestou v argumentech (`appdisk::launch`),
//!   pracovni adresar = slozka souboru; akce se nevola.
//! - `[[run]] warn_origin`: soubor se znackou puvodu (`sys.origin`, cte se
//!   relaci FS uzivatele; zapsat ji smi jen system a `fetch`) se spusti
//!   az po systemovem dialogu kompozitoru (vlastni kanal `dialog` initu):
//!   Spustit (Enter) / Zrusit (Esc). Rozhodnuti se neuklada, znacka
//!   zustava. Bez kompozitoru se soubor se znackou nespusti.
//! - Omezeni: kompozitor vybira aplikaci podle id, ne podle relace (vic
//!   prihlasenych uzivatelu soucasne zatim neni).

use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec;
use alloc::vec::Vec;

use fsproto::{FsClient, kind};
use guiproto::action::Value;
use guiproto::control::{CallerMsg, CallerReply};
use libos::initfs::Initfs;
use libos::{Channel, Error, Result, Signals, Startup, println, time};
use openwith::msg::{Reply, parse_request};
use openwith::{Registry, Target};

use crate::supervisor::Supervisor;

/// Jak dlouho cekat na aplikaci, nez se zadost vzda.
const PENDING_NS: u64 = 20_000_000_000;

struct SessionOpen {
    session: u64,
    /// Sdileny se supervisorem, ktery na nem ceka ([`wait_handles`]).
    mine: Arc<Channel>,
    theirs: Channel,
    fs: Option<FsClient>,
}

struct Pending {
    call: u32,
    session: u64,
    program: String,
    app: String,
    action: String,
    path: String,
    reveal: bool,
    reply: Channel,
    launched: bool,
    deadline: u64,
}

/// Spusteni aplikace s cestou (`[[run]]`), ceka na smycku se supervisorem.
struct RunReq {
    session: u64,
    app: String,
    args: Vec<String>,
    cwd: String,
    reply: Channel,
}

#[derive(Default)]
struct State {
    sessions: Vec<SessionOpen>,
    caller: Option<Arc<Channel>>,
    pending: Vec<Pending>,
    runs: Vec<RunReq>,
    /// Spusteni cekajici na dialog puvodu (id dialogu).
    asks: Vec<(u32, RunReq)>,
    /// Kanal systemovych dialogu kompozitoru (`control::DIALOG`).
    dialog: Option<Arc<Channel>>,
    registry: Option<Registry>,
    next_call: u32,
}

static OPEN: spin::Mutex<State> =
    spin::Mutex::new(State { sessions: Vec::new(), caller: None, pending: Vec::new(), runs: Vec::new(), asks: Vec::new(), dialog: None, registry: None, next_call: 1 });

/// Volby dialogu puvodu: Enter = Spustit, Esc (posledni) = Zrusit.
pub const ORIGIN_OPTIONS: [&str; 2] = ["Spustit", "Zrušit"];

/// Text dialogu puvodu: jmeno souboru a adresa z `sys.origin`
/// (`<adresa>\n<cas>`).
pub fn origin_text(path: &str, origin: &[u8]) -> String {
    let name = path.rsplit('/').next().unwrap_or(path);
    let text = String::from_utf8_lossy(origin);
    let url = text.lines().next().unwrap_or("").trim();
    let url: String = url.chars().take(200).collect();
    if url.is_empty() {
        alloc::format!("Soubor „{name}“ je stažený z internetu. Spustit ho?")
    } else {
        alloc::format!("Soubor „{name}“ je stažený z internetu ({url}). Spustit ho?")
    }
}

/// (Testy) Kanal dialogu kompozitoru testu.
#[cfg(feature = "tests")]
pub fn set_dialog(c: Channel) {
    OPEN.lock().dialog = Some(Arc::new(c));
}

/// (Testy) Asociace `[[run]]` pro soubor `path`: (id aplikace, argumenty, pracovni
/// adresar, `warn_origin`); `None` = soubor se otevira jinak.
#[cfg(feature = "tests")]
pub fn run_target(path: &str) -> Option<(String, Vec<String>, String, bool)> {
    let mut s = OPEN.lock();
    if s.registry.is_none() {
        s.registry = Some(registry());
    }
    let a = s.registry.as_ref()?.resolve(path, false)?.assoc().clone();
    let args = a.run_args(path)?;
    let cwd = match path.rfind('/') {
        Some(0) | None => String::from("/"),
        Some(i) => String::from(&path[..i]),
    };
    Some((a.app, args, cwd, a.warn_origin))
}

/// Otevreni relace: novy kanal sluzby.
pub fn open_session(session: u64) -> Result<()> {
    let (mine, theirs) = Channel::create()?;
    OPEN.lock().sessions.push(SessionOpen { session, mine: Arc::new(mine), theirs, fs: None });
    Ok(())
}

/// (Testy) Relace bez prihlaseni: kanal sluzby s danou relaci FS.
#[cfg(feature = "tests")]
pub fn test_session(session: u64, fs: FsClient) -> Result<()> {
    let (mine, theirs) = Channel::create()?;
    OPEN.lock().sessions.push(SessionOpen { session, mine: Arc::new(mine), theirs, fs: Some(fs) });
    Ok(())
}

/// (Testy) Kanal volajiciho ke kompozitoru testu (v testovacim behu neni
/// `gui::GUI`).
#[cfg(feature = "tests")]
pub fn set_caller(c: Channel) {
    OPEN.lock().caller = Some(Arc::new(c));
}

pub fn close_session(session: u64) {
    let mut s = OPEN.lock();
    s.sessions.retain(|o| o.session != session);
    s.pending.retain(|p| p.session != session);
}

/// Konec kanalu sluzby pro aplikaci relace.
pub fn endpoint(session: u64) -> Result<Channel> {
    let s = OPEN.lock();
    let o = s.sessions.iter().find(|o| o.session == session).ok_or(Error::NotFound)?;
    Ok(Channel::from_handle(o.theirs.handle().duplicate(None)?))
}

/// Kanaly, na ktere ma supervisor cekat (sdilene, ne duplikaty: viz
/// `libos::WaitSet`).
pub fn wait_handles(items: &mut Vec<(Arc<Channel>, Signals)>) {
    let s = OPEN.lock();
    let rd = Signals::READABLE | Signals::PEER_CLOSED;
    items.extend(s.sessions.iter().map(|o| &o.mine).chain(&s.caller).chain(&s.dialog).map(|c| (c.clone(), rd)));
}

/// Druha strana kanalu skoncila?
fn closed(c: &Channel) -> bool {
    libos::wait_one(c.handle(), Signals::PEER_CLOSED, Some(0)).is_ok()
}

/// Registr asociaci znovu pri dalsi zadosti (zmena aplikaci z disku).
pub fn invalidate() {
    OPEN.lock().registry = None;
}

fn registry() -> Registry {
    let fs: Option<&Initfs> = crate::install::STARTUP_INITFS.get();
    let mut texts: Vec<(String, String)> = crate::gui::DESKTOP_APPS
        .iter()
        .filter_map(|p| {
            let t = fs?.find(&alloc::format!("{p}.manifest.toml"))?;
            Some((String::from(*p), String::from(core::str::from_utf8(t).ok()?)))
        })
        .collect();
    // Aplikace z disku: program = id aplikace (spusti `appdisk::launch`).
    texts.extend(crate::appdisk::all().into_iter().map(|a| (a.id, a.manifest)));
    let (r, errors) = Registry::build(texts.iter().map(|(p, t)| (p.as_str(), t.as_str())));
    for e in errors {
        println!("init: asociace typu: {e}");
    }
    r
}

fn reply(ch: &Channel, r: Reply) {
    let _ = ch.write(&r.encode(), Vec::new());
}

/// Zadosti relaci a odpovedi kompozitoru (smycka supervisoru).
pub fn poll(startup: &Startup, sup: &mut Supervisor) {
    poll_with(Some((startup, sup)));
}

/// (Testy) Jako [`poll`], ale bez spousteni aplikaci (aplikace testu uz
/// bezi; aplikace, ktera nebezi = chyba).
#[cfg(feature = "tests")]
pub fn poll_test() {
    poll_with(None);
}

fn poll_with(mut launcher: Option<(&Startup, &mut Supervisor)>) {
    let mut s = OPEN.lock();
    if s.registry.is_none() {
        s.registry = Some(registry());
    }
    // Zadosti.
    let mut requests: Vec<(u64, String, bool, Channel)> = Vec::new();
    for o in &s.sessions {
        while let Ok(m) = o.mine.try_read() {
            let Some(reply_ch) = m.handles.into_iter().next().map(Channel::from_handle) else { continue };
            match parse_request(&m.data) {
                Some((p, app_only)) => requests.push((o.session, String::from(p), app_only, reply_ch)),
                None => reply(&reply_ch, Reply::Failed(String::from("neplatná žádost"))),
            }
        }
    }
    for (session, path, app_only, reply_ch) in requests {
        request(&mut s, session, path, app_only, reply_ch);
    }
    // Odpovedi kompozitoru.
    let mut results = Vec::new();
    if let Some(c) = &s.caller {
        while let Ok(m) = c.try_read() {
            if let Ok(CallerReply::Result { call, ok, message, .. }) = CallerReply::decode(&m.data) {
                results.push((call, ok, message));
            }
        }
    }
    // Kompozitor skoncil: kanal pryc (jinak by budil kazde kolo), dalsi
    // zadost si vezme novy.
    if s.caller.as_ref().is_some_and(|c| closed(c)) {
        s.caller = None;
    }
    let mut launch = Vec::new();
    for (call, ok, message) in results {
        let Some(i) = s.pending.iter().position(|p| p.call == call) else { continue };
        let p = s.pending.remove(i);
        if !ok && message == "aplikace nebezi" && !p.launched {
            launch.push(p);
            continue;
        }
        let r = match (ok, p.reveal) {
            (true, false) => Reply::Opened(p.app.clone()),
            (true, true) => Reply::Revealed(p.app.clone()),
            (false, _) => Reply::Failed(alloc::format!("{}: {message}", p.app)),
        };
        reply(&p.reply, r);
    }
    // Zadosti, na ktere aplikace neodpovedela.
    let now = time::now();
    let (late, keep): (Vec<Pending>, Vec<Pending>) = core::mem::take(&mut s.pending).into_iter().partition(|p| now > p.deadline);
    s.pending = keep;
    for p in late {
        reply(&p.reply, Reply::Failed(alloc::format!("{} neodpověděla", p.app)));
    }
    // Spustit v relaci a zavolat znovu (kompozitor ma klienta hned po
    // spusteni; akci aplikace zpracuje, az se rozbehne). Bez zamku sluzby:
    // spusteni spravce souboru si bere konec kanalu sluzby (`endpoint`).
    // Odpovedi dialogu puvodu.
    let mut answers = Vec::new();
    if let Some(d) = &s.dialog {
        while let Ok(m) = d.try_read() {
            match guiproto::control::DialogReply::decode(&m.data) {
                Ok(guiproto::control::DialogReply::Answer { id, choice, .. }) => answers.push((id, choice == 0)),
                Ok(guiproto::control::DialogReply::Cancelled { id }) => answers.push((id, false)),
                _ => {}
            }
        }
    }
    let dialog_gone = s.dialog.as_ref().is_some_and(|d| closed(d));
    if dialog_gone {
        s.dialog = None;
        // Dialogy zmizely s kompozitorem: nikdo uz neodpovi.
        answers.extend(s.asks.iter().map(|(id, _)| (*id, false)));
    }
    for (id, run) in answers {
        let Some(i) = s.asks.iter().position(|(x, _)| *x == id) else { continue };
        let (_, r) = s.asks.remove(i);
        if run {
            println!("init: uzivatel spusteni stazeneho souboru potvrdil ({})", r.app);
            s.runs.push(r);
        } else {
            println!("init: uzivatel spusteni stazeneho souboru zrusil ({})", r.app);
            reply(&r.reply, Reply::Failed(String::from("spuštění zrušeno")));
        }
    }
    let runs = core::mem::take(&mut s.runs);
    drop(s);
    for r in runs {
        let reply_msg = match launcher.as_mut() {
            Some((_, sup)) => match crate::appdisk::launch(sup, &r.app, Some(r.args), Some(r.cwd), r.session) {
                Ok(_) => Reply::Opened(r.app.clone()),
                Err(e) => Reply::Failed(alloc::format!("{} nejde spustit: {e}", r.app)),
            },
            None => Reply::Failed(String::from("spouštění programů jen v běžném běhu")),
        };
        reply(&r.reply, reply_msg);
    }
    for mut p in launch {
        let r = match launcher.as_mut() {
            // Aplikace z disku: pres launchd v relaci (`appdisk`).
            Some((_, sup)) if crate::appdisk::find(&p.program).is_some() => Some(crate::appdisk::launch(sup, &p.program, None, None, p.session).map(|_| 0)),
            Some((startup, sup)) => crate::gui::GUI.lock().as_mut().map(|g| crate::gui::launch_app(g, startup, sup, &p.program, p.session)),
            None => Some(Err(Error::NotFound)),
        };
        match r {
            Some(Ok(_)) => {
                p.launched = true;
                send_call(&mut OPEN.lock(), p);
            }
            Some(Err(e)) => reply(&p.reply, Reply::Failed(alloc::format!("{} nejde spustit: {e}", p.app))),
            None => reply(&p.reply, Reply::Failed(String::from("grafické rozhraní neběží"))),
        }
    }
}

/// `app_only` (`open-app`, hola cesta v shellu): bez asociace odpoved
/// `NoApp` misto ukazani ve spravci souboru.
fn request(s: &mut State, session: u64, path: String, app_only: bool, reply_ch: Channel) {
    let Some(o) = s.sessions.iter_mut().find(|o| o.session == session) else { return };
    if o.fs.is_none() {
        o.fs = crate::session::connect(session).ok();
    }
    let Some(fs) = &o.fs else {
        return reply(&reply_ch, Reply::Failed(String::from("relace nemá souborový systém")));
    };
    let st = match fs.stat(&path) {
        Ok(st) => st,
        Err(e) => return reply(&reply_ch, Reply::Failed(alloc::format!("{path}: {}", e.name()))),
    };
    let is_dir = matches!(st.kind, kind::DIR | kind::DATASET);
    let target = s.registry.as_ref().and_then(|r| r.resolve(&path, is_dir)).map(|t| (t.assoc().clone(), matches!(t, Target::Reveal(_))));
    let Some((a, reveal)) = target.filter(|(_, reveal)| !(app_only && *reveal)) else {
        let ext = if is_dir { String::new() } else { openwith::extension(&path) };
        return reply(&reply_ch, Reply::NoApp(ext));
    };
    // `[[run]]`: spustit aplikaci z disku s cestou (jen aplikace z disku;
    // `warn_origin` = dotaz u stazeneho souboru, krok 7 bodu 3).
    if let Some(args) = a.run_args(&path) {
        if crate::appdisk::find(&a.app).is_none() {
            return reply(&reply_ch, Reply::Failed(alloc::format!("{} není nainstalovaná", a.app)));
        }
        let cwd = match path.rfind('/') {
            Some(0) | None => String::from("/"),
            Some(i) => String::from(&path[..i]),
        };
        let r = RunReq { session, app: a.app, args, cwd, reply: reply_ch };
        // Stazeny soubor: znacka puvodu (cte relace uzivatele), pak dialog.
        let origin = if a.warn_origin {
            s.sessions.iter().find(|o| o.session == session).and_then(|o| o.fs.as_ref()).and_then(|fs| fs.get_xattr(&path, fsproto::perm::ORIGIN_XATTR).ok())
        } else {
            None
        };
        match origin {
            Some(v) => ask_origin(s, &path, &v, r),
            None => s.runs.push(r),
        }
        return;
    }
    let p = Pending { call: 0, session, program: a.program, app: a.app, action: a.action, path, reveal, reply: reply_ch, launched: false, deadline: time::now() + PENDING_NS };
    send_call(s, p);
}

/// Systemovy dialog pred spustenim stazeneho souboru.
fn ask_origin(s: &mut State, path: &str, origin: &[u8], r: RunReq) {
    if s.dialog.is_none() {
        s.dialog = crate::gui::GUI.lock().as_ref().and_then(|g| g.channel(guiproto::control::DIALOG.as_bytes()).ok()).map(Arc::new);
    }
    let Some(d) = &s.dialog else {
        return reply(&r.reply, Reply::Failed(String::from("stažený soubor nejde spustit bez potvrzení (grafické rozhraní neběží)")));
    };
    let id = s.next_call;
    s.next_call = s.next_call.wrapping_add(1).max(1);
    let app = crate::appdisk::find(&r.app).map_or_else(|| r.app.clone(), |a| a.name);
    let req = guiproto::control::DialogRequest::Ask {
        id,
        kind: guiproto::control::DialogKind::Confirm,
        app,
        text: origin_text(path, origin),
        options: ORIGIN_OPTIONS.iter().map(|o| String::from(*o)).collect(),
    };
    if d.write(&req.encode(), Vec::new()).is_err() {
        s.dialog = None;
        return reply(&r.reply, Reply::Failed(String::from("stažený soubor nejde spustit bez potvrzení (kompozitor neodpovídá)")));
    }
    println!("init: soubor {path} je stazeny, ptam se pred spustenim");
    s.asks.push((id, r));
}

fn send_call(s: &mut State, mut p: Pending) {
    if s.caller.is_none() {
        s.caller = crate::gui::GUI.lock().as_ref().and_then(|g| g.channel(b"actions system").ok()).map(Arc::new);
    }
    let Some(c) = &s.caller else {
        return reply(&p.reply, Reply::Failed(String::from("grafické rozhraní neběží")));
    };
    p.call = s.next_call;
    s.next_call = s.next_call.wrapping_add(1).max(1);
    let m = CallerMsg::Call { call: p.call, app: p.app.clone(), action: p.action.clone(), args: vec![(String::from("path"), Value::Path(p.path.clone()))], synthetic: false };
    if c.write(&m.encode(), Vec::new()).is_err() {
        s.caller = None;
        return reply(&p.reply, Reply::Failed(String::from("kompozitor neodpovídá")));
    }
    s.pending.push(p);
}
