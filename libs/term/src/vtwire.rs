//! Kodovani zprav suroveho terminalu (`proto`): useky bunek, klavesy,
//! mys. Oddelene od `proto.rs` kvuli velikosti souboru.

use alloc::vec::Vec;

use crate::emu::input::MouseEv;
use crate::emu::{Cell, Color, Span};
use crate::proto::{DecodeError, R, W};
use crate::ui::Key;

/// Nejvic useku a bunek v jedne zprave (200x60 se vejde).
pub const MAX_SPANS: usize = 512;
pub const MAX_CELLS: usize = 1024;

fn put_color(w: &mut W, c: Color) {
    match c {
        Color::Default => w.u8(0),
        Color::Idx(i) => {
            w.u8(1);
            w.u8(i);
        }
        Color::Rgb(r, g, b) => {
            w.u8(2);
            w.u8(r);
            w.u8(g);
            w.u8(b);
        }
    }
}

fn get_color(r: &mut R<'_>) -> Result<Color, DecodeError> {
    Ok(match r.u8()? {
        0 => Color::Default,
        1 => Color::Idx(r.u8()?),
        2 => Color::Rgb(r.u8()?, r.u8()?, r.u8()?),
        _ => return Err(DecodeError),
    })
}

pub fn put_spans(w: &mut W, spans: &[Span]) {
    w.u32(spans.len() as u32);
    for s in spans {
        w.u16(s.row);
        w.u16(s.col);
        w.u32(s.cells.len() as u32);
        for c in &s.cells {
            w.u32(c.ch as u32);
            put_color(w, c.fg);
            put_color(w, c.bg);
            w.u8(c.attrs);
        }
    }
}

pub fn get_spans(r: &mut R<'_>) -> Result<Vec<Span>, DecodeError> {
    let n = r.u32()? as usize;
    if n > MAX_SPANS {
        return Err(DecodeError);
    }
    let mut out = Vec::with_capacity(n);
    for _ in 0..n {
        let (row, col) = (r.u16()?, r.u16()?);
        let k = r.u32()? as usize;
        if k > MAX_CELLS {
            return Err(DecodeError);
        }
        let mut cells = Vec::with_capacity(k);
        for _ in 0..k {
            let ch = char::from_u32(r.u32()?).ok_or(DecodeError)?;
            cells.push(Cell { ch, fg: get_color(r)?, bg: get_color(r)?, attrs: r.u8()? });
        }
        out.push(Span { row, col, cells });
    }
    Ok(out)
}

pub fn put_key(w: &mut W, k: &Key) {
    let (tag, ch) = match k {
        Key::Char(c) => (1, *c as u32),
        Key::Enter => (2, 0),
        Key::Backspace => (3, 0),
        Key::Delete => (4, 0),
        Key::Left => (5, 0),
        Key::Right => (6, 0),
        Key::Up => (7, 0),
        Key::Down => (8, 0),
        Key::Home => (9, 0),
        Key::End => (10, 0),
        Key::PageUp => (11, 0),
        Key::PageDown => (12, 0),
        Key::Tab => (13, 0),
        Key::BackTab => (14, 0),
        Key::Esc => (15, 0),
        Key::ScrollPageUp => (16, 0),
        Key::ScrollPageDown => (17, 0),
        Key::Wheel(n) => (18, *n as u32),
        Key::AltLeft => (19, 0),
        Key::AltRight => (20, 0),
        Key::Ctrl(c) => (21, *c as u32),
    };
    w.u8(tag);
    w.u32(ch);
}

pub fn get_key(r: &mut R<'_>) -> Result<Key, DecodeError> {
    let (tag, v) = (r.u8()?, r.u32()?);
    let ch = || char::from_u32(v).ok_or(DecodeError);
    Ok(match tag {
        1 => Key::Char(ch()?),
        2 => Key::Enter,
        3 => Key::Backspace,
        4 => Key::Delete,
        5 => Key::Left,
        6 => Key::Right,
        7 => Key::Up,
        8 => Key::Down,
        9 => Key::Home,
        10 => Key::End,
        11 => Key::PageUp,
        12 => Key::PageDown,
        13 => Key::Tab,
        14 => Key::BackTab,
        15 => Key::Esc,
        16 => Key::ScrollPageUp,
        17 => Key::ScrollPageDown,
        18 => Key::Wheel(v as i32),
        19 => Key::AltLeft,
        20 => Key::AltRight,
        21 => Key::Ctrl(ch()?),
        _ => return Err(DecodeError),
    })
}

pub fn put_mouse(w: &mut W, ev: &MouseEv) {
    match *ev {
        MouseEv::Press { button, col, row } => {
            w.u8(1);
            w.u8(button);
            w.u16(col);
            w.u16(row);
        }
        MouseEv::Release { button, col, row } => {
            w.u8(2);
            w.u8(button);
            w.u16(col);
            w.u16(row);
        }
        MouseEv::Move { button, col, row } => {
            w.u8(3);
            w.u8(button.unwrap_or(0xff));
            w.u16(col);
            w.u16(row);
        }
        MouseEv::Wheel { up, col, row } => {
            w.u8(4);
            w.u8(up as u8);
            w.u16(col);
            w.u16(row);
        }
    }
}

pub fn get_mouse(r: &mut R<'_>) -> Result<MouseEv, DecodeError> {
    let (tag, b, col, row) = (r.u8()?, r.u8()?, r.u16()?, r.u16()?);
    Ok(match tag {
        1 if b < 3 => MouseEv::Press { button: b, col, row },
        2 if b < 3 => MouseEv::Release { button: b, col, row },
        3 => MouseEv::Move { button: (b < 3).then_some(b), col, row },
        4 => MouseEv::Wheel { up: b != 0, col, row },
        _ => return Err(DecodeError),
    })
}
