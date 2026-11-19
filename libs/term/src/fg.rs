//! Radek relace ve vlakne: hlavni vlakno sluzby relaci mezitim obsluhuje
//! okno (Ctrl+C, Ctrl+Z, vyzvy, dalsi radky do fronty).
//!
//! Radek bezi nad interpretem relace (`cd`, `let`, `fn` a undo plati jako
//! drive) a nad vlastni relaci FS (stejna identita; koncept a pohledy undo
//! jsou objekty FS, ne spojeni). Hlavni vlakno:
//!
//! - preposila zpravy radku oknu a uklada je do bloku (`outbox`),
//! - posila vyzvy radku oknu a vraci odpovedi (`prompt`),
//! - provadi pozadavky na sluzby prostredi (zvuk, agent, prehled uloh,
//!   napajeni, log): radek je ve vlakne nevola sam (`call`),
//! - Ctrl+C = priznak `cancel`; Ctrl+Z = `detached`: radek bezi dal jako
//!   uloha na pozadi a relace pokracuje kopii stavu ze zacatku radku,
//! - po konci vrati interpret relaci (radek v poprede) nebo ho zahodi
//!   (uloha na pozadi - jako subshell).

use alloc::boxed::Box;
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::any::Any;
use core::sync::atomic::{AtomicBool, Ordering};

use shlang::eval::Interp;
use shlang::host::{AudioReq, ExecNeeds, Fs, Host, Opened, TaskDone, TaskSpec, TasksOp};
use shlang::value::Value;
use shlang::{ShError, error::code};
use spin::Mutex;

use crate::proto::{ClientMsg, Item, ServerMsg};
use crate::session::{Env, InstallerMsg, Link};
use crate::taskboard::Board;
use crate::tasks::{self, Clock, Notify};

/// Pozadavek na hlavni vlakno (sluzby prostredi). Vysledek jako `Any`.
pub type MainCall = Box<dyn FnOnce(&mut MainCtx<'_>) -> Box<dyn Any + Send> + Send>;

/// Co hlavni vlakno da pozadavku radku.
pub struct MainCtx<'a> {
    pub env: &'a mut dyn Env,
    pub board: &'a mut Board,
    pub link: &'a mut dyn Link,
    pub attached: bool,
    pub tasks: &'a tasks::Shared,
    pub next_block: &'a mut u64,
    pub log: &'a mut Vec<ServerMsg>,
    pub session: u64,
    pub home: &'a str,
    pub task_stack: usize,
}

/// Odpoved okna na vyzvu radku.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Answer {
    Yes(bool),
    Choice(u32),
    /// Text (dotaz `Host::ask`, napr. heslo v pruvodci `install`).
    Text(String),
    /// Okno neni pripojene nebo radek je na pozadi bez okna.
    Refused,
}

pub struct LinePrompt {
    pub question: String,
    pub detail: Item,
    pub choices: Vec<String>,
    /// Dotaz na text (`ServerMsg::Ask`): skryty vstup a vychozi text.
    /// `None` = vyzva ano/ne nebo vyber (`ServerMsg::Prompt`).
    pub text: Option<(bool, String)>,
    /// Zdroj systemove vyzvy ("Účty"); prazdne = bezna vyzva.
    pub label: String,
    /// Cislo vyzvy v protokolu (az ji hlavni vlakno posle oknu).
    pub sent: Option<u64>,
    pub answer: Option<Answer>,
}

/// Konec radku: interpret (vrati se relaci, nebo se zahodi) a vysledek.
pub struct LineDone {
    pub interp: Box<Interp>,
    pub ok: bool,
    pub interrupted: bool,
    pub duration: i64,
}

#[derive(Default)]
pub struct LineState {
    pub outbox: Vec<ServerMsg>,
    pub prompt: Option<LinePrompt>,
    /// Cislo vyzvy, kterou ma okno (`prompt.sent`): zmizi-li vyzva bez
    /// odpovedi okna, relace posle `PromptClosed` (`session/line.rs`).
    pub shown: Option<u64>,
    pub call: Option<MainCall>,
    reply: Option<Box<dyn Any + Send>>,
    pub done: Option<LineDone>,
}

/// Vstup pro program v surovem terminalu (od okna pres hlavni vlakno).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VtIn {
    Key(crate::ui::Key),
    Mouse(crate::emu::input::MouseEv),
    Paste(String),
    /// Hotove bajty (okno VT pres SSH).
    Raw(Vec<u8>),
}

