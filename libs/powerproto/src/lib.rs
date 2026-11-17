//! Protokol sluzby napajeni `acpid` (verze 1).
//!
//! Kanal init <-> acpid je bootstrap kanal acpid. Init posila [`Request`],
//! acpid odpovida [`Reply`] (v poradi pozadavku) a kdykoli sam posle
//! [`Reply::Event`] (tlacitko napajeni, ...). Shell o vypnuti zada init
//! (stejne [`Request`] po vlastnim kanalu), ne primo acpid: init nejdriv
//! cisto ukonci sluzby (zapis FS na disk), az pak preda pozadavek acpid.
//!
//! Zprava = kod operace `u32` + pole (`libs/wire`, little-endian). Neplatna
//! zprava = `INVALID_ARGS`, nikdy panika.
//!
//! Jednotky: teplota v desetinach kelvinu (jako ACPI `_TMP`; 2982 = 25,0 C),
//! kapacita a vykon baterie v jednotkach z `_BIF`/`_BIX` (mWh a mW, nebo
//! mAh a mA - [`Battery::unit_mw`]).

#![cfg_attr(not(test), no_std)]

extern crate alloc;

#[cfg(test)]
mod tests;

use alloc::string::String;
use alloc::vec::Vec;

pub use abi::{Error, Result};
use wire::{Reader, Writer};

pub const VERSION: u32 = 1;

/// Nejvic termalnich zon, baterii a procesoru v jedne odpovedi.
pub const MAX_ITEMS: usize = 64;

