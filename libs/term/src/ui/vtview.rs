//! Okno terminalu se surovym terminalem programu (`crate::emu`): mrizka
//! od relace (`VtStart`, `VtCells`), klavesy a mys programu, zmena
//! velikosti. Okno VT pres SSH (`App::vt_raw`) dostava misto bunek bajty
//! programu (`VtRaw`, passthrough) a preda je ven beze zmeny.

use alloc::vec;
use alloc::vec::Vec;

use crate::emu::input::MouseEv;
use crate::emu::{Cell, Color, Span, attr};
use crate::proto::{ClientMsg, ServerMsg};
use crate::theme::{Rgb, Style, Theme};

use super::draw::Line;
use super::{App, Key};

/// Obrazovka programu v okne.
#[derive(Debug, Clone)]
pub struct VtView {
    pub block: u64,
    pub cols: u16,
    pub rows: u16,
    pub cells: Vec<Cell>,
    pub cursor: (u16, u16),
    pub cursor_visible: bool,
    /// Program chce mys (hlaseni xterm).
    pub mouse: bool,
}

impl VtView {
    fn new(block: u64, cols: u16, rows: u16) -> Self {
        VtView { block, cols, rows, cells: vec![Cell::default(); cols as usize * rows as usize], cursor: (0, 0), cursor_visible: true, mouse: false }
    }

    fn apply(&mut self, spans: &[Span]) {
        for s in spans {
            if s.row >= self.rows {
                continue;
            }
            for (i, c) in s.cells.iter().enumerate() {
                let col = s.col as usize + i;
                if col < self.cols as usize {
                    self.cells[s.row as usize * self.cols as usize + col] = *c;
                }
            }
        }
    }

    /// Text radku (pristupnost: ctecka dostane mrizku po radcich).
    pub fn row_text(&self, row: u16) -> alloc::string::String {
        let s = row as usize * self.cols as usize;
        let t: alloc::string::String = self.cells[s..s + self.cols as usize].iter().map(|c| c.ch).collect();
        alloc::string::String::from(t.trim_end())
    }
}

/// Zakladni paleta (xterm).
const BASE: [Rgb; 16] = [
    Rgb(0x00, 0x00, 0x00),
    Rgb(0xcd, 0x31, 0x31),
    Rgb(0x0d, 0xbc, 0x79),
    Rgb(0xe5, 0xe5, 0x10),
    Rgb(0x24, 0x72, 0xc8),
    Rgb(0xbc, 0x3f, 0xbc),
    Rgb(0x11, 0xa8, 0xcd),
    Rgb(0xe5, 0xe5, 0xe5),
    Rgb(0x66, 0x66, 0x66),
    Rgb(0xf1, 0x4c, 0x4c),
    Rgb(0x23, 0xd1, 0x8b),
    Rgb(0xf5, 0xf5, 0x43),
    Rgb(0x3b, 0x8e, 0xea),
    Rgb(0xd6, 0x70, 0xd6),
    Rgb(0x29, 0xb8, 0xdb),
    Rgb(0xff, 0xff, 0xff),
];

/// Barva palety 0..=255 (16 zakladnich, krychle 6x6x6, sede).
pub fn indexed(i: u8) -> Rgb {
    match i {
        0..=15 => BASE[i as usize],
        16..=231 => {
            let v = i - 16;
            let c = |x: u8| if x == 0 { 0 } else { 55 + x * 40 };
            Rgb(c(v / 36), c((v / 6) % 6), c(v % 6))
        }
        _ => {
            let g = 8 + (i - 232) * 10;
            Rgb(g, g, g)
        }
    }
}

fn rgb(c: Color, default: Rgb) -> Rgb {
    match c {
        Color::Default => default,
        Color::Idx(i) => indexed(i),
        Color::Rgb(r, g, b) => Rgb(r, g, b),
    }
}

/// Barvy bunky (popredi, pozadi) s atributy inverze a skryti.
fn colors(c: &Cell, t: &Theme) -> (Rgb, Rgb) {
    let (mut fg, mut bg) = (rgb(c.fg, t.ui.fg), rgb(c.bg, t.ui.bg));
    if c.attrs & attr::INVERSE != 0 {
        core::mem::swap(&mut fg, &mut bg);
    }
    if c.attrs & attr::HIDDEN != 0 {
        fg = bg;
    }
    (fg, bg)
}

