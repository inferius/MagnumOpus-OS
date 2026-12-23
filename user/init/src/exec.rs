//! Sluzba "exec": spousteni programu ze shellu relace uzivatele
//! (`launchproto::exec`, `docs/cs/navrh-shell.md`, kapitola Programy).
//!
//! - Shell (`shsess`) nema sit ani pravo razit relace. Kazda relace
//!   uzivatele (mistni i vzdalena) ma vlastni kanal sluzby; init z nej vi,
//!   za kterou relaci (uzivatel, skupiny, job) program spustit. Okna
//!   terminalu relace dostanou duplikat konce (`endpoint`), termd ho preda
//!   svym relacim shellu. Odpoved jde kanalem, ktery prisel v pozadavku
//!   (vic relaci shellu na jednom kanalu se nemicha).
//! - Program se hleda a spousti pres launchd (jeden registr prikazu: initfs,
//!   `/system/bin`); init je rodic: dodava job relace, relaci FS
//!   s identitou uzivatele (zuzenou pripojenymi cestami od shellu) a sit.
//!   Sit dostane jen program s `[network]` v manifestu
//!   (`NET_NEEDS_MANIFEST`), zuzenou manifestem; firewall rozhoduje podle id
//!   aplikace.
//! - Kazda relace ma vlakno sluzby; skonci, kdyz zavrou vsechny konce
//!   kanalu (konec relace: `close_session` zahodi konec initu, odhlaseni
//!   ukonci termd i shsess).

use alloc::string::String;
use alloc::vec::Vec;
use core::time::Duration;

use fsproto::FsClient;
use fsproto::perm::{Mount, mount_flags};
use launchproto::exec::{Exec, reply};
use launchproto::{Launch, Role, flags, is_bare_name, parse_reply};
use libos::{Channel, Error, Handle, Result, println, time};
use netproto::auth::Restriction;
use netproto::policy::{Policy, rights};

/// Konce kanalu sluzby, ktere init dava oknum relace (duplikaty).
static ENDPOINTS: spin::Mutex<Vec<(u64, Channel)>> = spin::Mutex::new(Vec::new());

/// Kanal sluzby relace `session` (duplikat; prvni volani zalozi kanal
/// a vlakno sluzby).
pub fn endpoint(session: u64) -> Result<Channel> {
    crate::session::uid(session).ok_or(Error::NotFound)?;
    let mut l = ENDPOINTS.lock();
    if let Some((_, theirs)) = l.iter().find(|(s, _)| *s == session) {
        return Ok(Channel::from_handle(theirs.handle().duplicate(None)?));
    }
    let (mine, theirs) = Channel::create()?;
    libos::thread::spawn("exec", move || serve(session, mine))?;
    let d = Channel::from_handle(theirs.handle().duplicate(None)?);
    l.push((session, theirs));
    Ok(d)
}

/// Konec relace: init zahodi svuj konec (vlakno skonci, az zavrou i okna).
pub fn close_session(session: u64) {
    ENDPOINTS.lock().retain(|(s, _)| *s != session);
    PROGRAMS.lock().retain(|p| p.session != session);
}

/// Program spusteny ze shellu: relace, identita z manifestu a job (strom
/// procesu aplikace; eskalace tvrdeho odvolani, `crate::revoke`).
pub struct Program {
    pub session: u64,
    pub app: String,
    pub job: libos::job::Job,
}

/// Bezici programy ze shellu (skoncene se uklidi pri dalsim pristupu).
pub static PROGRAMS: spin::Mutex<Vec<Program>> = spin::Mutex::new(Vec::new());

/// Ukonci joby programu `app` v relaci `session` (`*` = vsechny programy
/// relace). Vraci pocet ukoncenych.
pub fn kill_programs(session: u64, app: &str) -> usize {
    let mut l = PROGRAMS.lock();
    let mut n = 0;
    l.retain(|p| {
        if p.session == session && (app == "*" || p.app == app) {
            if p.job.kill(libos::abi::process::EXIT_KILLED).is_ok() {
                n += 1;
            }
            false
        } else {
            true
        }
    });
    n
}

/// Identity programu bezicich v relaci (seznam pro `app list`).
pub fn programs_in(session: u64) -> Vec<String> {
    let mut v: Vec<String> = PROGRAMS.lock().iter().filter(|p| p.session == session && !p.app.is_empty()).map(|p| p.app.clone()).collect();
    v.sort();
    v.dedup();
    v
}

