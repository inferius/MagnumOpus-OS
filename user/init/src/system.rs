//! Start systemovych sluzeb: sluzba casu, spravce zarizeni, souborovy
//! system, sluzba vstupu a sluzba site.

use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use core::time::Duration;

use blockproto::BlockClient;
use fsproto::FsClient;
use netproto::Net;
use libos::abi::bootstrap::kind;
use libos::initfs::Initfs;
use libos::spawn::StartHandle;
use libos::{Channel, Error, Process, Result, Rights, Startup, println, time};

use crate::supervisor::{Restart, Started};

/// Zarizeni a sluzby spustene pri startu (testy a supervisor je ctou).
pub static DEVICES: spin::Once<Devices> = spin::Once::new();

pub fn devices() -> Option<&'static Devices> {
    DEVICES.get()
}

/// Duplikat korenoveho prostredku jen s pravem `DIAG` (rizeni logu jadra
/// z prikazu `loglevel`).
pub static ROOT: spin::Once<libos::hw::Resource> = spin::Once::new();

/// Sluzba casu; supervisor ji po padu vymeni za novou.
pub static TIME: spin::Mutex<Option<TimeService>> = spin::Mutex::new(None);

/// Sluzba site (a firewallu) spustena pri startu.
pub static NET: spin::Once<NetService> = spin::Once::new();

/// Synchronizace casu (ntpd) spustena po siti.
pub static NTP: spin::Once<crate::ntp::NtpService> = spin::Once::new();
/// Sluzba odvolani certifikatu (kanal pro `client`, viz `revocation`).
pub static REVOCD: spin::Once<crate::revocation::Revocd> = spin::Once::new();
/// Systemovy resolver (sifrovane DNS, DNSSEC).
pub static DNSD: spin::Once<crate::dns::Dnsd> = spin::Once::new();
/// Zamek kanalu k revocd (zprava `client` a odpoved patri k sobe).
pub static REVOCD_LOCK: spin::Mutex<()> = spin::Mutex::new(());

/// Bezici spravce zarizeni, blokova zarizeni, ktera nasel, a souborovy
/// system (pokud je na nekterem disku).
pub struct Devices {
    pub devmgr: Process,
    /// Kanal ke spravci zarizeni (po `done` jim chodi zarizeni pripojena za
    /// behu; zpracovava je supervisor).
    pub control: Channel,
    pub blocks: Vec<BlockClient>,
    /// Kanaly k ovladacum vstupnich zarizeni (predaji se sluzbe vstupu).
    pub inputs: Vec<Channel>,
    pub input: Option<crate::input::Input>,
    /// Kanaly k ovladacum sitovych karet (dokud je neprevezme sluzba site).
    pub nets: Vec<Channel>,
    /// Kanaly k ovladacum zdroje nahody (drzet = ovladac bezi).
    pub _rngs: Vec<Channel>,
    /// Kanaly k ovladacum grafiky (dokud je neprevezme kompozitor).
    pub displays: Vec<Channel>,
    /// Kanaly k ovladacum zvukovych karet (dokud je neprevezme audiod).
    pub audios: Vec<Channel>,
    /// Ovladace z manifestu (`dev <jmeno>` od devmgr, viz
    /// `docs/cs/ovladace.md`): jmeno, kanal ke klientovi, kolikaty start.
    /// Po padu ovladace prijde novy kanal a nahradi stary.
    pub drivers: spin::Mutex<Vec<DriverChannel>>,
    /// Kanaly bezpecnostnich klicu od `usb-hid` (zprava `fido`), dokud je
    /// neprevezme sluzba uctu; ovladac zarizeni, ktere klic neni, kanal
    /// zavre.
    pub keys: spin::Mutex<Vec<Channel>>,
    /// Ridici relace initu k `fsd` s listkem (prezije pad sluzby).
    pub fs: Option<FsClient>,
    /// Oddil pro logy na flashce (FAT32 `MO-LOGY`), dostane ho logd
    /// (v rezimu "vytahni logy" logrescue).
    pub logy: spin::Mutex<Option<Channel>>,
    /// Index disku zive flashky v `blocks` (disk, za kterym ovladac nahlasil
    /// oddil MO-LOGY). Zive USB pouziva FS jen z ni, ne z internich disku.
    pub stick: Option<usize>,
    /// Raw kanaly disku pro instalator (cely disk, zapis jen do GPT
    /// a nasich oddilu - kontroluje ovladac) a model disku. Preda je jen
    /// instalatoru (`installd`).
    pub raw: spin::Mutex<Vec<(Channel, String)>>,
    /// Nase ESP vsech disku (`block-bootesp`): kanal a GUID oddilu. Init
    /// z nich vybere ESP, ze ktere zavadec startoval, a preda ji jen sluzbe
    /// aktualizaci (`docs/cs/aktualizace.md`); ostatni zavre.
    pub boot_esp: spin::Mutex<Vec<(Channel, [u8; 16])>>,
    /// Kopie initfs: spousteni procesu media za behu (`removable.rs`).
    pub initfs: Option<libos::Vmo>,
}

