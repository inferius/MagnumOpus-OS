//! Emulator terminalu pro programy v surovem rezimu (editory, `top`,
//! interaktivni `ssh`; `docs/cs/navrh-shell.md`, kapitola Surovy terminal).
//!
//! Bezi v relaci shellu (stav prezije odpojeni okna): bajty programu
//! (sekvence VT/xterm, parser `vte`) meni mrizku ([`Grid`]); oknu jdou jen
//! zmenene useky radku ([`Emu::take_changes`]). Podmnozina xterm: kurzor,
//! mazani, vkladani, oblast rolovani, SGR (barvy 16/256/truecolor), hlavni
//! a alternativni obrazovka, rezimy (aplikacni kurzor, autowrap, bracketed
//! paste, hlaseni mysi 1000/1002/1003 a SGR 1006), odpovedi DSR a DA.
//! Zatim ne: siroke znaky (vsechny 1 bunka), kombinovane znaky, DCS.

pub mod grid;
pub mod input;

use alloc::vec::Vec;

pub use grid::{Cell, Color, Grid, attr};

/// `ONLCR`: LF -> CR LF (terminal v kanonickem rezimu; surovy ho vypne).
pub fn onlcr(data: &[u8]) -> alloc::borrow::Cow<'_, [u8]> {
    if !data.contains(&0x0a) {
        return alloc::borrow::Cow::Borrowed(data);
    }
    let mut out = Vec::with_capacity(data.len() + 16);
    for &b in data {
        if b == 0x0a {
            out.push(0x0d);
        }
        out.push(b);
    }
    alloc::borrow::Cow::Owned(out)
}

/// Hlaseni mysi (xterm).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Mouse {
    #[default]
    Off,
    /// 1000: stisk a uvolneni, kolecko.
    Click,
    /// 1002: i tah se stisknutym tlacitkem.
    Drag,
    /// 1003: kazdy pohyb.
    Any,
}

/// Rezimy, ktere program zapina sekvencemi.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Modes {
    /// DECCKM: sipky jako `ESC O A`.
    pub app_cursor: bool,
    pub cursor_visible: bool,
    pub autowrap: bool,
    pub bracketed_paste: bool,
    pub mouse: Mouse,
    /// 1006: hlaseni mysi ve tvaru SGR (`ESC [ < b ; x ; y M`).
    pub mouse_sgr: bool,
    /// Alternativni obrazovka (1049/1047/47).
    pub alt_screen: bool,
}

impl Default for Modes {
    fn default() -> Self {
        Modes { app_cursor: false, cursor_visible: true, autowrap: true, bracketed_paste: false, mouse: Mouse::Off, mouse_sgr: false, alt_screen: false }
    }
}

/// Zmeneny usek radku: radek, prvni sloupec, bunky.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Span {
    pub row: u16,
    pub col: u16,
    pub cells: Vec<Cell>,
}

#[derive(Debug, Clone, Copy, Default)]
struct Saved {
    row: u16,
    col: u16,
    pen: Cell,
}

struct State {
    main: Grid,
    alt: Grid,
    row: u16,
    col: u16,
    /// Znak na poslednim sloupci: zalomeni az pred dalsim znakem.
    wrap_pending: bool,
    pen: Cell,
    saved: Saved,
    top: u16,
    bottom: u16,
    modes: Modes,
    /// Odpovedi programu (DSR, DA): jdou na jeho stdin.
    replies: Vec<u8>,
}

impl State {
    fn grid(&mut self) -> &mut Grid {
        if self.modes.alt_screen { &mut self.alt } else { &mut self.main }
    }

    fn size(&self) -> (u16, u16) {
        (self.main.cols, self.main.rows)
    }

    fn blank(&self) -> Cell {
        Cell { ch: ' ', fg: self.pen.fg, bg: self.pen.bg, attrs: 0 }
    }

    fn newline(&mut self) {
        let blank = self.blank();
        if self.row == self.bottom {
            let (t, b) = (self.top, self.bottom);
            self.grid().scroll_up(t, b, 1, blank);
        } else if self.row + 1 < self.size().1 {
            self.row += 1;
        }
    }