/// Pozadavek na sluzbu napajeni.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Request {
    /// Co platforma umi ([`Reply::Status`]).
    Status,
    /// Vypnout (S5). Uspech = pocitac se vypne, odpoved neprijde; chyba =
    /// [`Reply::Failed`].
    Shutdown,
    /// Restartovat (registr reset z FADT, jinak firmware).
    Reboot,
    /// Teploty termalnich zon (`_TZ`).
    Thermal,
    /// Stav baterii (`PNP0C0A`).
    Battery,
    /// Rizeni frekvence CPU: co firmware nabizi (`_PSS`, `_CPC`). Zatim jen
    /// zjisteni, rizeni neni.
    CpuPerf,
    /// Jen kanal shell -> init: balicek pro vyvojare (logy, zaznamy padu)
    /// od sluzby logu; odpoved [`Reply::Text`] (cesta a nahled) nebo
    /// [`Reply::Failed`].
    Report,
    /// Jen kanal shell -> init: uroven logu pro modul jadra nebo proces
    /// (`target` prazdny = vypis). `level`: `error` ... `trace`, nebo
    /// `vychozi` (zruseni prepsani). Odpoved [`Reply::Text`].
    LogLevel { target: String, level: String },
    /// Jen kanal shell -> init: diagnosticky snimek GUI hned (prikaz
    /// `diag snap`, `docs/cs/gui.md`); odpoved [`Reply::Text`] nebo
    /// [`Reply::Failed`] (GUI nebezi).
    Snapshot,
    /// Jen kanal shell -> init: kanal k instalatoru (`installd`, protokol
    /// `installplan::proto`). Odpoved [`Reply::Ok`] s kanalem jako handlem
    /// zpravy, nebo [`Reply::Failed`].
    OpenInstaller,
    /// Jen kanal shell -> init: volba vzhledu (prikaz `theme`). `system`
    /// = systemova volba (prihlasovaci obrazovka; ukon spravy pres
    /// `ELEVATE`), jinak volba uzivatele relace. `change`: prazdne = jen
    /// precist, jinak `schema svetly|tmavy|auto`, `kontrast ano|ne` nebo
    /// `pohyb ano|ne` (omezit pohyb). Odpoved [`Reply::Text`] s volbou
    /// (`theme::Pref::to_words`) nebo [`Reply::Failed`]; systemova zmena
    /// odpovi [`Reply::Ok`] s kanalem (handle), na ktery prijde vysledek
    /// az po potvrzeni v dialogu.
    Appearance { system: bool, change: String },
    /// Jen kanal shell -> init: povoleni aplikaci uzivatele relace (prikaz
    /// `permissions`): `app` prazdne = vypis (radek na rozhodnuti
    /// `aplikace\tpovoleni\tallow|deny`), jinak odvolat `perm` (slovo
    /// shellu, `microphone`) aplikace `app`. Odpoved [`Reply::Text`] nebo
    /// [`Reply::Failed`].
    Permissions { app: String, perm: String },
    /// Jen kanal shell -> init: ucty lidi pro jmena v prikazu `acl` (cislo
    /// <-> jmeno). Odpoved [`Reply::Text`], radek na ucet
    /// `uid\tjmeno\tzobrazovane jmeno` (init ze sluzby uctu, `NAMES`),
    /// nebo [`Reply::Failed`].
    Accounts,
    /// Jen kanal shell -> init: zmena v `/system` (prikaz `system`), ukon
    /// spravy `SYSTEM_FILE` (`accountproto::elevate`). `op`:
    /// `accountproto::elevate::FileOp` jako cislo, `data` = obsah zapisu
    /// (nejvic [`SYSTEM_FILE_MAX`] B). Odpoved [`Reply::Ok`] s kanalem
    /// (handle), na ktery po potvrzeni prijde [`Reply::Ok`] nebo
    /// [`Reply::Failed`]; spatna cesta hned [`Reply::Failed`].
    SystemFile { op: u8, path: String, data: Vec<u8> },
    /// Jen kanal shell -> init: rezim vyvojare (prikaz `devmode`; jen
    /// vyvojove sestaveni, feature `dev-mode`). `set` jako
    /// `accountproto::DEV_QUERY|DEV_OFF|DEV_ON`; odpoved [`Reply::Text`]
    /// `on` / `off` nebo [`Reply::Failed`].
    /// Jen kanal shell -> init: aktualizace systemu (prikaz `update`,
    /// `docs/cs/aktualizace.md`). `op` z [`UPDATE_OPS`]. `status` = odpoved
    /// [`Reply::Text`] hned; instalace a navrat = [`Reply::Ok`] s kanalem,
    /// na ktery po dialogu prijde [`Reply::Text`] (text vysledku).
    Update { op: String },
    #[cfg(feature = "dev-mode")]
    DevMode { set: u8 },
    /// Jen kanal shell -> init: vzdaleny pristup (SSH) jmenem uzivatele
    /// relace. `op`: `key-add` (`arg` = radek klice), `key-list`,
    /// `key-remove` (`arg` = cislo), `access` (stav), `access-on`,
    /// `access-off`, `sshd-status`, `sshd-enable`, `sshd-disable`.
    /// `password` jen u `key-add` a `access-on`. Odpoved [`Reply::Text`]
    /// nebo [`Reply::Failed`]; `sshd-enable` / `sshd-disable` (ukon spravy)
    /// odpovi [`Reply::Ok`] s kanalem a vysledek prijde na nej.
    Ssh { op: String, arg: String, password: String },
    /// Jen kanal shell nebo Nastaveni -> init: tvrde odvolani aplikace
    /// (prikaz `app revoke`, `docs/cs/odvolani.md`). `what` bity
    /// [`revoke`], `session` 0 = vlastni relace volajiciho. Ve vlastni
    /// relaci bez ukonu spravy, jinak `ELEVATE` `APP_REVOKE`. Odpoved
    /// [`Reply::Ok`] s kanalem (handle), na ktery prijde [`Reply::Text`]
    /// (co se zavrelo) nebo [`Reply::Failed`] (`ACCESS_DENIED` u
    /// chranenych sluzeb systemu).
    AppRevoke { app: String, what: u8, session: u64 },
    /// Jen kanal shell nebo Nastaveni -> init: aplikace bezici v relaci
    /// (`session` 0 = vlastni). Odpoved [`Reply::Text`], radek na aplikaci
    /// `identita\tco drzi` (`okna`, `program`).
    AppList { session: u64 },
}

