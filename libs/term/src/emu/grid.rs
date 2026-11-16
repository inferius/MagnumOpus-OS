//! Mrizka bunek terminalu: obsah, kurzor, oblast rolovani, sledovani
//! zmenenych radku (do okna jdou jen zmenene useky).

use alloc::vec;
use alloc::vec::Vec;

/// Barva bunky.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Color {
    #[default]
    Default,
    /// Paleta 0..=255 (0..=15 zakladni a jasne).
    Idx(u8),
    Rgb(u8, u8, u8),
}

/// Atributy bunky (bity).
pub mod attr {
    pub const BOLD: u8 = 1;
    pub const DIM: u8 = 2;
    pub const ITALIC: u8 = 4;
    pub const UNDERLINE: u8 = 8;
    pub const INVERSE: u8 = 16;
    pub const STRIKE: u8 = 32;
    pub const HIDDEN: u8 = 64;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cell {
    pub ch: char,
    pub fg: Color,
    pub bg: Color,
    pub attrs: u8,
}

impl Default for Cell {
    fn default() -> Self {
        Cell { ch: ' ', fg: Color::Default, bg: Color::Default, attrs: 0 }
    }
}

/// Jedna obrazovka (hlavni nebo alternativni).
#[derive(Debug, Clone)]
pub struct Grid {
    pub cols: u16,
    pub rows: u16,
    cells: Vec<Cell>,
    /// Zmenene radky od posledniho `take_dirty`.
    dirty: Vec<bool>,
}

impl Grid {
    pub fn new(cols: u16, rows: u16) -> Self {
        let (c, r) = (cols.max(1), rows.max(1));
        Grid { cols: c, rows: r, cells: vec![Cell::default(); c as usize * r as usize], dirty: vec![true; r as usize] }
    }

    fn idx(&self, row: u16, col: u16) -> usize {
        row as usize * self.cols as usize + col as usize
    }

    pub fn cell(&self, row: u16, col: u16) -> Cell {
        if row < self.rows && col < self.cols { self.cells[self.idx(row, col)] } else { Cell::default() }
    }

    pub fn row(&self, row: u16) -> &[Cell] {
        let s = self.idx(row, 0);
        &self.cells[s..s + self.cols as usize]
    }

    pub fn set(&mut self, row: u16, col: u16, c: Cell) {
        if row < self.rows && col < self.cols {
            let i = self.idx(row, col);
            if self.cells[i] != c {
                self.cells[i] = c;
                self.dirty[row as usize] = true;
            }
        }
    }

    /// Smaze bunky radku `row` od `from` do `to` (bez `to`) pozadim `blank`.
    pub fn clear(&mut self, row: u16, from: u16, to: u16, blank: Cell) {
        for c in from..to.min(self.cols) {
            self.set(row, c, blank);
        }
    }

    /// Posune radky `top..=bottom` o `n` nahoru (novy radek dole prazdny).
    pub fn scroll_up(&mut self, top: u16, bottom: u16, n: u16, blank: Cell) {
        let (top, bottom) = (top as usize, (bottom as usize).min(self.rows as usize - 1));
        if top > bottom {
            return;
        }
        let n = (n as usize).min(bottom - top + 1);
        let w = self.cols as usize;
        self.cells.copy_within((top + n) * w..(bottom + 1) * w, top * w);
        for c in &mut self.cells[(bottom + 1 - n) * w..(bottom + 1) * w] {
            *c = blank;
        }
        for d in &mut self.dirty[top..=bottom] {
            *d = true;
        }
    }

    /// Posune radky `top..=bottom` o `n` dolu (novy radek nahore prazdny).
    pub fn scroll_down(&mut self, top: u16, bottom: u16, n: u16, blank: Cell) {
        let (top, bottom) = (top as usize, (bottom as usize).min(self.rows as usize - 1));
        if top > bottom {
            return;
        }
        let n = (n as usize).min(bottom - top + 1);
        let w = self.cols as usize;
        self.cells.copy_within(top * w..(bottom + 1 - n) * w, (top + n) * w);
        for c in &mut self.cells[top * w..(top + n) * w] {
            *c = blank;
        }
        for d in &mut self.dirty[top..=bottom] {
            *d = true;
        }
    }

    /// Vlozi `n` prazdnych bunek na `col` (zbytek radku doprava).
    pub fn insert_cells(&mut self, row: u16, col: u16, n: u16, blank: Cell) {
        if row >= self.rows || col >= self.cols {
            return;
        }
        let s = self.idx(row, 0);
        let line = &mut self.cells[s..s + self.cols as usize];
        let (col, n) = (col as usize, (n as usize).min(line.len() - col as usize));
        line[col..].rotate_right(n);
        for c in &mut line[col..col + n] {
            *c = blank;
        }
        self.dirty[row as usize] = true;
    }

    /// Smaze `n` bunek na `col` (zbytek radku doleva, vpravo prazdne).
    pub fn delete_cells(&mut self, row: u16, col: u16, n: u16, blank: Cell) {
        if row >= self.rows || col >= self.cols {
            return;
        }
        let s = self.idx(row, 0);
        let line = &mut self.cells[s..s + self.cols as usize];
        let (col, n) = (col as usize, (n as usize).min(line.len() - col as usize));
        line[col..].rotate_left(n);
        let len = line.len();
        for c in &mut line[len - n..] {
            *c = blank;
        }
        self.dirty[row as usize] = true;
    }

    /// Nova velikost (obsah vlevo nahore zustane).
    pub fn resize(&mut self, cols: u16, rows: u16) {
        let mut g = Grid::new(cols, rows);
        for r in 0..self.rows.min(g.rows) {
            for c in 0..self.cols.min(g.cols) {
                let i = g.idx(r, c);
                g.cells[i] = self.cell(r, c);
            }
        }
        *self = g;
    }

    pub fn mark_all(&mut self) {
        for d in &mut self.dirty {
            *d = true;
        }
    }

    /// Zmenene radky (a vynuluje znacky).
    pub fn take_dirty(&mut self) -> Vec<u16> {
        let v = self.dirty.iter().enumerate().filter(|(_, d)| **d).map(|(i, _)| i as u16).collect();
        for d in &mut self.dirty {
            *d = false;
        }
        v
    }

    /// Text radku (pro pristupnost a testy; mezery vpravo oriznute).
    pub fn text(&self, row: u16) -> alloc::string::String {
        let s: alloc::string::String = self.row(row).iter().map(|c| c.ch).collect();
        alloc::string::String::from(s.trim_end())
    }
}
