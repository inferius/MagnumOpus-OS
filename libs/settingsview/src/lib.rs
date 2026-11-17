//! Aplikace Nastaveni (`user/gui-settings`, design/nastaveni.html): model
//! a rozhrani nad knihovnou `ui`. Hodnoty cte a meni jen pres sluzbu
//! nastaveni (`libs/settingsproto`); nic nedrzi jako vlastni kopii pravdy:
//! po zmene ukaze hodnotu, kterou sluzba skutecne ulozila, a zmeny odjinud
//! (lista, shell) prijdou udalosti `changed`.
//! - Odpovedi sluzby chodi v poradi pozadavku (ramovani `legacy tagged`):
//!   model si drzi frontu ocekavanych odpovedi (`inflight`) a odpoved
//!   paruje s jejim celem; udalost `changed` frontu nepouziva.
//!
//! - Kategorie vlevo (jen ty, pro ktere sluzba ma klice), stranka vpravo.
//!   Volby, za kterymi neni sluzba, se nezobrazi (`docs/cs/nastaveni.md`);
//!   vyjimka je radek, ktery navrh vyslovne ma a uzivatel by ho hledal
//!   (ctecka obrazovky jako "zatim neni").
//! - Systemove klice meni sluzba az po potvrzeni spravcem (dialog
//!   systemu); aplikace jen ceka na vysledek.

#![cfg_attr(not(test), no_std)]

extern crate alloc;

mod devices;
mod page;
mod test_backend;

#[cfg(test)]
mod tests;

use alloc::collections::{BTreeMap, VecDeque};
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

use settingsproto::{ActionInfo, Failure, FromClient, FromService, KeyInfo, SettingsError, Value};
use ui::{App, Cells, Node, col, column, row, table};

pub use page::Page;
pub use test_backend::TestBackend;

/// Spojeni se sluzbou nastaveni: odesle pozadavek; odpovedi, ktere jsou
/// hned k dispozici (testovaci zdroj), vrati, ostatni prijdou pres
/// [`Settings::reply`] (kanal, `App::external`). Odpovedi v poradi
/// pozadavku.
pub trait Backend {
    fn send(&mut self, req: FromClient) -> Vec<FromService>;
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
    fn send(&mut self, req: FromClient) -> Vec<FromService> {
        // Zakodovat jde vzdy (klic a hodnota prosly kontrolou proti
        // `KeyInfo` od sluzby, ktera ma stejne limity).
        if let Ok(data) = req.to_bytes() {
            (self.send)(data);
        }
        Vec::new()
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Msg {
    /// Kategorie (index v [`Settings::pages`]).
    Page(usize),
    Search(String),
    /// Zmenit klic (posle se sluzbe).
    Set(String, Value),
    /// Ukon sluzby (`invoke`): id ukonu a cil (napr. `media.eject`, medium).
    Invoke(String, String),
}

/// Na co ceka odeslany pozadavek (odpovedi chodi v poradi).
#[derive(Debug, Clone, PartialEq, Eq)]
enum Expect {
    Watch,
    /// Stranka `list` od poradi (0 = seznam znovu od zacatku).
    List(u32),
    Get(String),
    Set(String),
    Actions,
    Invoke(String, String),
}

/// Hodnoty z tokenu, ktere stranky ukazuji (nacteno jednou pri startu,
/// ne pri kazdem `view`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Tokens {
    /// Barvy nahledu motivu (pozadi svetleho a tmaveho rezimu).
    pub light: u32,
    pub dark: u32,
    /// Nejmensi cil okna bez a s volbou Vetsi cile (`size.hit_min_fine`,
    /// `size.hit_min_touch`, px).
    pub hit_fine: u32,
    pub hit_touch: u32,
}

impl Tokens {
    /// Z vestavenych tokenu (`design/tokens.toml`).
    pub fn builtin() -> Self {
        let (l, d) = (theme::Theme::builtin(theme::Mode::Light), theme::Theme::builtin(theme::Mode::Dark));
        Self { light: l.color.bg, dark: d.color.bg, hit_fine: l.size.hit_min_fine, hit_touch: l.size.hit_min_touch }
    }
}

pub struct Settings<B: Backend> {
    pub backend: B,
    /// Klice od sluzby (`list`, po strankach).
    pub keys: Vec<KeyInfo>,
    /// Hodnoty od sluzby (`get`, `set`, `changed`).
    pub values: BTreeMap<String, Value>,
    page: Page,
    pub search: String,
    /// Text o posledni zmene ("Čekám na potvrzení…", chyba).
    pub status: String,
    /// Ukony sluzby (`actions`) s platnymi cili.
    pub actions: Vec<ActionInfo>,
    /// Odeslane pozadavky bez odpovedi (v poradi odeslani).
    inflight: VecDeque<Expect>,
    tokens: Tokens,
}

impl<B: Backend> Settings<B> {
    pub fn new(backend: B, tokens: Tokens) -> Self {
        let mut s = Self {
            backend,
            keys: Vec::new(),
            values: BTreeMap::new(),
            page: Page::Look,
            search: String::new(),
            status: String::new(),
            actions: Vec::new(),
            inflight: VecDeque::new(),
            tokens,
        };
        s.send(FromClient::Watch {}, Expect::Watch);
        s.send(FromClient::List { start: 0 }, Expect::List(0));
        s.send(FromClient::Actions {}, Expect::Actions);
        s
    }

