//! Sluzba nastaveni (protokol `libs/settingsproto`, popis
//! `docs/cs/nastaveni.md`): tenka vrstva nad moduly initu, ktere
//! nastaveni drzi (vzhled `appearance.rs`, ...). Klienti jsou aplikace
//! Nastaveni a shell relace; jine aplikace kanal nedostanou.
//!
//! - Kanal patri relaci (`connect`): uzivatelske klice plati pro jejiho
//!   uzivatele, systemove jdou vzdy pres ukon spravy za tuto relaci
//!   (`ELEVATE`, systemovy dialog) ve vlakne; odpoved pak prijde na
//!   duplikat kanalu klienta.
//! - Opravneni, druh hodnoty a jen-pro-cteni vynucuje sluzba (`keys.rs`),
//!   ne klient. `SET` vraci skutecne ulozenou hodnotu.
//! - `WATCH`: zmeny klicu ([`changed`]) dostanou vsichni odberatele
//!   uzivatele (systemove klice vsichni), at zmenu udelal kdokoli (lista,
//!   shell, jine okno).

mod keys;

use alloc::string::String;
use alloc::vec::Vec;

use libos::{Channel, Error, Handle, Result, Signals, println};
use settingsproto::{Reply, Request, Scope, Value};

pub use keys::{appearance_changed, list};

/// Klient sluzby (kanal relace).
struct Client {
    session: u64,
    uid: u64,
    mine: Channel,
    watching: bool,
}

static CLIENTS: spin::Mutex<Vec<Client>> = spin::Mutex::new(Vec::new());

/// Nejvic klientu na relaci (aplikace Nastaveni a shell s rezervou).
const MAX_PER_SESSION: usize = 8;

/// Novy kanal sluzby pro relaci `session` (konec pro klienta).
pub fn connect(session: u64) -> Result<Channel> {
    let uid = crate::session::uid(session).ok_or(Error::NotFound)?;
    let mut c = CLIENTS.lock();
    c.retain(|x| !closed(&x.mine));
    if c.iter().filter(|x| x.session == session).count() >= MAX_PER_SESSION {
        return Err(Error::NoResources);
    }
    let (mine, theirs) = Channel::create()?;
    c.push(Client { session, uid, mine, watching: false });
    Ok(theirs)
}

/// (Testy) Kanal sluzby pro testovaci relaci `session` uzivatele `uid`
/// (relace neni v seznamu relaci initu).
#[cfg(feature = "tests")]
pub fn connect_test(session: u64, uid: u64) -> Result<Channel> {
    let (mine, theirs) = Channel::create()?;
    CLIENTS.lock().push(Client { session, uid, mine, watching: false });
    Ok(theirs)
}

/// Konec relace: jeji kanaly pryc.
pub fn close_session(session: u64) {
    CLIENTS.lock().retain(|c| c.session != session);
}

/// Handly, na ktere ma supervisor cekat.
pub fn wait_handles(items: &mut Vec<(Handle, Signals)>) {
    let rd = Signals::READABLE | Signals::PEER_CLOSED;
    for c in CLIENTS.lock().iter() {
        if let Ok(h) = c.mine.handle().duplicate(None) {
            items.push((h, rd));
        }
    }
}

/// Druha strana kanalu skoncila?
fn closed(ch: &Channel) -> bool {
    libos::wait_one(ch.handle(), Signals::PEER_CLOSED, Some(0)).is_ok()
}

fn send(ch: &Channel, r: &Reply) {
    let _ = ch.write(&r.encode(), Vec::new());
}

/// Pozadavky klientu (smycka supervisoru).
pub fn poll() {
    let mut work: Vec<(u64, u64, Request, Channel)> = Vec::new();
    {
        let mut c = CLIENTS.lock();
        for x in c.iter_mut() {
            while let Ok(m) = x.mine.try_read() {
                match Request::decode(&m.data) {
                    Ok(Request::Watch { req }) => {
                        x.watching = true;
                        send(&x.mine, &Reply::Result { req, result: Ok(()) });
                    }
                    Ok(r) => {
                        let Ok(h) = x.mine.handle().duplicate(None) else { continue };
                        work.push((x.session, x.uid, r, Channel::from_handle(h)));
                    }
                    Err(e) => send(&x.mine, &Reply::Result { req: 0, result: Err(e) }),
                }
            }
        }
        // Klient skoncil (zpravy uz prectene): kanal pryc.
        c.retain(|x| !closed(&x.mine));
    }
    // Bez zamku klientu: zmena vzhledu posle `changed` odberatelum.
    for (session, uid, r, ch) in work {
        handle(session, uid, r, ch);
    }
}

fn handle(session: u64, uid: u64, r: Request, ch: Channel) {
    match r {
        Request::List { req } => send(&ch, &Reply::Keys { req, keys: list() }),
        Request::Get { req, key } => send(
            &ch,
            &match keys::get(uid, &key) {
                Ok(value) => Reply::Value { req, key, value },
                Err(e) => Reply::Result { req, result: Err(e) },
            },
        ),
        Request::Set { req, key, value } => {
            let info = match keys::check(&key, &value) {
                Ok(i) => i,
                Err(e) => return send(&ch, &Reply::Result { req, result: Err(e) }),
            };
            match info.scope {
                Scope::User => send(
                    &ch,
                    &match keys::set_user(uid, &key, &value) {
                        Ok(v) => Reply::Value { req, key, value: v },
                        Err(e) => Reply::Result { req, result: Err(e) },
                    },
                ),
                // Systemovy klic: ukon spravy (dialog) ve vlakne, odpoved
                // az po nem; smycka initu mezitim bezi dal.
                Scope::System => {
                    let spawned = libos::thread::spawn("nastaveni-system", move || {
                        let r = match keys::set_system(session, &key, &value) {
                            Ok(v) => Reply::Value { req, key, value: v },
                            Err(e) => Reply::Result { req, result: Err(e) },
                        };
                        send(&ch, &r);
                    });
                    if let Err(e) = spawned {
                        println!("init: nastaveni: vlakno ukonu spravy: {e}");
                    }
                }
            }
        }
        Request::Watch { .. } => {}
    }
}

/// Zmena klice (kdokoli ji udelal): odberatelum uzivatele `uid`
/// (`None` = systemovy klic, vsem).
pub fn changed(uid: Option<u64>, key: &str, value: &Value) {
    let r = Reply::Changed { key: String::from(key), value: value.clone() };
    for c in CLIENTS.lock().iter().filter(|c| c.watching && uid.is_none_or(|u| u == c.uid)) {
        send(&c.mine, &r);
    }
}