/// Surovy terminal radku: udalosti okna, velikost, schopnosti okna.
#[derive(Debug, Clone)]
pub struct VtShared {
    pub input: Vec<VtIn>,
    pub size: (u16, u16),
    /// Okno je terminal VT: bajty programu misto bunek.
    pub raw: bool,
    /// Okno se znovu pripojilo: poslat celou obrazovku.
    pub snapshot: bool,
}

impl Default for VtShared {
    fn default() -> Self {
        VtShared { input: Vec::new(), size: (80, 24), raw: false, snapshot: false }
    }
}

/// Sdileny stav radku (hlavni vlakno a vlakno radku).
pub struct LineShared {
    pub cancel: AtomicBool,
    pub detached: AtomicBool,
    /// Probouzeni vlakna radku (odpoved, zruseni).
    wake: Option<Arc<dyn Notify>>,
    /// Probouzeni hlavniho vlakna (zprava, pozadavek, konec).
    main: Arc<dyn Notify>,
    pub st: Mutex<LineState>,
    pub vt: Mutex<VtShared>,
}

impl LineShared {
    pub fn new(main: Arc<dyn Notify>, wake: Option<Arc<dyn Notify>>) -> Arc<Self> {
        Arc::new(Self {
            cancel: AtomicBool::new(false),
            detached: AtomicBool::new(false),
            wake,
            main,
            st: Mutex::new(LineState::default()),
            vt: Mutex::new(VtShared::default()),
        })
    }

    /// Ctrl+C (nebo `kill`, konec relace).
    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Release);
        self.wake();
    }

    pub fn wake(&self) {
        if let Some(w) = &self.wake {
            w.notify();
        }
    }

    /// Hlavni vlakno: vysledek pozadavku `call`.
    pub fn reply(&self, r: Box<dyn Any + Send>) {
        self.st.lock().reply = Some(r);
        self.wake();
    }

    /// Hlavni vlakno: odpoved okna na vyzvu `prompt`; `false` = neni nase.
    pub fn answer(&self, prompt: u64, a: Answer) -> bool {
        let mut st = self.st.lock();
        match st.prompt.as_mut() {
            Some(p) if p.sent == Some(prompt) => {
                p.answer = Some(a);
                drop(st);
                self.wake();
                true
            }
            _ => false,
        }
    }
}

/// Hostitel interpretu ve vlakne radku.
struct LineHost {
    fs: Box<dyn Fs + Send>,
    sh: Arc<LineShared>,
    clock: Clock,
    session: u64,
    block: u64,
    home: String,
    tasks: tasks::Shared,
    /// Polozky bloku (pro aktualizace pruhu) a pruhy (id, index).
    items: usize,
    bars: Vec<(u32, usize)>,
}

/// Nad tolik zprav ve fronte pro okno vlakno radku necte vystup programu.
const OUTBOX_HIGH: usize = 64;

impl LineHost {
    fn send(&mut self, m: ServerMsg) {
        self.sh.st.lock().outbox.push(m);
        self.sh.main.notify();
    }

    fn push(&mut self, item: Item) {
        let item = match item {
            Item::Value(v) => Item::Value(crate::binary::for_window(v)),
            other => other,
        };
        self.items += 1;
        self.send(ServerMsg::Item { session: self.session, block: self.block, item });
    }

    fn bar(&mut self, id: u32, done: u64, total: u64, label: &str) {
        let item = Item::Progress { done, total, label: label.into() };
        match self.bars.iter().find(|(b, _)| *b == id).map(|(_, i)| *i) {
            Some(index) => self.send(ServerMsg::ItemUpdate { session: self.session, block: self.block, index: index as u32, item }),
            None => {
                self.bars.push((id, self.items));
                self.push(item);
            }
        }
    }

    /// Pocka nejvys `ns` (drive pri probuzeni).
    fn nap(&self, ns: i64) {
        match &self.sh.wake {
            Some(w) => w.wait(ns),
            None => (self.clock.sleep)(ns.min(20_000_000)),
        }
    }

