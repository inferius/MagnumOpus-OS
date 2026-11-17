//! Odber zmen stavu (`WATCH`, `libs/audioproto/src/watch.rs`): po kazdem
//! kole smycky se soucasny stav porovna s poslednim poslanym a pri zmene
//! (nebo novemu odberateli) se posle udalost `STATE`. Odberatel je init
//! (sluzba nastaveni); stav meni lista, shell, klavesy medii i on sam.

use alloc::string::String;
use alloc::vec::Vec;

use audioproto::watch::StateEvent;

use crate::service::Service;

impl Service {
    /// Je zarizeni `i` pripojene (ovladac bezi)?
    fn present(&self, i: usize) -> bool {
        self.slots.get(i).is_some_and(|s| s.chan.is_some()) || self.active == Some(i) || self.rec.as_ref().is_some_and(|r| r.0 == i)
    }

    /// Soucasny stav pro odberatele.
    pub fn state_event(&self) -> StateEvent {
        let name = |i: Option<usize>| i.and_then(|i| self.slots.get(i)).map_or(String::new(), |s| s.info.name.clone());
        let present: Vec<usize> = (0..self.slots.len()).filter(|&i| self.present(i)).collect();
        StateEvent {
            master: self.master,
            muted: self.muted,
            output: name(self.active),
            input: name(self.input_pref),
            outputs: present.iter().filter(|&&i| !self.slots[i].info.outputs.is_empty()).map(|&i| self.slots[i].info.name.clone()).collect(),
            inputs: present.iter().filter(|&&i| self.slots[i].info.input).map(|&i| self.slots[i].info.name.clone()).collect(),
        }
    }

    /// Udalost odberatelum: vsem pri zmene, novym vzdy.
    pub fn notify_state(&mut self) {
        if !self.clients.iter().any(|c| c.open && c.watching.is_some()) {
            return;
        }
        let cur = self.state_event();
        let changed = self.watch_last.as_ref() != Some(&cur);
        let msg = cur.encode();
        for c in self.clients.iter_mut().filter(|c| c.open) {
            match c.watching {
                Some(seen) if changed || !seen => {
                    if c.chan.write(&msg, Vec::new()).is_err() {
                        c.open = false;
                    }
                    c.watching = Some(true);
                }
                _ => {}
            }
        }
        self.watch_last = Some(cur);
    }
}
