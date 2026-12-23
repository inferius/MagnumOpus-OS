//! Klice zvuku (`audio.*`, volba uzivatele) nad odberem zmen audiod.
//!
//! Pravdu o zivem stavu drzi audiod a meni ho vic cest (lista, shell,
//! klavesy medii, sluzba nastaveni). Sluzba nastaveni proto stav jen
//! odebira (`audioproto::watch`, kanal [`WATCH`]): kazdou zmenu posle
//! klientum jako `changed`, zmenu seznamu zarizeni jako `keys_changed`,
//! a sloucene (nejdrive po [`SAVE_DELAY`]) ji ulozi uzivateli, jehoz relace
//! je na obrazovce (`/system/config/zvuk/<uid>.toml`, jen system).
//!
//! Po prihlaseni ([`session_opened`]) a po restartu audiod (novy odber)
//! posle ulozeny stav audiod. Zarizeni se ukladaji jmenem. Chybi-li
//! ulozene zarizeni, hraje vychozi a ulozena volba se neprepise ([`Hold`]):
//! vrati se, az se zarizeni objevi; prepise ji jen vyslovna jina volba
//! uzivatele.

use alloc::format;
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::time::Duration;

use audioproto::client::{DeviceEntry, Request};
use audioproto::watch::{StateEvent, is_event};
use fsproto::FsClient;
use fsproto::perm::{ACL_PROTECTED, Acl};
use libos::{Channel, Error, Result, Signals, println, time};
use settingsproto::{ChoiceOpt, Failure, KeyInfo, Kind, Scope, SettingsError, Value};

pub const VOLUME: &str = "audio.volume";
pub const MUTED: &str = "audio.muted";
pub const OUTPUT: &str = "audio.output";
pub const INPUT: &str = "audio.input";
/// Hodnota `audio.input` "vyber sam".
const AUTO: &str = "auto";
const DIR: &str = "/system/config/zvuk";
/// Slouceni zapisu (tah posuvniku hlasitosti = desitky zmen za sekundu).
const SAVE_DELAY: Duration = Duration::from_millis(500);
const REPLY: Duration = Duration::from_secs(3);

/// Ulozena volba uzivatele.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Saved {
    pub volume: u8,
    pub muted: bool,
    /// Jmeno zarizeni; prazdne = vychozi.
    pub output: String,
    /// Jmeno zarizeni pro nahravani; prazdne = automaticky.
    pub input: String,
}

/// Ulozene zarizeni, ktere ted chybi: (ulozene jmeno, co audiod zvolil
/// misto nej). Dokud se audiod drzi nahradni volby, soubor se nemeni.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Hold {
    saved: String,
    fallback: String,
}

struct Watch {
    /// Sdileny se supervisorem, ktery na nem ceka ([`wait_handles`]).
    chan: Arc<Channel>,
    /// Posledni stav od audiod (`None` = jeste neprisel).
    state: Option<StateEvent>,
    /// Uzivatel, kteremu se uklada, a ceka zapis (termin).
    dirty: Option<(u64, u64)>,
    hold_out: Option<Hold>,
    hold_in: Option<Hold>,
}

static WATCH: spin::Mutex<Option<Watch>> = spin::Mutex::new(None);

fn fs() -> Result<&'static FsClient> {
    crate::system::devices().and_then(|d| d.fs.as_ref()).ok_or(Error::NotFound)
}

fn path(uid: u64) -> String {
    format!("{DIR}/{uid}.toml")
}

impl Saved {
    fn to_text(&self) -> String {
        format!(
            "hlasitost = {}\nztlumeno = {}\nvystup = \"{}\"\nvstup = \"{}\"\n",
            self.volume,
            if self.muted { "ano" } else { "ne" },
            self.output.replace('"', ""),
            self.input.replace('"', "")
        )
    }

    /// Tolerantni cteni (CRLF, neznamy klic = vychozi u nej).
    fn parse(text: &str) -> Self {
        let mut s = Saved { volume: 100, ..Saved::default() };
        for line in text.lines() {
            let Some((k, v)) = line.split_once('=') else { continue };
            let v = v.trim().trim_matches('"');
            match k.trim() {
                "hlasitost" => s.volume = v.parse::<u8>().unwrap_or(100).min(100),
                "ztlumeno" => s.muted = v == "ano",
                "vystup" => s.output = String::from(v),
                "vstup" => s.input = String::from(v),
                _ => {}
            }
        }
        s
    }
}