    /// Pozadavek na hlavni vlakno; `None` = zadna odpoved (relace konci).
    fn call<T: Send + 'static>(&mut self, f: impl FnOnce(&mut MainCtx<'_>) -> T + Send + 'static) -> Option<T> {
        {
            let mut st = self.sh.st.lock();
            st.reply = None;
            st.call = Some(Box::new(move |c: &mut MainCtx<'_>| Box::new(f(c)) as Box<dyn Any + Send>));
        }
        self.sh.main.notify();
        let mut waited = 0i64;
        loop {
            if let Some(r) = self.sh.st.lock().reply.take() {
                return r.downcast::<T>().ok().map(|b| *b);
            }
            // Relace skoncila (zruseni bez odpovedi): nevisi navzdy.
            if self.sh.cancel.load(Ordering::Acquire) {
                waited += 1;
                if waited > 20 {
                    return None;
                }
            }
            self.nap(100_000_000);
        }
    }

    /// Vyzva v okne a cekani na odpoved (nebo zruseni).
    fn ask(&mut self, question: &str, detail: Item, choices: &[String]) -> Answer {
        self.wait_answer(LinePrompt { question: question.into(), detail, choices: choices.to_vec(), text: None, label: String::new(), sent: None, answer: None })
    }

    fn wait_answer(&mut self, prompt: LinePrompt) -> Answer {
        self.sh.st.lock().prompt = Some(prompt);
        self.sh.main.notify();
        loop {
            if self.sh.cancel.load(Ordering::Acquire) {
                self.sh.st.lock().prompt = None;
                return Answer::Refused;
            }
            let a = {
                let mut st = self.sh.st.lock();
                match st.prompt.as_mut().and_then(|p| p.answer.take()) {
                    Some(a) => {
                        st.prompt = None;
                        Some(a)
                    }
                    None => None,
                }
            };
            if let Some(a) = a {
                return a;
            }
            self.nap(500_000_000);
        }
    }
}

/// Za jak dlouho behu programu ukazat vyzvu pro jeho vstup.
const STDIN_PROMPT_NS: i64 = 300_000_000;

