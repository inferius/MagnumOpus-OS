// Vygenerovano z `libs/testctl/testctl.idl` (`cargo xtask idl`); rucne neupravovat.
// Jazyk a pravidla: docs/cs/idl.md.
#![allow(clippy::all, unused_variables, unused_mut, dead_code)]

use alloc::string::String;
use alloc::vec::Vec;

use abi::{Error, Result};
use wire::{Reader, Writer};

/// Verze protokolu.
pub const VERSION: u32 = 1;
/// Nejstarsi verze, kterou strana prijme.
pub const MIN_VERSION: u32 = 1;
pub const MAX_SUITE: usize = 64;
pub const MAX_SERVICE: usize = 32;

/// Cisla operaci.
pub mod op {
    pub const RUN: u32 = 1;
    pub const QUIT: u32 = 2;
    pub const GENERATION_OK: u32 = 110;
    pub const KILL_OK: u32 = 111;
    pub const HOLD_OK: u32 = 112;
    pub const RELEASE_OK: u32 = 113;
    pub const LAUNCH_OK: u32 = 114;
    pub const ERROR_MESSAGE: u32 = 199;
    pub const GENERATION: u32 = 10;
    pub const KILL: u32 = 11;
    pub const HOLD: u32 = 12;
    pub const RELEASE: u32 = 13;
    pub const LAUNCH: u32 = 14;
    pub const DONE: u32 = 101;
}

/// Zbyva bajtu ve zprave (kontrola poctu pred alokaci).
fn r_left(r: &Reader) -> usize {
    r.left()
}

fn get_bool(r: &mut Reader) -> Result<bool> {
    match r.u8()? {
        0 => Ok(false),
        1 => Ok(true),
        _ => Err(Error::InvalidArgs),
    }
}

fn get_str(r: &mut Reader, max: usize) -> Result<String> {
    let n = r.u16()? as usize;
    if n > max {
        return Err(Error::InvalidArgs);
    }
    core::str::from_utf8(r.take(n)?).map(String::from).map_err(|_| Error::InvalidArgs)
}

fn get_array<const N: usize>(r: &mut Reader) -> Result<[u8; N]> {
    let mut a = [0u8; N];
    a.copy_from_slice(r.take(N)?);
    Ok(a)
}

fn get_bytes(r: &mut Reader, max: usize) -> Result<Vec<u8>> {
    let n = r.u32()? as usize;
    if n > max {
        return Err(Error::InvalidArgs);
    }
    Ok(r.take(n)?.to_vec())
}

/// Dalsi handle zpravy; `check(handle, druh, prava)` overi druh a prava
/// (v systemu `HANDLE_INFO`; druh 0 = libovolny).
fn take_handle<H, I: Iterator<Item = H>>(hs: &mut I, kind: u32, rights: u32, check: &dyn Fn(&H, u32, u32) -> bool) -> Result<H> {
    let h = hs.next().ok_or(Error::InvalidArgs)?;
    if !check(&h, kind, rights) {
        return Err(Error::InvalidArgs);
    }
    Ok(h)
}

/// Chyba volani: vlastni chyba protokolu (`E`, kody -1000..-1999), nebo
/// systemova (`abi::Error`). Parovani odpovedi: `legacy tagged` v poradi
/// pozadavku (dela volajici), `v1` podle cisla pozadavku.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Failure<E> {
    Proto(E),
    Sys(Error),
}

impl<E> Failure<E> {
    /// Z kodu chyboveho hlaseni (`error_message`): `proto` prevede vlastni
    /// kod (`None` = neni z protokolu), jinak systemova chyba.
    pub fn from_code(code: i32, proto: impl Fn(i32) -> Option<E>) -> Self {
        match proto(code) {
            Some(e) => Failure::Proto(e),
            None => Failure::Sys(Error::from_code(i64::from(code)).unwrap_or(Error::IoError)),
        }
    }
}

/// Chyby sady (vlastni chyby protokolu, -1000..-1999).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RunError {
    /// Systest sadu nema.
    UnknownSuite,
}

impl RunError {
    pub fn to_raw(self) -> i32 {
        match self {
            Self::UnknownSuite => -1000,
        }
    }

    pub fn from_raw(v: i32) -> Result<Self> {
        Ok(match v {
            -1000 => Self::UnknownSuite,
            _ => return Err(Error::InvalidArgs),
        })
    }

    fn put<H>(&self, w: &mut Writer, hs: &mut Vec<H>, ver: u32) -> Result<()> {
        w.i32(self.to_raw());
        Ok(())
    }

    fn get<H, I: Iterator<Item = H>>(r: &mut Reader, hs: &mut I, ver: u32, check: &dyn Fn(&H, u32, u32) -> bool) -> Result<Self> {
        Self::from_raw(r.i32()?)
    }
}

