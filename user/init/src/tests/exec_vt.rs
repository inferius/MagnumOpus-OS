//! Surovy terminal programu ze shellu (`term::emu` v relaci, vlakno radku
//! `term::fg`): program `std-exec tui` vypne kanonicky rezim a zapne
//! alternativni obrazovku; okno GUI dostane mrizku po zmenenych usecich
//! (`VtCells`), klavesy a mys jdou programu jako bajty terminalu, zmena
//! velikosti okna je videt v programu, Ctrl+C v surovem rezimu je bajt.
//! `std-exec-vt` (manifest `[app] terminal = "vt"`) dostane surovy
//! terminal hned.

use alloc::format;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use core::time::Duration;

use libos::time;
use term::emu::input::MouseEv;
use term::proto::{ClientMsg, Item, ServerMsg};
use term::ui::Key;

use super::TestResult;
use super::shell::Window;
use crate::check;

/// Mrizka bloku podle zprav okna.
struct Grid {
    block: Option<u64>,
    cols: usize,
    rows: Vec<Vec<char>>,
    started: bool,
    ended: bool,
    done: Option<bool>,
    items: Vec<Item>,
}

impl Grid {
    fn new() -> Self {
        Grid { block: None, cols: 0, rows: Vec::new(), started: false, ended: false, done: None, items: Vec::new() }
    }

    fn row(&self, r: usize) -> String {
        self.rows.get(r).map(|l| l.iter().collect::<String>().trim_end().into()).unwrap_or_default()
    }

    fn apply(&mut self, m: ServerMsg) {
        match m {
            ServerMsg::BlockStart { block, .. } if self.block.is_none() => self.block = Some(block),
            ServerMsg::VtStart { block, cols, rows, .. } if Some(block) == self.block => {
                self.started = true;
                self.cols = cols as usize;
                self.rows = vec![vec![' '; cols as usize]; rows as usize];
            }
            ServerMsg::VtCells { block, spans, .. } if Some(block) == self.block => {
                for s in spans {
                    if let Some(line) = self.rows.get_mut(s.row as usize) {
                        for (i, c) in s.cells.iter().enumerate() {
                            if let Some(slot) = line.get_mut(s.col as usize + i) {
                                *slot = c.ch;
                            }
                        }
                    }
                }
            }
            ServerMsg::VtEnd { block, .. } if Some(block) == self.block => self.ended = true,
            ServerMsg::Item { block, item, .. } if Some(block) == self.block => self.items.push(item),
            ServerMsg::BlockEnd { block, ok, .. } if Some(block) == self.block => self.done = Some(ok),
            _ => {}
        }
    }

    /// Zpracovava zpravy, az plati `f` (nejvys 30 s).
    fn until(&mut self, w: &Window, what: &str, f: impl Fn(&Grid) -> bool) -> TestResult {
        let end = time::deadline_after(Duration::from_secs(30));
        while !f(self) {
            if time::now() > end {
                let rows: Vec<String> = (0..self.rows.len()).map(|r| self.row(r)).collect();
                return Err(format!("{what}: nedoslo (mrizka {rows:?}, polozky {:?}, konec {:?})", self.items, self.done));
            }
            if let Some(m) = w.recv_for(200)? {
                self.apply(m);
            }
        }
        Ok(())
    }
}

fn texts(items: &[Item]) -> Vec<String> {
    items
        .iter()
        .filter_map(|i| match i {
            Item::Value(shlang::value::Value::Str(s)) => Some(s.clone()),
            _ => None,
        })
        .collect()
}

pub fn raw_terminal(w: &Window, id: u64) -> TestResult {
    w.send(ClientMsg::Resize { session: id, cols: 40, rows: 10 })?;
    let mut g = Grid::new();
    w.send(ClientMsg::Run { session: id, line: "std-exec tui".into() })?;
    g.until(w, "start TUI", |g| g.started && g.row(0) == "tui 40x10")?;
    check!(g.cols == 40 && g.rows.len() == 10, format!("velikost mrizky {}x{}", g.cols, g.rows.len()));
    // Klavesa jako bajt, sipka jako sekvence.
    w.send(ClientMsg::Key { session: id, key: Key::Char('x') })?;
    g.until(w, "klavesa x", |g| g.row(1) == "in 78" && g.row(2) == "size 40x10")?;
    w.send(ClientMsg::Key { session: id, key: Key::Up })?;
    g.until(w, "sipka", |g| g.row(1) == "in 1b5b41")?;
    // Surovy rezim bez ISIG: Ctrl+C je bajt 0x03, program bezi dal.
    w.send(ClientMsg::Key { session: id, key: Key::Ctrl('c') })?;
    g.until(w, "Ctrl+C jako bajt", |g| g.row(1) == "in 03")?;
    // Mys (program zapnul 1000 + SGR 1006): ESC [ < 0 ; 4 ; 5 M.
    w.send(ClientMsg::Mouse { session: id, ev: MouseEv::Press { button: 0, col: 3, row: 4 } })?;
    g.until(w, "klik mysi", |g| g.row(1) == "in 1b5b3c303b343b354d")?;
    // Zmena velikosti okna: nova mrizka a program ji vidi.
    w.send(ClientMsg::Resize { session: id, cols: 50, rows: 12 })?;
    g.until(w, "nova velikost", |g| g.cols == 50 && g.rows.len() == 12)?;
    w.send(ClientMsg::Key { session: id, key: Key::Char('y') })?;
    g.until(w, "velikost v programu", |g| g.row(2) == "size 50x12")?;
    // Vlozeni (bez bracketed paste program dostane text).
    w.send(ClientMsg::Paste { session: id, text: "ab".into() })?;
    g.until(w, "vlozeni", |g| g.row(1) == "in 6162")?;
    w.send(ClientMsg::Key { session: id, key: Key::Char('q') })?;
    g.until(w, "konec TUI", |g| g.done.is_some())?;
    check!(g.ended, String::from("chybi VtEnd"));
    check!(g.done == Some(true), format!("TUI selhal: {:?}", g.items));
    check!(texts(&g.items).iter().any(|t| t == "tui konec"), format!("vystup po konci: {:?}", g.items));

    // Manifest vynuti surovy terminal i v kanonickem rezimu.
    let mut g = Grid::new();
    w.send(ClientMsg::Run { session: id, line: "\"a\\nb\\n\" | std-exec-vt echo".into() })?;
    g.until(w, "std-exec-vt", |g| g.done.is_some())?;
    check!(g.started && g.ended, format!("terminal = vt: start {} konec {}", g.started, g.ended));
    check!(g.row(0) == "a" && g.row(1) == "b", format!("mrizka: {:?} {:?}", g.row(0), g.row(1)));
    check!(g.done == Some(true), format!("std-exec-vt selhal: {:?}", g.items));
    // Okno zpet na vychozi velikost (dalsi testy).
    w.send(ClientMsg::Resize { session: id, cols: 80, rows: 24 })
}