impl LineHost {
    /// Obsluha beziciho programu az do jeho konce (viz `crate::program`).
    ///
    /// Vystup jde vzdy i do emulatoru terminalu (`crate::emu`): kdyz
    /// program vypne kanonicky rezim, zapne alternativni obrazovku nebo to
    /// vynuti manifest, blok se prepne na surovy terminal (`VtStart`,
    /// zmenene useky `VtCells`, pro okno VT bajty `VtRaw`).
    fn drive(&mut self, mut p: Box<dyn crate::program::Running>, name: &str, input: Value) -> Result<Value, ShError> {
        // Vstup z roury, jinak interaktivni: textova vyzva behem behu, ale
        // az po `STDIN_PROMPT_NS` (rychle programy ji neukazou vubec) nebo
        // hned, kdyz program vypne ECHO (heslo).
        // Program s oknem stdin z terminalu necte: zadna vyzva, konec vstupu.
        let windowed = p.window() && matches!(input, Value::Nothing);
        if windowed {
            p.close_stdin();
        }
        let mut interactive = matches!(input, Value::Nothing) && !windowed;
        let mut prompt_at = if interactive { (self.clock.now)().map(|t| t + STDIN_PROMPT_NS) } else { None };
        if !interactive {
            let data = match input {
                Value::Bytes(b) => b,
                Value::Str(s) => s.into_bytes(),
                other => other.to_text().into_bytes(),
            };
            p.write_stdin(&data);
            p.close_stdin();
        }
        let mut size = self.sh.vt.lock().size;
        p.resize(size.0, size.1);
        let mut emu = crate::emu::Emu::new(size.0, size.1);
        let mut vt_on = false;
        let mut cursor_sent: Option<(u16, u16, bool, bool)> = None;
        let mut bufs = [Vec::new(), Vec::new()];
        let mut killed = false;
        // Zobrazena vyzva vstupu programu: skryta? (`None` = zadna)
        let mut shown: Option<bool> = None;
        // Zobrazena systemova vyzva (sluzba uctu): jeji cislo.
        let mut system: Option<u32> = None;
        let code = loop {
            if !killed && self.interrupted() {
                p.kill();
                killed = true;
            }
            p.poll_control();
            let mut raw = Vec::new();
            // Zpetny tlak: okno nestiha -> vystup programu ted necist (jeho
            // stdout se zaplni a program pocka), fronta relace neroste.
            let backlog = self.sh.st.lock().outbox.len();
            let out = if backlog < OUTBOX_HIGH { p.output() } else { Vec::new() };
            let onlcr = p.onlcr();
            for o in out {
                let data = if onlcr { crate::emu::onlcr(&o.data) } else { alloc::borrow::Cow::Borrowed(&o.data[..]) };
                emu.feed(&data);
                if vt_on {
                    raw.extend_from_slice(&data);
                } else {
                    let i = o.stderr as usize;
                    for line in crate::program::lines(&mut bufs[i], &o.data) {
                        self.out_line(o.stderr, line);
                    }
                }
            }
            let replies = emu.take_replies();
            if !replies.is_empty() {
                p.write_stdin(&replies);
            }
            // Prepnuti rezimu.
            let want = !p.canonical() || emu.modes().alt_screen || p.vt_forced();
            let (new_size, snapshot) = {
                let mut v = self.sh.vt.lock();
                (v.size, core::mem::take(&mut v.snapshot))
            };
            if new_size != size {
                size = new_size;
                emu.resize(size.0, size.1);
                p.resize(size.0, size.1);
                if vt_on {
                    self.vt_start(&mut emu, size);
                    cursor_sent = None;
                }
            }
            if want && !vt_on {
                vt_on = true;
                for (i, b) in bufs.iter_mut().enumerate() {
                    if !b.is_empty() {
                        let line = String::from_utf8_lossy(b).into_owned();
                        b.clear();
                        self.out_line(i == 1, line);
                    }
                }
                if shown.take().is_some() {
                    self.sh.st.lock().prompt = None;
                }
                self.vt_start(&mut emu, size);
                cursor_sent = None;
                raw.clear();
            } else if !want && vt_on {
                vt_on = false;
                self.send(ServerMsg::VtEnd { session: self.session, block: self.block });
            } else if vt_on && snapshot {
                self.vt_start(&mut emu, size);
                cursor_sent = None;
                raw.clear();
            }
            if vt_on {
                self.vt_frame(&mut emu, &mut cursor_sent, raw);
                // Vstup okna jen v surovem terminalu (pred nim ho okno
                // posila jako radky vyzvy); prijaty driv ceka.
                let input = core::mem::take(&mut self.sh.vt.lock().input);
                for ev in input {
                    let m = emu.modes();
                    let bytes = match ev {
                        crate::fg::VtIn::Key(crate::ui::Key::Ctrl('c')) if p.isig() => {
                            if !killed {
                                p.kill();
                                killed = true;
                            }
                            continue;
                        }
                        crate::fg::VtIn::Key(k) => crate::emu::input::key(&k, &m),
                        crate::fg::VtIn::Mouse(e) => crate::emu::input::mouse(e, &m),
                        crate::fg::VtIn::Paste(t) => crate::emu::input::paste(&t, &m),
                        crate::fg::VtIn::Raw(b) => {
                            if p.isig() && b.contains(&0x03) && !killed {
                                p.kill();
                                killed = true;
                                continue;
                            }
                            b
                        }
                    };
                    if !bytes.is_empty() {
                        p.write_stdin(&bytes);
                    }
                }
            }
            // Systemova vyzva ma prednost (vstup programu ceka pod ni).
            if system.is_none()
                && let Some(sp) = p.system_prompt()
            {
                let lp = LinePrompt {
                    question: sp.question,
                    detail: Item::Note(String::new()),
                    choices: Vec::new(),
                    text: sp.secret.then(|| (true, String::new())),
                    label: String::from(crate::program::SYSTEM_LABEL),
                    sent: None,
                    answer: None,
                };
                self.sh.st.lock().prompt = Some(lp);
                self.sh.main.notify();
                system = Some(sp.id);
                shown = None;
            }
            if let Some(id) = system {
                let a = self.sh.st.lock().prompt.as_mut().and_then(|q| q.answer.take());
                if let Some(a) = a {
                    let (ok, text) = match a {
                        Answer::Text(t) => (true, t),
                        Answer::Yes(y) => (y, String::new()),
                        Answer::Choice(c) => (c == 0, String::new()),
                        Answer::Refused => (false, String::new()),
                    };
                    p.answer_system(id, ok, text);
                    self.sh.st.lock().prompt = None;
                    system = None;
                }
            } else if interactive && !vt_on {
                let secret = !p.echo();
                let due = prompt_at.is_none_or(|at| secret || (self.clock.now)().is_none_or(|t| t >= at));
                if due && shown != Some(secret) {
                    prompt_at = None;
                    self.stdin_prompt(name, secret);
                    shown = Some(secret);
                }
                let a = if shown.is_some() { self.sh.st.lock().prompt.as_mut().and_then(|q| q.answer.take()) } else { None };
                match a {
                    None => {}
                    Some(Answer::Text(t)) => {
                        let mut d = t.into_bytes();
                        d.push(b'\n');
                        shown = None;
                        if !p.write_stdin(&d) {
                            interactive = false;
                            self.sh.st.lock().prompt = None;
                        }
                    }
                    Some(_) => {
                        // Vyzva zavrena (okno pryc, odmitnuti): konec vstupu.
                        interactive = false;
                        shown = None;
                        self.sh.st.lock().prompt = None;
                        p.close_stdin();
                    }
                }
            }
            if let Some(code) = p.exit_code() {
                break code;
            }
            self.nap(20_000_000);
        };
        if vt_on {
            // Zbytek vystupu (posledni snimek) a konec suroveho terminalu.
            self.vt_frame(&mut emu, &mut cursor_sent, Vec::new());
            self.send(ServerMsg::VtEnd { session: self.session, block: self.block });
        }
        if shown.is_some() || system.is_some() {
            self.sh.st.lock().prompt = None;
        }
        for (i, b) in bufs.iter_mut().enumerate() {
            if !b.is_empty() {
                let line = String::from_utf8_lossy(b).into_owned();
                b.clear();
                self.out_line(i == 1, line);
            }
        }
        if killed {
            return Err(ShError::new(code::INTERRUPTED, alloc::format!("{name}: přerušeno (Ctrl+C)")));
        }
        if code != 0 {
            return Err(ShError::new(code::EXIT, alloc::format!("{name} skončil s kódem {code}")));
        }
        Ok(Value::Nothing)
    }