fn serve(session: u64, ch: Channel) {
    let mut launchd: Option<Channel> = None;
    loop {
        let m = match ch.read(None) {
            Ok(m) => m,
            Err(Error::PeerClosed) => break,
            Err(e) => {
                println!("init: exec relace {session}: {e}");
                break;
            }
        };
        let mut hs = m.handles.into_iter();
        let Some(back) = hs.next().map(Channel::from_handle) else { continue };
        if launchproto::exec::is_list(&m.data) {
            let _ = match list(session, &mut launchd) {
                Ok(data) => back.write(&launchproto::exec::list_reply(&data), Vec::new()),
                Err((e, msg)) => back.write(&reply(Err((e, &msg))), Vec::new()),
            };
            continue;
        }
        let stdio: Vec<Handle> = hs.by_ref().take(3).collect();
        let (tty, prompt) = (hs.next(), hs.next().map(Channel::from_handle));
        let r = match Exec::decode(&m.data) {
            Ok(req) if stdio.len() == 3 => run(session, &req, stdio, tty, prompt, &mut launchd),
            Ok(_) => Err((Error::InvalidArgs, String::from("chybi stdio"))),
            Err(e) => Err((e, String::from("neplatny pozadavek"))),
        };
        let _ = match r {
            Ok((proc_handles, flags)) => back.write(&reply(Ok(flags)), proc_handles),
            Err((e, msg)) => back.write(&reply(Err((e, &msg))), Vec::new()),
        };
    }
    println!("init: exec relace {session} skoncil");
}

type Fail = (Error, String);

fn err(e: Error, msg: impl Into<String>) -> Fail {
    (e, msg.into())
}

/// Jmeno aplikace z manifestu (initfs, aplikace z disku), jinak program.
fn app_name(program: &str, id: &str) -> String {
    let initfs = crate::install::STARTUP_INITFS.get();
    if let Some(m) = initfs.and_then(|f| crate::apps::manifest(f, program).ok().flatten()).filter(|m| m.id == id) {
        return m.name;
    }
    crate::appdisk::find(id).map(|a| a.name).unwrap_or_else(|| String::from(program))
}

/// Jmena programu, ktera by relace spustila (`launchproto::exec::LIST`):
/// launchd je zna, `/system/bin` prohleda relaci FS uzivatele (jako pri
/// spusteni).
fn list(session: u64, launchd: &mut Option<Channel>) -> core::result::Result<Vec<u8>, Fail> {
    let uid = crate::session::uid(session).ok_or_else(|| err(Error::NotFound, "relace skoncila"))?;
    let fs = session_fs(session, uid, &[]).map_err(|e| err(e, "relace FS"))?;
    let mut w = launchproto::Writer::new();
    w.u32(launchproto::op::LIST).u32(1);
    let msg = w.finish();
    let ch = match launchd.take() {
        Some(c) => c,
        None => crate::launch::client().map_err(|e| err(e, "spousteci sluzba nebezi"))?,
    };
    ch.write(&msg, alloc::vec![fs.into_channel().into_handle()]).map_err(|e| err(e, "spousteci sluzba"))?;
    let m = ch.read(Some(time::deadline_after(Duration::from_secs(10)))).map_err(|e| err(e, "spousteci sluzba neodpovida"))?;
    *launchd = Some(ch);
    match parse_reply(&m.data).map_err(|e| err(e, "odpoved spousteci sluzby"))? {
        (_, Ok(data)) => Ok(data),
        (_, Err((e, msg))) => Err((e, msg)),
    }
}