/// Ulozena volba uzivatele (`None` = jeste nic neulozil).
pub fn load(uid: u64) -> Option<Saved> {
    let (data, _) = crate::certs::load(fs().ok()?, &path(uid)).ok()??;
    Some(Saved::parse(&String::from_utf8_lossy(&data)))
}

fn store(uid: u64, s: &Saved) -> Result<()> {
    let fs = fs()?;
    match fs.create(DIR, fsproto::kind::DIR) {
        Ok(()) | Err(Error::AlreadyExists) => {}
        Err(e) => return Err(e),
    }
    // Jen system (init): bez grantu, jako volba vzhledu.
    if fs.permissions(DIR)?.acl.is_none_or(|a| a.flags & ACL_PROTECTED == 0 || !a.grants.is_empty()) {
        fs.set_acl(DIR, Some(&Acl { flags: ACL_PROTECTED, grants: Vec::new() }))?;
    }
    crate::certs::store(fs, &path(uid), s.to_text().as_bytes()).map(|_| ())
}

/// (Testy) Smazat ulozenou volbu.
#[cfg(feature = "tests")]
pub fn remove(uid: u64) -> Result<()> {
    fs()?.remove(&path(uid))
}

/// (Testy) Ulozit volbu primo (napr. chybejici zarizeni).
#[cfg(feature = "tests")]
pub fn store_for_test(uid: u64, s: &Saved) -> Result<()> {
    store(uid, s)
}

/// (Testy) Zahodit cekajici zapis (uklid pred smazanim souboru).
#[cfg(feature = "tests")]
pub fn discard_pending() {
    if let Some(w) = WATCH.lock().as_mut() {
        w.dirty = None;
        w.hold_out = None;
        w.hold_in = None;
    }
}

/// Uzivatel relace na obrazovce (ukladani a obnova).
fn screen_uid() -> Option<u64> {
    #[cfg(feature = "tests")]
    if let Some(u) = *TEST_UID.lock() {
        return Some(u);
    }
    crate::session::active().and_then(crate::session::uid)
}

/// (Testy) Uzivatel "na obrazovce" bez relace v seznamu relaci.
#[cfg(feature = "tests")]
pub static TEST_UID: spin::Mutex<Option<u64>> = spin::Mutex::new(None);

/// Odber zmen: novy kanal k audiod a `WATCH` (bez cekani na odpoved).
fn subscribe() -> Option<Watch> {
    let chan = crate::audio::connect().ok()?;
    chan.write(&Request::Watch.encode(), Vec::new()).ok()?;
    Some(Watch { chan: Arc::new(chan), state: None, dirty: None, hold_out: None, hold_in: None })
}

/// Kanal odberu pro supervisor (sdileny; pripoji se, kdyz audiod bezi).
pub fn wait_handles(items: &mut Vec<(Arc<Channel>, Signals)>) {
    let mut w = WATCH.lock();
    if w.is_none() {
        *w = subscribe();
    }
    if let Some(w) = w.as_ref() {
        items.push((w.chan.clone(), Signals::READABLE | Signals::PEER_CLOSED));
    }
}

/// Termin dalsiho zapisu (supervisor se probudi).
pub fn next_wake() -> Option<u64> {
    WATCH.lock().as_ref().and_then(|w| w.dirty.map(|d| d.1))
}

/// Udalosti od audiod a sloucene ukladani (smycka supervisoru, testy).
pub fn poll() {
    let mut out: Vec<(String, Value)> = Vec::new();
    let mut keys_changed = false;
    let mut restore = None;
    {
        let mut g = WATCH.lock();
        if g.is_none() {
            *g = subscribe();
        }
        let Some(w) = g.as_mut() else { return };
        let mut closed = false;
        loop {
            match w.chan.try_read() {
                Ok(m) if is_event(&m.data) => {
                    let Ok(new) = StateEvent::decode(&m.data) else { continue };
                    let first = w.state.is_none();
                    if let Some(old) = &w.state {
                        diff(old, &new, &mut out);
                        keys_changed |= old.outputs != new.outputs || old.inputs != new.inputs;
                    }
                    w.state = Some(new);
                    if first {
                        // Novy odber (start initu nebo restart audiod):
                        // ulozeny stav uzivatele na obrazovce zpet.
                        restore = screen_uid();
                        keys_changed = true;
                    } else {
                        on_change(w);
                    }
                }
                Ok(_) => {} // odpoved na WATCH
                Err(Error::ShouldWait) => break,
                Err(_) => {
                    closed = true;
                    break;
                }
            }
        }
        if closed || libos::wait_one(w.chan.handle(), Signals::PEER_CLOSED, Some(0)).is_ok() {
            // audiod skoncil: dalsi kolo se pripoji k nove instanci.
            flush(w, true);
            *g = None;
        } else {
            flush(w, false);
        }
    }
    for (k, v) in out {
        // Zvuk je jeden pro cely pocitac: zmenu vidi vsichni odberatele.
        super::changed(None, &k, &v);
    }
    if keys_changed {
        super::keys_changed();
    }
    if let Some(uid) = restore {
        apply_saved(uid);
    }
}

