//! Testy rozhrani jadra z userspace.
//!
//! Na rozdil od testu jadra test nepanikuje, ale vraci `Result<(), String>`
//! s popisem chyby, aby jeden neuspech nezastavil ostatni testy.

mod audio;
mod media;
mod media_ffmpeg;
mod audio_recovery;
mod audio_role;
mod accounts;
mod accounts_shell;
mod exec;
mod ssh_client;
mod agent;
mod agent_shell;
pub mod diag;
mod dns;
mod clock_sync;
mod disks;
mod download;
mod notify;
mod removable;
pub(crate) mod restore;
mod memory;
mod memory_lazy;
mod memory_regions;
mod memory_seal;
mod memory_cow;
mod memory_wx;
mod ipc;
mod fences;
mod jobs;
mod state;
mod systest;
mod removable_copy;
mod display;
mod drivers;
mod driverkit;
mod events;
mod dma;
mod firewall;
mod dynlink;
mod dynlink_disk;
mod process_memory;
mod wine;
mod fpu;
mod fpu_avx;
mod fs;
mod fs_data;
mod fs_links;
mod fs_datasets;
mod gui_files;
mod gui_look;
mod fs_hist;
mod fs_perf;
mod fs_recovery;
mod fs_recovery_media;
mod gui;
mod sdl;
mod ssh;
mod gui_gpu;
mod gui_video;
mod gui_clients;
mod gui_player;
mod gui_recovery;
mod gui_role;
mod wine_gui;
mod wine_net;
mod wine_w4;
mod gui_palette;
mod gui_snapshot;
mod gui_term;
mod input;
mod input_recovery;
pub mod net;
mod net_bind;
mod net_lo;
mod net_ready;
mod net_v2;
mod nic;
pub mod power;
mod process;
mod thread_state;
mod second_pointer;
mod exceptions;
mod exceptions_fast;
mod interrupt;
mod reboot;
mod recovery;
mod recovery_kit;
mod console;
mod shell;
mod cports;
mod cpp;
mod cstd;
mod std_app;
mod std_net;
mod std_proc;
mod std_ports;
mod supervisor;
mod tasks;
mod time;
mod usb;
mod web;
mod vulkan;

use alloc::string::String;
use alloc::vec::Vec;

use libos::{Startup, println};

