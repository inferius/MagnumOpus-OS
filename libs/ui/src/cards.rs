//! Karty vyberu (`choice_cards`, design/nastaveni.html `.themes`, `.prof`):
//! jedna volba z nekolika jako karty vedle sebe. Karta ma volitelny nahled
//! (dve barvy, napr. motiv svetly / tmavy), nebo dlazdici s ikonou, tucny
//! titulek a popis. Chovani jako segmentovy prepinac: skupina radio
//! (pristupnost `Segmented` s uzly `Radio`), sipky meni volbu, klik
//! vybere.
//!
//! Vzhled: okraj 2 px `border` (najeti `border_strong`), vybrana karta
//! okraj `accent` a podklad `accent_soft`, zaobleni `radius.card`, odsazeni
//! `s3`, nahled vysoky `2 x hit_min` se zaoblenim `radius.badge`
//! a okrajem `border`.

use alloc::string::String;
use alloc::vec::Vec;

use gfx::{Canvas, Rect};

use crate::layout::ElemKind;
use crate::{State, Ui};

/// Karta vyberu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Card {
    pub title: String,
    /// Popis pod titulkem (prazdny = bez popisu).
    pub desc: String,
    /// Dlazdice s ikonou nad titulkem (`.prof .pi`).
    pub icon: Option<&'static str>,
    /// Nahled dvou barev vedle sebe (`.themes .pv`), premultiplied
    /// `0xAARRGGBB` z tokenu motivu, ne pevna cisla.
    pub swatch: Option<(u32, u32)>,
}

impl Card {
    pub fn new(title: &str) -> Self {
        Card { title: String::from(title), desc: String::new(), icon: None, swatch: None }
    }

    pub fn desc(mut self, d: &str) -> Self {
        self.desc = String::from(d);
        self
    }

    pub fn icon(mut self, name: &'static str) -> Self {
        self.icon = Some(name);
        self
    }

    pub fn swatch(mut self, left: u32, right: u32) -> Self {
        self.swatch = Some((left, right));
        self
    }
}

/// Rozmery karet: (nejmensi sirka karty, vyska).
pub(crate) fn cards_size(t: &crate::Look, cards: &[Card]) -> (u32, u32) {
    let th = &t.theme;
    let sp = &th.space;
    let min_w = th.size.hit_min * 5;
    let mut h = 2 * sp[3] + th.text.body_strong.line;
    if cards.iter().any(|c| c.swatch.is_some()) {
        h += th.size.hit_min * 2 + sp[2];
    }
    if cards.iter().any(|c| c.icon.is_some()) {
        h += th.size.bar_icon + sp[3];
    }
    if cards.iter().any(|c| !c.desc.is_empty()) {
        h += sp[1] + th.text.small.line;
    }
    (min_w * cards.len() as u32 + sp[3] * cards.len().saturating_sub(1) as u32, h)
}

impl<M: Clone> Ui<M> {
    /// Obdelniky karet prvku `i` (stejna sirka, mezera `s3`).
    pub(crate) fn card_rects(&self, i: usize) -> Vec<Rect> {
        let e = &self.elems[i];
        let ElemKind::Cards { cards, .. } = &e.kind else { return Vec::new() };
        let n = cards.len().max(1) as u32;
        let gap = self.look.theme.space[3];
        let w = e.rect.w.saturating_sub(gap * (n - 1)) / n;
        (0..cards.len()).map(|k| Rect::new(e.rect.x + (k as u32 * (w + gap)) as i32, e.rect.y, w, e.rect.h)).collect()
    }

    /// Nakresli karty prvku `i`.
    pub(crate) fn draw_cards(&mut self, c: &mut Canvas<'_>, i: usize, st: State) {
        let ElemKind::Cards { cards, selected, .. } = &self.elems[i].kind else { return };
        let (cards, selected) = (cards.clone(), *selected);
        let th = self.look.theme.clone();
        let col = &th.color;
        let sp = &th.space;
        let k_dis = if st.disabled { th.opacity.disabled } else { 255 };
        let fade = |x: u32| crate::draw::fade(x, col.surface, k_dis);
        let (px, py) = self.to_space(i, self.pointer.0, self.pointer.1);
        let hover_on = st.hover && !st.disabled;
        for (k, (card, r)) in cards.iter().zip(self.card_rects(i)).enumerate() {
            let on = k == selected;
            let edge = if on {
                col.accent
            } else if hover_on && r.contains(px, py) {
                col.border_strong
            } else {
                col.border
            };
            c.round_fill_bordered(r, th.radius.card, fade(if on { col.accent_soft } else { col.surface }), fade(edge), 2);
            if on && st.focus_visible {
                crate::draw::focus_ring(c, r, th.radius.card, th.size.focus_ring, th.size.focus_offset, col.focus);
            }
            let x = r.x + sp[3] as i32;
            let inner = r.w.saturating_sub(2 * sp[3]);
            let mut y = r.y + sp[3] as i32;
            if let Some((a, b)) = card.swatch {
                let ph = th.size.hit_min * 2;
                let pv = Rect::new(x, y, inner, ph);
                let old = c.clip();
                c.set_clip(old.intersect(&Rect::new(pv.x, pv.y, pv.w / 2, pv.h)));
                c.round_fill(pv, th.radius.badge, a);
                c.set_clip(old.intersect(&Rect::new(pv.x + (pv.w / 2) as i32, pv.y, pv.w - pv.w / 2, pv.h)));
                c.round_fill(pv, th.radius.badge, b);
                c.set_clip(old);
                c.round_stroke(pv, th.radius.badge, 1, fade(col.border));
                y += (ph + sp[2]) as i32;
            }
            if let Some(name) = card.icon {
                let s = th.size.bar_icon;
                let tile = Rect::new(x, y, s, s);
                c.round_fill(tile, th.radius.control, fade(if on { col.accent } else { col.surface_3 }));
                let is = th.size.icon_m;
                self.icons.draw(c, name, x + (s - is) as i32 / 2, y + (s - is) as i32 / 2, is, th.icon_stroke, fade(if on { col.on_accent } else { col.accent_ink }));
                y += (s + sp[3]) as i32;
            }
            let ts = th.text.body_strong;
            let f = self.look.face(ts);
            f.draw_ellipsized(c, x, y + f.baseline_in(ts.size, ts.line), &card.title, ts.size, fade(if on { col.accent_ink } else { col.ink }), inner);
            y += ts.line as i32;
            if !card.desc.is_empty() {
                y += sp[1] as i32;
                let ds = th.text.small;
                let f = self.look.face(ds);
                f.draw_ellipsized(c, x, y + f.baseline_in(ds.size, ds.line), &card.desc, ds.size, fade(col.ink_muted), inner);
            }
        }
    }
}

/// Karty vyberu: `selected` = index vybrane karty, zprava `on_pick`.
pub fn choice_cards<M>(cards: Vec<Card>, selected: usize) -> crate::Node<M> {
    crate::node::node(crate::node::Kind::Cards { cards, selected, on_select: None })
}
