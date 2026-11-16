//! Vstup pro program v surovem terminalu: klavesy okna ([`crate::ui::Key`])
//! a mys -> bajty podle rezimu, ktery program zapnul ([`super::Modes`]).

use alloc::vec::Vec;

use super::{Modes, Mouse};
use crate::ui::Key;

/// Bajty klavesy (xterm; sipky podle DECCKM).
pub fn key(k: &Key, m: &Modes) -> Vec<u8> {
    let arrow = |c: u8| -> Vec<u8> { if m.app_cursor { alloc::vec![0x1b, b'O', c] } else { alloc::vec![0x1b, b'[', c] } };
    match k {
        Key::Char(c) => {
            let mut b = [0u8; 4];
            c.encode_utf8(&mut b).as_bytes().to_vec()
        }
        Key::Enter => alloc::vec![b'\r'],
        Key::Backspace => alloc::vec![0x7f],
        Key::Tab => alloc::vec![b'\t'],
        Key::BackTab => b"\x1b[Z".to_vec(),
        Key::Esc => alloc::vec![0x1b],
        Key::Up => arrow(b'A'),
        Key::Down => arrow(b'B'),
        Key::Right => arrow(b'C'),
        Key::Left => arrow(b'D'),
        Key::Home => arrow(b'H'),
        Key::End => arrow(b'F'),
        Key::Delete => b"\x1b[3~".to_vec(),
        Key::PageUp | Key::ScrollPageUp => b"\x1b[5~".to_vec(),
        Key::PageDown | Key::ScrollPageDown => b"\x1b[6~".to_vec(),
        Key::AltLeft => b"\x1b[1;3D".to_vec(),
        Key::AltRight => b"\x1b[1;3C".to_vec(),
        Key::Ctrl(c) => {
            let c = c.to_ascii_lowercase();
            if c.is_ascii_lowercase() {
                alloc::vec![(c as u8) - b'a' + 1]
            } else {
                match c {
                    ' ' | '@' => alloc::vec![0],
                    '[' => alloc::vec![0x1b],
                    '\\' => alloc::vec![0x1c],
                    ']' => alloc::vec![0x1d],
                    _ => Vec::new(),
                }
            }
        }
        // Kolecko bez hlaseni mysi: jako sipky (prohlizece, less).
        Key::Wheel(n) => {
            let one = if *n > 0 { arrow(b'A') } else { arrow(b'B') };
            one.repeat(n.unsigned_abs().min(5) as usize)
        }
    }
}

/// Udalost mysi v mrizce (sloupec a radek od 0).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MouseEv {
    /// Stisk tlacitka 0 leve, 1 prostredni, 2 prave.
    Press { button: u8, col: u16, row: u16 },
    Release { button: u8, col: u16, row: u16 },
    /// Pohyb (se stisknutym tlacitkem = tah).
    Move { button: Option<u8>, col: u16, row: u16 },
    /// Kolecko: kladne nahoru.
    Wheel { up: bool, col: u16, row: u16 },
}

/// Bajty udalosti mysi podle rezimu; prazdne = program mys nechce.
pub fn mouse(ev: MouseEv, m: &Modes) -> Vec<u8> {
    if m.mouse == Mouse::Off {
        return Vec::new();
    }
    let (code, col, row, release) = match ev {
        MouseEv::Press { button, col, row } => (button as u32, col, row, false),
        MouseEv::Release { button, col, row } => (button as u32, col, row, true),
        MouseEv::Move { button, col, row } => match (button, m.mouse) {
            (Some(b), Mouse::Drag | Mouse::Any) => (32 + b as u32, col, row, false),
            (None, Mouse::Any) => (35, col, row, false),
            _ => return Vec::new(),
        },
        MouseEv::Wheel { up, col, row } => (if up { 64 } else { 65 }, col, row, false),
    };
    if m.mouse_sgr {
        return alloc::format!("\x1b[<{code};{};{}{}", col as u32 + 1, row as u32 + 1, if release { 'm' } else { 'M' }).into_bytes();
    }
    // Stary tvar X10: souradnice nad 223 nejdou zakodovat.
    if col > 222 || row > 222 {
        return Vec::new();
    }
    let code = if release { 3 } else { code };
    alloc::vec![0x1b, b'[', b'M', (32 + code) as u8, (33 + col) as u8, (33 + row) as u8]
}

/// Vlozeny text (bracketed paste, kdyz ho program zapnul).
pub fn paste(text: &str, m: &Modes) -> Vec<u8> {
    // Konec znacky uvnitr textu by program zmatl: odstranit.
    let clean = text.replace("\x1b[201~", "");
    if m.bracketed_paste {
        let mut v = b"\x1b[200~".to_vec();
        v.extend_from_slice(clean.as_bytes());
        v.extend_from_slice(b"\x1b[201~");
        v
    } else {
        clean.into_bytes()
    }
}
