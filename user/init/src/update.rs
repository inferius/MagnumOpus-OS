//! Aktualizace systemu (`docs/cs/aktualizace.md`): spusteny slot od jadra
//! (`bootstrap::kind::BOOT_SLOT`), sluzba `updated` (uzivatel 904), prikaz
//! `update` ze shellu (ukon spravy `SYSTEM_UPDATE`) a potvrzeni startu.
//!
//! `updated` se spusti, kdyz je v `/system/config/aktualizace.toml`
//! `zapnuto = true`, nebo kdyz system bezi zkusebne (potvrzeni startu).
//! Dostane jen ESP, ze ktere zavadec startoval (GUID z `BOOT_SLOT`), relaci
//! FS jen na `/system/update` a sit jen TCP na server z nastaveni.

use alloc::format;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use core::time::Duration;

use accountproto::client::SelfService;
use accountproto::elevate::{SystemUpdate, action};
use fsproto::perm::Mount;
use libos::abi::bootslot::SlotInfo;
use libos::spawn::StartHandle;
use libos::{Channel, Error, Process, Result, Startup, println, time};
use netproto::{Rule, Target, proto};
use updateproto::control::{Request, Summary, parse_reply};

use crate::supervisor::Supervisor;
use crate::system::Devices;

/// Uzivatel sluzby aktualizaci (ESP a `/system/update` ma jen on).
pub const UPDATED_USER: u64 = 904;
/// Nastaveni (meni spravce pres `system write`).
pub const CONFIG: &str = "/system/config/aktualizace.toml";
/// Slozka sluzby (nejvyssi znama verze).
const STATE_DIR: &str = "/system/update";
/// Jak dlouho musi zakladni sluzby bezet bez padu, nez se start potvrdi.
const HEALTHY_FOR: Duration = Duration::from_secs(30);

/// Spusteny slot (nacte [`load`] pri startu initu).
pub static SLOT: spin::Once<SlotInfo> = spin::Once::new();

struct Updated {
    #[allow(dead_code)]
    process: Process,
    control: Channel,
}

static UPDATED: spin::Mutex<Option<Updated>> = spin::Mutex::new(None);

/// Potvrzeni startu: od kdy jsou zakladni sluzby zdrave, hotovo.
static HEALTH: spin::Mutex<(Option<u64>, bool)> = spin::Mutex::new((None, false));

/// Precte udaje o slotu od jadra a zaloguje je.
pub fn load(startup: &Startup) {
    let mut b = [0u8; libos::abi::bootslot::SIZE];
    let info = startup.boot_slot.as_ref().and_then(|v| v.read(0, &mut b).ok()).and_then(|()| SlotInfo::decode(&b));
    let Some(info) = info else {
        println!("init: jadro nepredalo udaje o slotu (stare jadro)");
        return;
    };
    match info.slot {
        0 => println!("init: system bez slotu aktualizaci (stare rozlozeni ESP)"),
        s => println!(
            "init: system ze slotu {}{}, zavadec verze {}",
            if s == 1 { "a" } else { "b" },
            if info.trial() { " (zkusebni start)" } else { "" },
            info.loader_version
        ),
    }
    SLOT.call_once(|| info);
}

/// Nastaveni: (zapnuto, server).
fn config(devices: &Devices) -> (bool, String) {
    let Some(fs) = devices.fs.as_ref() else { return (false, String::new()) };
    let Ok(Some((data, _))) = crate::certs::load(fs, CONFIG) else { return (false, String::new()) };
    let Ok(t) = conf::parse(&String::from_utf8_lossy(&data)) else {
        println!("init: {CONFIG}: spatny tvar, aktualizace vypnute");
        return (false, String::new());
    };
    (t.get_bool("zapnuto").unwrap_or(false), String::from(t.get_str("server").unwrap_or("")))
}

/// Server `http://host:port` -> pravidlo site (jen TCP na nej).
fn server_rule(server: &str) -> Option<Rule> {
    let url = httpc::Url::parse(server).ok()?;
    let target = match url.host.parse::<core::net::IpAddr>() {
        Ok(ip) => Target::Net { addr: ip, prefix: if ip.is_ipv4() { 32 } else { 128 } },
        Err(_) => netproto::dns::valid_name(&url.host).then(|| Target::Host(url.host.clone()))?,
    };
    Some(Rule::port(proto::TCP, target, url.port))
}

