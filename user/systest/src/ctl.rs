//! Hacky do stavu initu pres testovaci kanal (`libs/testctl/testctl.idl`,
//! duvody v komentarich `.idl`). Volaji se z testu behem sady: hlavni
//! smycka systestu tou dobou kanal necte, odpoved prijde hned po pozadavku.

use alloc::string::String;

use libos::{Channel, Handle, Startup, time};
use testctl::{FromInit, FromSystest, VERSION};

fn call(s: &Startup, h: FromSystest) -> Result<FromInit<Handle>, String> {
    let (d, hs) = h.encode::<Handle>(VERSION).map_err(|e| alloc::format!("testctl: {e}"))?;
    s.bootstrap.write(&d, hs).map_err(|e| alloc::format!("testctl: {e}"))?;
    let m = s
        .bootstrap
        .read(Some(time::deadline_after(core::time::Duration::from_secs(30))))
        .map_err(|e| alloc::format!("testctl: odpoved na hacek: {e}"))?;
    let check = |h: &Handle, kind: u32, rights: u32| libos::sys::handle_matches(h.raw(), kind, rights);
    match FromInit::decode(&m.data, m.handles, VERSION, &check) {
        Ok(FromInit::ErrorMessage { code }) => Err(alloc::format!("init odmitl hacek: {}", libos::Error::from_code(i64::from(code)).map_or(String::from("?"), |e| String::from(e.name())))),
        Ok(r) => Ok(r),
        Err(e) => Err(alloc::format!("testctl: neplatna odpoved: {e}")),
    }
}

/// Generace sluzby v supervisoru initu a jestli bezi (`None` = neni
/// v registru).
pub fn generation(s: &Startup, service: &str) -> Result<Option<(u64, bool)>, String> {
    match call(s, FromSystest::Generation { service: service.into() })? {
        FromInit::GenerationOk { state } => Ok(state.map(|st| (st.generation, st.running))),
        _ => Err(String::from("testctl: neocekavana odpoved")),
    }
}

/// Zamerny pad sluzby (jen sluzby povolene initem); vrati generaci pred.
pub fn kill(s: &Startup, service: &str) -> Result<u64, String> {
    match call(s, FromSystest::Kill { service: service.into() })? {
        FromInit::KillOk { generation } => Ok(generation),
        _ => Err(String::from("testctl: neocekavana odpoved")),
    }
}

/// Init prestane ridit supervisor (do [`release`]).
pub fn hold(s: &Startup) -> Result<(), String> {
    match call(s, FromSystest::Hold {})? {
        FromInit::HoldOk {} => Ok(()),
        _ => Err(String::from("testctl: neocekavana odpoved")),
    }
}

pub fn release(s: &Startup) -> Result<(), String> {
    match call(s, FromSystest::Release {})? {
        FromInit::ReleaseOk {} => Ok(()),
        _ => Err(String::from("testctl: neocekavana odpoved")),
    }
}

/// Novy klientsky kanal launchd (kazdy program testu vlastni).
pub fn launch(s: &Startup) -> Result<Channel, String> {
    match call(s, FromSystest::Launch {})? {
        FromInit::LaunchOk { client } => Ok(Channel::from_handle(client)),
        _ => Err(String::from("testctl: neocekavana odpoved")),
    }
}
