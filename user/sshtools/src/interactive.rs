//! Interaktivni `ssh server` (bez prikazu) s terminalem: shell serveru
//! s PTY o velikosti naseho terminalu, nas terminal v surovem rezimu
//! (bez ICANON, ECHO, ISIG - Ctrl+C jde serveru jako bajt), bajty obema
//! smery beze zmeny a zmena velikosti okna (`WATCH_SIZE`) -> `window-change`.
//!
//! Terminal shellu se po vypnuti ICANON sam prepne na surovy terminal
//! (emulator v relaci, `term::emu`); po konci se rezim vrati.

use std::io::{Read, Write};
use std::os::magnumopus::runtime as rt;
use std::sync::mpsc;

use ssh::client::{CState, Pty, Request};
use ttyproto::{Body, Mode, Request as Tty, Size};

use crate::session::{Sess, Target};

fn call(req: &Tty) -> Option<Body> {
    let (d, h) = rt::tty::call(&req.encode()).ok()?;
    rt::tty::close_handles(h);
    ttyproto::decode_reply(req, &d).ok()
}

/// Rezim a velikost terminalu (`None` = program terminal nema).
pub fn terminal() -> Option<(Mode, Size)> {
    if !rt::tty::available() {
        return None;
    }
    let Some(Body::Mode(m)) = call(&Tty::GetMode) else { return None };
    let Some(Body::Size(s)) = call(&Tty::GetSize) else { return None };
    Some((m, s))
}

fn set_mode(m: Mode) {
    let _ = call(&Tty::SetMode { when: ttyproto::when::NOW, mode: m });
}

/// Vrati rezim terminalu i pri predcasnem konci (panika, chyba).
struct Restore(Mode);

impl Drop for Restore {
    fn drop(&mut self) {
        set_mode(self.0);
    }
}

enum Ev {
    Input(Vec<u8>),
    Eof,
    Size(u32, u32),
}

/// Shell serveru s PTY; vraci kod ukonceni.
pub fn run(t: &Target, mode: Mode, size: Size) -> i32 {
    let term = std::env::var("TERM").unwrap_or_else(|_| String::from("xterm-256color"));
    let pty = Pty { cols: u32::from(size.cols), rows: u32::from(size.rows), term };
    let mut s = match Sess::open(t, Request::Shell { pty: Some(pty) }) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("ssh: {e}");
            return 255;
        }
    };
    // Surovy rezim az po prihlaseni (heslo k serveru jde do skryte vyzvy).
    let _restore = Restore(mode);
    let mut raw = mode;
    raw.make_raw();
    set_mode(raw);

    let (tx, rx) = mpsc::channel::<Ev>();
    let txi = tx.clone();
    std::thread::spawn(move || {
        let mut b = [0u8; 4096];
        loop {
            match std::io::stdin().lock().read(&mut b) {
                Ok(0) | Err(_) => {
                    let _ = txi.send(Ev::Eof);
                    return;
                }
                Ok(n) => {
                    if txi.send(Ev::Input(b[..n].to_vec())).is_err() {
                        return;
                    }
                }
            }
        }
    });
    // Zmena velikosti: udalost z WATCH_SIZE, pak nova velikost.
    if let Ok((d, h)) = rt::tty::call(&Tty::WatchSize.encode())
        && ttyproto::decode_reply(&Tty::WatchSize, &d).is_ok()
        && let Some(&ev) = h.first()
    {
        rt::tty::close_handles(h[1..].to_vec());
        std::thread::spawn(move || {
            while rt::tty::wait_resize(ev).is_ok() {
                if let Some(Body::Size(sz)) = call(&Tty::GetSize)
                    && tx.send(Ev::Size(u32::from(sz.cols), u32::from(sz.rows))).is_err()
                {
                    return;
                }
            }
        });
    }

    let mut stdin_open = true;
    loop {
        if let Err(e) = s.pump() {
            drop(_restore);
            eprintln!("\r\nssh: {e}");
            return 255;
        }
        while let Some((err, d)) = s.take() {
            let _ = if err { std::io::stderr().write_all(&d) } else { std::io::stdout().write_all(&d) };
        }
        let _ = std::io::stdout().flush();
        loop {
            match rx.try_recv() {
                Ok(Ev::Input(d)) if stdin_open => {
                    if s.write_all(&d).is_err() {
                        stdin_open = false;
                    }
                }
                Ok(Ev::Input(_)) => {}
                Ok(Ev::Eof) => {
                    if stdin_open {
                        stdin_open = false;
                        let _ = s.conn.send_eof();
                    }
                }
                Ok(Ev::Size(c, r)) => {
                    let _ = s.conn.winch(c, r);
                }
                Err(_) => break,
            }
        }
        match s.conn.state() {
            CState::Closed(code) if !s.pending() => return code.map_or(255, |c| c as i32),
            CState::Failed(_) => return 255,
            _ => {}
        }
    }
}