/// Spusti `updated`, je-li zapnuty nebo je start zkusebni.
pub fn start(devices: &Devices, sup: &mut Supervisor) {
    let slot = SLOT.get().copied().unwrap_or_default();
    let (on, server) = config(devices);
    if !on && !slot.trial() {
        return;
    }
    match spawn(devices, Some(sup), &slot, on, &server) {
        Ok(()) => println!("init: sluzba aktualizaci bezi{}", if on { "" } else { " (jen potvrzeni startu)" }),
        Err(e) => println!("init: sluzbu aktualizaci nelze spustit: {e}"),
    }
}

/// Spusti `updated` (`sup` = `None`: testovaci beh bez supervisoru, sluzba
/// dostane misto relace FS zavrene kanaly a nejvyssi verzi drzi jen ESP).
pub(crate) fn spawn(devices: &Devices, mut sup: Option<&mut Supervisor>, slot: &SlotInfo, on: bool, server: &str) -> Result<()> {
    let fs = devices.fs.as_ref().ok_or(Error::NotFound)?;
    // ESP, ze ktere se startovalo (ostatni nase ESP se zavrou).
    let esp = {
        let mut all = devices.boot_esp.lock();
        let i = all.iter().position(|(_, g)| *g == slot.esp_part_guid && *g != [0; 16]);
        let ch = i.map(|i| all.remove(i).0);
        all.clear();
        ch
    };
    if esp.is_none() {
        println!("init: ESP, ze ktere system startoval (GUID {}), nenalezena (aktualizace nepujdou)", updateproto::control::hex(&slot.esp_part_guid));
    }
    // FS: jen /system/update, vlastnik sluzba.
    match fs.create("/system", fsproto::kind::DIR) {
        Ok(()) | Err(Error::AlreadyExists) => {}
        Err(e) => return Err(e),
    }
    match fs.create(STATE_DIR, fsproto::kind::DIR) {
        Ok(()) | Err(Error::AlreadyExists) => {}
        Err(e) => return Err(e),
    }
    fs.set_owner(STATE_DIR, UPDATED_USER)?;
    crate::system::grant_traverse(fs, "/", UPDATED_USER)?;
    crate::system::grant_traverse(fs, "/system", UPDATED_USER)?;
    let recipe = crate::fsd::Recipe::User { user: UPDATED_USER, groups: Vec::new(), mounts: vec![Mount::new("/stav", STATE_DIR, 0)] };
    let (session, lease) = match sup.as_deref_mut() {
        Some(s) => s.session("fsd", recipe.encode())?,
        None => (Channel::create()?.0, Channel::create()?.0),
    };
    let grants = crate::accounts::channel("grants")?;
    let initfs = crate::install::STARTUP_INITFS.get().ok_or(Error::NotFound)?;
    let mut handles = vec![
        StartHandle::user(esp.map_or_else(|| Channel::create().map(|(a, _)| a), Ok)?.into_handle()),
        StartHandle::user(session.into_handle()),
        StartHandle::user(lease.into_handle()),
        StartHandle::user(grants.into_handle()),
    ];
    // Sit jen kdyz jsou aktualizace zapnute: TCP na server z nastaveni.
    if on && let (Some(net), Some(rule)) = (crate::system::NET.get(), server_rule(server)) {
        let manifest = crate::apps::manifest(initfs, "updated")?.ok_or(Error::NotFound)?;
        let mut r = manifest.network.clone().ok_or(Error::InvalidArgs)?;
        r.policy.connect = Some(vec![rule]);
        let session = net.root.restrict_with(&r)?;
        handles.push(StartHandle::user(session.into_channel()?.into_handle()));
    }
    let app = crate::apps::spawn_from(initfs, "updated", handles, None, false)?;
    let cfg = format!(
        "server = \"{}\"\narch = \"{}\"\nslot = {}\ntrial = {}\nloader = {}\n",
        if on { server } else { "" },
        if cfg!(target_arch = "aarch64") { "aarch64" } else { "x86_64" },
        slot.slot,
        slot.trial() as u8,
        slot.loader_version
    );
    app.control.write(cfg.as_bytes(), Vec::new())?;
    app.control.write(initfs.find("update-keys").unwrap_or(&[]), Vec::new())?;
    let msg = app.control.read(Some(time::deadline_after(Duration::from_secs(10))))?;
    if msg.data != b"ok" {
        let _ = app.process.kill();
        return Err(Error::IoError);
    }
    if let Some(s) = sup {
        s.watch("updated", &app.process, None);
    }
    if let Some(old) = UPDATED.lock().take() {
        let _ = old.process.kill();
    }
    *UPDATED.lock() = Some(Updated { process: app.process, control: app.control });
    Ok(())
}