/// Stav sluzby v registru supervisoru.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServiceState {
    /// Generace (roste s kazdym restartem).
    pub generation: u64,
    /// Sluzba bezi (ne jen startuje).
    pub running: bool,
}

impl ServiceState {
    fn put<H>(self, w: &mut Writer, hs: &mut Vec<H>, ver: u32) -> Result<()> {
        w.u64(self.generation);
        w.u8(u8::from(self.running));
        Ok(())
    }

    fn get<H, I: Iterator<Item = H>>(r: &mut Reader, hs: &mut I, ver: u32, check: &dyn Fn(&H, u32, u32) -> bool) -> Result<Self> {
        let generation = r.u64()?;
        let running = get_bool(r)?;
        Ok(Self { generation, running })
    }
}

/// Zpravy, ktere posila strana `init` (pozadavky, odpovedi na pozadavky druhe strany, chyba).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FromInit<H> {
    /// Spust vsechny testy sady (jmeno ze SUITES initu); systest vypisuje radky [ok] a [SELHAL] sam.
    Run { suite: String },
    /// Konec behu (systest skonci s kodem 0).
    Quit {  },
    /// Odpoved na `generation`.
    GenerationOk { state: Option<ServiceState> },
    /// Odpoved na `kill`.
    KillOk { generation: u64 },
    /// Odpoved na `hold`.
    HoldOk {  },
    /// Odpoved na `release`.
    ReleaseOk {  },
    /// Odpoved na `launch`.
    LaunchOk { client: H },
    /// Chybova odpoved (kod `abi::Error` nebo vlastni chyby protokolu).
    ErrorMessage { code: i32 },
}

impl<H> FromInit<H> {
    /// Kodovani (verze spojeni `ver`): data a handly v poradi poli.
    pub fn encode(self, ver: u32) -> Result<(Vec<u8>, Vec<H>)> {
        let mut hs = Vec::new();
        let hs = &mut hs;
        let mut w = match self {
            Self::Run { suite } => {
                let mut wr = Writer::op(op::RUN);
                let w = &mut wr;
                if suite.len() > 64 { return Err(Error::InvalidArgs); }
                w.str(&suite);
                wr
            }
            Self::Quit {  } => {
                let mut wr = Writer::op(op::QUIT);
                let w = &mut wr;
                wr
            }
            Self::GenerationOk { state } => {
                let mut wr = Writer::op(op::GENERATION_OK);
                let w = &mut wr;
                match state {
                    None => { w.u8(0); }
                    Some(x) => {
                        w.u8(1);
                        x.put(w, hs, ver)?;
                    }
                }
                wr
            }
            Self::KillOk { generation } => {
                let mut wr = Writer::op(op::KILL_OK);
                let w = &mut wr;
                w.u64(generation);
                wr
            }
            Self::HoldOk {  } => {
                let mut wr = Writer::op(op::HOLD_OK);
                let w = &mut wr;
                wr
            }
            Self::ReleaseOk {  } => {
                let mut wr = Writer::op(op::RELEASE_OK);
                let w = &mut wr;
                wr
            }
            Self::LaunchOk { client } => {
                let mut wr = Writer::op(op::LAUNCH_OK);
                let w = &mut wr;
                hs.push(client);
                wr
            }
            Self::ErrorMessage { code } => {
                let mut wr = Writer::op(op::ERROR_MESSAGE);
                let w = &mut wr;
                w.i32(code);
                wr
            }
        };
        let data = w.finish();
        if data.len() > 65536 {
            return Err(Error::InvalidArgs);
        }
        Ok((data, core::mem::take(hs)))
    }

    /// Dekodovani; neznama operace = `NOT_SUPPORTED`, poskozena zprava
    /// nebo spatne handly = `INVALID_ARGS`. Nikdy nepanikari.
    pub fn decode(data: &[u8], handles: Vec<H>, ver: u32, check: &dyn Fn(&H, u32, u32) -> bool) -> Result<Self> {
        let mut r = Reader::new(data);
        let r = &mut r;
        let mut it = handles.into_iter();
        let hs = &mut it;
        let msg = match r.u32()? {
            op::RUN => {
                let suite = get_str(r, 64)?;
                Self::Run { suite }
            }
            op::QUIT => {
                Self::Quit {  }
            }
            op::GENERATION_OK => {
                let state = match r.u8()? { 0 => None, 1 => Some(ServiceState::get(r, hs, ver, check)?), _ => return Err(Error::InvalidArgs) };
                Self::GenerationOk { state }
            }
            op::KILL_OK => {
                let generation = r.u64()?;
                Self::KillOk { generation }
            }
            op::HOLD_OK => {
                Self::HoldOk {  }
            }
            op::RELEASE_OK => {
                Self::ReleaseOk {  }
            }
            op::LAUNCH_OK => {
                let client = take_handle(hs, 4, 0x23, check)?;
                Self::LaunchOk { client }
            }
            op::ERROR_MESSAGE => {
                let code = r.i32()?;
                Self::ErrorMessage { code }
            }
            _ => return Err(Error::NotSupported),
        };
        // Nadbytecne handly = chyba (zbytek dat smi byt: pole novejsi verze).
        if hs.next().is_some() {
            return Err(Error::InvalidArgs);
        }
        Ok(msg)
    }
}

