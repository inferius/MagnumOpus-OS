//! Ukon spravy `SYSTEM_SETTING` (9) pro systemove klice sluzby nastaveni:
//! dialog za relaci kanalu (clovek s roli spravy potvrdi), pak init overi
//! a spotrebuje grant na kanalu `grants` sluzby uctu. Grant se overuje na
//! cele parametry (klic, hodnota a popis), takze plati jen pro presne to,
//! co sluzba hned potom zapise. Ktere klice smi touto cestou, urcuje
//! seznam klicu sluzby (`keys.rs`), ne volajici.

use alloc::string::String;
use alloc::vec::Vec;
use core::time::Duration;

use accountproto::client::SelfService;
use accountproto::elevate::{SystemSetting, action, encode_check};
use libos::{Error, time};
use settingsproto::{Failure, SettingsError};

/// Pozada o ukon spravy za relaci `session`; `Ok` = grant overeny
/// a spotrebovany. Odmitnuti v dialogu (nebo relace bez prava zadat) =
/// `refused`, jine chyby jsou selhani sluzby.
pub fn system_setting(session: u64, key: &str, value: &str, text: &str) -> Result<(), Failure> {
    let params = SystemSetting { key: String::from(key), value: String::from(value), text: String::from(text) }.encode();
    let own = crate::session::take_self(session).ok_or(Error::BadState)?;
    let me = SelfService(own);
    let r = me.elevate(action::SYSTEM_SETTING, params.clone());
    crate::session::put_self(session, me.0);
    let token = r.map_err(|e| match e {
        Error::AccessDenied | Error::Canceled => Failure::Settings(SettingsError::Refused),
        e => Failure::System(e),
    })?;
    let grants = crate::accounts::channel("grants")?;
    grants.write(&encode_check(&token, action::SYSTEM_SETTING, &params), Vec::new())?;
    let m = grants.read(Some(time::deadline_after(Duration::from_secs(5))))?;
    accountproto::parse_reply(&m.data)?;
    Ok(())
}