/// Spusti program; vraci handly pro shell `[proces, kanal k potomkovi]`.
fn run(session: u64, req: &Exec, stdio: Vec<Handle>, tty: Option<Handle>, prompt: Option<Channel>, launchd: &mut Option<Channel>) -> core::result::Result<(Vec<Handle>, u8), Fail> {
    let program = req.program.as_str();
    // v1: jen programy systemu z registru launchd (initfs, /system/bin).
    if !is_bare_name(program) {
        return Err(err(Error::NotSupported, alloc::format!("{program}: spusteni cestou zatim neni (jen programy systemu)")));
    }
    let uid = crate::session::uid(session).ok_or_else(|| err(Error::NotFound, "relace skoncila"))?;
    let fs = session_fs(session, uid, &req.mounts).map_err(|e| err(e, "relace FS programu"))?;
    let job = crate::session::job(session).map_err(|e| err(e, "job relace"))?;
    let net = if req.net { program_net(session).map_err(|e| err(e, "relace site"))? } else { None };
    // Prostredi: domov a jmeno uzivatele relace (napr. `~/.ssh` klienta SSH).
    let name = crate::session::name(session).unwrap_or_default();
    let env = [alloc::format!("HOME=/home/{name}"), alloc::format!("USER={name}")];
    let params = params(program, &req.cwd, &req.args, &env).ok_or_else(|| err(Error::InvalidArgs, "prilis dlouhe argumenty"))?;
    let mut roles = alloc::vec![Role::Job, Role::Fs];
    let mut handles: Vec<Handle> = alloc::vec![job.into_handle(), fs.into_channel().into_handle()];
    if let Some(n) = net {
        roles.push(Role::Net);
        handles.push(n);
    }
    for (role, h) in [Role::Stdin, Role::Stdout, Role::Stderr].into_iter().zip(stdio) {
        roles.push(role);
        handles.push(h);
    }
    if let Some(t) = tty {
        roles.push(Role::Tty);
        handles.push(t);
    }
    // Program s `[window]` v manifestu: relace okna jako ze spoustece
    // (identita z manifestu, relace uzivatele v identite kvuli odvolani).
    let windowed = match window(session, program) {
        Some((w, l)) => {
            roles.extend([Role::Gui, Role::GuiLease]);
            handles.extend([w.into_handle(), l.into_handle()]);
            true
        }
        None => false,
    };
    // Klient SSH: kanal podpisu u sluzby uctu (soukromy klic program nema)
    // a jen program z initfs (jmeno si nikdo jiny nevezme).
    // Job potomka si init necha (eskalace odvolani, `kill_programs`).
    let mut fl = flags::NET_NEEDS_MANIFEST | flags::RETURN_JOB;
    if launchproto::exec::SSH_PROGRAMS.contains(&program) {
        fl |= flags::INITFS_ONLY;
        let initfs = crate::install::STARTUP_INITFS.get().ok_or_else(|| err(Error::NotFound, "initfs"))?;
        let app = crate::apps::manifest(initfs, program)
            .ok()
            .flatten()
            .map(|m| m.id)
            .ok_or_else(|| err(Error::NotFound, alloc::format!("{program}: chybi manifest v systemu")))?;
        let (ours, theirs) = Channel::create().map_err(|e| err(e, "kanal podpisu"))?;
        crate::accounts::agent(session, uid, &app, theirs, prompt).map_err(|e| err(e, "sluzba uctu (podpis SSH)"))?;
        roles.push(Role::Agent);
        handles.push(ours.into_handle());
    }
    let l = Launch { program: String::from(program), flags: fl, roles, params };
    let msg = l.encode(1).map_err(|e| err(e, "pozadavek launchd"))?;
    let ch = match launchd.take() {
        Some(c) => c,
        None => crate::launch::client().map_err(|e| err(e, "spousteci sluzba nebezi"))?,
    };
    ch.write(&msg, handles).map_err(|e| err(e, "spousteci sluzba"))?;
    let m = ch.read(Some(time::deadline_after(Duration::from_secs(30)))).map_err(|e| err(e, "spousteci sluzba neodpovida"))?;
    *launchd = Some(ch);
    let (_, r) = parse_reply(&m.data).map_err(|e| err(e, "odpoved spousteci sluzby"))?;
    match r {
        Ok(data) => {
            println!("init: exec {program} v relaci {session} (uzivatel {uid})");
            let app = data.get(1..).map(|b| String::from_utf8_lossy(b).into_owned()).unwrap_or_default();
            let mut hs = m.handles;
            // Shell dostane [proces, kanal k potomkovi]; job zustane initu.
            if hs.len() >= 3 {
                let job = libos::job::Job::from_handle(hs.remove(2));
                // Aplikace s manifestem: uloha se jmenem a id z manifestu,
                // pomocne procesy jsou procesy jejiho jobu.
                if !app.is_empty() {
                    crate::tasks::app(&app_name(program, &app), &app, &job, session, crate::tasks::AppKind::App);
                }
                let mut l = PROGRAMS.lock();
                // Skoncene programy (job bez procesu) pryc.
                l.retain(|p| p.job.processes().is_ok_and(|ps| ps.iter().any(|x| x.flags & libos::abi::job::proc_flags::FINISHED == 0)));
                l.push(Program { session, app, job });
            }
            // Priznaky z manifestu (surovy terminal) jdou shellu dal.
            let mut fl = data.first().copied().unwrap_or(0);
            if windowed {
                fl |= launchproto::launched::WINDOW;
            }
            Ok((hs, fl))
        }
        Err((e, msg)) => Err((e, if msg.is_empty() { alloc::format!("{program}: {e}") } else { msg })),
    }
}