/// Zpravy, ktere posila strana `systest` (pozadavky, odpovedi na pozadavky druhe strany, chyba).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FromSystest {
    /// Generace sluzby v registru supervisoru (testy obnovy). Verejny protokol ji nema: klienti ji nepotrebuji, listek ji zakryje.
    Generation { service: String },
    /// Zamerny pad sluzby (jen KILLABLE v initu); vrati generaci pred padem. Verejny protokol zabijeni sluzeb nema a mit nebude.
    Kill { service: String },
    /// Init prestane ridit supervisor (test poradi: pad libd pred zpracovanim ADOPT).
    Hold {  },
    /// Init znovu ridi supervisor.
    Release {  },
    /// Novy klientsky kanal launchd (kazdy program testu vlastni; klientsky kanal launchd dalsi neumi vytvorit).
    Launch {  },
    /// Odpoved na `run`.
    Done { passed: u32, failed: u32 },
    /// Chybova odpoved (kod `abi::Error` nebo vlastni chyby protokolu).
    ErrorMessage { code: i32 },
}

impl FromSystest {
    /// Kodovani (verze spojeni `ver`): data a handly v poradi poli.
    pub fn encode<H>(self, ver: u32) -> Result<(Vec<u8>, Vec<H>)> {
        let mut hs = Vec::new();
        let hs = &mut hs;
        let mut w = match self {
            Self::Generation { service } => {
                let mut wr = Writer::op(op::GENERATION);
                let w = &mut wr;
                if service.len() > 32 { return Err(Error::InvalidArgs); }
                w.str(&service);
                wr
            }
            Self::Kill { service } => {
                let mut wr = Writer::op(op::KILL);
                let w = &mut wr;
                if service.len() > 32 { return Err(Error::InvalidArgs); }
                w.str(&service);
                wr
            }
            Self::Hold {  } => {
                let mut wr = Writer::op(op::HOLD);
                let w = &mut wr;
                wr
            }
            Self::Release {  } => {
                let mut wr = Writer::op(op::RELEASE);
                let w = &mut wr;
                wr
            }
            Self::Launch {  } => {
                let mut wr = Writer::op(op::LAUNCH);
                let w = &mut wr;
                wr
            }
            Self::Done { passed, failed } => {
                let mut wr = Writer::op(op::DONE);
                let w = &mut wr;
                w.u32(passed);
                w.u32(failed);
                wr
            }
            Self::ErrorMessage { code } => {
                let mut wr = Writer::op(op::ERROR_MESSAGE);
                let w = &mut wr;
                w.i32(code);
                wr
            }
        };
        let data = w.finish();
        if data.len() > 65536 {
            return Err(Error::InvalidArgs);
        }
        Ok((data, core::mem::take(hs)))
    }

    /// Dekodovani; neznama operace = `NOT_SUPPORTED`, poskozena zprava
    /// nebo spatne handly = `INVALID_ARGS`. Nikdy nepanikari.
    pub fn decode<H>(data: &[u8], handles: Vec<H>, ver: u32, check: &dyn Fn(&H, u32, u32) -> bool) -> Result<Self> {
        let mut r = Reader::new(data);
        let r = &mut r;
        let mut it = handles.into_iter();
        let hs = &mut it;
        let msg = match r.u32()? {
            op::GENERATION => {
                let service = get_str(r, 32)?;
                Self::Generation { service }
            }
            op::KILL => {
                let service = get_str(r, 32)?;
                Self::Kill { service }
            }
            op::HOLD => {
                Self::Hold {  }
            }
            op::RELEASE => {
                Self::Release {  }
            }
            op::LAUNCH => {
                Self::Launch {  }
            }
            op::DONE => {
                let passed = r.u32()?;
                let failed = r.u32()?;
                Self::Done { passed, failed }
            }
            op::ERROR_MESSAGE => {
                let code = r.i32()?;
                Self::ErrorMessage { code }
            }
            _ => return Err(Error::NotSupported),
        };
        // Nadbytecne handly = chyba (zbytek dat smi byt: pole novejsi verze).
        if hs.next().is_some() {
            return Err(Error::InvalidArgs);
        }
        Ok(msg)
    }
}

