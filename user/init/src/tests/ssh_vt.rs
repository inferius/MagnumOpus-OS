//! Interaktivni `ssh` (bez prikazu) v okne GUI: klient si vyzada PTY,
//! prepne svuj terminal do suroveho rezimu, blok v relaci se prepne na
//! surovy terminal (`term::emu`, `VtCells`) a vstup okna jde pres SSH do
//! shellu na serveru (nas sshd, loopback). Overi se prikaz a jeho vystup,
//! zmena velikosti az na server a konec `exit`. K tomu mereni rychleho
//! vypisu (80x24 a 200x60): mistne v surovem terminalu (`std-exec-vt
//! lines`) a pres SSH; cisla jdou do logu (`vt-mereni`).

use alloc::format;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use core::time::Duration;

use libos::{Startup, println, time};
use term::proto::{ClientMsg, ServerMsg};
use term::ui::Key;

use super::TestResult;
use super::shell::Window;
use crate::check;

/// Mrizka bloku a pocty zprav (mereni).
struct Grid {
    block: Option<u64>,
    rows: Vec<Vec<char>>,
    started: bool,
    done: Option<bool>,
    cells_msgs: usize,
    cells: usize,
}

impl Grid {
    fn new() -> Self {
        Grid { block: None, rows: Vec::new(), started: false, done: None, cells_msgs: 0, cells: 0 }
    }

    fn row(&self, r: usize) -> String {
        self.rows.get(r).map(|l| l.iter().collect::<String>().trim_end().into()).unwrap_or_default()
    }

    fn any_row(&self, f: impl Fn(&str) -> bool) -> bool {
        (0..self.rows.len()).any(|r| f(&self.row(r)))
    }

    fn apply(&mut self, m: ServerMsg) {
        match m {
            ServerMsg::BlockStart { block, .. } if self.block.is_none() => self.block = Some(block),
            ServerMsg::VtStart { block, cols, rows, .. } if Some(block) == self.block => {
                self.started = true;
                self.rows = vec![vec![' '; cols as usize]; rows as usize];
            }
            ServerMsg::VtCells { block, spans, .. } if Some(block) == self.block => {
                self.cells_msgs += 1;
                for s in spans {
                    self.cells += s.cells.len();
                    if let Some(line) = self.rows.get_mut(s.row as usize) {
                        for (i, c) in s.cells.iter().enumerate() {
                            if let Some(slot) = line.get_mut(s.col as usize + i) {
                                *slot = c.ch;
                            }
                        }
                    }
                }
            }
            ServerMsg::BlockEnd { block, ok, .. } if Some(block) == self.block => self.done = Some(ok),
            _ => {}
        }
    }

    /// Zpravy (a terminaly vzdalenych relaci), az plati `f`.
    fn until(&mut self, s: &Startup, w: &Window, secs: u64, what: &str, f: impl Fn(&Grid) -> bool) -> TestResult {
        let end = time::deadline_after(Duration::from_secs(secs));
        while !f(self) {
            if time::now() > end {
                let rows: Vec<String> = (0..self.rows.len()).map(|r| self.row(r)).filter(|r| !r.is_empty()).collect();
                return Err(format!("{what}: nedoslo (mrizka {rows:?}, konec {:?})", self.done));
            }
            crate::terminal::TERMINALS.lock().poll(s);
            if let Some(m) = w.recv_for(20)? {
                self.apply(m);
            }
        }
        Ok(())
    }
}

fn typed(w: &Window, id: u64, text: &str) -> TestResult {
    for c in text.chars() {
        w.send(ClientMsg::Key { session: id, key: Key::Char(c) })?;
    }
    w.send(ClientMsg::Key { session: id, key: Key::Enter })
}

