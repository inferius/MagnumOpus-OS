//! Vyzva vstupu programu: po konci programu ji okno dostane zrusenou
//! (`PromptClosed`), program s oknem (`Running::window`) vyzvu nedostane.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use crate::program::{Output, Request, Running};
use crate::proto::{ClientMsg, ServerMsg};
use crate::tests_tasks::Rig;

/// Konec falesneho programu (nastavi test; programy testu bezi jen jeden
/// po druhem v tomto souboru, `serial` zamkem).
static EXIT: AtomicBool = AtomicBool::new(false);
static SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Program, ktery stdin necte a skonci, az test nastavi [`EXIT`].
struct Waits {
    window: bool,
}

impl Running for Waits {
    fn output(&mut self) -> Vec<Output> {
        Vec::new()
    }
    fn write_stdin(&mut self, _data: &[u8]) -> bool {
        true
    }
    fn close_stdin(&mut self) {}
    fn exit_code(&mut self) -> Option<i64> {
        EXIT.load(Ordering::SeqCst).then_some(0)
    }
    fn kill(&mut self) {}
    fn window(&self) -> bool {
        self.window
    }
}

fn plain(_r: &Request) -> Box<dyn Running> {
    Box::new(Waits { window: false })
}

fn windowed(_r: &Request) -> Box<dyn Running> {
    Box::new(Waits { window: true })
}

fn rig(exec: fn(&Request) -> Box<dyn Running>) -> Rig {
    let mut r = Rig::new(true);
    r.svc.line_threads = true;
    r.env.exec = Some(exec);
    r.handle(ClientMsg::Hello { version: crate::proto::VERSION, cols: 80, rows: 24, flags: 0 });
    r
}

fn until(r: &mut Rig, what: &str, f: impl Fn(&Rig) -> bool) {
    let end = Instant::now() + Duration::from_secs(10);
    while !f(r) {
        assert!(Instant::now() < end, "{what}: {:?}", r.link.sent);
        r.idle();
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn ask_id(r: &Rig) -> Option<u64> {
    r.link.sent.iter().find_map(|m| match m {
        ServerMsg::Ask { prompt, .. } => Some(*prompt),
        _ => None,
    })
}

fn ended(r: &Rig) -> bool {
    r.link.sent.iter().any(|m| matches!(m, ServerMsg::BlockEnd { .. }))
}

#[test]
fn prompt_is_closed_when_program_ends() {
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    EXIT.store(false, Ordering::SeqCst);
    let mut r = rig(plain);
    let s = r.session;
    r.handle(ClientMsg::Run { session: s, line: "ceka".into() });
    until(&mut r, "vyzva vstupu", |r| ask_id(r).is_some());
    let id = ask_id(&r).unwrap();
    // Program skonci bez odpovedi na vyzvu (okno zavrene krizkem).
    EXIT.store(true, Ordering::SeqCst);
    until(&mut r, "konec bloku", ended);
    until(&mut r, "zrusena vyzva", |r| r.link.sent.iter().any(|m| matches!(m, ServerMsg::PromptClosed { prompt } if *prompt == id)));
    // Zruseni prijde pred koncem bloku nebo hned po nem, nikdy pred vyzvou.
    let ask_at = r.link.sent.iter().position(|m| matches!(m, ServerMsg::Ask { .. })).unwrap();
    let closed_at = r.link.sent.iter().position(|m| matches!(m, ServerMsg::PromptClosed { .. })).unwrap();
    assert!(ask_at < closed_at);
    // Okno vyzvu zavre (dalsi radek jde shellu).
    let mut app = crate::ui::App::new(crate::theme::Theme::dark(), 80, 24);
    app.on_msg(r.link.sent[ask_at].clone());
    assert!(app.prompt.is_some());
    app.on_msg(ServerMsg::PromptClosed { prompt: id });
    assert!(!app.prompt.is_some());
    // Cizi cislo vyzvy okno nezavre.
    app.on_msg(r.link.sent[ask_at].clone());
    app.on_msg(ServerMsg::PromptClosed { prompt: id + 1000 });
    assert!(app.prompt.is_some());
}

#[test]
fn windowed_program_gets_no_input_prompt() {
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    EXIT.store(false, Ordering::SeqCst);
    let mut r = rig(windowed);
    let s = r.session;
    r.handle(ClientMsg::Run { session: s, line: "okno".into() });
    // Dele nez prodleva vyzvy (300 ms), program porad bezi.
    let end = Instant::now() + Duration::from_millis(600);
    while Instant::now() < end {
        r.idle();
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(ask_id(&r).is_none(), "program s oknem dostal vyzvu: {:?}", r.link.sent);
    EXIT.store(true, Ordering::SeqCst);
    until(&mut r, "konec bloku", ended);
}

#[test]
fn prompt_closed_roundtrip() {
    let m = ServerMsg::PromptClosed { prompt: 42 };
    assert_eq!(ServerMsg::decode(&m.encode()).unwrap(), m);
}
