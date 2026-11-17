//! Emulator terminalu: text a kurzor, zalomeni a rolovani, mazani,
//! barvy, alternativni obrazovka, zmenene useky, odpovedi, vstup.

use alloc::vec;

use super::input::{MouseEv, key, mouse, paste};
use super::{Color, Emu, Mouse, attr};
use crate::ui::Key;

fn emu(s: &str) -> Emu {
    let mut e = Emu::new(10, 4);
    e.feed(s.as_bytes());
    e
}

#[test]
fn text_kurzor_zalomeni_rolovani() {
    let e = emu("ahoj\r\nsvete");
    assert_eq!(e.grid().text(0), "ahoj");
    assert_eq!(e.grid().text(1), "svete");
    assert_eq!(e.cursor(), (1, 5));
    // Zalomeni na konci radku a rolovani na poslednim.
    let e = emu("0123456789AB\r\n2\r\n3\r\n4\r\n5");
    // Sest radku do ctyr: prvni dva odrolovaly.
    assert_eq!(e.grid().text(0), "2");
    assert_eq!(e.grid().text(3), "5");
}

#[test]
fn pohyb_mazani_vkladani() {
    let e = emu("abcdef\x1b[1;3H\x1b[K");
    assert_eq!(e.grid().text(0), "ab");
    let e = emu("abcdef\x1b[1;2H\x1b[2P");
    assert_eq!(e.grid().text(0), "adef");
    let e = emu("abcdef\x1b[1;2H\x1b[2@");
    assert_eq!(e.grid().text(0), "a  bcdef");
    let e = emu("1\r\n2\r\n3\x1b[2J");
    assert!((0..4).all(|r| e.grid().text(r).is_empty()));
    // Oblast rolovani 2..3: radek 1 zustava.
    let e = emu("A\r\nB\r\nC\r\nD\x1b[2;3r\x1b[3;1H\n");
    assert_eq!(e.grid().text(0), "A");
    assert_eq!(e.grid().text(1), "C");
    assert_eq!(e.grid().text(2), "");
    assert_eq!(e.grid().text(3), "D");
}

#[test]
fn barvy_a_atributy() {
    let e = emu("\x1b[1;31mX\x1b[0;38;5;200;48;2;1;2;3mY\x1b[mZ");
    let g = e.grid();
    assert_eq!(g.cell(0, 0).fg, Color::Idx(1));
    assert_eq!(g.cell(0, 0).attrs & attr::BOLD, attr::BOLD);
    assert_eq!(g.cell(0, 1).fg, Color::Idx(200));
    assert_eq!(g.cell(0, 1).bg, Color::Rgb(1, 2, 3));
    assert_eq!(g.cell(0, 2), super::Cell { ch: 'Z', ..super::Cell::default() });
}

#[test]
fn alternativni_obrazovka_a_rezimy() {
    let mut e = emu("hlavni");
    e.feed(b"\x1b[?1049h\x1b[?1h\x1b[?1002h\x1b[?1006h\x1b[?2004h\x1b[HEDITOR");
    assert!(e.modes().alt_screen && e.modes().app_cursor && e.modes().mouse_sgr && e.modes().bracketed_paste);
    assert_eq!(e.modes().mouse, Mouse::Drag);
    assert_eq!(e.grid().text(0), "EDITOR");
    e.feed(b"\x1b[?1049l");
    assert_eq!(e.grid().text(0), "hlavni");
    assert_eq!(e.cursor(), (0, 6), "kurzor obnoven");
}

#[test]
fn zmenene_useky() {
    let mut e = Emu::new(10, 4);
    let first = e.take_changes();
    assert_eq!(first.len(), 4, "poprve cela obrazovka");
    assert!(e.take_changes().is_empty());
    e.feed(b"\x1b[2;4Hxy");
    let ch = e.take_changes();
    assert_eq!(ch.len(), 1);
    assert_eq!((ch[0].row, ch[0].col, ch[0].cells.len()), (1, 3, 2));
    // Stejny znak znovu = nic.
    e.feed(b"\x1b[2;4Hx");
    assert!(e.take_changes().is_empty());
    assert_eq!(e.snapshot().len(), 4);
}

#[test]
fn odpovedi_programu() {
    let mut e = emu("\x1b[2;3H\x1b[6n\x1b[c");
    assert_eq!(e.take_replies(), b"\x1b[2;3R\x1b[?62;22c".to_vec());
}

#[test]
fn klavesy_mys_vlozeni() {
    let mut e = Emu::new(80, 24);
    assert_eq!(key(&Key::Up, &e.modes()), b"\x1b[A");
    assert_eq!(key(&Key::Ctrl('c'), &e.modes()), vec![3]);
    assert_eq!(key(&Key::Char('é'), &e.modes()), "é".as_bytes());
    e.feed(b"\x1b[?1h");
    assert_eq!(key(&Key::Up, &e.modes()), b"\x1bOA");
    let ev = MouseEv::Press { button: 0, col: 4, row: 9 };
    assert!(mouse(ev, &e.modes()).is_empty(), "mys vypnuta");
    e.feed(b"\x1b[?1000h\x1b[?1006h");
    assert_eq!(mouse(ev, &e.modes()), b"\x1b[<0;5;10M");
    assert_eq!(mouse(MouseEv::Release { button: 0, col: 4, row: 9 }, &e.modes()), b"\x1b[<0;5;10m");
    assert_eq!(mouse(MouseEv::Wheel { up: true, col: 0, row: 0 }, &e.modes()), b"\x1b[<64;1;1M");
    assert!(mouse(MouseEv::Move { button: None, col: 1, row: 1 }, &e.modes()).is_empty(), "pohyb jen v 1003");
    e.feed(b"\x1b[?1006l");
    assert_eq!(mouse(ev, &e.modes()), vec![0x1b, b'[', b'M', 32, 37, 42]);
    assert_eq!(paste("x", &e.modes()), b"x");
    e.feed(b"\x1b[?2004h");
    assert_eq!(paste("a\x1b[201~b", &e.modes()), b"\x1b[200~ab\x1b[201~");
}
