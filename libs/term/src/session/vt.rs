//! Surovy terminal programu (`crate::emu`): zpravy okna pro radek
//! v poprede (velikost, klavesy, mys, vlozeni, bajty) a schopnosti okna.
//! Program obsluhuje vlakno radku (`fg.rs`); hlavni vlakno udalosti jen
//! predava (`LineShared::vt`).

use crate::fg::VtIn;
use crate::proto::{ClientMsg, hello};

use super::Service;

/// Okno pripojene ke sluzbe: velikost a schopnosti (`Hello`).
#[derive(Debug, Clone, Copy)]
pub struct WindowVt {
    pub cols: u16,
    pub rows: u16,
    /// Okno je terminal VT (SSH): bajty programu primo.
    pub raw: bool,
}

impl Default for WindowVt {
    fn default() -> Self {
        WindowVt { cols: 80, rows: 24, raw: false }
    }
}

impl Service {
    /// `Hello`: velikost a schopnosti okna.
    pub(super) fn vt_hello(&mut self, cols: u16, rows: u16, flags: u8) {
        self.window = WindowVt { cols: cols.max(1), rows: rows.max(1), raw: flags & hello::VT_RAW != 0 };
        let w = self.window;
        for s in &self.sessions {
            if let Some(fg) = &s.fg {
                let mut v = fg.sh.vt.lock();
                v.raw = w.raw;
                v.size = (w.cols, w.rows);
            }
        }
    }

    /// Okno se pripojilo k relaci `id`: bezici surovy terminal posle znovu
    /// celou obrazovku.
    pub(super) fn vt_attached(&mut self, id: u64) {
        let w = self.window;
        if let Some(i) = self.session_index(id)
            && let Some(fg) = &self.sessions[i].fg
        {
            let mut v = fg.sh.vt.lock();
            v.snapshot = true;
            v.raw = w.raw;
            v.size = (w.cols, w.rows);
            drop(v);
            fg.sh.wake();
        }
    }

    /// Zpravy suroveho terminalu; `false` = zprava sem nepatri.
    pub(super) fn vt_msg(&mut self, msg: &ClientMsg) -> bool {
        let (session, ev) = match msg {
            ClientMsg::Resize { session, cols, rows } => {
                self.window.cols = (*cols).max(1);
                self.window.rows = (*rows).max(1);
                (*session, None)
            }
            ClientMsg::Key { session, key } => (*session, Some(VtIn::Key(key.clone()))),
            ClientMsg::Mouse { session, ev } => (*session, Some(VtIn::Mouse(*ev))),
            ClientMsg::Paste { session, text } => (*session, Some(VtIn::Paste(text.clone()))),
            ClientMsg::RawInput { session, data } => (*session, Some(VtIn::Raw(data.clone()))),
            _ => return false,
        };
        let w = self.window;
        if let Some(i) = self.session_index(session)
            && let Some(fg) = &self.sessions[i].fg
        {
            let mut v = fg.sh.vt.lock();
            v.size = (w.cols, w.rows);
            if let Some(e) = ev {
                v.input.push(e);
            }
            drop(v);
            fg.sh.wake();
        }
        true
    }
}