impl App {
    /// Zprava suroveho terminalu; `true` = zpracovana.
    pub(super) fn vt_msg(&mut self, m: &ServerMsg) -> bool {
        match m {
            ServerMsg::VtStart { block, cols, rows, .. } => {
                self.vt = Some(VtView::new(*block, *cols, *rows));
            }
            ServerMsg::VtCells { block, spans, cursor, cursor_visible, mouse, .. } => {
                if let Some(v) = self.vt.as_mut().filter(|v| v.block == *block) {
                    v.apply(spans);
                    v.cursor = *cursor;
                    v.cursor_visible = *cursor_visible;
                    v.mouse = *mouse;
                }
            }
            ServerMsg::VtRaw { data, .. } => {
                if self.vt_raw {
                    self.vt_bytes.extend_from_slice(data);
                }
            }
            ServerMsg::VtEnd { block, .. } => {
                if self.vt.as_ref().is_some_and(|v| v.block == *block) {
                    self.vt = None;
                }
                self.vt_raw_active = false;
            }
            _ => return false,
        }
        if let ServerMsg::VtStart { .. } = m {
            self.vt_raw_active = self.vt_raw;
        }
        true
    }

    /// Bezi surovy terminal programu (klavesy patri programu)?
    pub fn vt_active(&self) -> bool {
        self.vt.is_some() || self.vt_raw_active
    }

    /// Klavesa pro program; `false` = surovy terminal nebezi.
    pub(super) fn vt_key(&mut self, k: &Key) -> bool {
        if !self.vt_active() || self.session == 0 {
            return false;
        }
        self.out.push(ClientMsg::Key { session: self.session, key: k.clone() });
        true
    }

    /// Mys v mrizce programu (okno GUI); `false` = program mys nechce.
    pub fn vt_mouse(&mut self, ev: MouseEv) -> bool {
        if self.vt.as_ref().is_none_or(|v| !v.mouse) || self.session == 0 {
            return false;
        }
        self.out.push(ClientMsg::Mouse { session: self.session, ev });
        true
    }

    /// Vlozeny text pro program (schranka).
    pub fn vt_paste(&mut self, text: &str) -> bool {
        if !self.vt_active() || self.session == 0 {
            return false;
        }
        self.out.push(ClientMsg::Paste { session: self.session, text: text.into() });
        true
    }

    /// Bajty vstupu od terminalu VT (SSH) pro program, beze zmeny.
    pub fn vt_raw_input(&mut self, data: &[u8]) -> bool {
        if !self.vt_raw_active || self.session == 0 {
            return false;
        }
        self.out.push(ClientMsg::RawInput { session: self.session, data: data.to_vec() });
        true
    }

    /// Bajty programu pro okno VT (passthrough).
    pub fn take_vt_bytes(&mut self) -> Vec<u8> {
        core::mem::take(&mut self.vt_bytes)
    }

    /// Okno zmenilo velikost: relace ji preda programu.
    pub(super) fn vt_resized(&mut self) {
        if self.session != 0 {
            self.out.push(ClientMsg::Resize { session: self.session, cols: self.cols as u16, rows: self.rows as u16 });
        }
    }

    /// Snimek se surovym terminalem: radky mrizky (kurzor inverzne).
    pub(super) fn vt_draw(&self, v: &VtView) -> Vec<Line> {
        let t = &self.theme;
        let mut out = Vec::with_capacity(v.rows as usize);
        for r in 0..v.rows {
            let mut l = Line::new();
            let row = &v.cells[r as usize * v.cols as usize..(r as usize + 1) * v.cols as usize];
            // Useky stejneho stylu (mene useku = rychlejsi kresleni).
            let mut run = alloc::string::String::new();
            let mut cur: Option<(Rgb, Rgb, u8)> = None;
            for (c_i, c) in row.iter().enumerate() {
                let (mut fg, mut bg) = colors(c, t);
                if v.cursor_visible && v.cursor == (r, c_i as u16) {
                    core::mem::swap(&mut fg, &mut bg);
                }
                let key = (fg, bg, c.attrs & (attr::BOLD | attr::ITALIC | attr::UNDERLINE));
                if cur != Some(key) {
                    if let Some((f, b, a)) = cur.take() {
                        l.push_bg(Some(style(f, a)), b, &run);
                        run.clear();
                    }
                    cur = Some(key);
                }
                run.push(if c.ch == '\0' { ' ' } else { c.ch });
            }
            if let Some((f, b, a)) = cur {
                l.push_bg(Some(style(f, a)), b, &run);
            }
            out.push(l);
        }
        out
    }
}

fn style(fg: Rgb, a: u8) -> Style {
    Style { fg, bold: a & attr::BOLD != 0, italic: a & attr::ITALIC != 0, underline: a & attr::UNDERLINE != 0 }
}
