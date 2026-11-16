//! Mys pro surovy terminal programu (`term::ui::App::vt_mouse`): klik,
//! uvolneni, tah a kolecko v bunkach mrizky. Program si hlaseni zapina
//! sam (xterm 1000/1002/1003, SGR 1006); kdyz ho nechce, udalost jde dal
//! (vyber textu, posun).

use guiproto::window::{InputEvent, InputRecord};
use inputproto::code::{BTN_LEFT, BTN_MIDDLE, BTN_RIGHT};
use term::emu::input::MouseEv;
use ui::client::Event;

use crate::Term;

/// Posledni poloha ukazatele (kolecko polohu nenese) a drzene tlacitko.
#[derive(Default)]
pub struct State {
    at: (u16, u16),
    held: Option<u8>,
}

fn button(code: u16) -> Option<u8> {
    match code {
        BTN_LEFT => Some(0),
        BTN_MIDDLE => Some(1),
        BTN_RIGHT => Some(2),
        _ => None,
    }
}

impl Term {
    /// `Some(redraw)` = udalost patrila programu.
    pub(crate) fn vt_pointer(&mut self, ev: &Event) -> Option<bool> {
        if !self.app.vt_active() {
            self.vt_mouse = State::default();
            return None;
        }
        let Event::Input(InputRecord { event, .. }) = ev else { return None };
        let mut cell = |x: i32, y: i32| self.cell_at(x, y).map(|(r, c)| (r as u16, c as u16));
        let me = match *event {
            InputEvent::Button { code, pressed, x, y } => {
                let b = button(code)?;
                let (row, col) = cell(x, y)?;
                self.vt_mouse.at = (row, col);
                if pressed {
                    self.vt_mouse.held = Some(b);
                    MouseEv::Press { button: b, col, row }
                } else {
                    self.vt_mouse.held = None;
                    MouseEv::Release { button: b, col, row }
                }
            }
            InputEvent::PointerMove { x, y } => {
                let (row, col) = cell(x, y)?;
                if (row, col) == self.vt_mouse.at {
                    return None;
                }
                self.vt_mouse.at = (row, col);
                MouseEv::Move { button: self.vt_mouse.held, col, row }
            }
            InputEvent::Scroll { dy, .. } if dy != 0 => {
                let (row, col) = self.vt_mouse.at;
                MouseEv::Wheel { up: dy > 0, col, row }
            }
            _ => return None,
        };
        if !self.app.vt_mouse(me) {
            return None;
        }
        self.send_out();
        Some(false)
    }
}