/// Operace prikazu `update` ([`Request::Update`]): "" = instalace nove
/// verze, `status`, `rollback`.
pub const UPDATE_OPS: [&str; 3] = ["", "status", "rollback"];

/// Co odvolat ([`Request::AppRevoke`]).
pub mod revoke {
    pub const NET: u8 = 1;
    pub const GUI: u8 = 2;
    pub const AUDIO: u8 = 4;
    /// Vse; po lhute se aplikace ukonci (eskalace).
    pub const ALL: u8 = NET | GUI | AUDIO;
}

/// Nejvetsi obsah jednoho zapisu [`Request::SystemFile`] (zprava kanalu
/// ma 64 KiB vcetne cesty).
pub const SYSTEM_FILE_MAX: usize = 60 * 1024;

/// Udalost hlasena sluzbou bez pozadavku.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event {
    /// Stisk tlacitka napajeni (pevna udalost nebo zarizeni `PNP0C0C`).
    PowerButton,
    /// Stisk tlacitka spanku (`PNP0C0E`).
    SleepButton,
}

/// Co platforma podporuje (bity [`Status::features`]).
pub mod feature {
    /// Vypnuti S5 (x86: registr spanku z FADT; aarch64: PSCI).
    pub const SHUTDOWN: u32 = 1 << 0;
    /// Restart.
    pub const REBOOT: u32 = 1 << 1;
    /// Tlacitko napajeni hlasi udalost.
    pub const POWER_BUTTON: u32 = 1 << 2;
    /// Platforma bez pevneho hardwaru ACPI (HW-reduced, typicky ARM).
    pub const HW_REDUCED: u32 = 1 << 3;
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Status {
    pub features: u32,
    /// Revize FADT a OEM ID (pro log a diagnostiku).
    pub fadt_revision: u8,
    pub oem: String,
    pub thermal_zones: u32,
    pub batteries: u32,
    pub cpus: u32,
}

/// Jedna termalni zona.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ThermalZone {
    /// Cesta v jmennem prostoru ACPI (napr. `\_TZ.TZ00`).
    pub name: String,
    /// Aktualni teplota (`_TMP`), desetiny K; `None` = nejde precist.
    pub temp_dk: Option<u32>,
    /// Kriticka teplota (`_CRT`), pri ktere se ma pocitac vypnout.
    pub critical_dk: Option<u32>,
    /// Pasivni chlazeni (`_PSV`, snizeni frekvence).
    pub passive_dk: Option<u32>,
}

/// Stav baterie (bity [`Battery::state`], jako `_BST`).
pub mod battery_state {
    pub const DISCHARGING: u32 = 1 << 0;
    pub const CHARGING: u32 = 1 << 1;
    pub const CRITICAL: u32 = 1 << 2;
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Battery {
    pub name: String,
    pub present: bool,
    /// Jednotky mWh/mW (`true`) nebo mAh/mA (`false`).
    pub unit_mw: bool,
    pub state: u32,
    /// Aktualni vykon/proud (`_BST`), `None` = nezname.
    pub rate: Option<u32>,
    pub remaining: Option<u32>,
    /// Plna kapacita a navrhova kapacita (`_BIF`/`_BIX`).
    pub full: Option<u32>,
    pub design: Option<u32>,
}

impl Battery {
    /// Nabiti v procentech (zbyva / plna kapacita).
    pub fn percent(&self) -> Option<u32> {
        let (r, f) = (self.remaining?, self.full?);
        (f > 0).then(|| ((r as u64 * 100) / f as u64).min(100) as u32)
    }
}

/// Moznosti rizeni vykonu jednoho CPU.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CpuPerf {
    pub name: String,
    /// Pocet stavu vykonu `_PSS` (0 = zadne).
    pub pss_states: u32,
    /// Nejvyssi frekvence z `_PSS` (MHz), 0 = neznama.
    pub max_mhz: u32,
    /// Firmware nabizi CPPC (`_CPC`).
    pub cppc: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reply {
    Ok,
    Failed(Error),
    Status(Status),
    Thermal(Vec<ThermalZone>),
    Battery(Vec<Battery>),
    CpuPerf(Vec<CpuPerf>),
    Event(Event),
    /// Textova odpoved (balicek pro vyvojare: cesta a nahled obsahu).
    Text(String),
}

mod op {
    pub const STATUS: u32 = 1;
    pub const SHUTDOWN: u32 = 2;
    pub const REBOOT: u32 = 3;
    pub const THERMAL: u32 = 4;
    pub const BATTERY: u32 = 5;
    pub const CPU_PERF: u32 = 6;
    pub const REPORT: u32 = 7;
    pub const LOG_LEVEL: u32 = 8;
    pub const SNAPSHOT: u32 = 9;
    pub const OPEN_INSTALLER: u32 = 10;
    pub const PERMISSIONS: u32 = 11;
    pub const APPEARANCE: u32 = 12;
    pub const ACCOUNTS: u32 = 13;
    pub const SSH: u32 = 16;
    pub const SYSTEM_FILE: u32 = 14;
    /// Rezim vyvojare; cislo rezervovane i ve vydani (tam neznama zprava).
    #[allow(dead_code)]
    pub const DEV_MODE: u32 = 15;
    pub const UPDATE: u32 = 17;
    pub const APP_REVOKE: u32 = 18;
    pub const APP_LIST: u32 = 19;