    fn send(&mut self, req: FromClient, e: Expect) {
        self.inflight.push_back(e);
        for r in self.backend.send(req) {
            self.reply(&r);
        }
    }

    /// Zprava od sluzby nastaveni.
    pub fn reply(&mut self, r: &FromService) {
        match r {
            FromService::Changed { key, value } => {
                self.values.insert(key.clone(), value.clone());
                return;
            }
            // Zarizeni nebo medium: klice i ukony znovu (seznam se nahradi).
            FromService::KeysChanged {} => {
                self.send(FromClient::List { start: 0 }, Expect::List(0));
                self.send(FromClient::Actions {}, Expect::Actions);
                return;
            }
            _ => {}
        }
        // Odpoved na nejstarsi pozadavek bez odpovedi.
        let Some(e) = self.inflight.pop_front() else { return };
        match (e, r) {
            (Expect::List(start), FromService::Keys { keys, more }) => {
                if start == 0 {
                    self.keys.clear();
                }
                self.keys.extend(keys.iter().cloned());
                if *more {
                    let start = self.keys.len() as u32;
                    self.send(FromClient::List { start }, Expect::List(start));
                } else {
                    let names: Vec<String> = self.keys.iter().map(|k| k.key.clone()).collect();
                    for key in names {
                        self.send(FromClient::Get { key: key.clone() }, Expect::Get(key));
                    }
                }
            }
            (Expect::Get(key), FromService::Value { value }) => {
                self.values.insert(key, value.clone());
            }
            (Expect::Set(key), FromService::Stored { value }) => {
                self.values.insert(key, value.clone());
                if !self.is_pending_any_set() {
                    self.status.clear();
                }
            }
            (Expect::Set(key), FromService::ErrorMessage { code }) => {
                let what = self.keys.iter().find(|k| k.key == key).map_or(key.clone(), |k| k.label.clone());
                self.status = match Failure::from_code(*code) {
                    Failure::Settings(SettingsError::Refused) => format!("{what}: změna zamítnuta."),
                    f => format!("{what}: změna se nepovedla ({}).", f.describe()),
                };
            }
            (Expect::Actions, FromService::ActionList { actions }) => self.actions = actions.clone(),
            // Jediny ukon je dnes `media.eject` (cil = jmeno media).
            (Expect::Invoke(_, target), FromService::Done {}) => {
                self.status = format!("Médium {target} je odpojené, můžeš ho vytáhnout.");
                self.send(FromClient::Actions {}, Expect::Actions);
            }
            (Expect::Invoke(_, target), FromService::ErrorMessage { code }) => {
                let what = format!("Médium {target}");
                self.status = match Failure::from_code(*code) {
                    Failure::Settings(SettingsError::InUse) => format!("{what}: používá se, zavři soubory a zkus to znovu."),
                    Failure::Settings(SettingsError::BadValue) => format!("{what}: už není připojené."),
                    f => format!("{what}: nepovedlo se ({}).", f.describe()),
                };
                self.send(FromClient::Actions {}, Expect::Actions);
            }
            // Chyba get, list nebo watch: hodnota se neukaze (stranka bez
            // ni volbu nezobrazi).
            _ => {}
        }
    }

    /// Ukon `id` (`None` = sluzba ho nema).
    pub fn service_action(&self, id: &str) -> Option<&ActionInfo> {
        self.actions.iter().find(|a| a.id == id)
    }

    /// Ceka ukon na odpoved?
    pub fn is_invoking(&self, action: &str, target: &str) -> bool {
        self.inflight.iter().any(|e| matches!(e, Expect::Invoke(a, t) if a == action && t == target))
    }

    fn invoke(&mut self, action: String, target: String) {
        let valid = self.service_action(&action).is_some_and(|a| a.targets.iter().any(|t| t.id == target));
        if !valid || self.is_invoking(&action, &target) {
            return;
        }
        self.send(FromClient::Invoke { action: action.clone(), target: target.clone() }, Expect::Invoke(action, target));
    }

    fn is_pending_any_set(&self) -> bool {
        self.inflight.iter().any(|e| matches!(e, Expect::Set(_)))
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
        self.inflight.iter().any(|e| matches!(e, Expect::Set(k) if k == key))
    }

    pub fn tokens(&self) -> Tokens {
        self.tokens
    }

    fn set(&mut self, key: String, value: Value) {
        if self.info(&key).is_none_or(|i| !i.writable || !i.kind.accepts(&value)) || self.value(&key) == Some(&value) {
            return;
        }
        let system = self.info(&key).is_some_and(|i| i.scope == settingsproto::Scope::System);
        if system {
            self.status = String::from("Čekám na potvrzení správcem…");
        }
        self.send(FromClient::Set { key: key.clone(), value }, Expect::Set(key));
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
            Msg::Invoke(a, t) => self.invoke(a, t),
        }
    }

    fn external(&mut self, data: &[u8]) -> bool {
        match FromService::from_bytes(data) {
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