    fn put(&mut self, ch: char) {
        let (cols, _) = self.size();
        if self.wrap_pending {
            self.wrap_pending = false;
            if self.modes.autowrap {
                self.col = 0;
                self.newline();
            }
        }
        let mut c = self.pen;
        c.ch = ch;
        let (r, col) = (self.row, self.col);
        self.grid().set(r, col, c);
        if self.col + 1 >= cols {
            self.wrap_pending = true;
        } else {
            self.col += 1;
        }
    }

    fn goto(&mut self, row: u16, col: u16) {
        let (cols, rows) = self.size();
        self.row = row.min(rows - 1);
        self.col = col.min(cols - 1);
        self.wrap_pending = false;
    }

    fn sgr(&mut self, params: &[u16]) {
        let mut i = 0;
        if params.is_empty() {
            self.pen = Cell::default();
            return;
        }
        while i < params.len() {
            let p = params[i];
            match p {
                0 => self.pen = Cell::default(),
                1 => self.pen.attrs |= attr::BOLD,
                2 => self.pen.attrs |= attr::DIM,
                3 => self.pen.attrs |= attr::ITALIC,
                4 => self.pen.attrs |= attr::UNDERLINE,
                7 => self.pen.attrs |= attr::INVERSE,
                8 => self.pen.attrs |= attr::HIDDEN,
                9 => self.pen.attrs |= attr::STRIKE,
                21 | 22 => self.pen.attrs &= !(attr::BOLD | attr::DIM),
                23 => self.pen.attrs &= !attr::ITALIC,
                24 => self.pen.attrs &= !attr::UNDERLINE,
                27 => self.pen.attrs &= !attr::INVERSE,
                28 => self.pen.attrs &= !attr::HIDDEN,
                29 => self.pen.attrs &= !attr::STRIKE,
                30..=37 => self.pen.fg = Color::Idx((p - 30) as u8),
                39 => self.pen.fg = Color::Default,
                40..=47 => self.pen.bg = Color::Idx((p - 40) as u8),
                49 => self.pen.bg = Color::Default,
                90..=97 => self.pen.fg = Color::Idx((p - 90 + 8) as u8),
                100..=107 => self.pen.bg = Color::Idx((p - 100 + 8) as u8),
                38 | 48 => {
                    let c = match params.get(i + 1) {
                        Some(5) => {
                            i += 2;
                            params.get(i).map(|v| Color::Idx(*v as u8))
                        }
                        Some(2) => {
                            i += 4;
                            match (params.get(i - 2), params.get(i - 1), params.get(i)) {
                                (Some(r), Some(g), Some(b)) => Some(Color::Rgb(*r as u8, *g as u8, *b as u8)),
                                _ => None,
                            }
                        }
                        _ => None,
                    };
                    if let Some(c) = c {
                        if p == 38 { self.pen.fg = c } else { self.pen.bg = c }
                    }
                }
                _ => {}
            }
            i += 1;
        }
    }

    fn private_mode(&mut self, p: u16, on: bool) {
        match p {
            1 => self.modes.app_cursor = on,
            7 => self.modes.autowrap = on,
            25 => self.modes.cursor_visible = on,
            1000 => self.modes.mouse = if on { Mouse::Click } else { Mouse::Off },
            1002 => self.modes.mouse = if on { Mouse::Drag } else { Mouse::Off },
            1003 => self.modes.mouse = if on { Mouse::Any } else { Mouse::Off },
            1006 => self.modes.mouse_sgr = on,
            2004 => self.modes.bracketed_paste = on,
            47 | 1047 | 1049 => {
                if on == self.modes.alt_screen {
                    return;
                }
                if p == 1049 && on {
                    self.saved = Saved { row: self.row, col: self.col, pen: self.pen };
                }
                self.modes.alt_screen = on;
                if on {
                    let (c, r) = self.size();
                    self.alt = Grid::new(c, r);
                } else {
                    self.main.mark_all();
                    if p == 1049 {
                        let s = self.saved;
                        self.pen = s.pen;
                        self.goto(s.row, s.col);
                    }
                }
            }
            _ => {}
        }
    }
}