    pub const R_OK: u32 = 100;
    pub const R_FAILED: u32 = 101;
    pub const R_STATUS: u32 = 102;
    pub const R_THERMAL: u32 = 103;
    pub const R_BATTERY: u32 = 104;
    pub const R_CPU_PERF: u32 = 105;
    pub const R_EVENT: u32 = 106;
    pub const R_TEXT: u32 = 107;
}

impl Request {
    pub fn encode(&self) -> Vec<u8> {
        let mut w = Writer::op(match self {
            Request::Status => op::STATUS,
            Request::Shutdown => op::SHUTDOWN,
            Request::Reboot => op::REBOOT,
            Request::Thermal => op::THERMAL,
            Request::Battery => op::BATTERY,
            Request::CpuPerf => op::CPU_PERF,
            Request::Report => op::REPORT,
            Request::LogLevel { .. } => op::LOG_LEVEL,
            Request::Snapshot => op::SNAPSHOT,
            Request::OpenInstaller => op::OPEN_INSTALLER,
            Request::Appearance { .. } => op::APPEARANCE,
            Request::Permissions { .. } => op::PERMISSIONS,
            Request::Accounts => op::ACCOUNTS,
            Request::SystemFile { .. } => op::SYSTEM_FILE,
            Request::Update { .. } => op::UPDATE,
            #[cfg(feature = "dev-mode")]
            Request::DevMode { .. } => op::DEV_MODE,
            Request::Ssh { .. } => op::SSH,
            Request::AppRevoke { .. } => op::APP_REVOKE,
            Request::AppList { .. } => op::APP_LIST,
        });
        if let Request::AppRevoke { app, what, session } = self {
            w.str(app).u8(*what).u64(*session);
        }
        if let Request::AppList { session } = self {
            w.u64(*session);
        }
        if let Request::Ssh { op, arg, password } = self {
            w.str(op).str(arg).str(password);
        }
        if let Request::LogLevel { target, level } = self {
            w.str(target).str(level);
        }
        if let Request::Appearance { system, change } = self {
            w.u8(*system as u8).str(change);
        }
        if let Request::Permissions { app, perm } = self {
            w.str(app).str(perm);
        }
        if let Request::SystemFile { op, path, data } = self {
            // Obsah az na konci (bez delky).
            w.u8(*op).str(path).bytes(data);
        }
        if let Request::Update { op } = self {
            w.str(op);
        }
        #[cfg(feature = "dev-mode")]
        if let Request::DevMode { set } = self {
            w.u8(*set);
        }
        w.finish()
    }