/// Kanal k ovladaci z manifestu.
pub struct DriverChannel {
    pub name: String,
    pub channel: Channel,
    /// 1 = prvni start, dalsi = obnoveny po padu nebo restartu.
    pub generation: u32,
}

/// Zprava `dev <jmeno>` od devmgr: ovladac z manifestu (novy nebo
/// obnoveny). Vraci jmeno ovladace, kdyz zprava byla `dev`.
pub fn driver_message(drivers: &spin::Mutex<Vec<DriverChannel>>, msg: libos::Message) -> Option<String> {
    let name = msg.data.strip_prefix(b"dev ")?;
    let name = String::from(core::str::from_utf8(name).ok()?);
    let channel = Channel::from_handle(msg.handles.into_iter().next()?);
    let mut list = drivers.lock();
    match list.iter_mut().find(|d| d.name == name) {
        Some(d) => {
            d.channel = channel;
            d.generation += 1;
            println!("init: ovladac {name} obnoven ({}. start)", d.generation);
        }
        None => list.push(DriverChannel {
            name: name.clone(),
            channel,
            generation: 1,
        }),
    }
    Some(name)
}

/// Zprava spravce zarizeni po startu (zarizeni pripojene za behu,
/// obnoveny ovladac). Vraci pocet zarizeni predanych sluzbe vstupu.
/// Pouziva ji supervisor a testy, ktere na zpravy devmgr cekaji samy.
pub fn devmgr_message(d: &Devices, m: libos::Message) -> usize {
    // Ovladac z manifestu (novy nebo obnoveny po padu).
    if m.data.starts_with(b"dev ") {
        driver_message(&d.drivers, m);
        return 0;
    }
    match &m.data[..] {
        b"input" => {
            let Some(input) = &d.input else { return 0 };
            let mut added = 0;
            for h in m.handles {
                match input.command(inputproto::control::DEVICE, vec![h]) {
                    Ok(_) => added += 1,
                    Err(e) => println!("init: zarizeni pro sluzbu vstupu: {e}"),
                }
            }
            added
        }
        b"fido" => {
            for h in m.handles {
                fido(d, Channel::from_handle(h));
            }
            0
        }
        b"block" => {
            println!("init: disk pripojeny za behu zatim nepouzivam");
            0
        }
        x if x.starts_with(b"block-media") => {
            crate::removable::offer(Some(d), x, m.handles);
            0
        }
        // Raw kanal disku pripojeneho za behu: instalator ho za behu nebere.
        x if x.starts_with(b"block-raw") || x.starts_with(b"block-bootesp") || x == b"block-logy" => 0,
        // Zvukova karta pripojena nebo jeji ovladac restartovany (devmgr).
        b"audio" => {
            let n = m.handles.len();
            for h in m.handles {
                crate::audio::driver_added(Channel::from_handle(h));
            }
            n
        }
        other => {
            println!("init: neznama zprava od devmgr: {:?}", other);
            0
        }
    }
}

/// Kanal bezpecnostniho klice: sluzbe uctu, nebo do zasoby, dokud
/// nebezi (preda ji `accounts::start`).
fn fido(d: &Devices, key: Channel) {
    match crate::accounts::add_key(key) {
        Ok(()) => {}
        Err(k) => d.keys.lock().push(k),
    }
}

/// Nejdelsi ticho od spravce zarizeni pri startu (vic nez jeho vlastni
/// cekani na PS/2 a USB dohromady).
const DEVMGR_TIMEOUT: Duration = Duration::from_secs(30);

