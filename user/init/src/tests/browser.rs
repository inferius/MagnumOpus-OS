//! Sada `prohlizec`: vnejsi std program `mob-browser` z `cargo xtask test
//! --only prohlizec --extra <target/magnumopus-dist>` (repozitar
//! MagnumOpus-Browser, `docs/cs/rust-std.md`, kapitola Vnejsi programy
//! v obrazu).
//!
//! Bez `--extra` (plna sada) programy prohlizece v obrazu nejsou: testy se
//! preskoci s hlaskou (`[preskoceno]`), neselzou.
//!
//! - data z `--extra` (`/extra` na datovem disku) cte clovek: relace FS
//!   s identitou uzivatele jako po prihlaseni (`connect_as`, profil
//!   Standard), ne relace initu (ta vidi vse); zapis a mazani ne,
//! - `mob-browser /extra/zeleny-100.html` pres launchd s roli Gui (jako
//!   `gui-probe`, `gui_role.rs`), relaci FS uzivatele (stranka z datoveho
//!   disku) a vlastnim jobem (konec testu ukonci i proces obsahu); v obsahu
//!   okna bod (7, 50) bily, (8, 8) a (107, 107) zelene, (108, 50) bily.

use alloc::format;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use core::time::Duration;

use accountproto::ids;
use fsproto::FsClient;
use fsproto::perm::Profile;
use guiproto::control::INSPECT;
use launchproto::{Launch, Role};
use libos::initfs::Initfs;
use libos::job::Job;
use libos::{Channel, Error, Process, Startup, time};

use super::gui::{self as gt, State, pixel, settle, windows};
use super::{Test, TestResult, devices, fail, skip};
use crate::check;
use crate::gui;
use crate::supervisor::Supervisor;

pub const TESTS: &[Test] = &[
    ("data z --extra cte uzivatel (relace FS cloveka)", user_reads_data),
    ("zeleny ctverec 100 x 100 v okne (std aplikace s bufferem)", green_square),
    // Posledni: kompozitor sady skonci (jako sdl).
    ("konec - kompozitor sady skonci", finish),
];

const BROWSER: &str = "mob-browser";
const BROWSER_ID: &str = "org.magnumopus.browser";
/// Stranka z `data/` adresare `--extra` (datovy disk, `/extra`).
const PAGE: &str = "/extra/zeleny-100.html";
const LIMIT: Duration = Duration::from_secs(90);

const WHITE: u32 = 0xFFFF_FFFF;
const GREEN: u32 = 0xFF00_8000;

/// Jsou programy prohlizece v obrazu? Jinak test preskocit.
fn present(s: &Startup) -> TestResult {
    let fs = Initfs::open(s).map_err(|e| fail("initfs", e))?;
    if fs.find(BROWSER).is_none() {
        return Err(skip("mob-browser neni v obrazu (spustte `cargo xtask test --only prohlizec --extra <MagnumOpus-Browser/target/magnumopus-dist>`)"));
    }
    Ok(())
}

/// Relace FS s identitou cloveka (prvni uzivatel, skupina lidi), stejna
/// jako po prihlaseni (`session::handle`, profil Standard). Ucet nemusi
/// existovat: prava rozhoduje fsd podle identity.
pub(super) fn user_fs() -> Result<FsClient, String> {
    let sys = devices().and_then(|d| d.fs.as_ref()).ok_or("sluzba fsd nebezi")?;
    let (_, fs) = sys.connect_as(ids::FIRST_USER, &[ids::GROUP_USERS], &Profile::Standard.user_mounts()).map_err(|e| fail("relace FS uzivatele", e))?;
    Ok(fs)
}

/// `/extra` (data z `--extra`) vidi a cte clovek, nezapise ani nesmaze.
fn user_reads_data(_: &Startup) -> TestResult {
    let sys = devices().and_then(|d| d.fs.as_ref()).ok_or("sluzba fsd nebezi")?;
    let files = match sys.list("/extra") {
        Ok(l) => l,
        Err(Error::NotFound) => return Err(skip("na datovem disku neni /extra (beh bez --extra s adresarem data/)")),
        Err(e) => return Err(fail("/extra", e)),
    };
    let fs = user_fs()?;
    fs.stat("/extra").map_err(|e| fail("uzivatel: /extra", e))?;
    let mut read = 0;
    for f in files.iter().filter(|f| f.kind == fsproto::kind::FILE) {
        let path = format!("/extra/{}", f.name);
        let want = sys.read(&path, 0, 4096).map_err(|e| fail(&path, e))?;
        let got = fs.read(&path, 0, 4096).map_err(|e| fail(&format!("uzivatel: {path}"), e))?;
        check!(got == want, format!("uzivatel: {path}: jiny obsah"));
        check!(fs.write(&path, 0, b"x").is_err(), format!("uzivatel zapsal do {path}"));
        check!(fs.remove(&path).is_err(), format!("uzivatel smazal {path}"));
        read += 1;
    }
    check!(read > 0, "v /extra neni zadny soubor");
    Ok(())
}

