//! Spusteni programu se std z initfs (stdout a stderr jako kanaly proudu)
//! pro testy (sady std, cstd, cpp v systestu; sdl v initu).

use alloc::string::String;
use alloc::vec::Vec;
use alloc::{format, vec};
use core::time::Duration;

use libos::abi::params::tag;
use libos::initfs::Initfs;
use libos::params::Params;
use libos::spawn::StartHandle;
use libos::{Channel, Error, Startup, time};

use crate::{TestResult, fail};

fn read_stream(ch: &Channel, deadline: u64) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    loop {
        match ch.read(Some(deadline)) {
            Ok(m) => out.extend_from_slice(&m.data),
            Err(Error::PeerClosed) => return Ok(out),
            Err(e) => return Err(format!("cteni proudu: {e}; zatim: {}", String::from_utf8_lossy(&out))),
        }
    }
}

/// Vysledek behu aplikace se std.
pub struct Run {
    pub code: i64,
    pub stdout: String,
    pub stderr: String,
}

/// Spusti aplikaci `name` z initfs s argumenty, prostredim, stdout/stderr
/// jako kanaly proudu a dalsimi handly (`extra`, napr. relace FS a site);
/// pocka na konec a vrati vystup (radky stdout vypise do logu).
/// Spusti program se std z initfs (stdout a stderr do kanalu), neceka.
pub fn start_std_app(
    s: &Startup,
    name: &str,
    args: &[&str],
    env: &[&str],
    extra: Vec<StartHandle>,
) -> Result<Started, String> {
    let initfs = Initfs::open(s).map_err(|e| fail("initfs", e))?;
    let image = initfs.find(name).ok_or_else(|| format!("{name} neni v initfs"))?;
    let params = Params {
        cwd: b"/".to_vec(),
        args: core::iter::once(name).chain(args.iter().copied()).map(|a| a.as_bytes().to_vec()).collect(),
        env: env.iter().map(|e| e.as_bytes().to_vec()).collect(),
        flags: 0,
        fds: vec![],
    };
    let (out, out_child) = Channel::create().map_err(|e| fail("kanal stdout", e))?;
    let (err, err_child) = Channel::create().map_err(|e| fail("kanal stderr", e))?;
    let mut handles = vec![
        params.start_handle().map_err(|e| fail("blok parametru", e))?,
        StartHandle::tagged(tag::STDOUT, out_child.into_handle()),
        StartHandle::tagged(tag::STDERR, err_child.into_handle()),
    ];
    handles.extend(extra);
    let (process, _bootstrap) = libos::spawn(name, image, handles).map_err(|e| fail("spusteni", e))?;
    Ok(Started { name: String::from(name), process, out, err, seen: Vec::new(), scanned: 0 })
}

/// Bezici program se std (viz [`start_std_app`]).
pub struct Started {
    name: String,
    process: libos::Process,
    out: Channel,
    err: Channel,
    /// Stdout prectene behem behu (`wait_line`); `finish` ho vrati cele.
    seen: Vec<u8>,
    /// Kam az `wait_line` uz radky prohledal.
    scanned: usize,
}

impl Started {
    /// Pocka na radek stdout, ktery zacina `prefix` (za drive nalezenymi);
    /// radky zapise do logu. Vrati cely radek.
    pub fn wait_line(&mut self, prefix: &str, limit: Duration) -> Result<String, String> {
        let deadline = time::deadline_after(limit);
        loop {
            while let Some(nl) = self.seen[self.scanned..].iter().position(|&b| b == b'\n') {
                let line = String::from_utf8_lossy(&self.seen[self.scanned..self.scanned + nl]).into_owned();
                self.scanned += nl + 1;
                libos::println!("test: {}: {line}", self.name);
                if line.starts_with(prefix) {
                    return Ok(line);
                }
            }
            match self.out.read(Some(deadline)) {
                Ok(m) => self.seen.extend_from_slice(&m.data),
                Err(e) => return Err(format!("{}: cekani na '{prefix}': {e}", self.name)),
            }
        }
    }

    /// Ukonci program (testy programu, ktere samy nekonci, napr. SDL).
    pub fn kill(self) {
        let _ = self.process.kill();
    }

    /// Precte vystup a pocka na konec (nejdele `limit`).
    pub fn finish(mut self, limit: Duration) -> Result<Run, String> {
        let deadline = time::deadline_after(limit);
        let mut stdout = core::mem::take(&mut self.seen);
        stdout.extend(read_stream(&self.out, deadline)?);
        // Radky uz zapsane do logu (`wait_line`) znovu nevypisovat.
        let logged = self.scanned.min(stdout.len());
        let code = self.process.wait_exit(Some(deadline)).map_err(|e| fail("konec procesu", e))?;
        let stderr = read_stream(&self.err, time::deadline_after(Duration::from_secs(1))).unwrap_or_default();
        let run = Run {
            code,
            stdout: String::from_utf8_lossy(&stdout).into_owned(),
            stderr: String::from_utf8_lossy(&stderr).into_owned(),
        };
        for line in String::from_utf8_lossy(&stdout[logged..]).lines() {
            libos::println!("test: {}: {line}", self.name);
        }
        Ok(run)
    }
}

/// Spusti program se std a pocka na jeho konec.
pub fn run_std_app(
    s: &Startup,
    name: &str,
    args: &[&str],
    env: &[&str],
    extra: Vec<StartHandle>,
    limit: Duration,
) -> Result<Run, String> {
    start_std_app(s, name, args, env, extra)?.finish(limit)
}

impl Run {
    /// Uspech = kod 0, posledni radek `<jmeno>: hotovo` a vsechna `ok <x>`.
    pub fn expect(&self, name: &str, oks: &[&str]) -> TestResult {
        if self.code != 0 || !self.stdout.contains(&format!("{name}: hotovo")) {
            return Err(format!("kod {}; stderr: {}; stdout: {}", self.code, self.stderr.trim(), self.stdout.trim()));
        }
        for ok in oks {
            if !self.stdout.contains(&format!("ok {ok}\n")) {
                return Err(format!("chybi ok {ok}"));
            }
        }
        Ok(())
    }
}