impl vte::Perform for State {
    fn print(&mut self, c: char) {
        self.put(c);
    }

    fn execute(&mut self, b: u8) {
        match b {
            b'\n' | 0x0b | 0x0c => {
                self.wrap_pending = false;
                self.newline();
            }
            b'\r' => {
                self.col = 0;
                self.wrap_pending = false;
            }
            0x08 => {
                self.col = self.col.saturating_sub(1);
                self.wrap_pending = false;
            }
            b'\t' => {
                let (cols, _) = self.size();
                self.col = ((self.col / 8 + 1) * 8).min(cols - 1);
            }
            _ => {}
        }
    }

    fn csi_dispatch(&mut self, params: &vte::Params, inter: &[u8], _ignore: bool, action: char) {
        let ps: Vec<u16> = params.iter().map(|p| p.first().copied().unwrap_or(0)).collect();
        let n = |i: usize| ps.get(i).copied().filter(|v| *v > 0).unwrap_or(1);
        let (cols, rows) = self.size();
        let blank = self.blank();
        if inter == [b'?'] {
            if matches!(action, 'h' | 'l') {
                for p in &ps {
                    self.private_mode(*p, action == 'h');
                }
            }
            return;
        }
        if !inter.is_empty() {
            return;
        }
        match action {
            'A' => self.goto(self.row.saturating_sub(n(0)), self.col),
            'B' | 'e' => self.goto(self.row.saturating_add(n(0)), self.col),
            'C' | 'a' => self.goto(self.row, self.col.saturating_add(n(0))),
            'D' => self.goto(self.row, self.col.saturating_sub(n(0))),
            'E' => self.goto(self.row.saturating_add(n(0)), 0),
            'F' => self.goto(self.row.saturating_sub(n(0)), 0),
            'G' | '`' => self.goto(self.row, n(0) - 1),
            'd' => self.goto(n(0) - 1, self.col),
            'H' | 'f' => self.goto(n(0) - 1, n(1) - 1),
            'J' => {
                let (r, c) = (self.row, self.col);
                let mode = ps.first().copied().unwrap_or(0);
                let g = self.grid();
                match mode {
                    0 => {
                        g.clear(r, c, cols, blank);
                        for y in r + 1..rows {
                            g.clear(y, 0, cols, blank);
                        }
                    }
                    1 => {
                        for y in 0..r {
                            g.clear(y, 0, cols, blank);
                        }
                        g.clear(r, 0, c + 1, blank);
                    }
                    _ => {
                        for y in 0..rows {
                            g.clear(y, 0, cols, blank);
                        }
                    }
                }
            }
            'K' => {
                let (r, c) = (self.row, self.col);
                let g = self.grid();
                match ps.first().copied().unwrap_or(0) {
                    0 => g.clear(r, c, cols, blank),
                    1 => g.clear(r, 0, c + 1, blank),
                    _ => g.clear(r, 0, cols, blank),
                }
            }
            'X' => {
                let (r, c) = (self.row, self.col);
                self.grid().clear(r, c, c.saturating_add(n(0)), blank);
            }
            '@' => {
                let (r, c) = (self.row, self.col);
                self.grid().insert_cells(r, c, n(0), blank);
            }
            'P' => {
                let (r, c) = (self.row, self.col);
                self.grid().delete_cells(r, c, n(0), blank);
            }
            'L' | 'M' => {
                if self.row >= self.top && self.row <= self.bottom {
                    let (r, b) = (self.row, self.bottom);
                    if action == 'L' { self.grid().scroll_down(r, b, n(0), blank) } else { self.grid().scroll_up(r, b, n(0), blank) }
                }
            }
            'S' => {
                let (t, b) = (self.top, self.bottom);
                self.grid().scroll_up(t, b, n(0), blank);
            }
            'T' => {
                let (t, b) = (self.top, self.bottom);
                self.grid().scroll_down(t, b, n(0), blank);
            }
            'm' => self.sgr(&ps),
            'r' => {
                let top = n(0) - 1;
                let bottom = ps.get(1).copied().filter(|v| *v > 0).unwrap_or(rows) - 1;
                if top < bottom && bottom < rows {
                    self.top = top;
                    self.bottom = bottom;
                    self.goto(0, 0);
                }
            }
            's' => self.saved = Saved { row: self.row, col: self.col, pen: self.pen },
            'u' => {
                let s = self.saved;
                self.goto(s.row, s.col);
            }
            'n' => match ps.first().copied().unwrap_or(0) {
                5 => self.replies.extend_from_slice(b"\x1b[0n"),
                6 => self.replies.extend_from_slice(alloc::format!("\x1b[{};{}R", self.row + 1, self.col + 1).as_bytes()),
                _ => {}
            },
            'c' => self.replies.extend_from_slice(b"\x1b[?62;22c"),
            _ => {}
        }
    }

