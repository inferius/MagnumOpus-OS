//! Ukony spravy pro cely pocitac (`ELEVATE`) a jejich parametry.
//!
//! Ukon potvrdi clovek s roli spravy v duveryhodnem dialogu kompozitoru.
//! Ukony uctu (1-4) provede rovnou sluzba uctu; ostatni (ovladace,
//! aktualizace, disky, firewall, cas) dostanou **grant**: token jen na tento
//! ukon s temito parametry, plati [`GRANT_TTL_SECS`] a jen jednou. Sluzba
//! ukonu ho overi a spotrebuje operaci `CHECK_GRANT` na kanalu `grants`.

use alloc::string::String;
use alloc::vec::Vec;

use wire::{Reader, Writer};

use crate::{Error, Result, Secret, get_secret, put_secret};

/// Kody ukonu.
pub mod action {
    pub const ACCOUNT_CREATE: u32 = 1;
    pub const ACCOUNT_DELETE: u32 = 2;
    pub const ACCOUNT_RESET_PASSWORD: u32 = 3;
    pub const ROLE_SET: u32 = 4;
    /// Prvni ukon jine sluzby (do [`LAST`]).
    pub const FIRST_SERVICE: u32 = 5;
    /// Systemova volba vzhledu (prihlasovaci obrazovka): parametry = text
    /// volby (`theme::Pref::to_words`, napr. `tmavy ne ne`). Sluzba ukonu
    /// je init (prikaz `vzhled --system`).
    pub const APPEARANCE_SYSTEM: u32 = 5;
    /// Zmena systemoveho souboru v `/system` (parametry
    /// [`super::SystemFile`]). Sluzba ukonu je init (prikaz shellu
    /// `system`); `/system/accounts` nejde nikdy.
    pub const SYSTEM_FILE: u32 = 6;
    /// Vzdaleny pristup SSH pro cely pocitac: parametry = `enable <otisk
    /// klice hostitele>` nebo `disable`. Sluzba ukonu je init (prikaz
    /// `sshd enable` / `sshd disable`).
    pub const SSHD: u32 = 7;
    /// Aktualizace systemu (parametry [`super::SystemUpdate`]): nainstalovat
    /// overenou verzi do neaktivniho slotu, nebo navrat na druhy slot.
    /// Sluzba ukonu je `updated` (prikaz `update`, `docs/cs/aktualizace.md`).
    pub const SYSTEM_UPDATE: u32 = 8;
    /// Systemovy klic sluzby nastaveni (parametry
    /// [`super::SystemSetting`]: klic, hodnota a lidsky popis). Sluzba ukonu
    /// je init (`user/init/src/settings/`); ktere klice smi touto cestou,
    /// je pevne ve sluzbe, grant plati jen pro presne tento klic a hodnotu.
    pub const SYSTEM_SETTING: u32 = 9;
    /// Tvrde odvolani aplikace v cizi relaci nebo systemove aplikace
    /// (parametry [`super::AppRevoke`]). Sluzba ukonu je init (prikaz
    /// `app revoke`, Nastaveni; `docs/cs/odvolani.md`). Ve vlastni relaci
    /// uzivatel odvolava bez ukonu spravy.
    pub const APP_REVOKE: u32 = 10;
    pub const LAST: u32 = 15;
}

/// Jak dlouho plati grant (s).
pub const GRANT_TTL_SECS: i64 = 60;
/// Rezim spravy (volba v dialogu): s.
pub const ADMIN_MODE_SECS: i64 = 300;
/// Delka tokenu grantu.
pub const TOKEN_LEN: usize = 16;

/// Parametry ukonu uctu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Params {
    AccountCreate { name: String, display: String, password: Secret, admin: bool },
    AccountDelete { uid: u64 },
    ResetPassword { uid: u64, password: Secret },
    RoleSet { uid: u64, on: bool },
}

impl Params {
    pub fn action(&self) -> u32 {
        match self {
            Params::AccountCreate { .. } => action::ACCOUNT_CREATE,
            Params::AccountDelete { .. } => action::ACCOUNT_DELETE,
            Params::ResetPassword { .. } => action::ACCOUNT_RESET_PASSWORD,
            Params::RoleSet { .. } => action::ROLE_SET,
        }
    }

    pub fn encode(&self) -> Vec<u8> {
        let mut w = Writer::new();
        match self {
            Params::AccountCreate { name, display, password, admin } => {
                w.str(name).str(display);
                put_secret(&mut w, password);
                w.u8(*admin as u8);
            }
            Params::AccountDelete { uid } => {
                w.u64(*uid);
            }
            Params::ResetPassword { uid, password } => {
                w.u64(*uid);
                put_secret(&mut w, password);
            }
            Params::RoleSet { uid, on } => {
                w.u64(*uid).u8(*on as u8);
            }
        }
        w.finish()
    }

