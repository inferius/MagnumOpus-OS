//! Sady testu v systestu. Jmena sad jsou stejna jako v `SUITES` initu
//! (`user/init/src/tests/mod.rs`, tam s `Where::Systest`); sada muze mit
//! vic modulu (pamet).

mod basic;
mod cports;
mod cpp;
mod cstd;
mod dynlink;
mod dynlink_disk;
mod exceptions;
mod exceptions_fast;
mod fpu;
mod fpu_avx;
mod interrupt;
mod process;
mod process_memory;
mod second_pointer;
mod thread_state;
mod fences;
mod fs;
mod fs_data;
mod fs_datasets;
mod fs_hist;
mod fs_links;
mod fs_perf;
mod ipc;
mod jobs;
mod memory;
mod memory_cow;
mod memory_lazy;
mod memory_regions;
mod memory_seal;
mod memory_wx;
mod std_app;
mod std_net;
mod std_ports;
mod std_proc;

mod net;
mod restore;

use fsproto::FsClient;
use libos::{Channel, Startup, println};

pub use testkit::{TestResult, fail};
pub type Test = (&'static str, fn(&Startup) -> TestResult);

/// Co systest dostal od initu (stejna jmena jako `system::Devices` initu,
/// aby se testy stehovaly beze zmeny): jen predane capability.
pub struct Devices {
    /// Ridici relace FS (`testctl::tag::FS`).
    pub fs: Option<FsClient>,
    /// Relace site jen ke hostiteli slirp (`testctl::tag::NET`).
    pub net: Option<netproto::Net>,
}

static DEVICES: spin::Once<Devices> = spin::Once::new();

/// Prevezme capability od initu (pred prvni sadou).
pub fn init(startup: &mut Startup) {
    let fs = startup.take_tagged(testctl::tag::FS).map(|h| FsClient::new(Channel::from_handle(h)));
    let net = startup.take_tagged(testctl::tag::NET).map(|h| netproto::Net::new(Channel::from_handle(h)));
    DEVICES.call_once(|| Devices { fs, net });
}

pub fn devices() -> Option<&'static Devices> {
    DEVICES.get()
}

/// Sady systestu (jmeno, testy); poradi uvnitr sady zachovane.
const SUITES: &[(&str, &[Test])] = &[
    ("zaklad", basic::TESTS),
    ("pamet", memory::TESTS),
    ("pamet", memory_lazy::TESTS),
    ("pamet", memory_regions::TESTS),
    ("pamet", memory_seal::TESTS),
    ("pamet", memory_cow::TESTS),
    ("pamet", memory_wx::TESTS),
    ("ipc", ipc::TESTS),
    ("ploty", fences::TESTS),
    ("procesy", process::TESTS),
    ("procesy", thread_state::TESTS),
    ("procesy", second_pointer::TESTS),
    ("procesy", exceptions::TESTS),
    ("procesy", exceptions_fast::TESTS),
    ("procesy", interrupt::TESTS),
    ("procesy", process_memory::TESTS),
    ("procesy", fpu::TESTS),
    ("procesy", dynlink::TESTS),
    ("procesy", dynlink_disk::TESTS),
    ("joby", jobs::TESTS),
    ("souborovy system", fs::TESTS),
    ("souborovy system", fs_links::TESTS),
    ("historie FS", fs_hist::TESTS),
    ("data FS", fs_data::TESTS),
    ("vykon FS", fs_perf::TESTS),
    ("std", std_app::TESTS),
    ("std sit", std_net::TESTS),
    ("std procesy", std_proc::TESTS),
    ("std porty", std_ports::TESTS),
    ("cstd", cstd::TESTS),
    ("cstd porty", cports::TESTS),
    ("cstd dyn", cports::DYN_TESTS),
    ("cpp", cpp::TESTS),
];

/// Pusti vsechny testy sady `suite`; `None` = systest ji nema.
pub fn run(startup: &Startup, suite: &str) -> Option<(u32, u32)> {
    let mut found = false;
    let (mut passed, mut failed) = (0, 0);
    for (name, tests) in SUITES.iter().filter(|(n, _)| *n == suite) {
        found = true;
        for (test, f) in *tests {
            let start = libos::time::now();
            match f(startup) {
                Ok(()) => {
                    println!("[ok] {name}: {test}");
                    passed += 1;
                }
                Err(e) => {
                    println!("[SELHAL] {name}: {test}: {e}");
                    failed += 1;
                }
            }
            let ms = (libos::time::now() - start) / 1_000_000;
            if ms > 20_000 {
                println!("[pomaly] {name}: {test}: {ms} ms");
            }
        }
    }
    found.then_some((passed, failed))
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
