//! Aplikace Nastaveni (`user/gui-settings`, design/nastaveni.html): model
//! a rozhrani nad knihovnou `ui`. Hodnoty cte a meni jen pres sluzbu
//! nastaveni (`libs/settingsproto`); nic nedrzi jako vlastni kopii pravdy:
//! po zmene ukaze hodnotu, kterou sluzba skutecne ulozila, a zmeny odjinud
//! (lista, shell) prijdou udalosti `CHANGED`.
//!
//! - Kategorie vlevo (jen ty, pro ktere sluzba ma klice), stranka vpravo.
//!   Volby, za kterymi neni sluzba, se nezobrazi (`docs/cs/nastaveni.md`);
//!   vyjimka je radek, ktery navrh vyslovne ma a uzivatel by ho hledal
//!   (ctecka obrazovky jako "zatim neni").
//! - Systemove klice meni sluzba az po potvrzeni spravcem (dialog
//!   systemu); aplikace jen ceka na vysledek.

#![cfg_attr(not(test), no_std)]

extern crate alloc;

mod page;
mod test_backend;

#[cfg(test)]
mod tests;

use alloc::collections::BTreeMap;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

use settingsproto::{KeyInfo, Reply, Request, Value};
use ui::{App, Cells, Node, col, column, row, table};

pub use page::Page;
pub use test_backend::TestBackend;

/// Spojeni se sluzbou nastaveni: odesle pozadavek; odpovedi, ktere jsou
/// hned k dispozici (testovaci zdroj), vrati, ostatni prijdou pres
/// [`Settings::reply`] (kanal, `App::external`).
pub trait Backend {
    fn send(&mut self, req: Request) -> Vec<Reply>;
}

/// Spojeni se sluzbou pres kanal (zapisovac `send`).
pub struct ChannelBackend {
    send: alloc::boxed::Box<dyn FnMut(Vec<u8>)>,
}

impl ChannelBackend {
    pub fn new(send: impl FnMut(Vec<u8>) + 'static) -> Self {
        Self { send: alloc::boxed::Box::new(send) }
    }
}

impl Backend for ChannelBackend {
    fn send(&mut self, req: Request) -> Vec<Reply> {
        (self.send)(req.encode());
        Vec::new()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Msg {
    /// Kategorie (index v [`Settings::pages`]).
    Page(usize),
    Search(String),
    /// Zmenit klic (posle se sluzbe).
    Set(String, Value),
}

/// Barvy nahledu motivu (pozadi svetleho a tmaveho rezimu z tokenu).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Swatches {
    pub light: u32,
    pub dark: u32,
}

pub struct Settings<B: Backend> {
    pub backend: B,
    /// Klice od sluzby (`LIST`).
    pub keys: Vec<KeyInfo>,
    /// Hodnoty od sluzby (`GET`, `SET`, `CHANGED`).
    pub values: BTreeMap<String, Value>,
    page: Page,
    pub search: String,
    /// Text o posledni zmene ("Čekám na potvrzení…", chyba).
    pub status: String,
    /// Klice, jejichz zmena ceka na odpoved (cislo pozadavku -> klic).
    pending: BTreeMap<u32, String>,
    next_req: u32,
    swatches: Swatches,
}

impl<B: Backend> Settings<B> {
    pub fn new(backend: B, swatches: Swatches) -> Self {
        let mut s = Self {
            backend,
            keys: Vec::new(),
            values: BTreeMap::new(),
            page: Page::Look,
            search: String::new(),
            status: String::new(),
            pending: BTreeMap::new(),
            next_req: 1,
            swatches,
        };
        s.send_req(|req| Request::Watch { req });
        s.send_req(|req| Request::List { req });
        s
    }

    fn req(&mut self) -> u32 {
        let r = self.next_req;
        self.next_req = self.next_req.wrapping_add(1).max(1);
        r
    }

    fn send_req(&mut self, make: impl FnOnce(u32) -> Request) -> u32 {
        let req = self.req();
        for r in self.backend.send(make(req)) {
            self.reply(&r);
        }
        req
    }

    /// Zprava od sluzby nastaveni.
    pub fn reply(&mut self, r: &Reply) {
        match r {
            Reply::Keys { keys, .. } => {
                self.keys = keys.clone();
                let names: Vec<String> = self.keys.iter().map(|k| k.key.clone()).collect();
                for key in names {
                    self.send_req(|req| Request::Get { req, key });
                }
            }
            Reply::Value { req, key, value } => {
                self.values.insert(key.clone(), value.clone());
                if self.pending.remove(req).is_some() {
                    self.status.clear();
                }
            }
            Reply::Changed { key, value } => {
                self.values.insert(key.clone(), value.clone());
            }
            Reply::Result { req, result: Err(e) } => {
                if let Some(key) = self.pending.remove(req) {
                    let what = self.keys.iter().find(|k| k.key == key).map_or(key.clone(), |k| k.label.clone());
                    self.status = match e {
                        settingsproto::Error::AccessDenied => format!("{what}: změna zamítnuta."),
                        e => format!("{what}: změna se nepovedla ({}).", e.name()),
                    };
                }
            }
            Reply::Result { .. } => {}
        }
    }