    /// Zacatek (nebo znovu cela obrazovka) suroveho terminalu: rozmer,
    /// vsechny bunky, pro okno VT obrazovka jako sekvence.
    fn vt_start(&mut self, emu: &mut crate::emu::Emu, size: (u16, u16)) {
        self.send(ServerMsg::VtStart { session: self.session, block: self.block, cols: size.0, rows: size.1 });
        let spans = emu.snapshot();
        self.vt_cells(emu, spans);
        self.send(ServerMsg::VtRaw { session: self.session, block: self.block, data: emu.ansi() });
    }

    /// Zmeny od posledniho snimku: useky bunek (okno GUI) a bajty programu
    /// (okno VT); hlavni vlakno posle oknu jen to, co umi.
    fn vt_frame(&mut self, emu: &mut crate::emu::Emu, sent: &mut Option<(u16, u16, bool, bool)>, raw: Vec<u8>) {
        let spans = emu.take_changes();
        let m = emu.modes();
        let (r, c) = emu.cursor();
        let now = (r, c, m.cursor_visible, m.mouse != crate::emu::Mouse::Off);
        if !spans.is_empty() || *sent != Some(now) {
            *sent = Some(now);
            self.vt_cells(emu, spans);
        }
        for chunk in raw.chunks(32 * 1024) {
            self.send(ServerMsg::VtRaw { session: self.session, block: self.block, data: chunk.to_vec() });
        }
    }

    /// Useky po davkach (zprava kanalu ma limit; 200x60 = vic zprav).
    fn vt_cells(&mut self, emu: &crate::emu::Emu, spans: Vec<crate::emu::Span>) {
        let m = emu.modes();
        let cursor = emu.cursor();
        let mouse = m.mouse != crate::emu::Mouse::Off;
        let mut batch: Vec<crate::emu::Span> = Vec::new();
        let mut cells = 0;
        for s in spans {
            if cells + s.cells.len() > 1000 && !batch.is_empty() {
                let b = core::mem::take(&mut batch);
                self.send(ServerMsg::VtCells { session: self.session, block: self.block, spans: b, cursor, cursor_visible: m.cursor_visible, mouse });
                cells = 0;
            }
            cells += s.cells.len();
            batch.push(s);
        }
        self.send(ServerMsg::VtCells { session: self.session, block: self.block, spans: batch, cursor, cursor_visible: m.cursor_visible, mouse });
    }

    /// Radek vystupu programu: stdout jako text, stderr jako poznamka.
    fn out_line(&mut self, stderr: bool, line: String) {
        if stderr {
            self.push(Item::Note(line));
        } else {
            self.push(Item::Value(Value::Str(line)));
        }
    }