    pub fn decode(b: &[u8]) -> Result<Self> {
        let mut r = Reader::new(b);
        let req = match r.u32()? {
            op::STATUS => Request::Status,
            op::SHUTDOWN => Request::Shutdown,
            op::REBOOT => Request::Reboot,
            op::THERMAL => Request::Thermal,
            op::BATTERY => Request::Battery,
            op::CPU_PERF => Request::CpuPerf,
            op::REPORT => Request::Report,
            op::LOG_LEVEL => Request::LogLevel { target: r.str()?, level: r.str()? },
            op::SNAPSHOT => Request::Snapshot,
            op::OPEN_INSTALLER => Request::OpenInstaller,
            op::APPEARANCE => Request::Appearance { system: r.u8()? != 0, change: r.str()? },
            op::PERMISSIONS => Request::Permissions { app: r.str()?, perm: r.str()? },
            op::ACCOUNTS => Request::Accounts,
            op::SSH => Request::Ssh { op: r.str()?, arg: r.str()?, password: r.str()? },
            op::SYSTEM_FILE => {
                let (op, path) = (r.u8()?, r.str()?);
                // Obsah = zbytek zpravy.
                let data = r.rest().to_vec();
                if data.len() > SYSTEM_FILE_MAX {
                    return Err(Error::InvalidArgs);
                }
                Request::SystemFile { op, path, data }
            }
            op::UPDATE => {
                let op = r.str()?;
                if !UPDATE_OPS.contains(&op.as_str()) {
                    return Err(Error::InvalidArgs);
                }
                Request::Update { op }
            }
            op::APP_REVOKE => {
                let (app, what, session) = (r.str()?, r.u8()?, r.u64()?);
                if app.is_empty() || app == "*" || what == 0 || what & !revoke::ALL != 0 {
                    return Err(Error::InvalidArgs);
                }
                Request::AppRevoke { app, what, session }
            }
            op::APP_LIST => Request::AppList { session: r.u64()? },
            #[cfg(feature = "dev-mode")]
            op::DEV_MODE => Request::DevMode { set: r.u8()? },
            _ => return Err(Error::InvalidArgs),
        };
        if !r.is_empty() {
            return Err(Error::InvalidArgs);
        }
        Ok(req)
    }
}

/// `Option<u32>` jako priznak + hodnota.
fn opt(w: &mut Writer, v: Option<u32>) {
    w.u8(v.is_some() as u8).u32(v.unwrap_or(0));
}

fn read_opt(r: &mut Reader) -> Result<Option<u32>> {
    let some = r.u8()?;
    let v = r.u32()?;
    match some {
        0 => Ok(None),
        1 => Ok(Some(v)),
        _ => Err(Error::InvalidArgs),
    }
}

fn read_count(r: &mut Reader) -> Result<usize> {
    let n = r.u32()? as usize;
    if n > MAX_ITEMS {
        return Err(Error::InvalidArgs);
    }
    Ok(n)
}

impl Reply {
    pub fn encode(&self) -> Vec<u8> {
        let mut w;
        match self {
            Reply::Ok => w = Writer::op(op::R_OK),
            Reply::Failed(e) => {
                w = Writer::op(op::R_FAILED);
                w.i32(e.code() as i32);
            }
            Reply::Status(s) => {
                w = Writer::op(op::R_STATUS);
                w.u32(s.features).u8(s.fadt_revision).str(&s.oem).u32(s.thermal_zones).u32(s.batteries).u32(s.cpus);
            }
            Reply::Thermal(zones) => {
                w = Writer::op(op::R_THERMAL);
                w.u32(zones.len().min(MAX_ITEMS) as u32);
                for z in zones.iter().take(MAX_ITEMS) {
                    w.str(&z.name);
                    opt(&mut w, z.temp_dk);
                    opt(&mut w, z.critical_dk);
                    opt(&mut w, z.passive_dk);
                }
            }
            Reply::Battery(bats) => {
                w = Writer::op(op::R_BATTERY);
                w.u32(bats.len().min(MAX_ITEMS) as u32);
                for b in bats.iter().take(MAX_ITEMS) {
                    w.str(&b.name).u8(b.present as u8).u8(b.unit_mw as u8).u32(b.state);
                    opt(&mut w, b.rate);
                    opt(&mut w, b.remaining);
                    opt(&mut w, b.full);
                    opt(&mut w, b.design);
                }
            }
            Reply::CpuPerf(cpus) => {
                w = Writer::op(op::R_CPU_PERF);
                w.u32(cpus.len().min(MAX_ITEMS) as u32);
                for c in cpus.iter().take(MAX_ITEMS) {
                    w.str(&c.name).u32(c.pss_states).u32(c.max_mhz).u8(c.cppc as u8);
                }
            }
            Reply::Text(t) => {
                w = Writer::op(op::R_TEXT);
                w.str(t);
            }
            Reply::Event(e) => {
                w = Writer::op(op::R_EVENT);
                w.u32(match e {
                    Event::PowerButton => 1,
                    Event::SleepButton => 2,
                });
            }
        }
        w.finish()
    }

