//! `std-exec tui`: maly program pro surovy terminal (test emulatoru
//! terminalu v relaci, `term::emu`). Vypne kanonicky rezim, zapne
//! alternativni obrazovku a hlaseni mysi (SGR 1006), vypisuje, co prislo:
//!
//! - radek 1: `tui <sloupce>x<radky>`,
//! - radek 2: `in <hex bajtu>` posledniho vstupu,
//! - radek 3: `size <sloupce>x<radky>` (aktualni velikost pri vstupu).
//!
//! `q` = konec (obrazovka a rezim zpet, na stdout `tui konec`).
//! `std-exec lines <n>`: n radku po 100 znacich co nejrychleji (mereni).

use std::io::{Read, Write};
use std::os::magnumopus::runtime as rt;

use ttyproto::{Body, Request};

fn call(req: &Request) -> Option<Body> {
    let (d, h) = rt::tty::call(&req.encode()).ok()?;
    rt::tty::close_handles(h);
    ttyproto::decode_reply(req, &d).ok()
}

fn size() -> (u16, u16) {
    match call(&Request::GetSize) {
        Some(Body::Size(s)) => (s.cols, s.rows),
        _ => (0, 0),
    }
}

pub fn tui() -> i32 {
    let Some(Body::Mode(cooked)) = call(&Request::GetMode) else {
        eprintln!("tui: bez terminalu");
        return 2;
    };
    let mut raw = cooked;
    raw.make_raw();
    let _ = call(&Request::SetMode { when: ttyproto::when::NOW, mode: raw });
    let mut out = std::io::stdout().lock();
    let (c, r) = size();
    let _ = write!(out, "\x1b[?1049h\x1b[?1000h\x1b[?1006h\x1b[2J\x1b[Htui {c}x{r}");
    let _ = out.flush();
    let mut b = [0u8; 256];
    let mut stdin = std::io::stdin().lock();
    loop {
        let n = match stdin.read(&mut b) {
            Ok(0) | Err(_) => break,
            Ok(n) => n,
        };
        if &b[..n] == b"q" {
            break;
        }
        let hex: String = b[..n].iter().map(|x| format!("{x:02x}")).collect();
        let (c, r) = size();
        let _ = write!(out, "\x1b[2;1H\x1b[Kin {hex}\x1b[3;1H\x1b[Ksize {c}x{r}");
        let _ = out.flush();
    }
    let _ = write!(out, "\x1b[?1006l\x1b[?1000l\x1b[?1049l");
    let _ = out.flush();
    let _ = call(&Request::SetMode { when: ttyproto::when::NOW, mode: cooked });
    let _ = writeln!(out, "tui konec");
    0
}

pub fn lines(n: usize) -> i32 {
    let mut out = std::io::BufWriter::with_capacity(64 * 1024, std::io::stdout().lock());
    let body = "x".repeat(92);
    for i in 0..n {
        let _ = writeln!(out, "{i:07} {body}");
    }
    let _ = out.flush();
    0
}
