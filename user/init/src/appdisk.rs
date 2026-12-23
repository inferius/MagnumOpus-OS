//! Aplikace z disku (`/apps/<id>/`, `docs/cs/aplikace.md`): registr
//! a spusteni v relaci uzivatele.
//!
//! - **Registr:** init projde `/apps` svou relaci FS. Aplikace se prijme,
//!   jen kdyz jeji adresar, `app.manifest.toml` i hlavni program vlastni
//!   system (vlastnik 0) a nejsou to odkazy; `app.id` = jmeno adresare.
//!   Podpisy balicku zatim nejsou (brana spusteni je navrh), duveru dava
//!   vlastnik souboru: do `/apps` zapisuje jen system (instalator, xtask).
//! - Seznam dostane launchd (prikazy a spousteni podle id, ridici zprava
//!   `apps`), spoustec v liste (`gui::connect_launcher`) a sluzba "otevri
//!   cestu" (asociace `[open]`).
//! - **Spusteni** jde pres launchd s jobem relace a relaci FS uzivatele
//!   (program cte s jeho pravy), s relaci okna a listkem (role Gui), zvukem
//!   (role Audio) a siti zuzenou manifestem (role Net). Systemova aplikace
//!   z disku byt nemuze (odznak "Systém" jen z initfs).

use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use core::time::Duration;

use fsproto::{FsClient, kind};
use guiproto::control::ConnectInfo;
use launchproto::apps::{APP_MANIFEST, APPS_DIR, DiskApp};
use launchproto::{Launch, Role};
use libos::{Error, Process, Result, println, time};
use manifest::Manifest;

use crate::supervisor::Supervisor;

/// Nejvetsi manifest aplikace.
const MAX_MANIFEST: usize = 64 << 10;
/// Odpoved launchd na spusteni.
const LAUNCH_TIMEOUT: Duration = Duration::from_secs(20);

/// Posledni registr (po `refresh`).
static APPS: spin::Mutex<Vec<DiskApp>> = spin::Mutex::new(Vec::new());
/// Bezici aplikace z disku po relacich (ukonci je konec relace).
static RUNNING: spin::Mutex<Vec<(u64, Process)>> = spin::Mutex::new(Vec::new());

/// Polozka z adresare `dir` (`/apps/<jmeno>`) a textu manifestu: `app.id`
/// musi byt jmeno adresare, `app.program` povinny. Chyba = duvod do logu.
pub fn from_manifest(dir: &str, text: &str) -> core::result::Result<DiskApp, String> {
    let m = Manifest::parse(text).map_err(|e| alloc::format!("manifest: {}", e.0))?;
    let leaf = dir.rsplit('/').next().unwrap_or("");
    if m.id != leaf {
        return Err(alloc::format!("app.id {} neni jmeno adresare {leaf}", m.id));
    }
    let program = m.program.as_deref().ok_or_else(|| String::from("chybi app.program"))?;
    Ok(DiskApp {
        id: m.id.clone(),
        name: m.name.clone(),
        dir: String::from(dir),
        program: alloc::format!("{dir}/{program}"),
        args: m.args.clone(),
        manifest: String::from(text),
    })
}

/// Patri soubor systemu (vlastnik 0) a je to `want` (ne odkaz)?
fn system_owned(fs: &FsClient, path: &str, want: u8) -> core::result::Result<(), String> {
    let st = fs.lstat(path).map_err(|e| alloc::format!("{path}: {}", e.name()))?;
    if st.kind != want {
        return Err(alloc::format!("{path}: neni {}", if want == kind::DIR { "adresar" } else { "soubor" }));
    }
    if st.owner != 0 {
        return Err(alloc::format!("{path}: vlastnik {} (ne system)", st.owner));
    }
    Ok(())
}

/// Jedna aplikace: kontrola vlastniku a manifestu.
fn check(fs: &FsClient, dir: &str) -> core::result::Result<DiskApp, String> {
    system_owned(fs, dir, kind::DIR)?;
    let mpath = alloc::format!("{dir}/{APP_MANIFEST}");
    system_owned(fs, &mpath, kind::FILE)?;
    let data = fs.read(&mpath, 0, MAX_MANIFEST).map_err(|e| alloc::format!("{mpath}: {}", e.name()))?;
    let text = core::str::from_utf8(&data).map_err(|_| alloc::format!("{mpath}: neni UTF-8"))?;
    let app = from_manifest(dir, text)?;
    // Kazda cast cesty programu (adresare i soubor) patri systemu.
    let rel = &app.program[dir.len() + 1..];
    let mut at = String::from(dir);
    let parts: Vec<&str> = rel.split('/').collect();
    for (i, p) in parts.iter().enumerate() {
        at.push('/');
        at.push_str(p);
        system_owned(fs, &at, if i + 1 == parts.len() { kind::FILE } else { kind::DIR })?;
    }
    Ok(app)
}