    fn esc_dispatch(&mut self, inter: &[u8], _ignore: bool, b: u8) {
        if !inter.is_empty() {
            return;
        }
        let blank = self.blank();
        match b {
            b'7' => self.saved = Saved { row: self.row, col: self.col, pen: self.pen },
            b'8' => {
                let s = self.saved;
                self.pen = s.pen;
                self.goto(s.row, s.col);
            }
            b'D' => self.newline(),
            b'E' => {
                self.col = 0;
                self.newline();
            }
            b'M' => {
                if self.row == self.top {
                    let (t, bt) = (self.top, self.bottom);
                    self.grid().scroll_down(t, bt, 1, blank);
                } else {
                    self.row = self.row.saturating_sub(1);
                }
            }
            b'c' => {
                let (c, r) = self.size();
                *self = State::new(c, r);
            }
            _ => {}
        }
    }
}

impl State {
    fn new(cols: u16, rows: u16) -> Self {
        let main = Grid::new(cols, rows);
        let (c, r) = (main.cols, main.rows);
        State {
            main,
            alt: Grid::new(c, r),
            row: 0,
            col: 0,
            wrap_pending: false,
            pen: Cell::default(),
            saved: Saved::default(),
            top: 0,
            bottom: r - 1,
            modes: Modes::default(),
            replies: Vec::new(),
        }
    }
}

/// Emulator (parser + stav + posledni stav odeslany oknu).
pub struct Emu {
    parser: vte::Parser,
    st: State,
    /// Obrazovka posledne poslana oknu (rozdil = zmenene useky).
    sent: Vec<Vec<Cell>>,
    sent_alt: bool,
}

impl Emu {
    pub fn new(cols: u16, rows: u16) -> Self {
        let st = State::new(cols, rows);
        let (c, r) = st.size();
        Emu { parser: vte::Parser::new(), st, sent: alloc::vec![alloc::vec![Cell { ch: '\0', ..Cell::default() }; c as usize]; r as usize], sent_alt: false }
    }

    /// Bajty programu.
    pub fn feed(&mut self, data: &[u8]) {
        self.parser.advance(&mut self.st, data);
    }

    pub fn size(&self) -> (u16, u16) {
        self.st.size()
    }

    pub fn resize(&mut self, cols: u16, rows: u16) {
        self.st.main.resize(cols, rows);
        self.st.alt.resize(cols, rows);
        let (c, r) = self.st.size();
        self.st.top = 0;
        self.st.bottom = r - 1;
        self.st.goto(self.st.row, self.st.col);
        self.sent = alloc::vec![alloc::vec![Cell { ch: '\0', ..Cell::default() }; c as usize]; r as usize];
    }

    /// Zobrazena obrazovka.
    pub fn grid(&self) -> &Grid {
        if self.st.modes.alt_screen { &self.st.alt } else { &self.st.main }
    }

    pub fn cursor(&self) -> (u16, u16) {
        (self.st.row, self.st.col)
    }

    pub fn modes(&self) -> Modes {
        self.st.modes
    }

    /// Odpovedi pro program (na jeho stdin).
    pub fn take_replies(&mut self) -> Vec<u8> {
        core::mem::take(&mut self.st.replies)
    }