/// Spusti spravce zarizeni a pocka, az nahlasi vsechna zarizeni.
pub fn start_devices(startup: &Startup) -> Result<Devices> {
    let fs = Initfs::open(startup)?;
    let image = fs.find("devmgr").ok_or(Error::NotFound)?;
    let resource = startup.root_resource.as_ref().ok_or(Error::NotFound)?;
    // Spravce zarizeni dostane pristup k hardwaru, ale ne nastaveni hodin.
    let mut handles = vec![StartHandle::new(
        kind::ROOT_RESOURCE,
        0,
        resource.handle().duplicate(Some(Rights::BASIC | Rights::MANAGE))?,
    )];
    for (vmo, arg) in &startup.pci_ecam {
        handles.push(StartHandle::new(
            kind::PCI_ECAM,
            *arg,
            vmo.handle().duplicate(None)?,
        ));
    }
    let initfs = startup.initfs.as_ref().ok_or(Error::NotFound)?;
    handles.push(StartHandle::new(
        kind::INITFS,
        0,
        initfs.handle().duplicate(None)?,
    ));

    let (devmgr, control) = libos::spawn("devmgr", image, handles)?;
    let mut blocks = Vec::new();
    let mut inputs = Vec::new();
    let mut nets = Vec::new();
    let mut rngs = Vec::new();
    let mut displays = Vec::new();
    let mut audios = Vec::new();
    let keys = spin::Mutex::new(Vec::new());
    let drivers = spin::Mutex::new(Vec::new());
    let logy = spin::Mutex::new(None);
    let mut stick = None;
    let raw = spin::Mutex::new(Vec::new());
    let boot_esp = spin::Mutex::new(Vec::new());
    loop {
        // Spravce muze mlcet dlouho: PS/2 (az 5 s) a pruchod USB (az 10 s).
        let msg = control.read(Some(time::deadline_after(DEVMGR_TIMEOUT)))?;
        match &msg.data[..] {
            b"done" => break,
            // Spravce zarizeni jeste ceka na ovladac (napr. reset radice
            // NVMe nebo roztoceni disku); jen prodlouzi cekani.
            b"busy" => {}
            b"block" => {
                for h in msg.handles {
                    match BlockClient::new(Channel::from_handle(h)) {
                        Ok(b) => blocks.push(b),
                        Err(e) => println!("init: blokove zarizeni neodpovida: {e}"),
                    }
                }
            }
            b"block-logy" => {
                if let Some(h) = msg.handles.into_iter().next() {
                    *logy.lock() = Some(Channel::from_handle(h));
                    // Ovladac hlasi oddil logu hned za hlavnim pohledem
                    // tehoz disku: posledni pridany disk je flashka.
                    stick = blocks.len().checked_sub(1);
                }
            }
            d if d.starts_with(b"block-media") => crate::removable::offer(None, d, msg.handles),
            d if d.starts_with(b"block-bootesp") => {
                // `block-bootesp <ss> <guid hex> <model>`
                let guid = core::str::from_utf8(d).ok().and_then(|t| t.split(' ').nth(2)).and_then(parse_guid);
                if let (Some(g), Some(h)) = (guid, msg.handles.into_iter().next()) {
                    boot_esp.lock().push((Channel::from_handle(h), g));
                }
            }
            d if d.starts_with(b"block-raw") => {
                if let Some(h) = msg.handles.into_iter().next() {
                    let model = core::str::from_utf8(&d[9..]).unwrap_or("").trim();
                    raw.lock().push((Channel::from_handle(h), String::from(model)));
                }
            }
            b"input" => inputs.extend(msg.handles.into_iter().map(Channel::from_handle)),
            b"net" => nets.extend(msg.handles.into_iter().map(Channel::from_handle)),
            b"rng" => rngs.extend(msg.handles.into_iter().map(Channel::from_handle)),
            b"display" => displays.extend(msg.handles.into_iter().map(Channel::from_handle)),
            b"audio" => audios.extend(msg.handles.into_iter().map(Channel::from_handle)),
            b"fido" => keys.lock().extend(msg.handles.into_iter().map(Channel::from_handle)),
            d if d.starts_with(b"display-native ") => crate::display_native::add(d, msg.handles),
            m if m.starts_with(b"dev ") => {
                driver_message(&drivers, msg);
            }
            other => println!("init: neznama zprava od devmgr: {:?}", other),
        }
    }
    println!(
        "init: {} blokovych a {} vstupnich zarizeni, {} sitovych karet",
        blocks.len(),
        inputs.len(),
        nets.len()
    );
    Ok(Devices {
        devmgr,
        control,
        blocks,
        inputs,
        input: None,
        nets,
        _rngs: rngs,
        displays,
        audios,
        drivers,
        keys,
        fs: None,
        logy,
        stick,
        raw,
        boot_esp,
        initfs: crate::removable::initfs_vmo(startup),
    })
}

