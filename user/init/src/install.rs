//! Instalator: start sluzby `installd` na prvni zadost pruvodce (`install`
//! v shellu) a kanaly pro pruvodce; nastaveni systemu z
//! `/system/config/system.toml` pri startu (pasmo, rozlozeni klavesnice).
//! Soubor je jediny zdroj pravdy: chybi-li (QEMU bez instalace, zive USB),
//! init ho pri startu zapise s vychozimi hodnotami
//! (`installplan::config::Settings::default`, klavesnice
//! `keymap::LayoutId::DEFAULT`). Kdyz zapsat nejde (medium jen pro cteni),
//! plati tytez vychozi hodnoty. Existujici soubor (i poskozeny) init nikdy
//! neprepisuje.
//!
//! installd dostane raw kanaly vsech disku (zapis do cizich oddilu odmita
//! ovladac, `diskguard::install`). Init je predava jen jemu a jen jednou.

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use core::time::Duration;

use installplan::config::{self, Settings};
use libos::initfs::Initfs;
use libos::spawn::StartHandle;
use libos::{Channel, Error, Process, Result, println, time};

struct Installd {
    _process: Process,
    control: Channel,
}

static INSTALLD: spin::Mutex<Option<Installd>> = spin::Mutex::new(None);
/// Startovni zprava initu (kvuli initfs).
pub static STARTUP_INITFS: spin::Once<Initfs> = spin::Once::new();
/// VMO initfs (sluzby spoustene za behu, ktere samy spousteji programy
/// z initfs: sshd).
pub static STARTUP_INITFS_VMO: spin::Once<libos::Vmo> = spin::Once::new();

/// Kanal k instalatoru (sluzbu spusti, kdyz jeste nebezi).
pub fn open() -> Result<Channel> {
    let mut g = INSTALLD.lock();
    if g.is_none() {
        *g = Some(start()?);
    }
    let svc = g.as_ref().unwrap();
    let (ours, theirs) = Channel::create()?;
    svc.control.write(b"klient", alloc::vec![theirs.into_handle()])?;
    Ok(ours)
}

fn start() -> Result<Installd> {
    let devices = crate::system::devices().ok_or(Error::NotFound)?;
    let raw = core::mem::take(&mut *devices.raw.lock());
    if raw.is_empty() {
        println!("init: instalator: zadny disk s raw kanalem (NVMe, SATA, USB)");
    }
    let initfs = STARTUP_INITFS.get().ok_or(Error::NotFound)?;
    let image = initfs.find("installd").ok_or(Error::NotFound)?;
    let qemu = initfs.find("accounts-qemu").is_some();
    let mut cfg = String::from(if qemu { "qemu-kdf\n" } else { "hw\n" });
    let mut handles = Vec::new();
    for (ch, desc) in raw {
        cfg.push_str(&desc);
        cfg.push('\n');
        handles.push(StartHandle::user(ch.into_handle()));
    }
    let (process, control) = libos::spawn("installd", image, handles)?;
    control.write(cfg.as_bytes(), Vec::new())?;
    let ok = control.read(Some(time::deadline_after(Duration::from_secs(20))))?;
    if ok.data != b"ok" {
        return Err(Error::IoError);
    }
    println!("init: instalator (installd) bezi");
    // Instalace jako uloha v prehledu uloh (Spravce uloh, terminal).
    if let Err(e) = crate::tasks::give_producer(&control, "installd") {
        println!("init: prehled uloh pro installd: {e}");
    }
    Ok(Installd { _process: process, control })
}

/// Vychozi nastaveni systemu (bez `system.toml`).
pub fn default_settings() -> Settings {
    Settings::default()
}

/// Nastaveni pri startu: `system.toml`, a kdyz chybi, zapise ho
/// s vychozimi hodnotami. Existujici soubor jen precte (poskozeny = co jde
/// rozebrat, zbytek vychozi) a nemeni. Bez FS, pri chybe cteni nebo zapisu
/// plati vychozi hodnoty (stejne, jake by soubor dostal).
pub fn ensure_settings(fs: Option<&fsproto::FsClient>) -> Settings {
    let Some(fs) = fs else {
        println!("init: nastaveni systemu: bez souborove sluzby, plati vychozi");
        return default_settings();
    };
    match crate::certs::load(fs, config::PATH) {
        Ok(Some((data, _))) => Settings::parse(&String::from_utf8_lossy(&data)),
        Ok(None) => {
            let s = default_settings();
            match create_settings(fs, &s) {
                Ok(()) => println!("init: nastaveni systemu: {} chybel, zapsan s vychozimi hodnotami", config::PATH),
                Err(e) => println!("init: nastaveni systemu: {} nejde zapsat ({e}), plati vychozi", config::PATH),
            }
            s
        }
        Err(e) => {
            println!("init: nastaveni systemu: {} nejde cist ({e}), plati vychozi, soubor nemenim", config::PATH);
            default_settings()
        }
    }
}