    pub fn decode(b: &[u8]) -> Result<Self> {
        let mut r = Reader::new(b);
        let bool8 = |r: &mut Reader| -> Result<bool> {
            match r.u8()? {
                0 => Ok(false),
                1 => Ok(true),
                _ => Err(Error::InvalidArgs),
            }
        };
        let reply = match r.u32()? {
            op::R_OK => Reply::Ok,
            op::R_FAILED => Reply::Failed(Error::from_code(r.i32()? as i64).ok_or(Error::InvalidArgs)?),
            op::R_STATUS => Reply::Status(Status {
                features: r.u32()?,
                fadt_revision: r.u8()?,
                oem: r.str()?,
                thermal_zones: r.u32()?,
                batteries: r.u32()?,
                cpus: r.u32()?,
            }),
            op::R_THERMAL => {
                let n = read_count(&mut r)?;
                let mut v = Vec::with_capacity(n);
                for _ in 0..n {
                    v.push(ThermalZone {
                        name: r.str()?,
                        temp_dk: read_opt(&mut r)?,
                        critical_dk: read_opt(&mut r)?,
                        passive_dk: read_opt(&mut r)?,
                    });
                }
                Reply::Thermal(v)
            }
            op::R_BATTERY => {
                let n = read_count(&mut r)?;
                let mut v = Vec::with_capacity(n);
                for _ in 0..n {
                    v.push(Battery {
                        name: r.str()?,
                        present: bool8(&mut r)?,
                        unit_mw: bool8(&mut r)?,
                        state: r.u32()?,
                        rate: read_opt(&mut r)?,
                        remaining: read_opt(&mut r)?,
                        full: read_opt(&mut r)?,
                        design: read_opt(&mut r)?,
                    });
                }
                Reply::Battery(v)
            }
            op::R_CPU_PERF => {
                let n = read_count(&mut r)?;
                let mut v = Vec::with_capacity(n);
                for _ in 0..n {
                    v.push(CpuPerf { name: r.str()?, pss_states: r.u32()?, max_mhz: r.u32()?, cppc: bool8(&mut r)? });
                }
                Reply::CpuPerf(v)
            }
            op::R_TEXT => Reply::Text(r.str()?),
            op::R_EVENT => Reply::Event(match r.u32()? {
                1 => Event::PowerButton,
                2 => Event::SleepButton,
                _ => return Err(Error::InvalidArgs),
            }),
            _ => return Err(Error::InvalidArgs),
        };
        if !r.is_empty() {
            return Err(Error::InvalidArgs);
        }
        Ok(reply)
    }
}

/// Teplota v desetinach K jako text ve stupnich Celsia ("25.0 C").
pub fn celsius_text(dk: u32) -> String {
    let c10 = dk as i64 - 2732;
    let sign = if c10 < 0 { "-" } else { "" };
    let a = c10.unsigned_abs();
    alloc::format!("{sign}{}.{} C", a / 10, a % 10)
}