    /// Parametry ukonu uctu; `NOT_SUPPORTED` = ukon jine sluzby.
    pub fn decode(action: u32, b: &[u8]) -> Result<Self> {
        let mut r = Reader::new(b);
        let p = match action {
            action::ACCOUNT_CREATE => Params::AccountCreate {
                name: r.str()?,
                display: r.str()?,
                password: get_secret(&mut r)?,
                admin: r.u8()? != 0,
            },
            action::ACCOUNT_DELETE => Params::AccountDelete { uid: r.u64()? },
            action::ACCOUNT_RESET_PASSWORD => Params::ResetPassword { uid: r.u64()?, password: get_secret(&mut r)? },
            action::ROLE_SET => Params::RoleSet { uid: r.u64()?, on: r.u8()? != 0 },
            a if (action::FIRST_SERVICE..=action::LAST).contains(&a) => return Err(Error::NotSupported),
            _ => return Err(Error::InvalidArgs),
        };
        if !r.is_empty() {
            return Err(Error::InvalidArgs);
        }
        Ok(p)
    }
}

/// Operace ukonu [`action::SYSTEM_FILE`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileOp {
    /// Zapsat soubor (zalozit nebo prepsat cely obsah).
    Write,
    /// Smazat soubor nebo prazdnou slozku.
    Remove,
    /// Zalozit slozku.
    Mkdir,
}

impl FileOp {
    pub fn to_u8(self) -> u8 {
        match self {
            FileOp::Write => 1,
            FileOp::Remove => 2,
            FileOp::Mkdir => 3,
        }
    }

    pub fn from_u8(v: u8) -> Result<Self> {
        match v {
            1 => Ok(FileOp::Write),
            2 => Ok(FileOp::Remove),
            3 => Ok(FileOp::Mkdir),
            _ => Err(Error::InvalidArgs),
        }
    }
}

/// Parametry ukonu [`action::SYSTEM_FILE`]: operace, cesta a u zapisu
/// delka a otisk obsahu (XXH3-128, spocita sluzba ukonu z dat, ktera
/// zapise). Grant tak plati jen pro tento obsah; dialog ukaze cestu
/// a velikost.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SystemFile {
    pub op: FileOp,
    pub path: String,
    pub len: u64,
    pub hash: u128,
}

impl SystemFile {
    pub fn encode(&self) -> Vec<u8> {
        let mut w = Writer::new();
        w.u8(self.op.to_u8()).str(&self.path).u64(self.len).u64(self.hash as u64).u64((self.hash >> 64) as u64);
        w.finish()
    }

    pub fn decode(b: &[u8]) -> Result<Self> {
        let mut r = Reader::new(b);
        let op = FileOp::from_u8(r.u8()?)?;
        let path = r.str()?;
        let len = r.u64()?;
        let hash = r.u64()? as u128 | (r.u64()? as u128) << 64;
        if !r.is_empty() {
            return Err(Error::InvalidArgs);
        }
        system_path(&path)?;
        Ok(Self { op, path, len, hash })
    }
}

/// Parametry ukonu [`action::SYSTEM_SETTING`]: klic a hodnota v textovem
/// tvaru sluzby (`keyboard.layout`, `cz`) a popis pro cloveka, ktery ukaze
/// dialog (`Rozlozeni klavesnice: Ceska (QWERTZ)`). Popis sestavi sluzba
/// z pevneho seznamu klicu; grant se overuje na cele parametry, takze
/// plati jen pro tento klic, hodnotu i popis.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SystemSetting {
    pub key: String,
    pub value: String,
    pub text: String,
}

/// Limity [`SystemSetting`] (bajty).
pub const SETTING_KEY_MAX: usize = 64;
pub const SETTING_VALUE_MAX: usize = 256;
pub const SETTING_TEXT_MAX: usize = 400;

impl SystemSetting {
    pub fn encode(&self) -> Vec<u8> {
        let mut w = Writer::new();
        w.str(&self.key).str(&self.value).str(&self.text);
        w.finish()
    }

    pub fn decode(b: &[u8]) -> Result<Self> {
        let mut r = Reader::new(b);
        let (key, value, text) = (r.str()?, r.str()?, r.str()?);
        if !r.is_empty() || key.is_empty() || key.len() > SETTING_KEY_MAX || value.len() > SETTING_VALUE_MAX || text.len() > SETTING_TEXT_MAX {
            return Err(Error::InvalidArgs);
        }
        // Do dialogu jen jeden radek textu (zadne ridici znaky).
        if text.chars().chain(value.chars()).chain(key.chars()).any(char::is_control) {
            return Err(Error::InvalidArgs);
        }
        Ok(Self { key, value, text })
    }
}

