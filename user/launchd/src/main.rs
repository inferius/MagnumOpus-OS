//! launchd: spousteci sluzba (protokol `libs/launchproto`, popis
//! `docs/cs/rust-std.md`, kapitola Procesy).
//!
//! Spusti ji init a preda ji obraz initfs (`kind::INITFS`). Kanalova
//! prava nema zadna: vsechny schopnosti potomka (job, relace FS a site,
//! stdio) dodava volajici v pozadavku, takze potomek nikdy nedostane vic
//! nez rodic. launchd pridava jen to, co rodic sam neumi: najde program
//! (registr prikazu, `/system/bin`, initfs), uplatni manifest (limity
//! jobu, zuzeni site) a da potomkovi vlastni kanal k launchd.
//!
//! Bootstrap kanal = ridici kanal od initu: `client` -> `ok` + kanal
//! klienta (init ho preda aplikaci se stitkem `LAUNCH`); `apps\0<seznam>`
//! -> `ok` = registr aplikaci z disku (`launchproto::apps`, overil init).
//! Prikazy aplikaci z disku se pridaji za prikazy z initfs. `netgrant` +
//! handle = kanal k initu pro sit potomka stejne aplikace
//! (`launchproto::netgrant`): launchd si u kazdeho kanalu, ktery sam
//! vyrobil pro spusteny program, pamatuje id aplikace a puvod programu
//! ([`Caller`]), aby vedel, kdo je rodic.

#![no_std]
#![no_main]

extern crate alloc;

mod launch;

use alloc::vec::Vec;

use launchproto::{Reader, Registry, Source, op, reply, request_head};
use libos::initfs::Initfs;
use libos::{Channel, Error, Handle, Port, Signals, Startup, println};

libos::entry!(main);

/// Klic ridiciho kanalu v portu (klienti maji klic = index + 1).
const CONTROL: u64 = 0;

pub struct Launchd {
    pub initfs: Initfs,
    pub registry: Registry,
    /// Aplikace z disku (posledni seznam od initu).
    pub apps: Vec<launchproto::apps::DiskApp>,
    port: Port,
    /// Klientske kanaly (index + 1 = klic v portu; `None` = volne misto).
    clients: Vec<Option<Channel>>,
    /// Kdo je na klientskem kanalu (stejny index): jen u kanalu, ktery
    /// launchd vyrobil pro program se svym manifestem; jinak `None`.
    callers: Vec<Option<Caller>>,
    /// Kanal k initu pro sit potomka (`launchproto::netgrant`).
    pub netgrant: Option<Channel>,
}

/// Program na klientskem kanalu (spustil ho launchd).
#[derive(Clone)]
pub struct Caller {
    /// Id aplikace z manifestu.
    pub app: alloc::string::String,
    /// Odkud se program vzal.
    pub source: Source,
}

impl Launchd {
    /// Novy seznam aplikaci z disku: registr prikazu = initfs + jejich
    /// `[[command]]` (prvni registrace jmena vyhrava, initfs ma prednost).
    pub fn set_apps(&mut self, apps: Vec<launchproto::apps::DiskApp>) {
        let mut reg = launch::registry(&self.initfs);
        for a in &apps {
            launch::add_app_commands(&mut reg, a);
        }
        println!("launchd: {} aplikaci z disku, {} prikazu v registru", apps.len(), reg.commands().len());
        self.registry = reg;
        self.apps = apps;
    }

    /// Novy klientsky kanal: nas konec se hlida v portu, druhy se vrati.
    pub fn new_client(&mut self) -> Result<Channel, Error> {
        self.new_client_slot().map(|(_, ch)| ch)
    }

    /// Jako [`Self::new_client`], navic index (pro [`Self::set_caller`]).
    pub fn new_client_slot(&mut self) -> Result<(usize, Channel), Error> {
        let (mine, theirs) = Channel::create()?;
        let slot = match self.clients.iter().position(Option::is_none) {
            Some(i) => i,
            None => {
                self.clients.push(None);
                self.clients.len() - 1
            }
        };
        self.port.wait_async(mine.handle(), slot as u64 + 1, Signals::READABLE | Signals::PEER_CLOSED)?;
        self.clients[slot] = Some(mine);
        if self.callers.len() <= slot {
            self.callers.resize(slot + 1, None);
        }
        self.callers[slot] = None;
        Ok((slot, theirs))
    }

    /// Program na kanalu `slot` (po spusteni).
    pub fn set_caller(&mut self, slot: usize, c: Caller) {
        if let Some(x) = self.callers.get_mut(slot) {
            *x = Some(c);
        }
    }

    /// Kdo vola z kanalu `slot` (`None` = neznamy: kanal od initu, `CONNECT`).
    pub fn caller(&self, slot: usize) -> Option<&Caller> {
        self.callers.get(slot).and_then(Option::as_ref)
    }