/// Zmeny klicu mezi dvema stavy.
fn diff(old: &StateEvent, new: &StateEvent, out: &mut Vec<(String, Value)>) {
    if old.master != new.master {
        out.push((String::from(VOLUME), Value::Int { v: new.master as i64 }));
    }
    if old.muted != new.muted {
        out.push((String::from(MUTED), Value::bool(new.muted)));
    }
    if old.output != new.output {
        out.push((String::from(OUTPUT), Value::choice(&new.output)));
    }
    if old.input != new.input {
        out.push((String::from(INPUT), Value::choice(input_id(&new.input))));
    }
}

fn input_id(name: &str) -> &str {
    if name.is_empty() { AUTO } else { name }
}

/// Zmena stavu: ulozit uzivateli na obrazovce (sloucene), vratit zarizeni
/// z [`Hold`], kdyz se objevilo.
fn on_change(w: &mut Watch) {
    let Some(st) = w.state.clone() else { return };
    // Ulozene zarizeni se objevilo: zpet na nej (hold zustane, dokud ho
    // audiod nepotvrdi).
    for (hold, list, cur, input) in [(&w.hold_out, &st.outputs, &st.output, false), (&w.hold_in, &st.inputs, &st.input, true)] {
        if let Some(h) = hold
            && list.contains(&h.saved)
            && *cur != h.saved
        {
            let r = if input { select_input_name(&h.saved) } else { select_output_name(&h.saved) };
            if let Err(e) = r {
                println!("init: zvuk: navrat na {}: {e}", h.saved);
            }
        }
    }
    if w.hold_out.as_ref().is_some_and(|h| st.output == h.saved || st.output != h.fallback) {
        w.hold_out = None;
    }
    if w.hold_in.as_ref().is_some_and(|h| st.input == h.saved || st.input != h.fallback) {
        w.hold_in = None;
    }
    if let Some(uid) = screen_uid() {
        w.dirty = Some((uid, time::deadline_after(SAVE_DELAY)));
    }
}

/// Zapis, kdyz uplynul termin (nebo `now`).
fn flush(w: &mut Watch, now: bool) {
    let Some((uid, due)) = w.dirty else { return };
    if !now && time::now() < due {
        return;
    }
    w.dirty = None;
    let Some(st) = &w.state else { return };
    let s = Saved {
        volume: st.master,
        muted: st.muted,
        output: w.hold_out.as_ref().map_or_else(|| st.output.clone(), |h| h.saved.clone()),
        input: w.hold_in.as_ref().map_or_else(|| st.input.clone(), |h| h.saved.clone()),
    };
    if let Err(e) = store(uid, &s) {
        println!("init: zvuk: ulozeni volby uzivatele {uid}: {e}");
    }
}

/// Prihlaseni: ulozena volba uzivatele do audiod.
pub fn session_opened(uid: u64) {
    apply_saved(uid);
}

fn apply_saved(uid: u64) {
    let Some(s) = load(uid) else { return };
    let r = (|| -> Result<()> {
        call(Request::MasterVolume { percent: s.volume })?;
        call(Request::Mute { on: s.muted })?;
        Ok(())
    })();
    if let Err(e) = r {
        println!("init: zvuk: obnova hlasitosti uzivatele {uid}: {e}");
        return;
    }
    let mut g = WATCH.lock();
    let st = g.as_ref().and_then(|w| w.state.clone()).unwrap_or_default();
    let mut hold_out = None;
    let mut hold_in = None;
    if !s.output.is_empty() && s.output != st.output {
        if st.outputs.contains(&s.output) {
            let _ = select_output_name(&s.output);
        } else {
            hold_out = Some(Hold { saved: s.output.clone(), fallback: st.output.clone() });
        }
    }
    if s.input != st.input {
        if s.input.is_empty() {
            let _ = call(Request::SelectInput { index: u8::MAX });
        } else if st.inputs.contains(&s.input) {
            let _ = select_input_name(&s.input);
        } else {
            hold_in = Some(Hold { saved: s.input.clone(), fallback: st.input.clone() });
        }
    }
    if let Some(w) = g.as_mut() {
        w.hold_out = hold_out;
        w.hold_in = hold_in;
    }
    println!("init: zvuk: obnovena volba uzivatele {uid}");
}