/// Parametry ukonu [`action::APP_REVOKE`]: co se odebira komu. Dialog
/// ukaze jmeno aplikace, uzivatele relace a co se odebira.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppRevoke {
    /// Identita z manifestu.
    pub app: String,
    /// Jmeno aplikace pro cloveka.
    pub app_name: String,
    /// Relace (0 = ve vsech relacich).
    pub session: u64,
    /// Jmeno uzivatele relace (prazdne = vsichni).
    pub owner: String,
    /// Bity `1` sit, `2` okna, `4` zvuk.
    pub what: u8,
}

impl AppRevoke {
    pub fn encode(&self) -> Vec<u8> {
        let mut w = Writer::new();
        w.str(&self.app).str(&self.app_name).u64(self.session).str(&self.owner).u8(self.what);
        w.finish()
    }

    pub fn decode(b: &[u8]) -> Result<Self> {
        let mut r = Reader::new(b);
        let a = Self { app: r.str()?, app_name: r.str()?, session: r.u64()?, owner: r.str()?, what: r.u8()? };
        if !r.is_empty() || a.app.is_empty() || a.what == 0 || a.what & !7 != 0 {
            return Err(Error::InvalidArgs);
        }
        Ok(a)
    }

    /// Co se odebira, cesky (dialog, hlaseni).
    pub fn what_text(&self) -> String {
        let mut v = Vec::new();
        if self.what & 1 != 0 {
            v.push("síť");
        }
        if self.what & 2 != 0 {
            v.push("okna");
        }
        if self.what & 4 != 0 {
            v.push("zvuk");
        }
        v.join(", ")
    }
}

/// Parametry ukonu [`action::SYSTEM_UPDATE`]. Grant plati jen pro tento
/// manifest (SHA-256 jeho bajtu); dialog ukaze verzi, stitek a velikost.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SystemUpdate {
    Install { version: u64, label: String, size: u64, manifest_sha256: [u8; 32] },
    /// Navrat na druhy potvrzeny slot pri dalsim startu.
    Rollback { label: String },
}

impl SystemUpdate {
    pub fn encode(&self) -> Vec<u8> {
        let mut w = Writer::new();
        match self {
            SystemUpdate::Install { version, label, size, manifest_sha256 } => {
                w.u8(1).u64(*version).str(label).u64(*size).bytes(manifest_sha256);
            }
            SystemUpdate::Rollback { label } => {
                w.u8(2).str(label);
            }
        }
        w.finish()
    }

    pub fn decode(b: &[u8]) -> Result<Self> {
        let mut r = Reader::new(b);
        let u = match r.u8()? {
            1 => {
                let (version, label, size) = (r.u64()?, r.str()?, r.u64()?);
                let manifest_sha256: [u8; 32] = r.take(32)?.try_into().map_err(|_| Error::InvalidArgs)?;
                SystemUpdate::Install { version, label, size, manifest_sha256 }
            }
            2 => SystemUpdate::Rollback { label: r.str()? },
            _ => return Err(Error::InvalidArgs),
        };
        if !r.is_empty() {
            return Err(Error::InvalidArgs);
        }
        Ok(u)
    }
}

/// Kontrola cesty ukonu [`action::SYSTEM_FILE`]: absolutni cesta pod
/// `/system/` bez prazdnych slozek, `.` a `..`. `ACCESS_DENIED` =
/// `/system/accounts` (databaze uctu: hashe hesel, klic zarizeni), ten
/// nezmeni ani role spravy; `INVALID_ARGS` = spatny tvar.
pub fn system_path(path: &str) -> Result<()> {
    let rest = path.strip_prefix("/system/").ok_or(Error::InvalidArgs)?;
    if rest.is_empty() || path.len() > 1024 {
        return Err(Error::InvalidArgs);
    }
    let mut parts = rest.split('/');
    if parts.clone().any(|p| p.is_empty() || p == "." || p == "..") {
        return Err(Error::InvalidArgs);
    }
    if parts.next() == Some("accounts") {
        return Err(Error::AccessDenied);
    }
    Ok(())
}

/// `CHECK_GRANT` (kanal `grants`): token, ukon, parametry.
pub fn encode_check(token: &[u8], action: u32, params: &[u8]) -> Vec<u8> {
    let mut w = Writer::op(crate::op::CHECK_GRANT);
    crate::put_blob(&mut w, token);
    w.u32(action);
    crate::put_blob(&mut w, params);
    w.finish()
}

pub fn decode_check(b: &[u8]) -> Result<(Vec<u8>, u32, Vec<u8>)> {
    let mut r = Reader::new(b);
    if r.u32()? != crate::op::CHECK_GRANT {
        return Err(Error::NotSupported);
    }
    let t = crate::get_blob(&mut r)?;
    let a = r.u32()?;
    let p = crate::get_blob(&mut r)?;
    if !r.is_empty() || t.len() != TOKEN_LEN {
        return Err(Error::InvalidArgs);
    }
    Ok((t, a, p))
}