/// Projde `/apps`: prijate aplikace a duvody odmitnutych.
pub fn scan(fs: &FsClient) -> (Vec<DiskApp>, Vec<String>) {
    let entries = match fs.list(APPS_DIR) {
        Ok(e) => e,
        Err(Error::NotFound) => return (Vec::new(), Vec::new()),
        Err(e) => return (Vec::new(), vec![alloc::format!("{APPS_DIR}: {}", e.name())]),
    };
    let (mut ok, mut bad) = (Vec::new(), Vec::new());
    for e in entries {
        let dir = alloc::format!("{APPS_DIR}/{}", e.name);
        match check(fs, &dir) {
            Ok(a) => ok.push(a),
            Err(why) => bad.push(why),
        }
    }
    ok.sort_by(|a: &DiskApp, b| a.id.cmp(&b.id));
    (ok, bad)
}

/// Znovu nacte registr (system FS initu) a preda ho launchd. Vraci pocet
/// aplikaci a duvody odmitnutych.
pub fn refresh() -> Result<(usize, Vec<String>)> {
    let fs = crate::system::devices().and_then(|d| d.fs.as_ref()).ok_or(Error::ServiceUnavailable)?;
    let (apps, bad) = scan(fs);
    for why in &bad {
        println!("init: aplikace z disku odmitnuta: {why}");
    }
    crate::launch::set_apps(&apps)?;
    let n = apps.len();
    *APPS.lock() = apps;
    crate::open::invalidate();
    Ok((n, bad))
}

/// Aplikace z disku podle id.
pub fn find(id: &str) -> Option<DiskApp> {
    APPS.lock().iter().find(|a| a.id == id).cloned()
}

/// Kopie registru.
pub fn all() -> Vec<DiskApp> {
    APPS.lock().clone()
}

/// Radky seznamu aplikaci pro listu (`id\tjmeno\tsingle|multi`, viz
/// `gui::connect_launcher`).
pub fn launcher_lines() -> String {
    let mut out = String::new();
    for a in APPS.lock().iter() {
        out.push_str(&launcher_line(a));
    }
    out
}

/// Radek spoustece `\n<id>\t<jmeno>\tsingle|multi`; `[app] hidden` =
/// prazdny (pomocny proces aplikace neni ve spousteci ani v palete).
pub fn launcher_line(a: &DiskApp) -> String {
    let t = conf::parse(&a.manifest).ok();
    if t.as_ref().and_then(|t| t.get_bool("app.hidden")).unwrap_or(false) {
        return String::new();
    }
    let multi = t.and_then(|t| t.get_str("window.instances").map(|s| s == "multi")).unwrap_or(false);
    alloc::format!("\n{}\t{}\t{}", a.id, a.name, if multi { "multi" } else { "single" })
}

/// Recept relace okna (odznak duvery: jmeno z manifestu, nikdy "Systém").
pub fn recipe(a: &DiskApp, session: u64) -> Result<ConnectInfo> {
    let m = Manifest::parse(&a.manifest).map_err(|_| Error::Corrupted)?;
    let actions = guiproto::action::parse_manifest(&a.manifest).map_err(|_| Error::InvalidArgs)?;
    let mut perms = Vec::new();
    if m.network.is_some() {
        perms.push(String::from("síť"));
    }
    Ok(ConnectInfo { system: false, id: m.id, name: m.name, perms, actions, session })
}

/// Spusti aplikaci z disku v relaci `session`: `args` = argumenty (`None`
/// = z manifestu), `cwd` = pracovni adresar (`None` = domov uzivatele).
pub fn launch(sup: &mut Supervisor, id: &str, args: Option<Vec<String>>, cwd: Option<String>, session: u64) -> Result<Process> {
    let ctx = Ctx {
        job: crate::session::job(session)?,
        fs: crate::session::connect(session)?,
        uid: crate::session::uid(session).unwrap_or(0),
        home: crate::session::user_name(session).map(|u| alloc::format!("/home/{u}")),
        session,
    };
    let p = launch_with(sup, id, args, cwd, ctx)?;
    println!("init: {id} spustena z disku v relaci {session}");
    RUNNING.lock().push((session, Process::from_handle(p.handle().duplicate(None)?)));
    Ok(p)
}

/// Bezici aplikace relace (konec relace ji ukonci); i vnejsi programy.
pub fn track(session: u64, p: &Process) -> Result<()> {
    RUNNING.lock().push((session, Process::from_handle(p.handle().duplicate(None)?)));
    Ok(())
}

