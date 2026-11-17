//! Sluzba nastaveni (protokol `libs/settingsproto/settingsproto.idl`,
//! popis `docs/cs/nastaveni.md`): tenka vrstva nad moduly initu, ktere
//! nastaveni drzi (vzhled `appearance.rs`, ...). Klienti jsou aplikace
//! Nastaveni a shell relace; jine aplikace kanal nedostanou.
//!
//! - Kanal patri relaci (`connect`): uzivatelske klice plati pro jejiho
//!   uzivatele, systemove jdou vzdy pres ukon spravy za tuto relaci
//!   (`ELEVATE`, systemovy dialog) ve vlakne.
//! - **Odpovedi v poradi pozadavku** (ramovani `legacy tagged` nema cisla
//!   pozadavku). Dokud ceka systemovy `set` na dialog, dalsi pozadavky
//!   klienta cekaji v jeho fronte (`Client::queue`); jini klienti bezi dal.
//!   Vlakno po odpovedi ohlasi konec cislem klienta na kanal `DONE`, na
//!   ktery ceka supervisor.
//! - Opravneni, druh hodnoty a jen-pro-cteni vynucuje sluzba (`keys.rs`),
//!   ne klient. `set` vraci skutecne ulozenou hodnotu.
//! - `watch`: zmeny klicu ([`changed`]) dostanou vsichni odberatele
//!   uzivatele (systemove klice vsichni), at zmenu udelal kdokoli (lista,
//!   shell, jine okno).

pub mod audio;
mod elevate;
mod keyboard;
mod keys;
mod storage;
#[cfg(feature = "tests")]
pub mod testkey;

use alloc::collections::VecDeque;
use alloc::string::String;
use alloc::vec::Vec;

use libos::{Channel, Error, Handle, Result, Signals, println};
use settingsproto::{Failure, FromClient, FromService, Value};

pub use keys::{appearance_changed, list};

/// Klient sluzby (kanal relace).
struct Client {
    id: u64,
    session: u64,
    uid: u64,
    /// Vzdalena relace (SSH): jen uzivatelske klice vzhledu ([`remote_allows`]).
    remote: bool,
    mine: Channel,
    watching: bool,
    /// Systemovy `set` ceka na dialog: dalsi pozadavky jen do fronty.
    busy: bool,
    /// Prectene, dosud nezpracovane pozadavky (v poradi).
    queue: VecDeque<Result<FromClient>>,
}

static CLIENTS: spin::Mutex<Vec<Client>> = spin::Mutex::new(Vec::new());
static NEXT_ID: spin::Mutex<u64> = spin::Mutex::new(1);
/// Kanal "vlakno ukonu spravy skoncilo" (tx, rx); zprava = cislo klienta.
static DONE: spin::Mutex<Option<(Channel, Channel)>> = spin::Mutex::new(None);

/// Nejvic klientu na relaci (aplikace Nastaveni a shell s rezervou).
const MAX_PER_SESSION: usize = 8;
/// Nejvic cekajicich pozadavku klienta za systemovym `set`; vic = klient
/// nedodrzuje protokol (ceka na odpoved), kanal se zavre.
const MAX_QUEUE: usize = 32;
/// Stranka `list` (limit `MAX_PAGE` v .idl).
const PAGE: usize = settingsproto::MAX_PAGE as usize;

fn add(session: u64, uid: u64, mine: Channel, remote: bool) {
    let id = {
        let mut n = NEXT_ID.lock();
        *n += 1;
        *n
    };
    CLIENTS.lock().push(Client { id, session, uid, remote, mine, watching: false, busy: false, queue: VecDeque::new() });
}

/// Smi vzdalena relace (SSH) klic? Jen uzivatelske klice vzhledu: zvuk meni
/// fyzicky pocitac, systemove klice chteji ukon spravy (vzdalena relace ho
/// nema), ukony (odpojit medium) jen mistni relace. `list` vzdalene relaci
/// vrati jen tyto klice, ostatni se chovaji jako neznamy klic.
fn remote_allows(key: &str) -> bool {
    key.starts_with("appearance.") && !key.starts_with("appearance.system.")
}