pub type TestResult = Result<(), String>;
type Test = (&'static str, fn(&Startup) -> TestResult);

/// Kde sada bezi: v initu, nebo v procesu `systest` (`systest.rs`,
/// presun sad z initu: `docs/cs/init.md`, kapitola Testy mimo init).
enum Where {
    Init(&'static [Test]),
    Systest,
}

const SUITES: &[(&str, Where)] = &[
    ("zaklad", Where::Systest),
    ("pamet", Where::Init(memory::TESTS)),
    ("pamet", Where::Init(memory_lazy::TESTS)),
    ("pamet", Where::Init(memory_regions::TESTS)),
    ("pamet", Where::Init(memory_seal::TESTS)),
    ("pamet", Where::Init(memory_cow::TESTS)),
    ("pamet", Where::Init(memory_wx::TESTS)),
    ("ipc", Where::Init(ipc::TESTS)),
    ("udalosti a nahoda", Where::Init(events::TESTS)),
    ("ploty", Where::Init(fences::TESTS)),
    ("dma", Where::Init(dma::TESTS)),
    ("procesy", Where::Init(process::TESTS)),
    ("procesy", Where::Init(thread_state::TESTS)),
    ("procesy", Where::Init(second_pointer::TESTS)),
    ("procesy", Where::Init(exceptions::TESTS)),
    ("procesy", Where::Init(exceptions_fast::TESTS)),
    ("procesy", Where::Init(interrupt::TESTS)),
    ("procesy", Where::Init(process_memory::TESTS)),
    ("procesy", Where::Init(fpu::TESTS)),
    ("procesy", Where::Init(dynlink::TESTS)),
    ("procesy", Where::Init(dynlink_disk::TESTS)),
    ("joby", Where::Init(jobs::TESTS)),
    ("ovladace", Where::Init(drivers::TESTS)),
    ("ovladace z manifestu", Where::Init(driverkit::TESTS)),
    ("disky", Where::Init(disks::TESTS)),
    ("vymenna media", Where::Init(removable::TESTS)),
    ("oznameni", Where::Init(notify::TESTS)),
    ("stahovani", Where::Init(download::TESTS)),
    ("sitove karty", Where::Init(nic::TESTS)),
    ("acpi", Where::Init(power::TESTS)),
    ("diagnostika", Where::Init(diag::TESTS)),
    ("souborovy system", Where::Init(fs::TESTS)),
    ("souborovy system", Where::Init(fs_links::TESTS)),
    ("std", Where::Init(std_app::TESTS)),
    ("ucty", Where::Init(accounts::TESTS)),
    ("vstup", Where::Init(input::TESTS)),
    ("usb", Where::Init(usb::TESTS)),
    ("zvuk", Where::Init(audio::TESTS)),
    ("media", Where::Init(media::TESTS)),
    ("media ffmpeg", Where::Init(media_ffmpeg::TESTS)),
    ("historie FS", Where::Init(fs_hist::TESTS)),
    // Pri bezne sade jeden start (pocitadlo 1); xtask boottest ji pousti
    // opakovane nad stejnym diskem.
    ("opakovany-start", Where::Init(reboot::TESTS)),
    ("data FS", Where::Init(fs_data::TESTS)),
    ("cas", Where::Init(time::TESTS)),
    ("synchronizace casu", Where::Init(clock_sync::TESTS)),
    ("firewall", Where::Init(firewall::TESTS)),
    ("sit", Where::Init(net::TESTS)),
    ("std sit", Where::Init(std_net::TESTS)),
    ("std procesy", Where::Init(std_proc::TESTS)),
    ("wine", Where::Init(wine::TESTS)),
    ("std porty", Where::Init(std_ports::TESTS)),
    ("cstd", Where::Init(cstd::TESTS)),
    ("cstd sit", Where::Init(cstd::NET_TESTS)),
    ("cstd porty", Where::Init(cports::TESTS)),
    ("cstd dyn", Where::Init(cports::DYN_TESTS)),
    ("cpp", Where::Init(cpp::TESTS)),
    ("sit soubeh", Where::Init(net_v2::TESTS)),
    ("sit pripravenost", Where::Init(net_ready::TESTS)),
    ("sit loopback", Where::Init(net_lo::TESTS)),
    ("TLS a HTTP", Where::Init(web::TESTS)),
    ("sifrovane DNS", Where::Init(dns::TESTS)),
    ("supervisor", Where::Init(supervisor::TESTS)),
    ("obnova sluzeb", Where::Init(recovery::TESTS)),
    ("shell", Where::Init(shell::TESTS)),
    ("ulohy", Where::Init(tasks::TESTS)),
    // Vulkan pred GUI: render uzel otevre init pres displej, ktery pak
    // prevezme kompozitor.
    ("vulkan", Where::Init(vulkan::TESTS)),
    // Nastaveni obrazu (bochs-display, vlastni compd) pred GUI.
    ("displej", Where::Init(display::TESTS)),
    ("agent AI", Where::Init(agent::TESTS)),
    // GUI posledni: kompozitor prevezme fokus vstupu.
    ("gui", Where::Init(gui::TESTS)),
    // Port SDL: okno kompozitoru (sdili ho se sadou gui, bezi-li).
    ("sdl", Where::Init(sdl::TESTS)),
    ("ssh", Where::Init(ssh::TESTS)),
    // Zvuk po padu: ridi hlavni supervisor (jako obnova fsd, pred ni).
    ("obnova zvuku", Where::Init(audio_recovery::TESTS)),
    // Po vsech testech FS: cena radku shellu na plnem svazku.
    ("vykon FS", Where::Init(fs_perf::TESTS)),
    // Posledni: zabije hlavni fsd (relace s listkem obnovi hlavni supervisor, ktery
    // v testovacim behu ridi jen tato sada).
    ("obnova fsd", Where::Init(fs_recovery::TESTS)),
];

/// Zarizeni spustena pri startu (pro testy ovladacu a souboroveho systemu).
fn devices() -> Option<&'static crate::system::Devices> {
    crate::system::devices()
}

/// Sluzba site spustena pri startu (pro testy site).
fn net_service() -> Option<&'static crate::system::NetService> {
    crate::system::NET.get()
}

