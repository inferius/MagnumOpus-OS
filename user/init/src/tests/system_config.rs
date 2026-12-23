//! `system.toml` jako jediny zdroj pravdy nastaveni systemu (sada
//! `supervisor`, vedle pasma z konfigurace).
//!
//! - Chybi-li soubor, init ho pri startu (tady `apply_settings`) zapise
//!   s vychozimi hodnotami a Nastaveni (sluzba nastaveni) i sluzba vstupu
//!   hlasi stejne rozlozeni (`keymap::LayoutId::DEFAULT`).
//! - Existujici soubor (vlastni i poskozeny) zustane bajt po bajtu stejny;
//!   plati z nej, co jde rozebrat.
//!
//! Na konci soubor, init i `inputd` zpet jako pred testem.

use alloc::string::String;
use alloc::vec::Vec;

use fsproto::FsClient;
use installplan::config::{self, Settings};
use libos::Startup;
use settingsproto::{FromClient, FromService, Value};

use super::settings_service::{expect, send};
use super::{TestResult, devices, fail};
use crate::{check, check_eq};

const SESSION: u64 = 0x5e_7703;
const UID: u64 = 1_000_323;

fn read(fs: &FsClient) -> Option<Vec<u8>> {
    crate::certs::load(fs, config::PATH).ok().flatten().map(|(d, _)| d)
}

fn write(fs: &FsClient, data: &[u8]) -> TestResult {
    let _ = fs.remove(config::PATH);
    fs.create(config::PATH, fsproto::kind::FILE).map_err(|e| fail("system.toml", e))?;
    fs.write(config::PATH, 0, data).map_err(|e| fail("zapis system.toml", e)).map(|_| ())
}

/// Rozlozeni podle Nastaveni (klic `keyboard.layout` pres sluzbu) a podle
/// `inputd` (stav sluzby).
fn reported() -> Result<(String, String), String> {
    let ch = crate::settings::connect_test(SESSION, UID).map_err(|e| fail("kanal nastaveni", e))?;
    send(&ch, FromClient::Get { key: String::from("keyboard.layout") })?;
    let settings = match expect(&ch, "get keyboard.layout")? {
        FromService::Value { value: Value::Choice { v } } => v,
        other => return Err(alloc::format!("get keyboard.layout: {other:?}")),
    };
    let d = devices().ok_or("zarizeni")?;
    let input = d.input.as_ref().ok_or("sluzba vstupu nebezi")?;
    let st = input.status().map_err(|e| fail("stav inputd", e))?;
    Ok((settings, String::from(st.layout_name())))
}

/// Spusti `f` a pak vrati soubor, init i `inputd` do stavu pred testem.
fn keep_state(f: impl FnOnce(&FsClient) -> TestResult) -> TestResult {
    let d = devices().ok_or("zarizeni")?;
    let fs = d.fs.as_ref().ok_or("sluzba fsd nebezi")?;
    let old = read(fs);
    let r = f(fs);
    match &old {
        Some(data) => {
            let _ = write(fs, data);
        }
        None => {
            let _ = fs.remove(config::PATH);
        }
    }
    crate::install::apply_settings(d);
    r
}

pub fn created_when_missing(_: &Startup) -> TestResult {
    let d = devices().ok_or("zarizeni")?;
    keep_state(|fs| {
        // Nejdriv jine rozlozeni v inputd: vychozi musi prijit od initu.
        write(fs, b"klavesnice = [\"us\"]\n")?;
        crate::install::apply_settings(d);
        check_eq!(reported()?.1, String::from("us"), "inputd po souboru s us");
        let _ = fs.remove(config::PATH);
        crate::install::apply_settings(d);
        let data = read(fs).ok_or("system.toml po startu bez souboru nevznikl")?;
        let s = Settings::parse(&String::from_utf8_lossy(&data));
        check!(s == Settings::default(), alloc::format!("system.toml nema vychozi hodnoty: {s:?}"));
        let want = String::from(keymap::LayoutId::DEFAULT.name());
        check_eq!(s.keyboards.first().cloned().unwrap_or_default(), want.clone(), "klavesnice v system.toml");
        let (settings, input) = reported()?;
        check_eq!(settings, want.clone(), "Nastaveni: keyboard.layout");
        check_eq!(input, want, "inputd: rozlozeni");
        Ok(())
    })
}

pub fn existing_untouched(_: &Startup) -> TestResult {
    let d = devices().ok_or("zarizeni")?;
    keep_state(|fs| {
        // Vlastni soubor (komentar, poradi, jine rozlozeni): beze zmeny.
        let own = b"# vlastni\nklavesnice = [\"us\", \"cz\"]\npasmo = \"Europe/Prague\"\n";
        write(fs, own)?;
        crate::install::apply_settings(d);
        check!(read(fs).as_deref() == Some(&own[..]), "existujici system.toml init prepsal");
        let (settings, input) = reported()?;
        check_eq!(settings, String::from("us"), "Nastaveni podle souboru");
        check_eq!(input, String::from("us"), "inputd podle souboru");
        // Poskozeny soubor: zustane, plati vychozi.
        let bad = b"\x00\xff\xfeklavesnice = [\n==\n";
        write(fs, bad)?;
        crate::install::apply_settings(d);
        check!(read(fs).as_deref() == Some(&bad[..]), "poskozeny system.toml init prepsal");
        let want = String::from(keymap::LayoutId::DEFAULT.name());
        let (settings, input) = reported()?;
        check_eq!(settings, want.clone(), "Nastaveni pri poskozenem souboru");
        check_eq!(input, want, "inputd pri poskozenem souboru");
        Ok(())
    })
}