/// Nastaveni casu systemu (format viz `libos::time::zone::Settings`).
///
/// TODO: cist z konfigurace systemu na disku. Do te doby pevne: QEMU ma RTC
/// v UTC; na pocitaci s Windows (RTC v mistnim case) patri `rtc = local`.
pub const TIME_SETTINGS: &str = "zone = Europe/Prague\nrtc = utc\n";

/// Platne nastaveni casu: [`TIME_SETTINGS`], dokud init neprecte
/// `/system/config/system.toml` ([`set_time_settings`]). Plati pro sluzbu
/// casu (i po jejim restartu), hodiny v liste a `TZ` aplikaci.
static TIME_TEXT: spin::Mutex<Option<String>> = spin::Mutex::new(None);

/// Platne nastaveni casu (text pro sluzbu casu).
pub fn time_settings() -> String {
    TIME_TEXT.lock().clone().unwrap_or_else(|| String::from(TIME_SETTINGS))
}

/// Nastaveni casu ze system.toml (nebo zmena za behu); posila ho
/// volajici, tady se jen pamatuje pro restart sluzby a nove klienty.
pub fn set_time_settings(text: String) {
    *TIME_TEXT.lock() = Some(text);
}

/// Jmeno pasma systemu z platneho nastaveni (hodiny v liste, `TZ` aplikaci).
pub fn zone_name() -> String {
    let t = time_settings();
    libos::time::zone::Settings::parse(&t).ok().map(|s| String::from(s.zone.name)).filter(|n| !n.is_empty()).unwrap_or_else(|| String::from("UTC"))
}

/// Bezici sluzba casu a jeji kanal.
pub struct TimeService {
    pub process: Process,
    pub channel: Channel,
}

/// Spusti sluzbu casu: jako jedina dostane pravo nastavovat hodiny
/// (`SET_CLOCK`, bez `MANAGE`). Posle ji nastaveni a pocka na potvrzeni
/// (pripadna oprava RTC v mistnim case probehne pred startem ostatnich
/// sluzeb, takze casy souboru jsou od zacatku spravne).
pub fn start_time(startup: &Startup) -> Result<TimeService> {
    let t = spawn_time(startup)?;
    let deadline = Some(time::deadline_after(Duration::from_secs(5)));
    match time_ready(&t, |c| c.read(deadline)) {
        Ok(()) => Ok(t),
        Err(e) => {
            let _ = t.process.kill();
            Err(e)
        }
    }
}

/// Spusti proces sluzby casu a posle mu nastaveni (potvrzeni precte
/// [`time_ready`]). Kdyz zapis selze, proces ukonci: nesmi zustat bezet
/// nikym nehlidany s pravem nastavovat hodiny.
pub(crate) fn spawn_time(startup: &Startup) -> Result<TimeService> {
    let fs = Initfs::open(startup)?;
    let image = fs.find("timed").ok_or(Error::NotFound)?;
    let resource = startup.root_resource.as_ref().ok_or(Error::NotFound)?;
    let clock = resource
        .handle()
        .duplicate(Some(Rights::BASIC | Rights::SET_CLOCK))?;
    let (process, channel) = libos::spawn("timed", image, vec![StartHandle::user(clock)])?;
    // Platne nastaveni (ze system.toml), ne pevne vychozi: restart sluzby
    // nesmi vratit pasmo instalace na vychozi.
    if let Err(e) = channel.write(time_settings().as_bytes(), Vec::new()) {
        let _ = process.kill();
        return Err(e);
    }
    Ok(TimeService { process, channel })
}

