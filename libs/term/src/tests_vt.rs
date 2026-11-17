//! Surovy terminal: zpravy (`vtwire`), prepnuti bloku na mrizku po
//! zapnuti alternativni obrazovky, klavesy do stdin, Ctrl+C s ISIG,
//! zmena velikosti, okno VT (bajty) proti oknu GUI (bunky).

use std::cell::RefCell;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::emu::input::MouseEv;
use crate::emu::{Cell, Span};
use crate::program::{Output, Request, Running};
use crate::proto::{ClientMsg, Item, ServerMsg, hello};
use crate::tests_tasks::Rig;
use crate::ui::Key;

#[test]
fn vt_messages_roundtrip() {
    let cell = |ch| Cell { ch, ..Cell::default() };
    let client = [
        ClientMsg::Hello { version: crate::proto::VERSION, cols: 200, rows: 60, flags: hello::VT_RAW },
        ClientMsg::Resize { session: 3, cols: 81, rows: 25 },
        ClientMsg::Key { session: 3, key: Key::Ctrl('c') },
        ClientMsg::Key { session: 3, key: Key::Char('ž') },
        ClientMsg::Mouse { session: 3, ev: MouseEv::Press { button: 2, col: 5, row: 7 } },
        ClientMsg::Mouse { session: 3, ev: MouseEv::Move { button: None, col: 1, row: 1 } },
        ClientMsg::Mouse { session: 3, ev: MouseEv::Wheel { up: true, col: 0, row: 0 } },
        ClientMsg::Paste { session: 3, text: "a\nb".into() },
        ClientMsg::RawInput { session: 3, data: vec![0x1b, b'[', b'A'] },
    ];
    for m in client {
        assert_eq!(ClientMsg::decode(&m.encode()).unwrap(), m);
    }
    let server = [
        ServerMsg::VtStart { session: 1, block: 2, cols: 80, rows: 24 },
        ServerMsg::VtCells {
            session: 1,
            block: 2,
            spans: vec![Span { row: 0, col: 3, cells: vec![cell('A'), cell('B')] }],
            cursor: (0, 5),
            cursor_visible: false,
            mouse: true,
        },
        ServerMsg::VtRaw { session: 1, block: 2, data: b"\x1b[?1049h".to_vec() },
        ServerMsg::VtEnd { session: 1, block: 2 },
    ];
    for m in server {
        assert_eq!(ServerMsg::decode(&m.encode()).unwrap(), m);
    }
    // Hello starsiho okna bez priznaku = 0.
    let old = ClientMsg::Hello { version: 3, cols: 80, rows: 24, flags: 0 }.encode();
    let short = &old[..old.len() - 1];
    assert_eq!(ClientMsg::decode(short).unwrap(), ClientMsg::Hello { version: 3, cols: 80, rows: 24, flags: 0 });
}

/// Stav falesneho programu (cte ho test).
#[derive(Default)]
struct Seen {
    stdin: Vec<u8>,
    size: (u16, u16),
    killed: bool,
}

thread_local! {
    /// Posledni spusteny falesny program (exec_start bezi v hlavnim
    /// vlakne = vlakno testu).
    static LAST: RefCell<Option<Arc<Mutex<Seen>>>> = const { RefCell::new(None) };
}

/// TUI: radek textu, pak alternativni obrazovka s "AB"; `q` na stdin =
/// konec (obrazovka zpet), Ctrl+C s ISIG ukonci.
struct Tui {
    seen: Arc<Mutex<Seen>>,
    step: u32,
    raw: bool,
    code: Option<i64>,
}

impl Running for Tui {
    fn output(&mut self) -> Vec<Output> {
        self.step += 1;
        let out = |d: &[u8]| vec![Output { stderr: false, data: d.to_vec() }];
        match self.step {
            1 => out(b"hi\n"),
            2 => out(b"\x1b[?1049h\x1b[HAB"),
            _ if self.code.is_none() && self.seen.lock().unwrap().stdin.contains(&b'q') => {
                self.code = Some(0);
                out(b"\x1b[?1049l")
            }
            _ => Vec::new(),
        }
    }
    fn write_stdin(&mut self, data: &[u8]) -> bool {
        self.seen.lock().unwrap().stdin.extend_from_slice(data);
        true
    }
    fn close_stdin(&mut self) {}
    fn exit_code(&mut self) -> Option<i64> {
        self.code
    }
    fn kill(&mut self) {
        self.seen.lock().unwrap().killed = true;
        self.code = Some(-1);
    }
    fn canonical(&self) -> bool {
        !self.raw
    }
    fn isig(&self) -> bool {
        true
    }
    fn resize(&mut self, cols: u16, rows: u16) {
        self.seen.lock().unwrap().size = (cols, rows);
    }
}