    /// Textova vyzva pro dalsi radek vstupu programu (`secret` = program
    /// vypnul ECHO: skryty vstup, do bloku ani logu nejde).
    fn stdin_prompt(&mut self, name: &str, secret: bool) {
        let p = LinePrompt {
            question: alloc::format!("vstup pro {name} (Ctrl+C ukončí)"),
            detail: Item::Note(String::new()),
            choices: Vec::new(),
            text: Some((secret, String::new())),
            label: String::new(),
            sent: None,
            answer: None,
        };
        self.sh.st.lock().prompt = Some(p);
        self.sh.main.notify();
    }
}

impl Host for LineHost {
    fn fs(&mut self) -> &mut dyn Fs {
        &mut *self.fs
    }

    fn emit(&mut self, value: Value) {
        self.push(Item::Value(value));
    }

    fn note(&mut self, text: &str) {
        self.push(Item::Note(text.into()));
    }

    fn now(&mut self) -> Option<i64> {
        (self.clock.now)()
    }

    fn sleep(&mut self, ns: i64) {
        // Preruseni hned (udalost), delsi cekani s pruhem prubehu.
        let Some(start) = (self.clock.now)() else {
            (self.clock.sleep)(ns);
            return;
        };
        let long = ns >= 1_000_000_000;
        let ms = |v: i64| (v.max(0) / 1_000_000) as u64;
        let end = start.saturating_add(ns);
        while !self.interrupted() {
            let Some(now) = (self.clock.now)() else { return };
            if now >= end {
                break;
            }
            if long {
                self.bar(0, ms(now - start), ms(ns), "sleep");
            }
            self.nap((end - now).min(250_000_000));
        }
        if long && !self.interrupted() {
            self.bar(0, ms(ns), ms(ns), "sleep");
        }
    }

    fn progress(&mut self, id: u32, done: u64, total: u64, label: &str) {
        self.bar(id, done, total, label);
    }

    fn interrupted(&mut self) -> bool {
        self.sh.cancel.load(Ordering::Acquire)
    }

    fn confirm(&mut self, question: &str, detail: &Value) -> bool {
        let yes = matches!(self.ask(question, Item::Value(detail.clone()), &[]), Answer::Yes(true) | Answer::Choice(0));
        self.push(Item::Note(alloc::format!("{question} -> {}", if yes { "ano" } else { "ne" })));
        yes
    }

    fn choose(&mut self, question: &str, choices: &[String]) -> Option<usize> {
        if choices.is_empty() {
            return None;
        }
        match self.ask(question, Item::Note(String::new()), choices) {
            Answer::Choice(i) if (i as usize) < choices.len() => {
                self.push(Item::Note(alloc::format!("{question} -> {}", choices[i as usize])));
                Some(i as usize)
            }
            _ => None,
        }
    }

    fn ask(&mut self, question: &str, secret: bool, default: &str) -> Option<String> {
        let p = LinePrompt {
            question: question.into(),
            detail: Item::Note(String::new()),
            choices: Vec::new(),
            text: Some((secret, default.into())),
            label: String::new(),
            sent: None,
            answer: None,
        };
        match self.wait_answer(p) {
            Answer::Text(text) => {
                // Heslo do vypisu bloku nepatri.
                let shown = if secret { String::from("***") } else { text.clone() };
                self.push(Item::Note(alloc::format!("{question} -> {shown}")));
                Some(text)
            }
            _ => None,
        }
    }

    fn installer(&mut self, req: &[u8], progress: &mut dyn FnMut(&[u8])) -> Result<Vec<u8>, abi::Error> {
        // Kratka volani hlavniho vlakna: mezi nimi obsluhuje okno (vyzvy,
        // Ctrl+C jinych radku) a prubeh chodi hned. Instalace se Ctrl+C
        // neprerusi (zapis na disk bezi v installd), cekani pokracuje.
        let req = req.to_vec();
        self.call(move |c| c.env.installer_send(&req)).unwrap_or(Err(abi::Error::Canceled))?;
        loop {
            match self.call(|c| c.env.installer_recv(200)).unwrap_or(Err(abi::Error::Canceled))? {
                Some(InstallerMsg::Progress(m)) => progress(&m),
                Some(InstallerMsg::Done(m)) => return Ok(m),
                None => {}
            }
        }
    }