/// Potvrzeni nastaveni od nove sluzby casu (`read` = jak ho precist).
fn time_ready(t: &TimeService, read: impl Fn(&Channel) -> Result<libos::Message>) -> Result<()> {
    let msg = read(&t.channel)?;
    if msg.data != b"ok" {
        println!(
            "init: sluzba casu hlasi: {}",
            core::str::from_utf8(&msg.data).unwrap_or("?")
        );
    }
    Ok(())
}

/// Podpis superbloku naseho souboroveho systemu (format v3).
const FS_MAGIC: &[u8; 8] = b"OSFS\0\0v3";

/// Ma disk nas souborovy system? Superbloky lezi v blocich 1..=8
/// (bloky po 4 KiB = sektory 8..72).
pub(crate) fn has_fs(b: &BlockClient) -> bool {
    let mut buf = vec![0u8; 8 * 4096];
    if b.sectors() < 72 || b.read(8, &mut buf).is_err() {
        return false;
    }
    buf.chunks(4096).any(|blk| &blk[..8] == FS_MAGIC)
}

/// Spusti sluzbu souboroveho systemu nad prvnim diskem, ktery ho obsahuje.
/// Vraci bezici proces a adapter pro supervisor (`None` = zadny disk s FS).
/// Konec kanalu k disku drzi adapter (`Kept`): po padu `fsd` ho dostane
/// nova instance.
pub fn start_fs(startup: &Startup, devices: &mut Devices) -> Result<Option<(Process, crate::fsd::Fsd)>> {
    // Zive USB: jen FS z flashky (interni disky s jinym systemem se
    // nepripojuji zapisovatelne).
    let i = match devices.stick {
        Some(s) if devices.blocks.get(s).is_some_and(has_fs) => s,
        Some(_) => {
            println!("init: flashka nema souborovy system");
            return Ok(None);
        }
        None => match devices.blocks.iter().position(has_fs) {
            Some(i) => i,
            None => {
                println!("init: zadny disk se souborovym systemem");
                return Ok(None);
            }
        },
    };
    let disk = crate::supervisor::Kept::new(devices.blocks.remove(i).into_channel());
    // Testy potrebuji simulaci vypadku proudu - jen v testovacim behu, na
    // beznem systemu by ji mohl spustit kterykoli klient.
    let debug = startup.flags & libos::abi::bootstrap::flags::TEST_RUN != 0;
    let (process, control, session) = crate::fsd::Fsd::spawn(startup, disk.give()?, debug, None)?;
    let ok = control.read(Some(time::deadline_after(FSD_START_TIMEOUT)));
    if !ok.as_ref().is_ok_and(|m| m.data == b"ok") {
        let _ = process.kill();
        return Err(ok.err().unwrap_or(Error::IoError));
    }
    // fsd hlasi scrub a udrzbu do prehledu uloh (taskd uz bezi).
    if let Err(e) = crate::tasks::give_producer(&control, "fsd") {
        println!("init: prehled uloh pro fsd: {e}");
    }
    let info = session.info()?;
    println!(
        "init: souborovy system '{}' pripojen (generace {})",
        info.label, info.generation
    );
    Ok(Some((process, crate::fsd::Fsd::running(disk, debug, control, session))))
}

/// Jak dlouho ceka init pri startu systemu na pripojeni FS (prehrani logu).
const FSD_START_TIMEOUT: Duration = Duration::from_secs(60);

/// Sluzba casu po restartu, ktera jeste nepotvrdila nastaveni.
static STARTING_TIME: spin::Mutex<Option<TimeService>> = spin::Mutex::new(None);

/// Restart sluzby casu pro supervisor: spusti ji a neceka. Supervisor
/// pocka na jeji kanal a zavola [`time_started`].
pub const TIME_RESTART: Restart = Restart {
    start: restart_time,
    ready: Some(time_started),
};

fn restart_time(startup: &Startup) -> Result<Started> {
    let t = spawn_time(startup)?;
    let handles = t
        .process
        .handle()
        .duplicate(None)
        .and_then(|p| Ok((p, t.channel.handle().duplicate(None)?)));
    match handles {
        Ok((process, ready)) => {
            *STARTING_TIME.lock() = Some(t);
            Ok(Started {
                process,
                ready: Some(ready),
            })
        }
        Err(e) => {
            let _ = t.process.kill();
            Err(e)
        }
    }
}

