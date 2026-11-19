//! std-exec: test spousteni programu ze shellu (sluzba exec initu,
//! `user/init/src/tests/exec.rs`).
//!
//! - `std-exec net`: `sit: ano` / `sit: ne` (zda proces dostal relaci site),
//! - `std-exec echo`: stdin na stdout po radcich az do konce vstupu,
//! - `std-exec exit <n>`: vypise `konec <n>` (stderr) a skonci s kodem n,
//! - `std-exec cwd`: pracovni slozka,
//! - `std-exec write <soubor>`: zapise `std-exec` do souboru (identita FS),
//! - `std-exec tui`, `std-exec lines <n>`: surovy terminal (`tui.rs`).
//! - `std-exec spawn-net <program>`: spusti `<program> net` se siti
//!   (`CommandExt::network`) a vypise `potomek: <jeho radek>` nebo
//!   `potomek: chyba <druh>`; kod 0 = potomek mel sit, 4 = bez site,
//!   5 = spusteni selhalo (sit potomka podle manifestu, sada
//!   `sit potomka`; kod cte test, ktery stdout nevidi).
//!
//! Pod jmenem `std-exec-vt` s manifestem `[app] terminal = "vt"`.

#![feature(rustc_private)]

mod tui;

use std::io::{BufRead, Write};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let code = match args.first().map(String::as_str) {
        Some("net") => {
            let ok = std::net::UdpSocket::bind("0.0.0.0:0").is_ok();
            println!("sit: {}", if ok { "ano" } else { "ne" });
            0
        }
        Some("echo") => {
            let stdin = std::io::stdin();
            let mut out = std::io::stdout().lock();
            for line in stdin.lock().lines() {
                let Ok(line) = line else { break };
                let _ = writeln!(out, "{line}");
                let _ = out.flush();
            }
            0
        }
        Some("exit") => {
            let n: i32 = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(1);
            eprintln!("konec {n}");
            n
        }
        Some("cwd") => {
            println!("{}", std::env::current_dir().map(|p| p.display().to_string()).unwrap_or_default());
            0
        }
        Some("write") => match args.get(1).map(|p| std::fs::write(p, b"std-exec")) {
            Some(Ok(())) => {
                println!("zapsano");
                0
            }
            Some(Err(e)) => {
                eprintln!("zapis: {e}");
                3
            }
            None => 2,
        },
        Some("spawn-net") => {
            use std::os::magnumopus::process::CommandExt;
            let Some(prog) = args.get(1) else { return std::process::exit(2) };
            match std::process::Command::new(prog).arg("net").network(true).output() {
                Ok(o) => {
                    let line = String::from_utf8_lossy(&o.stdout).trim().to_string();
                    println!("potomek: {line}");
                    if line == "sit: ano" { 0 } else { 4 }
                }
                Err(e) => {
                    println!("potomek: chyba {:?}: {e}", e.kind());
                    eprintln!("std-exec: spusteni {prog}: {e}");
                    5
                }
            }
        }
        Some("tui") => tui::tui(),
        Some("lines") => tui::lines(args.get(1).and_then(|s| s.parse().ok()).unwrap_or(1000)),
        _ => {
            eprintln!("std-exec: net | echo | exit <n> | cwd | write <soubor> | tui | lines <n>");
            2
        }
    };
    std::process::exit(code);
}