/// Smi klient klic?
fn allows(remote: bool, key: &str) -> bool {
    !remote || remote_allows(key)
}

/// Novy kanal sluzby pro relaci `session` (konec pro klienta): mistni
/// relace (plocha, shell) vse podle opravneni klicu, vzdalena relace (SSH)
/// jen [`remote_allows`].
pub fn connect(session: u64) -> Result<Channel> {
    let (uid, remote) = match crate::session::uid(session) {
        Some(u) => (u, false),
        None => (crate::remote::uid(session).ok_or(Error::NotFound)?, true),
    };
    {
        let mut c = CLIENTS.lock();
        c.retain(|x| !closed(&x.mine));
        if c.iter().filter(|x| x.session == session).count() >= MAX_PER_SESSION {
            return Err(Error::NoResources);
        }
    }
    let (mine, theirs) = Channel::create()?;
    add(session, uid, mine, remote);
    Ok(theirs)
}

/// (Testy) Kanal jako pro vzdalenou relaci (SSH).
#[cfg(feature = "tests")]
pub fn connect_test_remote(session: u64, uid: u64) -> Result<Channel> {
    let (mine, theirs) = Channel::create()?;
    add(session, uid, mine, true);
    Ok(theirs)
}

/// (Testy) Kanal sluzby pro testovaci relaci `session` uzivatele `uid`
/// (relace neni v seznamu relaci initu).
#[cfg(feature = "tests")]
pub fn connect_test(session: u64, uid: u64) -> Result<Channel> {
    let (mine, theirs) = Channel::create()?;
    add(session, uid, mine, false);
    TEST_SESSIONS.lock().push(session);
    Ok(theirs)
}

/// (Testy) Relace z `connect_test` (plati jako mistni relace s plochou).
#[cfg(feature = "tests")]
static TEST_SESSIONS: spin::Mutex<Vec<u64>> = spin::Mutex::new(Vec::new());

#[cfg(feature = "tests")]
pub fn is_test_session(session: u64) -> bool {
    TEST_SESSIONS.lock().contains(&session)
}


/// Konec relace: jeji kanaly pryc.
pub fn close_session(session: u64) {
    CLIENTS.lock().retain(|c| c.session != session);
    #[cfg(feature = "tests")]
    TEST_SESSIONS.lock().retain(|s| *s != session);
}

/// Prihlaseni (plocha relace): ulozena volba zvuku uzivatele do audiod.
pub fn session_opened(uid: u64) {
    audio::session_opened(uid);
}

/// Termin, kdy ma supervisor sluzbu probudit (sloucene ukladani zvuku,
/// odlozene `keys_changed`).
pub fn next_wake() -> Option<u64> {
    [audio::next_wake(), *LATER.lock()].into_iter().flatten().min()
}

/// Odlozene `keys_changed` (termin).
static LATER: spin::Mutex<Option<u64>> = spin::Mutex::new(None);

/// Nove medium predane fsd: klienti si ukony nactou hned a jeste jednou po
/// kratke lhute. fsd medium ohlasi pripravene az po odpovedi procesu media
/// (udalost od fsd zatim neni), prvni dotaz ho tak muze minout.
pub fn media_added() {
    keys_changed();
    *LATER.lock() = Some(libos::time::deadline_after(MEDIA_RECHECK));
}

/// Lhuta druheho dotazu po pripojeni media.
const MEDIA_RECHECK: core::time::Duration = core::time::Duration::from_millis(1500);

/// Konec kanalu `DONE` pro vlakno (tx) nebo supervisor (rx).
fn done_end(rx: bool) -> Option<Channel> {
    let mut d = DONE.lock();
    if d.is_none() {
        *d = Channel::create().ok();
    }
    let (tx, r) = d.as_ref()?;
    let h = if rx { r } else { tx }.handle().duplicate(None).ok()?;
    Some(Channel::from_handle(h))
}