/// Nova sluzba casu odpovedela (nebo zavrela kanal): nahradi starou
/// v [`TIME`]. Chyba = supervisor ji ukonci.
fn time_started() -> Result<()> {
    let t = STARTING_TIME.lock().take().ok_or(Error::NotFound)?;
    time_ready(&t, |c| c.try_read())?;
    *TIME.lock() = Some(t);
    Ok(())
}

/// Bezici sluzba site a korenova relace (vsechna prava). Programy dostavaji
/// jen uzsi relace (`Net::restrict`).
pub struct NetService {
    pub process: Process,
    /// Ridici kanal netd (`revoke\0<identita>`, [`revoke_net`]).
    #[cfg_attr(not(feature = "tests"), allow(dead_code))]
    pub control: Channel,
    pub root: Net,
    /// Sluzba firewallu (proces, bootstrap kanal); `None` = nebezi.
    pub fwd: Option<(Process, Channel)>,
    /// Kanal agenta uzivatele u `fwd` (dotazy na cile a site). Zatim ho
    /// drzi init (testy); pozdeji ho dostane UI sezeni.
    #[cfg_attr(not(feature = "tests"), allow(dead_code))]
    pub agent: Option<Channel>,
    /// Konec kanalu netd <-> dnsd pro dnsd (preda se pri jejim startu).
    pub dnsd_end: Option<Channel>,
}

/// Cesta konfigurace firewallu na FS (fwd ji vidi jako `/config`).
pub const FIREWALL_DIR: &str = "/system/config/firewall";
/// Servisni ucet sluzby firewallu na FS (systemovy ucet 0 relaci dostat
/// nemuze - ma ho jen ridici kanal). Ucty sluzeb: 900-999.
pub const FWD_USER: u64 = 900;

/// Spusti sluzbu site nad prvni sitovou kartou.
///
/// TODO: vic karet (smerovani mezi rozhranimi), nastaveni site z konfigurace
/// systemu (staticka adresa, servery DNS a NTP).
pub fn start_net(startup: &Startup, devices: &mut Devices, sup: &mut crate::supervisor::Supervisor) -> Result<NetService> {
    if devices.nets.is_empty() {
        return Err(Error::NotFound);
    }
    let link = devices.nets.remove(0);
    let (root, server) = Channel::create()?;
    let (fw_netd, fw_fwd) = Channel::create()?;
    let (dns_netd, dns_dnsd) = Channel::create()?;
    let handles = vec![
        StartHandle::user(link.into_handle()),
        StartHandle::user(server.into_handle()),
        StartHandle::user(fw_netd.into_handle()),
        StartHandle::user(dns_netd.into_handle()),
    ];
    let app = crate::apps::spawn(startup, "netd", handles)?;
    let (process, control) = (app.process, app.control);
    let msg = control.read(Some(time::deadline_after(Duration::from_secs(10))))?;
    if msg.data != b"ok" {
        println!(
            "init: sluzba site hlasi: {}",
            core::str::from_utf8(&msg.data).unwrap_or("?")
        );
        return Err(Error::IoError);
    }
    // Firewall: kdyz nenabehne, netd uvidi zavreny kanal a dotazy odmita
    // (verejny profil, nic dovnitr).
    let (fwd, agent) = match start_fwd(startup, devices, fw_fwd, sup) {
        Ok((p, c, a)) => (Some((p, c)), Some(a)),
        Err(e) => {
            println!("init: sluzbu firewallu nelze spustit: {e}");
            (None, None)
        }
    };
    Ok(NetService {
        process,
        control,
        root: Net::new(root),
        fwd,
        agent,
        dnsd_end: Some(dns_dnsd),
    })
}

/// Odvola sit aplikaci `app` (id z manifestu): netd zavre vsechny jeji
/// relace a sockety (i predane jinym procesum). Vraci pocet zavrenych
/// kanalu.
#[cfg(feature = "tests")]
pub fn revoke_net(app: &str) -> Result<usize> {
    let net = NET.get().ok_or(Error::ServiceUnavailable)?;
    while net.control.try_read().is_ok() {}
    let mut m = Vec::from(&b"revoke\0"[..]);
    m.extend_from_slice(app.as_bytes());
    net.control.write(&m, Vec::new())?;
    let r = net.control.read(Some(time::deadline_after(Duration::from_secs(5))))?;
    let n = core::str::from_utf8(&r.data).ok().and_then(|t| t.strip_prefix("revoked ")).and_then(|t| t.parse().ok()).ok_or(Error::Corrupted)?;
    println!("init: sit aplikace {app} odvolana ({n} kanalu)");
    Ok(n)
}