/// Pozadavek na audiod (vlastni kanal, kratky termin).
fn call(req: Request) -> Result<Vec<u8>> {
    let ch = crate::audio::connect()?;
    ch.write(&req.encode(), Vec::new())?;
    let m = ch.read(Some(time::deadline_after(REPLY)))?;
    audioproto::decode_reply(&m.data).map(|d| d.to_vec())
}

fn devices() -> Result<Vec<DeviceEntry>> {
    DeviceEntry::decode_list(&call(Request::Devices)?)
}

fn index_of(name: &str) -> Result<u8> {
    devices()?.into_iter().find(|d| d.name == name).map(|d| d.index).ok_or(Error::NotFound)
}

fn select_output_name(name: &str) -> Result<()> {
    call(Request::Select { index: index_of(name)? }).map(|_| ())
}

fn select_input_name(name: &str) -> Result<()> {
    call(Request::SelectInput { index: index_of(name)? }).map(|_| ())
}

/// Posledni stav od audiod (`None` = zvuk nebezi nebo jeste neodpovedel).
fn state() -> Option<StateEvent> {
    WATCH.lock().as_ref().and_then(|w| w.state.clone())
}

/// Klice zvuku (jen kdyz audiod bezi; vystup a vstup jen s zarizenim).
pub fn list() -> Vec<KeyInfo> {
    let Some(st) = state() else { return Vec::new() };
    let key = |key: &str, label: &str, kind| KeyInfo { key: String::from(key), label: String::from(label), scope: Scope::User, writable: true, kind };
    let mut v = alloc::vec![key(VOLUME, "Hlavní hlasitost", Kind::Int { min: 0, max: 100, step: 1 }), key(MUTED, "Ztlumit", Kind::Bool {})];
    if !st.outputs.is_empty() {
        let options = st.outputs.iter().take(settingsproto::MAX_CHOICES as usize).map(|d| ChoiceOpt::new(d, d)).collect();
        v.push(key(OUTPUT, "Výstup", Kind::Choice { options }));
    }
    if !st.inputs.is_empty() {
        let mut options = alloc::vec![ChoiceOpt::new(AUTO, "Automaticky")];
        options.extend(st.inputs.iter().take(settingsproto::MAX_CHOICES as usize - 1).map(|d| ChoiceOpt::new(d, d)));
        v.push(key(INPUT, "Vstup", Kind::Choice { options }));
    }
    v
}

pub fn get(key: &str) -> Option<Result<Value, Failure>> {
    if !key.starts_with("audio.") {
        return None;
    }
    let Some(st) = state() else { return Some(Err(SettingsError::UnknownKey.into())) };
    Some(match key {
        VOLUME => Ok(Value::Int { v: st.master as i64 }),
        MUTED => Ok(Value::bool(st.muted)),
        OUTPUT => Ok(Value::choice(&st.output)),
        INPUT => Ok(Value::choice(input_id(&st.input))),
        _ => Err(SettingsError::UnknownKey.into()),
    })
}

/// Zmena (klic uz prosel `keys::check`): prikaz audiod. Ulozeni a `changed`
/// prijdou z odberu jako u kazde jine zmeny.
pub fn set(key: &str, value: &Value) -> Result<Value, Failure> {
    let r = match (key, value) {
        (VOLUME, Value::Int { v }) => call(Request::MasterVolume { percent: (*v).clamp(0, 100) as u8 }),
        (MUTED, Value::Bool { v }) => call(Request::Mute { on: *v }),
        (OUTPUT, Value::Choice { v }) => {
            // Vyslovna volba: ceka-li ulozene zarizeni, uz neplati.
            if let Some(w) = WATCH.lock().as_mut() {
                w.hold_out = None;
            }
            select_output_name(v).map(|_| Vec::new())
        }
        (INPUT, Value::Choice { v }) => {
            if let Some(w) = WATCH.lock().as_mut() {
                w.hold_in = None;
            }
            if v == AUTO { call(Request::SelectInput { index: u8::MAX }) } else { select_input_name(v).map(|_| Vec::new()) }
        }
        _ => return Err(SettingsError::BadValue.into()),
    };
    r.map_err(|e| match e {
        Error::NotFound | Error::InvalidArgs => Failure::Settings(SettingsError::BadValue),
        e => Failure::System(e),
    })?;
    Ok(value.clone())
}