/// Handly, na ktere ma supervisor cekat.
pub fn wait_handles(items: &mut Vec<(Handle, Signals)>) {
    let rd = Signals::READABLE | Signals::PEER_CLOSED;
    for c in CLIENTS.lock().iter() {
        if let Ok(h) = c.mine.handle().duplicate(None) {
            items.push((h, rd));
        }
    }
    if let Some(rx) = done_end(true) {
        items.push((rx.into_handle(), Signals::READABLE));
    }
    audio::wait_handles(items);
}

/// Druha strana kanalu skoncila?
fn closed(ch: &Channel) -> bool {
    libos::wait_one(ch.handle(), Signals::PEER_CLOSED, Some(0)).is_ok()
}

fn send(ch: &Channel, m: FromService) {
    match m.to_bytes() {
        Ok(data) => {
            let _ = ch.write(&data, Vec::new());
        }
        Err(e) => println!("init: nastaveni: odpoved nejde zakodovat: {e}"),
    }
}

fn reply<T>(ch: &Channel, r: core::result::Result<T, Failure>, ok: impl FnOnce(T) -> FromService) {
    send(ch, r.map_or_else(FromService::error, ok));
}

/// Jeden pozadavek k obsluze bez zamku klientu.
struct Work {
    id: u64,
    session: u64,
    uid: u64,
    remote: bool,
    ch: Channel,
    req: Result<FromClient>,
}

/// Pozadavky klientu (smycka supervisoru, v testech test).
pub fn poll() {
    // Stav zvuku (odber audiod) driv nez pozadavky: `get` vidi novy stav.
    audio::poll();
    let due = LATER.lock().is_some_and(|t| libos::time::now() >= t);
    if due {
        *LATER.lock() = None;
        keys_changed();
    }
    // Vlakna ukonu spravy, ktera skoncila: klient zase muze dal.
    if let Some(rx) = done_end(true) {
        while let Ok(m) = rx.try_read() {
            let id = m.data.get(..8).and_then(|b| b.try_into().ok()).map(u64::from_le_bytes);
            if let Some(c) = CLIENTS.lock().iter_mut().find(|c| Some(c.id) == id) {
                c.busy = false;
            }
        }
    }
    {
        let mut c = CLIENTS.lock();
        for x in c.iter_mut() {
            while let Ok(m) = x.mine.try_read() {
                x.queue.push_back(FromClient::from_bytes(&m.data));
            }
        }
        // Klient skoncil (zpravy uz prectene) nebo zahlcuje frontu: pryc.
        c.retain(|x| !closed(&x.mine) && x.queue.len() <= MAX_QUEUE);
    }
    // Po jednom pozadavku bez zamku klientu (zmena vzhledu posle
    // `changed` odberatelum a ten zamek bere).
    while let Some(w) = next_work() {
        handle(w);
    }
}

/// Dalsi pozadavek klienta, ktery na nic neceka (poradi v jeho fronte).
fn next_work() -> Option<Work> {
    let mut c = CLIENTS.lock();
    let x = c.iter_mut().find(|x| !x.busy && !x.queue.is_empty())?;
    let req = x.queue.pop_front()?;
    if matches!(req, Ok(FromClient::Watch {})) {
        x.watching = true;
    }
    if let Ok(FromClient::Set { key, .. }) = &req
        && keys::is_system(key)
        && allows(x.remote, key)
    {
        x.busy = true;
    }
    let ch = Channel::from_handle(x.mine.handle().duplicate(None).ok()?);
    Some(Work { id: x.id, session: x.session, uid: x.uid, remote: x.remote, ch, req })
}