/// Relace okna pro program z terminalu: jen s `[window]` v manifestu
/// (initfs, i vnejsi programy z `--extra`, nebo aplikace z disku podle id).
/// Bez kompozitoru (textovy rezim, SSH) nic: program pak okno nema, jako
/// by ho nemel ze spoustece.
fn window(session: u64, program: &str) -> Option<(Channel, Channel)> {
    let initfs = crate::install::STARTUP_INITFS.get()?;
    let info = match initfs.find(&alloc::format!("{program}.manifest.toml")).and_then(|t| core::str::from_utf8(t).ok()) {
        Some(text) => {
            conf::parse(text).ok()?.get_table("window")?;
            crate::gui::recipe_in(initfs, program).ok()?
        }
        None => {
            let a = crate::appdisk::find(program)?;
            conf::parse(&a.manifest).ok()?.get_table("window")?;
            crate::appdisk::recipe(&a, session).ok()?
        }
    };
    let mut info = info;
    info.session = session;
    match crate::gui::app_session(&info) {
        Ok(s) => Some(s),
        Err(e) => {
            println!("init: exec {program}: relace okna: {e}");
            None
        }
    }
}

/// Relace FS programu: identita uzivatele relace; s pripojenymi cestami
/// od shellu jen ony (zuzeni, nikdy vic nez uzivatel).
fn session_fs(session: u64, uid: u64, mounts: &[launchproto::exec::Mount]) -> Result<FsClient> {
    if mounts.is_empty() {
        return crate::session::connect(session);
    }
    let groups = crate::session::groups(session).ok_or(Error::NotFound)?;
    let ctl = crate::system::devices().and_then(|d| d.fs.as_ref()).ok_or(Error::ServiceUnavailable)?;
    let list: Vec<Mount> = mounts
        .iter()
        .map(|m| Mount::new(&m.name, &m.target, if m.read_only { mount_flags::READ_ONLY } else { 0 }))
        .collect();
    Ok(ctl.connect_as(uid, &groups, &list)?.1)
}

/// Sit pro program: bezna prava klienta i serveru a `RESTRICT` (launchd
/// ji zuzi manifestem programu); bez nastaveni a auditu. Bez site = `None`.
fn program_net(session: u64) -> Result<Option<Handle>> {
    let Some(net) = crate::system::NET.get() else { return Ok(None) };
    // Relace uzivatele v identite: odvolani programu jen v teto relaci;
    // launchd ji pri zuzeni manifestem zdedi.
    let r = Restriction { scope: session, ..Restriction::new(rights::CLIENT | rights::TCP_LISTEN | rights::PING | rights::RESTRICT, Policy::default()) };
    Ok(Some(net.root.restrict_with(&r)?.into_channel()?.into_handle()))
}

/// Blok parametru: `argv[0]` = jmeno programu, prostredi `env`.
fn params(program: &str, cwd: &str, args: &[String], env: &[String]) -> Option<Vec<u8>> {
    let argv: Vec<&[u8]> = core::iter::once(program.as_bytes()).chain(args.iter().map(|a| a.as_bytes())).collect();
    let env: Vec<&[u8]> = env.iter().map(|e| e.as_bytes()).collect();
    let len = libos::abi::params::encoded_len(cwd.as_bytes(), argv.iter().copied(), env.iter().copied(), &[]);
    let mut out = alloc::vec![0u8; len];
    libos::abi::params::encode(&mut out, 0, cwd.as_bytes(), argv.iter().copied(), env.iter().copied(), &[])?;
    Some(out)
}