/// Pozadavek na `updated` (odpoved az po dokonceni, stahovani muze trvat).
pub(crate) fn call(r: &Request, timeout: Duration) -> core::result::Result<String, String> {
    let g = UPDATED.lock();
    let u = g.as_ref().ok_or_else(|| String::from("aktualizace jsou vypnute (/system/config/aktualizace.toml: zapnuto = true)"))?;
    u.control.write(&r.encode(), Vec::new()).map_err(|e| format!("sluzba aktualizaci: {e}"))?;
    let m = u.control.read(Some(time::deadline_after(timeout))).map_err(|e| format!("sluzba aktualizaci: {e}"))?;
    parse_reply(&m.data)
}

/// Ukon spravy za relaci shellu: dialog, token grantu.
fn elevate(session: u64, params: Vec<u8>) -> core::result::Result<[u8; 16], String> {
    let own = crate::session::take_self(session).ok_or("relace shellu")?;
    let me = SelfService(own);
    let r = me.elevate(action::SYSTEM_UPDATE, params);
    crate::session::put_self(session, me.0);
    let token = r.map_err(|e| format!("ukon spravy: {e}"))?;
    token.as_slice().try_into().map_err(|_| String::from("token grantu"))
}

/// Prikaz `update` ze shellu: `op` = "" (instalace), `status`, `rollback`.
/// Instalace a navrat cekaji na dialog: odpoved prijde na vraceny kanal.
pub fn from_shell(session: Option<u64>, op: &str) -> core::result::Result<Channel, powerproto::Reply> {
    use powerproto::Reply;
    if op == "status" {
        return Err(match call(&Request::Status, Duration::from_secs(10)) {
            Ok(t) => Reply::Text(t),
            Err(t) => Reply::Text(format!("chyba: {t}")),
        });
    }
    if op != "" && op != "rollback" {
        return Err(Reply::Failed(Error::InvalidArgs));
    }
    let session = session.ok_or(Reply::Failed(Error::AccessDenied))?;
    let rollback = op == "rollback";
    let (mine, theirs) = Channel::create().map_err(Reply::Failed)?;
    libos::thread::spawn("update", move || {
        let r = if rollback { do_rollback(session) } else { do_install(session) };
        let text = match r {
            Ok(t) => t,
            Err(t) => format!("chyba: {t}"),
        };
        let _ = mine.write(&Reply::Text(text).encode(), Vec::new());
    })
    .map_err(Reply::Failed)?;
    Ok(theirs)
}

pub(crate) fn do_install(session: u64) -> core::result::Result<String, String> {
    let s = call(&Request::Check, Duration::from_secs(60))?;
    let sum = Summary::decode(&s).ok_or("odpoved check")?;
    let params = SystemUpdate::Install { version: sum.version, label: sum.label.clone(), size: sum.size, manifest_sha256: sum.manifest_sha256 }.encode();
    let token = elevate(session, params)?;
    // Stazeni a zapis slotu (stovky MiB pod emulaci trvaji minuty).
    call(&Request::Install { token }, Duration::from_secs(1800))
}

fn do_rollback(session: u64) -> core::result::Result<String, String> {
    let label = call(&Request::RollbackInfo, Duration::from_secs(10))?;
    let token = elevate(session, SystemUpdate::Rollback { label }.encode())?;
    call(&Request::Rollback { token }, Duration::from_secs(30))
}

/// Potvrzeni zkusebniho startu (kazde kolo supervisoru): zakladni sluzby
/// bezi [`HEALTHY_FOR`] bez restartu; s GUI i kompozitor s vykreslenou
/// obrazovkou (prihlasovaci nebo plocha). Pad jen GUI start nepotvrdi.
pub fn health(sup: &Supervisor) {
    if !SLOT.get().is_some_and(SlotInfo::trial) {
        return;
    }
    let mut h = HEALTH.lock();
    if h.1 {
        return;
    }
    let fs_ok = crate::system::devices().is_some_and(|d| d.fs.is_some());
    let up = |n: &str| sup.status_of(n).is_some_and(|s| s.restarts == 0 && sup.is_running(n));
    let gui = crate::gui::GUI.lock().as_ref().map(|g| g.status().is_ok_and(|s| s.presented > 0 && !s.splash));
    let ok = fs_ok && up("accountd") && up("netd") && gui.is_none_or(|shown| shown && up(crate::gui::NAME));
    let now = time::now();
    if !ok {
        h.0 = None;
        return;
    }
    let since = *h.0.get_or_insert(now);
    if now.saturating_sub(since) < HEALTHY_FOR.as_nanos() as u64 {
        return;
    }
    h.1 = true;
    drop(h);
    match call(&Request::Confirm, Duration::from_secs(10)) {
        Ok(t) => println!("init: start po aktualizaci potvrzen ({t})"),
        Err(e) => println!("init: start po aktualizaci nejde potvrdit: {e}"),
    }
}