fn handle(w: Work) {
    let Work { id, session, uid, remote, ch, req } = w;
    let req = match req {
        Ok(r) => r,
        Err(e) => return send(&ch, FromService::error(Failure::System(e))),
    };
    // Klic, ktery relace nesmi, je pro ni neznamy (neni ani v `list`).
    if let FromClient::Get { key } | FromClient::Set { key, .. } = &req
        && !allows(remote, key)
    {
        return send(&ch, FromService::error(Failure::Settings(settingsproto::SettingsError::UnknownKey)));
    }
    match req {
        FromClient::List { start } => {
            let all: Vec<settingsproto::KeyInfo> = list().into_iter().filter(|k| allows(remote, &k.key)).collect();
            let start = (start as usize).min(all.len());
            let end = (start + PAGE).min(all.len());
            send(&ch, FromService::Keys { keys: all[start..end].to_vec(), more: end < all.len() });
        }
        FromClient::Get { key } => reply(&ch, keys::get(uid, &key), |value| FromService::Value { value }),
        FromClient::Watch {} => send(&ch, FromService::Watching {}),
        // Ukony jen mistni relace.
        FromClient::Actions {} if remote => send(&ch, FromService::ActionList { actions: Vec::new() }),
        FromClient::Invoke { .. } if remote => send(&ch, FromService::error(Failure::Settings(settingsproto::SettingsError::UnknownAction))),
        FromClient::Actions {} => send(&ch, FromService::ActionList { actions: storage::actions() }),
        FromClient::Invoke { action, target } => reply(&ch, storage::invoke(session, &action, &target), |_| FromService::Done {}),
        // Klient chyby neposila (sluzba nic nevola): bez odpovedi.
        // Uzivatelsky (nebo neznamy) klic hned. `busy` a `finish` jen pro
        // systemovy klic: stejny predikat jako v `next_work`, jinak by
        // stara zprava `DONE` uvolnila klienta pri dalsim systemovem `set`.
        FromClient::Set { key, value } if !keys::is_system(&key) => reply(
            &ch,
            keys::check(&key, &value).and_then(|_| keys::set_user(uid, &key, &value)),
            |value| FromService::Stored { value },
        ),
        // Systemovy klic: ukon spravy (dialog) ve vlakne, odpoved az po nem;
        // smycka initu mezitim bezi dal.
        FromClient::Set { key, value } => {
            if let Err(e) = keys::check(&key, &value) {
                return finish(id, &ch, Err(e));
            }
            let thread_ch = match ch.handle().duplicate(None) {
                Ok(h) => Channel::from_handle(h),
                Err(e) => return finish(id, &ch, Err(e.into())),
            };
            let spawned = libos::thread::spawn("nastaveni-system", move || {
                finish(id, &thread_ch, keys::set_system(session, &key, &value));
            });
            if let Err(e) = spawned {
                println!("init: nastaveni: vlakno ukonu spravy: {e}");
                finish(id, &ch, Err(e.into()));
            }
        }
    }
}

/// Odpoved na systemovy `set` a konec cekani klienta `id` (`busy`).
fn finish(id: u64, ch: &Channel, r: core::result::Result<Value, Failure>) {
    reply(ch, r, |value| FromService::Stored { value });
    if let Some(tx) = done_end(false) {
        let _ = tx.write(&id.to_le_bytes(), Vec::new());
    }
}

/// Klice, ukony nebo jejich moznosti se zmenily (zarizeni, medium):
/// odberatele si je nactou znovu.
pub fn keys_changed() {
    let Ok(data) = (FromService::KeysChanged {}).to_bytes() else { return };
    for c in CLIENTS.lock().iter().filter(|c| c.watching) {
        let _ = c.mine.write(&data, Vec::new());
    }
}

/// Zmena klice (kdokoli ji udelal): odberatelum uzivatele `uid`
/// (`None` = systemovy klic, vsem).
pub fn changed(uid: Option<u64>, key: &str, value: &Value) {
    let Ok(data) = (FromService::Changed { key: String::from(key), value: value.clone() }).to_bytes() else {
        return;
    };
    for c in CLIENTS.lock().iter().filter(|c| c.watching && uid.is_none_or(|u| u == c.uid) && allows(c.remote, key)) {
        let _ = c.mine.write(&data, Vec::new());
    }
}