/// Kde aplikace pobezi: job (rodic jejiho jobu), relace FS, uzivatel.
pub struct Ctx {
    pub job: libos::job::Job,
    pub fs: FsClient,
    pub uid: u64,
    pub home: Option<String>,
    /// Relace v identite (odvolani `crate::revoke`; 0 = bez relace).
    pub session: u64,
}

/// Jako [`launch`], ale s vlastnim kontextem (testy: job a FS initu).
pub fn launch_with(sup: &mut Supervisor, id: &str, args: Option<Vec<String>>, cwd: Option<String>, ctx: Ctx) -> Result<Process> {
    let a = find(id).ok_or(Error::NotFound)?;
    launch_app(sup, &a, &a.id, args, cwd, ctx)
}

/// Spusti aplikaci `a` pres launchd jmenem `launch_name` (aplikace z disku:
/// id, vnejsi program z initfs: jmeno programu) s relaci okna, zvuku a siti
/// podle manifestu.
pub fn launch_app(sup: &mut Supervisor, a: &DiskApp, launch_name: &str, args: Option<Vec<String>>, cwd: Option<String>, ctx: Ctx) -> Result<Process> {
    let id = a.id.as_str();
    let m = Manifest::parse(&a.manifest).map_err(|_| Error::Corrupted)?;
    let Ctx { job, fs: fsc, uid, home, session } = ctx;
    let cwd = cwd.or(home.clone()).unwrap_or_else(|| String::from("/"));
    let (win, lease) = sup.session(crate::gui::NAME, recipe(a, session)?.encode())?;
    let mut roles = vec![Role::Job, Role::Fs, Role::Gui, Role::GuiLease];
    let mut handles = vec![job.duplicate(None)?.into_handle(), fsc.into_channel().into_handle(), win.into_handle(), lease.into_handle()];
    let audio = audioproto::session::Recipe {
        app_id: m.id.clone(),
        app_name: m.name.clone(),
        uid,
        capture: if m.audio_capture { audioproto::session::Capture::Ask } else { audioproto::session::Capture::No },
        session,
    };
    if let Ok((s, l)) = crate::audio::app_session(sup, &audio) {
        roles.extend([Role::Audio, Role::AudioLease]);
        handles.extend([s.into_handle(), l.into_handle()]);
    }
    // Sit podle manifestu s identitou aplikace (launchd ji zuzi znovu tymz
    // manifestem, nic nepribude); bez `[network]` zadna.
    if let Some(n) = crate::system::NET.get()
        && let Ok(Some(net)) = crate::apps::net_session(&n.root, &m, session)
        && let Ok(ch) = net.into_channel()
    {
        roles.push(Role::Net);
        handles.push(ch.into_handle());
    }
    let mut env: Vec<Vec<u8>> = Vec::new();
    if let Some(h) = &home {
        env.push(alloc::format!("HOME={h}").into_bytes());
    }
    let args = args.unwrap_or_else(|| a.args.clone());
    let params = libos::params::Params {
        cwd: cwd.into_bytes(),
        args: core::iter::once(a.program.clone()).chain(args).map(String::into_bytes).collect(),
        env,
        flags: 0,
        fds: Vec::new(),
    }
    .encode()?;
    // Job aplikace (RETURN_JOB) pro ulohu ve Spravci uloh.
    let req = Launch { program: String::from(launch_name), flags: launchproto::flags::RETURN_JOB, roles, params }.encode(1)?;
    let launch = crate::launch::client()?;
    launch.write(&req, handles)?;
    let reply = launch.read(Some(time::deadline_after(LAUNCH_TIMEOUT)))?;
    let (_, r) = launchproto::parse_reply(&reply.data)?;
    if let Err((e, msg)) = r {
        println!("init: {id} nelze spustit: {msg}");
        return Err(e);
    }
    // Handly [proces, kanal k potomkovi, job].
    let mut hs = reply.handles.into_iter();
    let process = Process::from_handle(hs.next().ok_or(Error::Corrupted)?);
    let _child = hs.next();
    if let Some(job) = hs.next().map(libos::job::Job::from_handle) {
        crate::tasks::app(&a.name, &a.id, &job, session, crate::tasks::AppKind::App);
    }
    Ok(process)
}

/// Konec relace: jeji aplikace z disku ukoncit.
pub fn close_session(session: u64) {
    RUNNING.lock().retain(|(s, p)| {
        if *s == session {
            let _ = p.kill();
            false
        } else {
            true
        }
    });
}

/// Odebere skoncene procesy ze seznamu.
pub fn reap() {
    RUNNING.lock().retain(|(_, p)| p.wait_exit(Some(0)).is_err());
}