/// Kompozitor a inspekce: sdilene se sadou `gui` (bezi-li po ni), jinak
/// vlastni start (jako `sdl.rs`).
pub(super) fn ensure_gui(startup: &Startup) -> TestResult {
    let mut g = gt::STATE.lock();
    if g.is_some() {
        return Ok(());
    }
    let gui = gui::start(startup).map_err(|e| fail("start kompozitoru", e))?;
    let input = devices().and_then(|d| d.input.as_ref()).ok_or("sluzba vstupu nebezi")?;
    gui.take_input(input).map_err(|e| fail("predani vstupu", e))?;
    let inspect = gui.channel(INSPECT.as_bytes()).map_err(|e| fail("inspect", e))?;
    *g = Some(State { gui, inspect, demo: 0 });
    Ok(())
}

/// Bezici prohlizec: vlastni job (zabije i proces obsahu), proces
/// a stdout/stderr.
struct Browser {
    job: Job,
    process: Process,
    out: Channel,
    err: Channel,
    text: Vec<u8>,
}

impl Browser {
    fn drain(&mut self) {
        for ch in [&self.out, &self.err] {
            while let Ok(m) = ch.try_read() {
                self.text.extend_from_slice(&m.data);
            }
        }
    }

    fn log(&mut self) -> String {
        self.drain();
        let t = String::from_utf8_lossy(&self.text);
        let tail: String = t.chars().rev().take(600).collect::<Vec<_>>().into_iter().rev().collect();
        format!("vystup prohlizece: {}", tail.trim())
    }
}

impl Drop for Browser {
    fn drop(&mut self) {
        let _ = self.job.kill(0);
        let _ = libos::wait_one(self.process.handle(), libos::Signals::TERMINATED, Some(time::deadline_after(Duration::from_secs(5))));
    }
}

/// `mob-browser <args>` pres launchd: job, FS (relace testu), stdout,
/// stderr, okno a listek od supervisoru testu.
fn launch(s: &Startup, st: &State, sup: &mut Supervisor, args: &[&str]) -> Result<Browser, String> {
    let info = gui::recipe(s, BROWSER).map_err(|e| fail("identita mob-browser", e))?;
    let (session, lease) = sup.session(gui::NAME, info.encode()).map_err(|e| fail("relace okna", e))?;
    let _ = st;
    // Relace FS uzivatele (jako aplikace spustena v jeho relaci), ne initu.
    let own = user_fs()?;
    let launch = crate::launch::client().map_err(|e| fail("kanal k launchd", e))?;
    let params = libos::params::Params {
        cwd: b"/".to_vec(),
        args: core::iter::once(BROWSER).chain(args.iter().copied()).map(|a| a.as_bytes().to_vec()).collect(),
        env: Vec::new(),
        flags: 0,
        fds: Vec::new(),
    }
    .encode()
    .map_err(|e| fail("blok parametru", e))?;
    let roles = vec![Role::Job, Role::Fs, Role::Stdout, Role::Stderr, Role::Gui, Role::GuiLease];
    let req = Launch { program: String::from(BROWSER), flags: 0, roles, params }.encode(1).map_err(|e| fail("pozadavek", e))?;
    let job = Job::create(&libos::job::current().map_err(|e| fail("job", e))?).map_err(|e| fail("job prohlizece", e))?;
    let (out, out_child) = Channel::create().map_err(|e| fail("kanal stdout", e))?;
    let (err, err_child) = Channel::create().map_err(|e| fail("kanal stderr", e))?;
    launch
        .write(
            &req,
            vec![
                job.duplicate(None).map_err(|e| fail("job", e))?.into_handle(),
                own.into_channel().into_handle(),
                out_child.into_handle(),
                err_child.into_handle(),
                session.into_handle(),
                lease.into_handle(),
            ],
        )
        .map_err(|e| fail("LAUNCH", e))?;
    let m = launch.read(Some(time::deadline_after(Duration::from_secs(10)))).map_err(|e| fail("odpoved launchd", e))?;
    let (_, r) = launchproto::parse_reply(&m.data).map_err(|e| fail("odpoved launchd", e))?;
    if let Err((e, msg)) = r {
        return Err(format!("launchd: {e}: {msg}"));
    }
    let mut hs = m.handles;
    let _control = hs.pop();
    let process = Process::from_handle(hs.pop().ok_or("chybi proces")?);
    Ok(Browser { job, process, out, err, text: Vec::new() })
}