/// Novy `system.toml` (adresare podle potreby); existujici soubor zustane
/// (`save_if` bez revize = soubor nesmi existovat -> `CONFLICT`).
fn create_settings(fs: &fsproto::FsClient, s: &Settings) -> Result<()> {
    for dir in ["/system", "/system/config"] {
        match fs.create(dir, fsproto::kind::DIR) {
            Ok(()) | Err(Error::AlreadyExists) => {}
            Err(e) => return Err(e),
        }
    }
    fs.save_if(config::PATH, None, s.to_toml().as_bytes()).map(|_| ())
}

/// `/system/config/system.toml` (zapsal instalator, meni sluzba nastaveni);
/// chybi-li nebo nejde cist, vychozi.
pub fn load_settings() -> Settings {
    let Some(fs) = crate::system::devices().and_then(|d| d.fs.as_ref()) else { return default_settings() };
    match crate::certs::load(fs, config::PATH) {
        Ok(Some((data, _))) => Settings::parse(&String::from_utf8_lossy(&data)),
        _ => default_settings(),
    }
}

/// Zapise `system.toml` (sluzba nastaveni po ukonu spravy; atomicky).
pub fn store_settings(s: &Settings) -> Result<()> {
    let fs = crate::system::devices().and_then(|d| d.fs.as_ref()).ok_or(Error::NotFound)?;
    crate::certs::store(fs, config::PATH, s.to_toml().as_bytes()).map(|_| ())
}

/// Nastaveni z `/system/config/system.toml` ([`ensure_settings`]: chybi-li,
/// vznikne s vychozimi): pasmo a hodiny pro sluzbu casu, rozlozeni
/// klavesnice pro sluzbu vstupu. Posila se vzdy, i vychozi - jinak by sluzby
/// mely vlastni vychozi stav.
pub fn apply_settings(devices: &crate::system::Devices) {
    let s = ensure_settings(devices.fs.as_ref());
    // Pamatovat pro restart sluzby casu, hodiny v liste a `TZ` aplikaci.
    crate::system::set_time_settings(s.time_settings());
    if let Some(t) = crate::system::TIME.lock().as_ref() {
        let msg = format!("settings {}", s.time_settings());
        if t.channel.write(msg.as_bytes(), Vec::new()).is_ok() {
            match t.channel.read(Some(time::deadline_after(Duration::from_secs(5)))) {
                Ok(m) if m.data.starts_with(b"ok") => {}
                Ok(m) => println!("init: sluzba casu odmitla nastaveni: {}", String::from_utf8_lossy(&m.data)),
                Err(e) => println!("init: sluzba casu na nastaveni neodpovedela: {e}"),
            }
        }
    }
    if let Some(i) = devices.input.as_ref()
        && let Err(e) = i.set_layouts(&s.keyboards)
    {
        println!("init: rozlozeni klavesnice {:?}: {e}", s.keyboards);
    }
    println!("init: nastaveni systemu: pasmo {}, klavesnice {}", s.zone, s.keyboards.join(", "));
}

/// Soubor odpovedi testu instalace v initfs zive flashky (na obrazu pro
/// uzivatele neni).
fn answers() -> Option<String> {
    STARTUP_INITFS.get().and_then(|f| f.find("install-answers")).map(|a| String::from_utf8_lossy(a).into_owned())
}

/// Hodnota `rozhrani` v souboru odpovedi (`gui`, `gui-vstup`).
fn ui_mode(text: &str) -> Option<String> {
    text.lines().find_map(|l| {
        let l = l.split('#').next().unwrap_or("").replace(' ', "");
        l.strip_prefix("rozhrani=").map(|v| String::from(v.trim_matches('"')))
    })
}

/// Test GUI instalace: odpovedi s `rozhrani = "gui"` projde graficky
/// instalator (autopilot), ne textova cesta.
fn gui_test(text: &str) -> bool {
    ui_mode(text).as_deref() == Some("gui")
}

/// Test skutecneho vstupu (`rozhrani = "gui-vstup"`): instalator bezi bez
/// autopilota a klika `cargo xtask` pres QMP. Init jen najde inspekci
/// kompozitoru pole casoveho pasma a tlacitko Pokracovat a zaloguje
/// jejich stred na obrazovce, takze klik nezavisi na rozliseni (aarch64
/// ramfb 800 x 600, x86_64 1280 x 800) ani na poloze okna.
fn input_test_targets() {
    let r = libos::thread::spawn("test-vstupu", || {
        if let Err(e) = find_targets() {
            println!("init: test vstupu instalatoru: {e}");
        }
    });
    if let Err(e) = r {
        println!("init: test vstupu instalatoru: vlakno: {e}");
    }
}