    /// Zmenene useky zobrazene obrazovky od posledniho volani (po
    /// prepnuti obrazovky nebo zmene velikosti vsechny radky).
    pub fn take_changes(&mut self) -> Vec<Span> {
        let alt = self.st.modes.alt_screen;
        if alt != self.sent_alt {
            self.sent_alt = alt;
            for r in &mut self.sent {
                for c in r.iter_mut() {
                    c.ch = '\0';
                }
            }
        }
        let g = if alt { &mut self.st.alt } else { &mut self.st.main };
        let dirty = g.take_dirty();
        let mut out = Vec::new();
        for row in dirty {
            let now = g.row(row);
            let was = &mut self.sent[row as usize];
            let first = now.iter().zip(was.iter()).position(|(a, b)| a != b);
            let Some(first) = first else { continue };
            let last = now.iter().zip(was.iter()).rposition(|(a, b)| a != b).unwrap_or(first);
            out.push(Span { row, col: first as u16, cells: now[first..=last].to_vec() });
            was[first..=last].copy_from_slice(&now[first..=last]);
        }
        out
    }

    /// Cela obrazovka jako sekvence VT (okno VT pripojene uprostred behu:
    /// smazat, radky s barvami, kurzor, rezimy mysi a kurzoru).
    pub fn ansi(&self) -> Vec<u8> {
        use alloc::string::String;
        let g = self.grid();
        let mut s = String::from("\x1b[0m\x1b[H\x1b[2J");
        let color = |c: Color, fg: bool| -> String {
            match c {
                Color::Default => String::from(if fg { "39" } else { "49" }),
                Color::Idx(i) => alloc::format!("{};5;{i}", if fg { 38 } else { 48 }),
                Color::Rgb(r, gg, b) => alloc::format!("{};2;{r};{gg};{b}", if fg { 38 } else { 48 }),
            }
        };
        for r in 0..g.rows {
            s.push_str(&alloc::format!("\x1b[{};1H", r + 1));
            let mut last: Option<(Color, Color, u8)> = None;
            for c in g.row(r) {
                let k = (c.fg, c.bg, c.attrs);
                if last != Some(k) {
                    s.push_str(&alloc::format!("\x1b[0;{};{}", color(c.fg, true), color(c.bg, false)));
                    for (bit, code) in [(attr::BOLD, 1), (attr::DIM, 2), (attr::ITALIC, 3), (attr::UNDERLINE, 4), (attr::INVERSE, 7), (attr::HIDDEN, 8), (attr::STRIKE, 9)] {
                        if c.attrs & bit != 0 {
                            s.push_str(&alloc::format!(";{code}"));
                        }
                    }
                    s.push('m');
                    last = Some(k);
                }
                s.push(c.ch);
            }
        }
        let m = self.st.modes;
        s.push_str(&alloc::format!("\x1b[0m\x1b[{};{}H", self.st.row + 1, self.st.col + 1));
        s.push_str(if m.cursor_visible { "\x1b[?25h" } else { "\x1b[?25l" });
        s.push_str(if m.app_cursor { "\x1b[?1h" } else { "\x1b[?1l" });
        let mouse = match m.mouse {
            Mouse::Off => "\x1b[?1000l",
            Mouse::Click => "\x1b[?1000h",
            Mouse::Drag => "\x1b[?1002h",
            Mouse::Any => "\x1b[?1003h",
        };
        s.push_str(mouse);
        if m.mouse_sgr {
            s.push_str("\x1b[?1006h");
        }
        if m.bracketed_paste {
            s.push_str("\x1b[?2004h");
        }
        s.into_bytes()
    }

    /// Cela obrazovka znovu (nove pripojene okno).
    pub fn snapshot(&mut self) -> Vec<Span> {
        for r in &mut self.sent {
            for c in r.iter_mut() {
                c.ch = '\0';
            }
        }
        let g = if self.st.modes.alt_screen { &mut self.st.alt } else { &mut self.st.main };
        g.mark_all();
        self.take_changes()
    }
}

#[cfg(test)]
mod tests;