fn tui(_r: &Request) -> Box<dyn Running> {
    let seen = Arc::new(Mutex::new(Seen::default()));
    LAST.with(|l| *l.borrow_mut() = Some(seen.clone()));
    Box::new(Tui { seen, step: 0, raw: false, code: None })
}

fn rig(flags: u8) -> Rig {
    let mut r = Rig::new(true);
    r.svc.line_threads = true;
    r.env.exec = Some(tui);
    r.handle(ClientMsg::Hello { version: crate::proto::VERSION, cols: 20, rows: 5, flags });
    r
}

fn seen() -> Arc<Mutex<Seen>> {
    LAST.with(|l| l.borrow().clone()).expect("program nebezi")
}

/// Pocka (obsluha hlavniho vlakna), az plati `f`.
fn until(r: &mut Rig, what: &str, f: impl Fn(&Rig) -> bool) {
    let end = Instant::now() + Duration::from_secs(10);
    while !f(r) {
        assert!(Instant::now() < end, "{what}: {:?}", r.link.sent);
        r.idle();
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn has(r: &Rig, p: impl Fn(&ServerMsg) -> bool) -> bool {
    r.link.sent.iter().any(p)
}

fn ended(r: &Rig) -> Option<bool> {
    r.link.sent.iter().find_map(|m| match m {
        ServerMsg::BlockEnd { ok, .. } => Some(*ok),
        _ => None,
    })
}

/// Text radku mrizky z poslanych useku (posledni hodnota bunky plati).
fn grid_row(r: &Rig, row: u16, cols: usize) -> String {
    let mut line = vec![' '; cols];
    for m in &r.link.sent {
        if let ServerMsg::VtCells { spans, .. } = m {
            for s in spans.iter().filter(|s| s.row == row) {
                for (i, c) in s.cells.iter().enumerate() {
                    if let Some(slot) = line.get_mut(s.col as usize + i) {
                        *slot = c.ch;
                    }
                }
            }
        }
    }
    line.into_iter().collect::<String>().trim_end().to_string()
}

#[test]
fn gui_window_gets_cells_and_keys_go_to_stdin() {
    let mut r = rig(0);
    let s = r.session;
    r.handle(ClientMsg::Run { session: s, line: "tui".into() });
    until(&mut r, "VtStart", |r| has(r, |m| matches!(m, ServerMsg::VtStart { cols: 20, rows: 5, .. })));
    until(&mut r, "AB v mrizce", |r| grid_row(r, 0, 20) == "AB");
    // Radek pred prepnutim zustal v bloku jako text.
    assert!(has(&r, |m| matches!(m, ServerMsg::Item { item: Item::Value(v), .. } if v.to_text() == "hi")));
    // Okno GUI bajty programu nedostane.
    assert!(!has(&r, |m| matches!(m, ServerMsg::VtRaw { .. })));
    // Velikost programu = okno.
    assert_eq!(seen().lock().unwrap().size, (20, 5));
    // Zmena velikosti: program i nova mrizka.
    r.handle(ClientMsg::Resize { session: s, cols: 30, rows: 6 });
    until(&mut r, "resize", |r| has(r, |m| matches!(m, ServerMsg::VtStart { cols: 30, rows: 6, .. })));
    assert_eq!(seen().lock().unwrap().size, (30, 6));
    // Klavesy jako bajty terminalu.
    r.handle(ClientMsg::Key { session: s, key: Key::Up });
    r.handle(ClientMsg::Key { session: s, key: Key::Char('q') });
    until(&mut r, "konec", |r| ended(r).is_some());
    assert_eq!(ended(&r), Some(true));
    let stdin = seen().lock().unwrap().stdin.clone();
    assert!(stdin.ends_with(b"\x1b[Aq"), "{stdin:?}");
    assert!(has(&r, |m| matches!(m, ServerMsg::VtEnd { .. })));
}

#[test]
fn raw_window_gets_bytes_and_ctrl_c_kills() {
    let mut r = rig(hello::VT_RAW);
    let s = r.session;
    r.handle(ClientMsg::Run { session: s, line: "tui".into() });
    until(&mut r, "VtRaw", |r| has(r, |m| matches!(m, ServerMsg::VtRaw { data, .. } if data.windows(2).any(|w| w == b"AB"))));
    assert!(!has(&r, |m| matches!(m, ServerMsg::VtCells { .. })), "okno VT bunky nedostane");
    r.handle(ClientMsg::RawInput { session: s, data: vec![0x03] });
    until(&mut r, "konec", |r| ended(r).is_some());
    assert_eq!(ended(&r), Some(false));
    assert!(seen().lock().unwrap().killed);
    assert!(has(&r, |m| matches!(m, ServerMsg::VtEnd { .. })));
}

#[test]
fn onlcr_only_adds_cr() {
    assert_eq!(&*crate::emu::onlcr(b"a\nb"), b"a\r\nb");
    assert!(matches!(crate::emu::onlcr(b"ab"), alloc::borrow::Cow::Borrowed(_)));
}