/// Vyber testu z initfs `test-filter` (`cargo xtask test --only ...
/// --repeat N`): `suites = sit,firewall` (jmena sad, prazdne = vse),
/// `repeat = N` (kolikrat vybrane sady pustit; hledani nestabilnich testu).
fn filter(startup: &Startup) -> (Vec<String>, usize) {
    let Some(text) = libos::initfs::Initfs::open(startup)
        .ok()
        .and_then(|fs| fs.find("test-filter").map(|d| String::from_utf8_lossy(d).into_owned()))
    else {
        return (Vec::new(), 1);
    };
    let mut suites = Vec::new();
    let mut repeat = 1;
    for line in text.lines() {
        match line.split_once('=') {
            Some((k, v)) if k.trim() == "suites" => {
                suites = v.split(',').map(|s| String::from(s.trim())).filter(|s| !s.is_empty()).collect();
            }
            Some((k, v)) if k.trim() == "repeat" => repeat = v.trim().parse().unwrap_or(1).clamp(1, 1000),
            _ => {}
        }
    }
    (suites, repeat)
}

/// Sady jen na vyzadani (`--only`): potrebuji zvlastni beh (`wine` =
/// datovy disk s Wine, `cargo xtask test --only wine --wine`), plny beh je
/// preskoci.
const ON_REQUEST: &[&str] = &["wine"];

/// Spusti vsechny testy, vraci pocet selhanych.
pub fn run_all(startup: &Startup) -> usize {
    let (only, repeat) = filter(startup);
    let mut failed = 0;
    let mut passed = 0;
    let selected = |suite: &str| {
        if only.is_empty() { !ON_REQUEST.contains(&suite) } else { only.iter().any(|s| s == suite) }
    };
    // Systest predem: snimek stavu prvni sady ho uz vidi (jinak by jeho
    // start vypadal jako proces, ktery sada nechala bezet).
    if SUITES.iter().any(|(n, w)| matches!(w, Where::Systest) && selected(n)) {
        systest::start(startup);
    }
    for round in 1..=repeat {
        if repeat > 1 {
            println!("--- kolo {round}/{repeat} ---");
        }
        for (suite, place) in SUITES {
            if !selected(suite) {
                continue;
            }
            let before = state::take();
            match place {
                Where::Systest => {
                    let (p, f) = systest::run(startup, suite);
                    passed += p as usize;
                    failed += f as usize;
                }
                Where::Init(tests) => {
                    for (name, test) in *tests {
                        let start = libos::time::now();
                        match test(startup) {
                            Ok(()) => {
                                println!("[ok] {suite}: {name}");
                                passed += 1;
                            }
                            Err(e) => {
                                println!("[SELHAL] {suite}: {name}: {e}");
                                failed += 1;
                            }
                        }
                        let ms = (libos::time::now() - start) / 1_000_000;
                        if ms > 20_000 {
                            println!("[pomaly] {suite}: {name}: {ms} ms");
                        }
                    }
                }
            }
            // Co sada nechala (soubory, opravneni, procesy, media): mimo
            // vyjimky s duvodem (`state::EXCEPTIONS`) selhani sady.
            let after = state::settled(suite, &before);
            let left = state::diff(suite, &before, &after);
            if !left.is_empty() {
                println!("[SELHAL] {suite}: stav po sade: {}", left.join("; "));
                failed += 1;
            }
            let removed = state::cleanup(suite, &before, &after);
            if !removed.is_empty() {
                println!("init: uklid po sade {suite}: smazano {removed:?}");
            }
            // Pamet po sade (job initu = cely system): unik se pozna podle
            // toho, ktera sada pamet nevrati.
            if let Ok(i) = libos::job::current().and_then(|j| j.info()) {
                let mib = |b: u64| b / (1024 * 1024);
                println!(
                    "init: pamet po sade {suite}: uzivatel {} MiB, jadro {} MiB",
                    mib(i.user.used),
                    mib(i.kernel.used)
                );
            }
        }
    }
    systest::stop();
    println!("{passed} testu userspace proslo, {failed} selhalo");
    failed
}

/// Overi rovnost, jinak vrati chybu s popisem.
#[macro_export]
macro_rules! check_eq {
    ($left:expr, $right:expr, $what:expr) => {{
        let (l, r) = (&$left, &$right);
        if l != r {
            return Err(alloc::format!("{}: ocekavano {:?}, je {:?}", $what, r, l));
        }
    }};
}

/// Overi podminku, jinak vrati chybu s popisem.
#[macro_export]
macro_rules! check {
    ($cond:expr, $what:expr) => {{
        if !$cond {
            return Err(alloc::string::String::from($what));
        }
    }};
}

/// Prevod chyby libos na popis testu.
pub fn fail(what: &str, e: libos::Error) -> String {
    alloc::format!("{what}: {e}")
}