    fn open_path(&mut self, path: &str, app_only: bool) -> Result<Opened, abi::Error> {
        // Kratka volani hlavniho vlakna jako u instalatoru (aplikace muze
        // startovat az 20 s); Ctrl+C cekani prerusi.
        let p = String::from(path);
        self.call(move |c| c.env.open_send(&p, app_only)).unwrap_or(Err(abi::Error::Canceled))?;
        loop {
            if let Some(r) = self.call(|c| c.env.open_recv(200)).unwrap_or(Err(abi::Error::Canceled))? {
                return Ok(r);
            }
            if self.interrupted() {
                return Err(abi::Error::Canceled);
            }
        }
    }

    fn exec(&mut self, name: &str, args: &[(Option<String>, Value)], input: Value, needs: &ExecNeeds) -> Option<Result<Value, ShError>> {
        let req = crate::program::Request::new(name, args, needs);
        let (n, a, nd, inp) = (String::from(name), args.to_vec(), needs.clone(), input.clone());
        if let Some(r) = self.call(move |c| c.env.exec(&n, &a, inp, &nd)).flatten() {
            return Some(r);
        }
        match self.call(move |c| c.env.exec_start(&req)).flatten()? {
            Ok(running) => Some(self.drive(running, name, input)),
            Err(e) => Some(Err(e)),
        }
    }

    fn home(&self) -> String {
        self.home.clone()
    }

    fn audio(&mut self, req: AudioReq) -> Option<Result<Value, ShError>> {
        self.call(move |c| c.env.audio(req)).flatten()
    }

    fn power(&mut self, reboot: bool) -> Result<(), abi::Error> {
        self.call(move |c| c.env.power(reboot)).unwrap_or(Err(abi::Error::Canceled))
    }

    fn report(&mut self) -> Result<String, abi::Error> {
        self.call(|c| c.env.report()).unwrap_or(Err(abi::Error::Canceled))
    }

    fn log_level(&mut self, target: &str, level: &str) -> Result<String, abi::Error> {
        let (t, l) = (String::from(target), String::from(level));
        self.call(move |c| c.env.log_level(&t, &l)).unwrap_or(Err(abi::Error::Canceled))
    }

    fn appearance(&mut self, system: bool, change: &str) -> Result<String, abi::Error> {
        let c = String::from(change);
        self.call(move |s| s.env.appearance(system, &c)).unwrap_or(Err(abi::Error::Canceled))
    }

    fn settings(&mut self, req: shlang::host::SettingsReq) -> Result<shlang::host::SettingsOut, abi::Error> {
        self.call(move |s| s.env.settings(req)).unwrap_or(Err(abi::Error::Canceled))
    }

    fn permissions(&mut self, app: &str, perm: &str) -> Result<String, abi::Error> {
        let (a, p) = (String::from(app), String::from(perm));
        self.call(move |c| c.env.permissions(&a, &p)).unwrap_or(Err(abi::Error::Canceled))
    }

    fn app_revoke(&mut self, app: &str, what: u8, session: u64) -> Result<String, abi::Error> {
        let a = String::from(app);
        self.call(move |c| c.env.app_revoke(&a, what, session)).unwrap_or(Err(abi::Error::Canceled))
    }

    fn app_list(&mut self, session: u64) -> Result<String, abi::Error> {
        self.call(move |c| c.env.app_list(session)).unwrap_or(Err(abi::Error::Canceled))
    }

    fn system_file(&mut self, op: u8, path: &str, data: &[u8]) -> Result<(), abi::Error> {
        let (p, d) = (String::from(path), data.to_vec());
        self.call(move |c| c.env.system_file(op, &p, &d)).unwrap_or(Err(abi::Error::Canceled))
    }

    fn update(&mut self, op: &str) -> Result<String, abi::Error> {
        let o = String::from(op);
        self.call(move |c| c.env.update(&o)).unwrap_or(Err(abi::Error::Canceled))
    }

    #[cfg(feature = "dev-mode")]
    fn dev_mode(&mut self, set: u8) -> Result<bool, abi::Error> {
        self.call(move |c| c.env.dev_mode(set)).unwrap_or(Err(abi::Error::Canceled))
    }

    fn accounts(&mut self) -> Result<Vec<shlang::acl::Account>, abi::Error> {
        self.call(|c| c.env.accounts()).unwrap_or(Err(abi::Error::Canceled))
    }

    fn ssh(&mut self, op: &str, arg: &str, password: &str) -> Result<String, abi::Error> {
        let (o, a, p) = (String::from(op), String::from(arg), String::from(password));
        self.call(move |c| c.env.ssh(&o, &a, &p)).unwrap_or(Err(abi::Error::Canceled))
    }