    /// Stranky, pro ktere sluzba ma klice (a odpovidaji hledani).
    pub fn pages(&self) -> Vec<Page> {
        Page::ALL.iter().copied().filter(|p| p.available(&self.keys) && p.matches(&self.search, &self.keys)).collect()
    }

    pub fn page(&self) -> Page {
        self.page
    }

    /// Otevrit stranku (akce `settings.show`, tlacitka v panelech listy).
    pub fn show(&mut self, p: Page) {
        self.page = p;
        self.search.clear();
    }

    /// Hodnota klice (`None` = sluzba ji jeste neposlala nebo klic nema).
    pub fn value(&self, key: &str) -> Option<&Value> {
        self.values.get(key)
    }

    pub fn info(&self, key: &str) -> Option<&KeyInfo> {
        self.keys.iter().find(|k| k.key == key)
    }

    /// Ceka klic na odpoved (systemovy klic: potvrzeni spravcem)?
    pub fn is_pending(&self, key: &str) -> bool {
        self.pending.values().any(|k| k == key)
    }

    pub fn swatches(&self) -> Swatches {
        self.swatches
    }

    fn set(&mut self, key: String, value: Value) {
        if self.info(&key).is_none_or(|i| !i.writable || !i.kind.accepts(&value)) || self.value(&key) == Some(&value) {
            return;
        }
        let system = self.info(&key).is_some_and(|i| i.scope == settingsproto::Scope::System);
        if system {
            self.status = String::from("Čekám na potvrzení správcem…");
        }
        let req = self.req();
        self.pending.insert(req, key.clone());
        for r in self.backend.send(Request::Set { req, key, value }) {
            self.reply(&r);
        }
    }
}

impl<B: Backend> App for Settings<B> {
    type Msg = Msg;

    fn title(&self) -> String {
        String::from("Nastavení")
    }

    fn view(&self, cx: &ui::Context) -> Node<Msg> {
        let pages = self.pages();
        let w = cx.min_hit.max(1);
        let sel = pages.iter().position(|p| *p == self.page);
        let names: alloc::rc::Rc<Vec<(String, &'static str)>> = alloc::rc::Rc::new(pages.iter().map(|p| (String::from(p.title()), p.icon())).collect());
        let n = names.len();
        let nav = column([
            ui::search_input(&self.search).placeholder("Hledat v nastavení").on_change(Msg::Search).key("hledat"),
            table(alloc::vec![col("", 0)], n, |i| i as u64 + 1, move |i| names.get(i).map_or_else(Cells::default, |(t, ic)| Cells::new([t.clone()]).icon(ic)))
                .header(false)
                .plain()
                .selection(sel.map(|i| i as u64 + 1).into_iter().collect())
                .on_selection(|ids: Vec<u64>| Msg::Page(ids.first().map_or(usize::MAX, |&id| id as usize - 1)))
                .key("kategorie"),
        ])
        .width(7 * w);
        let content = if pages.is_empty() {
            ui::label("Nic neodpovídá hledání.")
        } else {
            let p = if pages.contains(&self.page) { self.page } else { pages[0] };
            p.view(self)
        };
        let mut body = alloc::vec![row([nav, ui::scroll(content).grow()]).grow()];
        if !self.status.is_empty() {
            body.push(ui::label(&self.status).key("stav"));
        }
        column(body)
    }

    fn update(&mut self, m: Msg) {
        match m {
            Msg::Page(i) => {
                if let Some(p) = self.pages().get(i) {
                    self.page = *p;
                }
            }
            Msg::Search(s) => self.search = s,
            Msg::Set(k, v) => self.set(k, v),
        }
    }

    fn external(&mut self, data: &[u8]) -> bool {
        match Reply::decode(data) {
            Ok(r) => {
                self.reply(&r);
                true
            }
            Err(_) => false,
        }
    }

    fn action(&mut self, id: &str, args: &[guiproto::action::Arg]) -> core::result::Result<Option<guiproto::action::Value>, String> {
        if id != "settings.show" {
            return Err(String::from("neznámá akce"));
        }
        let name = args.iter().find(|a| a.0 == "page").and_then(|a| match &a.1 {
            guiproto::action::Value::Text(t) => Some(t.clone()),
            _ => None,
        });
        match name.as_deref().map(Page::from_id) {
            None => Ok(None),
            Some(Some(p)) => {
                self.show(p);
                Ok(None)
            }
            Some(None) => Err(String::from("neznámá stránka")),
        }
    }
}
