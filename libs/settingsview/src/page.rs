//! Stranky Nastaveni (kategorie z design/nastaveni.html). Stranka se ukaze,
//! jen kdyz sluzba nastaveni ma jeji klice; volba bez klice se nezobrazi.

use alloc::string::String;
use alloc::vec::Vec;

use settingsproto::{KeyInfo, Kind, Value};
use ui::{Card, Node, TextTone, column, label, switch};

use crate::{Backend, Msg, Settings};

/// Kategorie nastaveni (poradi = poradi v navrhu).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Look,
    Accessibility,
    Devices,
}

const SCHEME: &str = "appearance.scheme";
const CONTRAST: &str = "appearance.contrast";
const MOTION: &str = "appearance.reduce_motion";
const TARGETS: &str = "appearance.large_targets";

impl Page {
    pub const ALL: [Page; 3] = [Page::Look, Page::Accessibility, Page::Devices];

    /// Jmeno stranky v akci `settings.show` (`page`).
    pub fn id(self) -> &'static str {
        match self {
            Page::Look => "look",
            Page::Accessibility => "a11y",
            Page::Devices => "dev",
        }
    }

    pub fn from_id(id: &str) -> Option<Page> {
        Page::ALL.iter().copied().find(|p| p.id() == id)
    }

    pub fn title(self) -> &'static str {
        match self {
            Page::Look => "Vzhled",
            Page::Accessibility => "Přístupnost",
            Page::Devices => "Zařízení",
        }
    }

    pub fn icon(self) -> &'static str {
        match self {
            Page::Look => "palette",
            Page::Accessibility => "accessibility",
            Page::Devices => "keyboard",
        }
    }

    /// Klice, ktere stranka ukazuje.
    fn keys(self) -> &'static [&'static str] {
        match self {
            Page::Look => &[SCHEME],
            Page::Accessibility => &[CONTRAST, MOTION, TARGETS],
            Page::Devices => crate::devices::KEYS,
        }
    }

    /// Ma sluzba nejaky klic stranky?
    pub fn available(self, keys: &[KeyInfo]) -> bool {
        self.keys().iter().any(|k| keys.iter().any(|i| i.key == *k))
    }

    /// Odpovida stranka hledani (nazev stranky nebo popis klice)?
    pub fn matches(self, q: &str, keys: &[KeyInfo]) -> bool {
        let q = q.trim().to_lowercase();
        if q.is_empty() {
            return true;
        }
        let hit = |s: &str| s.to_lowercase().contains(&q);
        hit(self.title()) || keys.iter().filter(|i| self.keys().contains(&i.key.as_str())).any(|i| hit(&i.label))
    }

    pub(crate) fn view<B: Backend>(self, s: &Settings<B>) -> Node<Msg> {
        match self {
            Page::Look => look(s),
            Page::Accessibility => accessibility(s),
            Page::Devices => crate::devices::view(s),
        }
    }
}

/// Nadpis stranky (`h2`) a sekce (`h3`).
pub(crate) fn h2(t: &str) -> Node<Msg> {
    label(t).heading()
}

pub(crate) fn h3(t: &str) -> Node<Msg> {
    label(t).tone(TextTone::Strong)
}

pub(crate) fn note(t: &str) -> Node<Msg> {
    label(t).tone(TextTone::Muted)
}

/// Prepinac klice (radek volby); bez hodnoty od sluzby neaktivni.
fn bool_row<B: Backend>(s: &Settings<B>, key: &'static str, icon: &'static str, desc: &str) -> Option<Node<Msg>> {
    let info = s.info(key)?;
    let on = matches!(s.value(key), Some(Value::Bool { v: true }));
    let known = s.value(key).is_some();
    Some(
        switch(&info.label, on)
            .on_toggle(move |b| Msg::Set(String::from(key), Value::bool(b)))
            .setting_row(icon, desc)
            .disabled(!known || !info.writable || s.is_pending(key))
            .key(key),
    )
}

fn look<B: Backend>(s: &Settings<B>) -> Node<Msg> {
    let mut v: Vec<Node<Msg>> = alloc::vec![h2("Vzhled")];
    if let Some(info) = s.info(SCHEME)
        && let Kind::Choice { options: opts } = &info.kind
    {
        let sw = s.tokens();
        let cards: Vec<Card> = opts
            .iter()
            .map(|o| {
                let (a, b) = match o.id.as_str() {
                    "light" => (sw.light, sw.light),
                    "dark" => (sw.dark, sw.dark),
                    _ => (sw.light, sw.dark),
                };
                Card::new(&o.label).swatch(a, b)
            })
            .collect();
        let ids: Vec<String> = opts.iter().map(|o| o.id.clone()).collect();
        let sel = match s.value(SCHEME) {
            Some(Value::Choice { v: c }) => ids.iter().position(|i| i == c).unwrap_or(0),
            _ => 0,
        };
        v.push(h3("Motiv"));
        v.push(
            ui::choice_cards(cards, sel)
                .on_pick(move |k| Msg::Set(String::from(SCHEME), Value::Choice { v: ids.get(k).cloned().unwrap_or_default() }))
                .disabled(s.value(SCHEME).is_none() || s.is_pending(SCHEME))
                .key("motiv"),
        );
        v.push(note("„Podle denní doby“ přepíná podle východu a západu slunce v časovém pásmu systému. Když právě píšeš, přepnutí počká."));
    }
    v.push(h3("Písmo"));
    v.push(label("Písmo systému").setting_row("textsize", "Inter; v terminálu JetBrains Mono"));
    column(v)
}

fn accessibility<B: Backend>(s: &Settings<B>) -> Node<Msg> {
    let mut v: Vec<Node<Msg>> = alloc::vec![
        h2("Přístupnost"),
        note("Každá aplikace posílá kompozitoru strom přístupnosti (role, popisky, stavy). Proto tyto volby fungují všude stejně, i u vlastního titulku okna."),
        h3("Zrak"),
    ];
    v.extend(bool_row(s, CONTRAST, "contrast", "Text 7 : 1, hranice prvků 4,5 : 1, bez stínů a průhlednosti."));
    // Ctecka obrazovky: radek z navrhu, sluzba zatim neni.
    v.push(label("Čtečka obrazovky").setting_row("eye", "Zatím není: strom přístupnosti už aplikace posílají, čtečka ho zatím nečte."));
    v.push(h3("Pohyb"));
    v.extend(bool_row(s, MOTION, "gauge", "Změna motivu a přechody proběhnou bez animace."));
    if s.info(TARGETS).is_some() {
        let t = s.tokens();
        v.push(h3("Ovládání"));
        v.extend(bool_row(s, TARGETS, "accessibility", &alloc::format!("Nejmenší cíl {} px místo {} px.", t.hit_touch, t.hit_fine)));
    }
    column(v)
}