/// Ceka (a ridi supervisor testu: listky potomku), dokud `done` nevrati
/// `Some`; konec procesu prohlizece = chyba s jeho vystupem.
fn drive<T>(s: &Startup, sup: &mut Supervisor, b: &mut Browser, what: &str, mut done: impl FnMut() -> Result<Option<T>, String>) -> Result<T, String> {
    let end = time::deadline_after(LIMIT);
    loop {
        b.drain();
        if let Some(v) = done()? {
            return Ok(v);
        }
        match b.process.wait_exit(Some(0)) {
            Ok(code) => return Err(format!("{what}: mob-browser skoncil s kodem {code}; {}", b.log())),
            Err(Error::TimedOut) => {}
            Err(e) => return Err(fail(what, e)),
        }
        if time::now() > end {
            return Err(format!("{what}: vyprsel cas; {}", b.log()));
        }
        sup.step(s, Some(time::deadline_after(Duration::from_millis(50))));
    }
}

fn green_square(s: &Startup) -> TestResult {
    present(s)?;
    if let Err(e) = user_fs()?.stat(PAGE) {
        return Err(format!("{PAGE}: uzivatel ji nevidi ({e}; --extra bez data/zeleny-100.html, nebo prava /extra)"));
    }
    ensure_gui(s)?;
    gt::with(|st| {
        let mut sup = Supervisor::for_tests(Duration::from_secs(10));
        st.gui.register(&mut sup);
        let mut b = launch(s, st, &mut sup, &[PAGE])?;
        let w = drive(s, &mut sup, &mut b, "okno prohlizece", || Ok(windows(&st.inspect)?.into_iter().find(|w| w.app == BROWSER_ID)))?;
        // Prvni snimek: stranka se nacte a vykresli asynchronne; body se
        // kontroluji opakovane, dokud nesedi (nebo vyprsi cas).
        let points = [(7, 50, WHITE), (8, 8, GREEN), (107, 107, GREEN), (108, 50, WHITE)];
        let mut last = Vec::new();
        let r = drive(s, &mut sup, &mut b, "zeleny ctverec", || {
            settle(&st.inspect)?;
            last.clear();
            for (x, y, _) in points {
                last.push(pixel(&st.inspect, w.rect.x + x, w.rect.y + y)?);
            }
            Ok(points.iter().zip(&last).all(|((_, _, want), got)| want == got).then_some(()))
        });
        if let Err(e) = r {
            let got: Vec<String> = points.iter().zip(&last).map(|((x, y, want), got)| format!("({x},{y}) {got:#010x} ma byt {want:#010x}")).collect();
            return Err(format!("{e}; body: {}", got.join(", ")));
        }
        check!(b.process.wait_exit(Some(0)).is_err(), format!("prohlizec po vykresleni bezi dal; {}", b.log()));
        Ok(())
    })
}

fn finish(s: &Startup) -> TestResult {
    present(s)?;
    stop_gui();
    Ok(())
}

/// Kompozitor sady skonci (ovladac displeje bezi dal pro dalsi sady).
pub(super) fn stop_gui() {
    let Some(st) = gt::STATE.lock().take() else { return };
    for a in &st.gui.apps {
        let _ = a.process.kill();
    }
    if let Some(p) = st.gui.shared.lock().process.as_ref() {
        let _ = p.kill();
        let _ = libos::wait_one(p.handle(), libos::Signals::TERMINATED, Some(time::deadline_after(Duration::from_secs(10))));
    }
    // Ovladac displeje bezi dal pro dalsi sady (`gui::park_display`).
    gui::park_display(&st.gui.shared);
}