fn find_targets() -> core::result::Result<(), String> {
    use guiproto::a11y::{Node, Role};
    use guiproto::control::{INSPECT, InspectReply, InspectRequest};
    let end = time::deadline_after(Duration::from_secs(600));
    let pause = || time::sleep(Duration::from_millis(500));
    // Kompozitor startuje se supervisorem: kanal az bude.
    let ch = loop {
        let c = crate::gui::GUI.lock().as_ref().map(|g| g.channel(INSPECT.as_bytes()));
        match c {
            Some(Ok(ch)) => break ch,
            _ if time::now() > end => return Err(String::from("kompozitor nedal kanal inspect")),
            _ => pause(),
        }
    };
    let ask = |r: InspectRequest| -> core::result::Result<InspectReply, String> {
        while ch.try_read().is_ok() {}
        ch.write(&r.encode(), Vec::new()).map_err(|e| format!("inspekce: {e}"))?;
        let m = ch.read(Some(time::deadline_after(Duration::from_secs(10)))).map_err(|e| format!("inspekce: {e}"))?;
        InspectReply::decode(&m.data).map_err(|e| format!("inspekce: {e}"))
    };
    // Strom z inspekce ma obdelniky uz na obrazovce (vcetne posuvnych
    // vrstev a orezu, `Comp::screen_tree`).
    let center = |n: &Node| (n.bounds.x + n.bounds.w as i32 / 2, n.bounds.y + n.bounds.h as i32 / 2);
    loop {
        if let InspectReply::Windows(ws) = ask(InspectRequest::Windows)?
            && let Some(w) = ws.iter().find(|w| w.app == "org.magnumopus.install")
            && let InspectReply::Tree(t) = ask(InspectRequest::Tree { window: w.id })?
        {
            let zone = t.iter().find(|n| n.role == Role::TextInput && n.name == "Europe/Prague");
            let next = t.iter().find(|n| n.role == Role::Button && n.name == "Pokračovat");
            if let (Some(z), Some(n)) = (zone, next) {
                let (zx, zy) = center(z);
                let (nx, ny) = center(n);
                println!("init: test vstupu instalatoru: pasmo {zx},{zy}; pokracovat {nx},{ny}");
                return Ok(());
            }
        }
        if time::now() > end {
            return Err(String::from("okno instalatoru s polem pasma a tlacitkem Pokracovat se neobjevilo"));
        }
        pause();
    }
}

/// Handly pro graficky instalator: kanal k installd, v testu GUI instalace
/// navic kanal se souborem odpovedi.
pub fn app_handles() -> Result<Vec<StartHandle>> {
    let mut v = alloc::vec![StartHandle::user(open()?.into_handle())];
    if let Some(text) = answers().filter(|t| gui_test(t)) {
        let (ours, theirs) = Channel::create()?;
        ours.write(text.as_bytes(), Vec::new())?;
        v.push(StartHandle::user(theirs.into_handle()));
        println!("init: test GUI instalace: instalator dostal odpovedi");
    }
    Ok(v)
}

/// Test instalace (`cargo xtask test`, soubor `install-answers` v initfs
/// zive flashky): instalace bez dotazu podle odpovedi, stejne jako
/// `install --odpovedi`. S `rozhrani = "gui"` ji dela graficky
/// instalator (`app_handles`). Na obrazu pro uzivatele soubor neni.
pub fn test_hook() {
    use installplan::proto::{Reply, Request};
    let Some(text) = answers() else { return };
    match ui_mode(&text).as_deref() {
        Some("gui") => return,
        Some("gui-vstup") => return input_test_targets(),
        _ => {}
    }
    let run = || -> core::result::Result<String, String> {
        let ans = installplan::answers::parse(&text)?;
        let ch = open().map_err(|e| format!("installd: {e}"))?;
        let call = |req: &Request| -> core::result::Result<Reply, String> {
            ch.write(&req.encode(), Vec::new()).map_err(|e| format!("{e}"))?;
            loop {
                let m = ch.read(Some(time::deadline_after(Duration::from_secs(900)))).map_err(|e| format!("{e}"))?;
                match Reply::decode(&m.data).map_err(|e| format!("{e}"))? {
                    Reply::Progress { step, text } => println!("init: test instalace: krok {}: {text}", step + 1),
                    Reply::Failed(e, t) => return Err(format!("{t} ({e})")),
                    r => return Ok(r),
                }
            }
        };
        let Reply::Disks(list) = call(&Request::Disks)? else { return Err(String::from("disky")) };
        let d = list.iter().find(|d| d.model == ans.disk).ok_or_else(|| format!("disk '{}' nenalezen", ans.disk))?;
        let req = Request::Install { disk: d.index, mode: ans.mode, confirm: ans.confirm, settings: ans.settings, account: ans.account };
        match call(&req)? {
            Reply::Done(s) => Ok(s),
            _ => Err(String::from("neplatna odpoved")),
        }
    };
    match run() {
        Ok(s) => println!("init: test instalace: HOTOVO; {}", s.lines().collect::<Vec<_>>().join(" ")),
        Err(e) => println!("init: test instalace selhala: {e}"),
    }
}
