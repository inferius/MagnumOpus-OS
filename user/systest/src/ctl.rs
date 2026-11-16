//! Hacky do stavu initu pres testovaci kanal (`testctl::Hook`; duvody
//! v `libs/testctl`). Volaji se z testu behem sady: hlavni smycka systestu
//! tou dobou kanal necte, odpoved prijde hned po pozadavku.

use alloc::string::String;
use alloc::vec::Vec;

use libos::{Startup, time};
use testctl::{Hook, Reply, Request};

fn call(s: &Startup, h: Hook) -> Result<String, String> {
    s.bootstrap.write(&Reply::Hook(h).encode(), Vec::new()).map_err(|e| alloc::format!("testctl: {e}"))?;
    let m = s
        .bootstrap
        .read(Some(time::deadline_after(core::time::Duration::from_secs(30))))
        .map_err(|e| alloc::format!("testctl: odpoved na hacek: {e}"))?;
    match Request::decode(&m.data) {
        Some(Request::HookOk(t)) => Ok(t),
        Some(Request::HookErr(e)) => Err(alloc::format!("init odmitl hacek: {e}")),
        _ => Err(String::from("testctl: neocekavana odpoved na hacek")),
    }
}

/// Generace sluzby v supervisoru initu a jestli bezi (`None` = neni
/// v registru).
pub fn generation(s: &Startup, service: &str) -> Result<Option<(u64, bool)>, String> {
    let t = call(s, Hook::Generation(service.into()))?;
    if t == "none" {
        return Ok(None);
    }
    let (g, state) = t.split_once(' ').ok_or("testctl: generace")?;
    Ok(Some((g.parse().map_err(|_| "testctl: generace")?, state == "running")))
}

/// Zamerny pad sluzby (jen sluzby povolene initem); vrati generaci pred.
pub fn kill(s: &Startup, service: &str) -> Result<u64, String> {
    call(s, Hook::Kill(service.into()))?.parse().map_err(|_| String::from("testctl: generace po kill"))
}

/// Init prestane ridit supervisor (do [`release`]).
pub fn hold(s: &Startup) -> Result<(), String> {
    call(s, Hook::Hold).map(|_| ())
}

pub fn release(s: &Startup) -> Result<(), String> {
    call(s, Hook::Release).map(|_| ())
}