/// Mistni surovy terminal: `std-exec-vt lines <n>` v dane velikosti.
fn local_speed(s: &Startup, w: &Window, id: u64, cols: u16, rows: u16, n: u32) -> TestResult {
    w.send(ClientMsg::Resize { session: id, cols, rows })?;
    let mut g = Grid::new();
    let t0 = time::now();
    w.send(ClientMsg::Run { session: id, line: format!("std-exec-vt lines {n}") })?;
    let last = format!("{:07}", n - 1);
    g.until(s, w, 120, "mistni vypis", |g| g.done.is_some())?;
    let ms = (time::now() - t0) / 1_000_000;
    check!(g.done == Some(true) && g.any_row(|r| r.starts_with(&last)), format!("posledni radek {last} chybi"));
    println!("vt-mereni: mistne {cols}x{rows}: {n} radku po 100 B za {ms} ms, {} zprav VtCells, {} bunek", g.cells_msgs, g.cells);
    Ok(())
}

pub fn interactive(s: &Startup, w: &Window, id: u64) -> TestResult {
    local_speed(s, w, id, 80, 24, 20_000)?;
    local_speed(s, w, id, 200, 60, 20_000)?;

    w.send(ClientMsg::Resize { session: id, cols: 80, rows: 24 })?;
    let mut g = Grid::new();
    w.send(ClientMsg::Run { session: id, line: "ssh 127.0.0.1".into() })?;
    g.until(s, w, 60, "surovy terminal ssh", |g| g.started && g.any_row(|r| !r.is_empty()))?;
    typed(w, id, "echo vt-ok")?;
    g.until(s, w, 60, "vystup prikazu na serveru", |g| g.any_row(|r| r.contains("vt-ok") && !r.contains("echo")))?;
    // Rychly vypis pres SSH (shell serveru, okno 80x24, pak 200x60).
    for (cols, rows) in [(80u16, 24u16), (200, 60)] {
        w.send(ClientMsg::Resize { session: id, cols, rows })?;
        g.until(s, w, 30, "nova velikost", |g| g.rows.len() == rows as usize && g.rows[0].len() == cols as usize)?;
        let n = 3000;
        // Radkovy rezim na serveru (bloky okna sshd, snimky VT100). Konec
        // pozna jedinecna znacka za vypisem (posledni radek uz muze byt
        // videt z minula; psat driv by slo do vyzvy vstupu programu).
        let (m0, c0) = (g.cells_msgs, g.cells);
        let t0 = time::now();
        typed(w, id, &format!("std-exec lines {n}; echo radky-{cols}"))?;
        let mark = format!("radky-{cols}");
        g.until(s, w, 180, "vypis pres ssh", |g| g.any_row(|r| r.contains(&mark) && !r.contains("echo")))?;
        let ms = (time::now() - t0) / 1_000_000;
        println!("vt-mereni: ssh radky {cols}x{rows}: {n} radku po 100 B za {ms} ms, {} zprav VtCells, {} bunek", g.cells_msgs - m0, g.cells - c0);
        // Surovy terminal na serveru (bajty programu az do nasi mrizky).
        let (m0, c0) = (g.cells_msgs, g.cells);
        let t0 = time::now();
        typed(w, id, &format!("std-exec-vt lines {n}; echo hotovo-{cols}"))?;
        let done = format!("hotovo-{cols}");
        g.until(s, w, 180, "surovy vypis pres ssh", |g| g.any_row(|r| r.contains(&done) && !r.contains("echo")))?;
        let ms = (time::now() - t0) / 1_000_000;
        println!("vt-mereni: ssh surovy {cols}x{rows}: {n} radku po 100 B za {ms} ms, {} zprav VtCells, {} bunek", g.cells_msgs - m0, g.cells - c0);
    }
    w.send(ClientMsg::Resize { session: id, cols: 80, rows: 24 })?;
    typed(w, id, "exit")?;
    g.until(s, w, 60, "konec ssh", |g| g.done.is_some())?;
    check!(g.done == Some(true), "interaktivni ssh skoncil chybou");
    Ok(())
}
