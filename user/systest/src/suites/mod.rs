//! Sady testu v systestu. Jmena sad jsou stejna jako v `SUITES` initu
//! (`user/init/src/tests/mod.rs`, tam s `Where::Systest`); sada muze mit
//! vic modulu (pamet).

mod basic;
mod fences;
mod ipc;
mod jobs;
mod memory;
mod memory_cow;
mod memory_lazy;
mod memory_regions;
mod memory_seal;
mod memory_wx;

use alloc::string::String;

use libos::{Startup, println};

pub type TestResult = Result<(), String>;
pub type Test = (&'static str, fn(&Startup) -> TestResult);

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
    ("joby", jobs::TESTS),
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

/// Prevod chyby libos na popis testu.
pub fn fail(what: &str, e: libos::Error) -> String {
    alloc::format!("{what}: {e}")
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