    fn serve_client(&mut self, slot: usize) {
        loop {
            let Some(ch) = self.clients.get(slot).and_then(Option::as_ref) else { return };
            let msg = match ch.try_read() {
                Ok(m) => m,
                Err(Error::ShouldWait) => break,
                Err(_) => {
                    // Klient skoncil.
                    self.clients[slot] = None;
                    if let Some(c) = self.callers.get_mut(slot) {
                        *c = None;
                    }
                    return;
                }
            };
            let (data, handles) = self.request(slot, &msg.data, msg.handles);
            if let Some(ch) = self.clients[slot].as_ref() {
                let _ = ch.write(&data, handles);
            }
        }
        if let Some(ch) = self.clients[slot].as_ref() {
            let _ = self.port.wait_async(ch.handle(), slot as u64 + 1, Signals::READABLE | Signals::PEER_CLOSED);
        }
    }

    /// Obslouzi jeden pozadavek; vraci odpoved a jeji handly.
    fn request(&mut self, slot: usize, data: &[u8], handles: Vec<Handle>) -> (Vec<u8>, Vec<Handle>) {
        let mut r = Reader::new(data);
        let Ok((code, id)) = request_head(&mut r) else {
            return (reply(0, Err((Error::Corrupted, "neplatna zprava"))), Vec::new());
        };
        match code {
            op::LAUNCH => match launch::launch(self, slot, &mut r, handles) {
                Ok((hs, data)) => (reply(id, Ok(&data)), hs),
                Err((e, msg)) => (reply(id, Err((e, &msg))), Vec::new()),
            },
            op::LOOKUP => match r.str().map_err(|e| (e, alloc::string::String::from("neplatna zprava"))).and_then(|p| launch::lookup(self, &p)) {
                Ok(data) => (reply(id, Ok(&data)), Vec::new()),
                Err((e, msg)) => (reply(id, Err((e, &msg))), Vec::new()),
            },
            op::LIST => {
                let fs = handles.into_iter().next().map(|h| fsproto::FsClient::new(Channel::from_handle(h)));
                let names = launch::list(self, fs.as_ref());
                (reply(id, Ok(&launchproto::encode_names(&names))), Vec::new())
            }
            op::CONNECT => match self.new_client() {
                Ok(ch) => (reply(id, Ok(&[])), alloc::vec![ch.into_handle()]),
                Err(e) => (reply(id, Err((e, "novy kanal"))), Vec::new()),
            },
            _ => (reply(id, Err((Error::NotSupported, "neznama operace"))), Vec::new()),
        }
    }
}

fn main(startup: Startup) -> i64 {
    let initfs = match Initfs::open(&startup) {
        Ok(f) => f,
        Err(e) => {
            println!("launchd: chybi initfs: {e}");
            return 1;
        }
    };
    let registry = launch::registry(&initfs);
    let Ok(port) = Port::create() else { return 2 };
    let control = startup.bootstrap;
    if port.wait_async(control.handle(), CONTROL, Signals::READABLE | Signals::PEER_CLOSED).is_err() {
        return 3;
    }
    let mut d = Launchd { initfs, registry, apps: Vec::new(), port, clients: Vec::new(), callers: Vec::new(), netgrant: None };
    println!("launchd: bezim, {} prikazu v registru", d.registry.commands().len());
    loop {
        let Ok(p) = d.port.wait(None) else { continue };
        if p.key == CONTROL {
            loop {
                match control.try_read() {
                    Ok(m) => {
                        if let Some(list) = m.data.strip_prefix(b"apps\0") {
                            let reply = match launchproto::apps::decode(list) {
                                Ok(apps) => {
                                    d.set_apps(apps);
                                    "ok"
                                }
                                Err(_) => "err CORRUPTED",
                            };
                            let _ = control.write(reply.as_bytes(), Vec::new());
                            continue;
                        }
                        if m.data == launchproto::netgrant::CONTROL {
                            let mut hs = m.handles;
                            let reply = match (hs.pop(), hs.is_empty()) {
                                (Some(h), true) => {
                                    d.netgrant = Some(Channel::from_handle(h));
                                    "ok"
                                }
                                _ => "err INVALID_ARGS",
                            };
                            let _ = control.write(reply.as_bytes(), Vec::new());
                            continue;
                        }
                        let text = core::str::from_utf8(&m.data).unwrap_or("");
                        let (reply, hs) = match text {
                            "client" => match d.new_client() {
                                Ok(ch) => ("ok", alloc::vec![ch.into_handle()]),
                                Err(_) => ("err NO_RESOURCES", Vec::new()),
                            },
                            _ => ("err NOT_SUPPORTED", Vec::new()),
                        };
                        let _ = control.write(reply.as_bytes(), hs);
                    }
                    Err(Error::ShouldWait) => break,
                    Err(_) => {
                        println!("launchd: init zavrel ridici kanal, koncim");
                        return 0;
                    }
                }
            }
            let _ = d.port.wait_async(control.handle(), CONTROL, Signals::READABLE | Signals::PEER_CLOSED);
        } else {
            d.serve_client(p.key as usize - 1);
        }
    }
}