/// Prida uctu `who` pravo pruchodu adresarem (ostatni granty zustanou).
pub(crate) fn grant_traverse(fs: &FsClient, path: &str, who: u64) -> Result<()> {
    use fsproto::perm::{Grant, grant, rights};
    let mut acl = fs.permissions(path)?.acl.unwrap_or_default();
    if acl.grants.iter().any(|g| g.who == who && g.rights & rights::TRAVERSE != 0) {
        return Ok(());
    }
    acl.grants.push(Grant {
        who,
        rights: rights::TRAVERSE,
        flags: grant::THIS,
    });
    fs.set_acl(path, Some(&acl))
}

/// Relace FS pro fwd: jen adresar konfigurace firewallu jako `/config`.
/// Adresar patri servisnimu uctu fwd, nadrazene adresare smi jen projit.
/// Vraci kanal relace a listek (fwd ji po padu `fsd` obnovi).
fn firewall_fs(devices: &Devices, sup: &mut crate::supervisor::Supervisor) -> Result<(Channel, Channel)> {
    use fsproto::kind;
    use fsproto::perm::Mount;
    let fs = devices.fs.as_ref().ok_or(Error::NotFound)?;
    grant_traverse(fs, "/", FWD_USER)?;
    let mut path = String::new();
    for part in FIREWALL_DIR.split('/').filter(|p| !p.is_empty()) {
        path.push('/');
        path.push_str(part);
        match fs.create(&path, kind::DIR) {
            Ok(()) | Err(Error::AlreadyExists) => {}
            Err(e) => return Err(e),
        }
        if path != FIREWALL_DIR {
            grant_traverse(fs, &path, FWD_USER)?;
        }
    }
    fs.set_owner(FIREWALL_DIR, FWD_USER)?;
    let recipe = crate::fsd::Recipe::User {
        user: FWD_USER,
        groups: Vec::new(),
        mounts: vec![Mount::new("/config", FIREWALL_DIR, 0)],
    };
    sup.session("fsd", recipe.encode())
}

/// Spusti fwd: kanal k netd, kanal agenta, relace FS a vychozi konfigurace
/// z initfs. Vraci proces, jeho bootstrap kanal a kanal agenta.
fn start_fwd(startup: &Startup, devices: &Devices, netd: Channel, sup: &mut crate::supervisor::Supervisor) -> Result<(Process, Channel, Channel)> {
    let defaults = Initfs::open(startup)?
        .find("firewall.toml")
        .ok_or(Error::NotFound)?
        .to_vec();
    let (agent, agent_fwd) = Channel::create()?;
    let mut handles = vec![
        StartHandle::user(netd.into_handle()),
        StartHandle::user(agent_fwd.into_handle()),
    ];
    match firewall_fs(devices, sup) {
        Ok((ch, lease)) => {
            handles.push(StartHandle::user(ch.into_handle()));
            handles.push(StartHandle::user(lease.into_handle()));
        }
        Err(e) => println!("init: firewall bez FS (konfigurace se neulozi): {e}"),
    }
    let app = crate::apps::spawn(startup, "fwd", handles)?;
    app.control.write(&defaults, Vec::new())?;
    let msg = app
        .control
        .read(Some(time::deadline_after(Duration::from_secs(10))))?;
    if msg.data != b"ok" {
        println!(
            "init: sluzba firewallu hlasi: {}",
            core::str::from_utf8(&msg.data).unwrap_or("?")
        );
        return Err(Error::IoError);
    }
    Ok((app.process, app.control, agent))
}

/// GUID oddilu z hex textu zpravy `block-bootesp` (32 znaku).
fn parse_guid(h: &str) -> Option<[u8; 16]> {
    if h.len() != 32 {
        return None;
    }
    let mut g = [0u8; 16];
    for (i, b) in g.iter_mut().enumerate() {
        *b = u8::from_str_radix(h.get(2 * i..2 * i + 2)?, 16).ok()?;
    }
    Some(g)
}