    fn task_spawn(&mut self, spec: TaskSpec) -> Option<Result<u64, ShError>> {
        let wire = match tasks::SpecWire::of(&spec) {
            Ok(w) => w,
            Err(e) => return Some(Err(e)),
        };
        self.call(move |c| crate::session::spawn_task(c, wire)).flatten()
    }

    fn task_wait(&mut self, ids: &[u64], any: bool, deadline: Option<i64>) -> Result<Vec<TaskDone>, ShError> {
        // Zpravy uloh oknu preposila hlavni vlakno (volna chvile).
        loop {
            if let Some(bad) = ids.iter().find(|i| !tasks::exists(&self.tasks, **i)) {
                return Err(ShError::new(code::ARGS, alloc::format!("úloha {bad} neexistuje")));
            }
            let done: Vec<u64> = ids.iter().copied().filter(|i| tasks::is_done(&self.tasks, *i)).collect();
            let failed = !any && done.iter().any(|i| tasks::failed(&self.tasks, *i));
            if (any && !done.is_empty()) || done.len() == ids.len() || failed {
                let out = done.into_iter().filter_map(|i| tasks::take(&self.tasks, i)).collect();
                self.sh.main.notify();
                return Ok(out);
            }
            if self.interrupted() {
                for i in ids {
                    tasks::cancel(&self.tasks, *i);
                }
                return Err(ShError::new(code::INTERRUPTED, "await přerušen (Ctrl-C), úlohy zrušeny"));
            }
            let mut step = 100_000_000;
            if let Some(d) = deadline {
                match (self.clock.now)() {
                    Some(n) if n < d => step = step.min(d - n),
                    _ => return Err(ShError::sys(abi::Error::TimedOut, "await: čas vypršel (úlohy běží dál)")),
                }
            }
            self.nap(step);
        }
    }

    fn tasks(&mut self, op: TasksOp) -> Option<Result<Value, ShError>> {
        self.call(move |c| crate::session::tasks_op(c.board, c.env, op)).flatten()
    }

    fn task_cancel(&mut self, id: u64) -> Option<TaskDone> {
        let d = tasks::cancel(&self.tasks, id);
        self.sh.main.notify();
        d
    }
}

/// Zadani radku pro vlakno.
pub struct LineJob {
    pub sh: Arc<LineShared>,
    pub interp: Box<Interp>,
    pub fs: Box<dyn Fs + Send>,
    pub clock: Clock,
    pub session: u64,
    pub block: u64,
    pub home: String,
    pub line: String,
    pub tasks: tasks::Shared,
}

/// Telo vlakna radku: provede radek, zpravy do schranky, na konci vrati
/// interpret (`done`).
pub fn run(job: LineJob) {
    let LineJob { sh, mut interp, fs, clock, session, block, home, line, tasks } = job;
    let start = (clock.now)();
    let mut host = LineHost { fs, sh: sh.clone(), clock, session, block, home, tasks, items: 0, bars: Vec::new() };
    let out = interp.run_line(&mut host, &line);
    for w in out.warnings {
        host.push(Item::Warning(w.message));
    }
    if !out.diff.is_empty() {
        host.push(Item::Diff(shlang::vfs::diff::diff_value(&out.diff)));
    }
    let ok = out.result.is_ok();
    let interrupted = matches!(&out.result, Err(e) if e.code == code::INTERRUPTED);
    if let Err(e) = out.result {
        host.push(Item::Error { code: e.code.clone(), message: e.message.clone(), report: e.report(&line) });
    }
    // Klony k zahozeni: radek na pozadi uz zadnou volnou chvili relace nema.
    if sh.detached.load(Ordering::Acquire) {
        interp.flush(&mut host);
    }
    let duration = match (start, (clock.now)()) {
        (Some(a), Some(b)) => b - a,
        _ => 0,
    };
    sh.st.lock().done = Some(LineDone { interp, ok, interrupted, duration });
    sh.main.notify();
}

/// Zprava okna patri radku (odpoved na jeho vyzvu)?
pub fn answer_of(m: &ClientMsg) -> Option<(u64, Answer)> {
    match m {
        ClientMsg::Answer { prompt, yes } => Some((*prompt, Answer::Yes(*yes))),
        ClientMsg::Choose { prompt, index } => Some((*prompt, Answer::Choice(*index))),
        ClientMsg::Text { prompt, text } => Some((*prompt, Answer::Text(text.clone()))),
        _ => None,
    }
}
