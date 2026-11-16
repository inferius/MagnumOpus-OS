//! Stav slotu na ESP: dve kopie (`os/stav0.cfg`, `os/stav1.cfg`), kazda
//! pevnych [`SIZE`] B = jeden sektor. Plati platna kopie s vyssim `gen`;
//! zapisuje se vzdy do druhe (starsi nebo neplatne) kopie s `gen + 1`,
//! takze vypadek pri zapisu poskodi jen kopii, ktera se prave pise.
//!
//! Soubory vytvari instalator predem v plne velikosti a za behu se jen
//! prepisuji na miste (zadna zmena delky, clusteru ani adresare FAT).
//!
//! Format (text kvuli citelnosti, ASCII, LF):
//!
//! ```text
//! gen = 17
//! active = "a"
//! trial = "b"
//! tries = 2
//! min_version = 1763200000
//! last = "navrat a"
//! crc = 0x1a2b3c4d
//! ```
//!
//! `crc` = CRC32 (IEEE) vsech bajtu pred radkem `crc`; zbytek do [`SIZE`]
//! jsou mezery a posledni bajt je LF. Rozbor nepouziva `unwrap` ani
//! indexaci nad daty (soubor muze byt poskozeny).

use alloc::string::String;

/// Velikost jedne kopie stavu (B).
pub const SIZE: usize = 512;
/// Pocet pokusu nove verze.
pub const TRIES: u8 = 3;
/// Nejdelsi text `last`.
pub const LAST_MAX: usize = 48;

/// Slot na ESP.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Slot {
    A,
    B,
}

impl Slot {
    pub fn name(self) -> &'static str {
        match self {
            Slot::A => "a",
            Slot::B => "b",
        }
    }

    pub fn other(self) -> Slot {
        match self {
            Slot::A => Slot::B,
            Slot::B => Slot::A,
        }
    }

    pub fn from_name(s: &str) -> Option<Slot> {
        match s {
            "a" => Some(Slot::A),
            "b" => Some(Slot::B),
            _ => None,
        }
    }

    /// Cislo pro `BootInfo::boot_slot` (0 = stare rozlozeni bez slotu).
    pub fn number(self) -> u32 {
        match self {
            Slot::A => 1,
            Slot::B => 2,
        }
    }

    /// Slozka slotu na ESP (`os/a`, `os/b`).
    pub fn dir(self) -> &'static str {
        match self {
            Slot::A => "os/a",
            Slot::B => "os/b",
        }
    }
}

/// Stav slotu (jedna platna kopie).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SlotState {
    pub generation: u64,
    /// Potvrzeny slot.
    pub active: Slot,
    /// Zkouseny slot (`None` = zadny).
    pub trial: Option<Slot>,
    /// Zbyvajici pokusy zkouseneho slotu.
    pub tries: u8,
    /// Nejvyssi potvrzena verze (ochrana proti navratu).
    pub min_version: u64,
    /// Posledni udalost zavadece nebo `updated` (log pri startu), ASCII.
    pub last: String,
}

/// Chyba stavu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StateError {
    /// Kopie nema spravnou velikost.
    Size,
    /// Spatny tvar, chybejici pole nebo CRC nesedi.
    Corrupt,
    /// Text neni ASCII nebo je moc dlouhy.
    Text,
    /// `gen` uz nejde zvysit.
    Exhausted,
}

/// CRC32 (IEEE 802.3, polynom 0xEDB88320), bez tabulky.
pub fn crc32(data: &[u8]) -> u32 {
    let mut c = !0u32;
    for &b in data {
        c ^= b as u32;
        for _ in 0..8 {
            c = if c & 1 != 0 { (c >> 1) ^ 0xEDB8_8320 } else { c >> 1 };
        }
    }
    !c
}

/// Zapisovac do pevneho bufferu (bez alokace, bez preteceni).
struct Buf {
    b: [u8; SIZE],
    n: usize,
}

impl Buf {
    fn put(&mut self, s: &[u8]) -> Result<(), StateError> {
        let end = self.n.checked_add(s.len()).ok_or(StateError::Text)?;
        let dst = self.b.get_mut(self.n..end).ok_or(StateError::Text)?;
        dst.copy_from_slice(s);
        self.n = end;
        Ok(())
    }

    fn num(&mut self, mut v: u64) -> Result<(), StateError> {
        let mut digits = [0u8; 20];
        let mut i = digits.len();
        loop {
            i -= 1;
            if let Some(d) = digits.get_mut(i) {
                *d = b'0' + (v % 10) as u8;
            }
            v /= 10;
            if v == 0 || i == 0 {
                break;
            }
        }
        self.put(digits.get(i..).unwrap_or(&[]))
    }

    fn hex32(&mut self, v: u32) -> Result<(), StateError> {
        let mut h = [0u8; 8];
        for (k, d) in h.iter_mut().enumerate() {
            let nib = (v >> (28 - 4 * k as u32)) & 0xF;
            *d = if nib < 10 { b'0' + nib as u8 } else { b'a' + nib as u8 - 10 };
        }
        self.put(&h)
    }
}

impl SlotState {
    /// Stav po instalaci: aktivni slot A, bez zkouseni.
    pub fn installed(min_version: u64) -> Self {
        Self { generation: 1, active: Slot::A, trial: None, tries: 0, min_version, last: String::from("instalace") }
    }

    /// Kopie stavu ([`SIZE`] B).
    pub fn encode(&self) -> Result<[u8; SIZE], StateError> {
        if self.last.len() > LAST_MAX || !self.last.bytes().all(|c| (0x20..0x7f).contains(&c) && c != b'"' && c != b'\\') {
            return Err(StateError::Text);
        }
        let mut w = Buf { b: [b' '; SIZE], n: 0 };
        w.put(b"gen = ")?;
        w.num(self.generation)?;
        w.put(b"\nactive = \"")?;
        w.put(self.active.name().as_bytes())?;
        w.put(b"\"\ntrial = \"")?;
        w.put(self.trial.map_or("", Slot::name).as_bytes())?;
        w.put(b"\"\ntries = ")?;
        w.num(self.tries as u64)?;
        w.put(b"\nmin_version = ")?;
        w.num(self.min_version)?;
        w.put(b"\nlast = \"")?;
        w.put(self.last.as_bytes())?;
        w.put(b"\"\n")?;
        let crc = crc32(w.b.get(..w.n).unwrap_or(&[]));
        w.put(b"crc = 0x")?;
        w.hex32(crc)?;
        w.put(b"\n")?;
        // Zbytek mezery, posledni bajt LF (soubor konci novym radkem).
        if let Some(last) = w.b.last_mut() {
            *last = b'\n';
        }
        Ok(w.b)
    }

    /// Rozbor kopie; poskozena kopie = chyba (nikdy panika).
    pub fn decode(data: &[u8]) -> Result<Self, StateError> {
        if data.len() != SIZE {
            return Err(StateError::Size);
        }
        let marker = b"crc = 0x";
        let pos = data.windows(marker.len()).position(|w| w == marker).ok_or(StateError::Corrupt)?;
        // Radek crc musi zacinat na zacatku radku.
        if pos != 0 && data.get(pos - 1) != Some(&b'\n') {
            return Err(StateError::Corrupt);
        }
        let body = data.get(..pos).ok_or(StateError::Corrupt)?;
        let hex = data.get(pos + marker.len()..pos + marker.len() + 8).ok_or(StateError::Corrupt)?;
        let want = parse_hex32(hex).ok_or(StateError::Corrupt)?;
        if crc32(body) != want {
            return Err(StateError::Corrupt);
        }
        let text = core::str::from_utf8(body).map_err(|_| StateError::Corrupt)?;
        let (mut generation, mut active, mut trial, mut tries, mut min_version, mut last) = (None, None, None, None, None, None);
        for line in text.split('\n').filter(|l| !l.is_empty()) {
            let (k, v) = line.split_once(" = ").ok_or(StateError::Corrupt)?;
            match k {
                "gen" => generation = Some(v.parse::<u64>().map_err(|_| StateError::Corrupt)?),
                "active" => active = Some(Slot::from_name(unquote(v)?).ok_or(StateError::Corrupt)?),
                "trial" => {
                    let s = unquote(v)?;
                    trial = Some(if s.is_empty() { None } else { Some(Slot::from_name(s).ok_or(StateError::Corrupt)?) });
                }
                "tries" => tries = Some(v.parse::<u8>().map_err(|_| StateError::Corrupt)?),
                "min_version" => min_version = Some(v.parse::<u64>().map_err(|_| StateError::Corrupt)?),
                "last" => last = Some(String::from(unquote(v)?)),
                _ => return Err(StateError::Corrupt),
            }
        }
        let st = SlotState {
            generation: generation.ok_or(StateError::Corrupt)?,
            active: active.ok_or(StateError::Corrupt)?,
            trial: trial.ok_or(StateError::Corrupt)?,
            tries: tries.ok_or(StateError::Corrupt)?,
            min_version: min_version.ok_or(StateError::Corrupt)?,
            last: last.ok_or(StateError::Corrupt)?,
        };
        if st.trial == Some(st.active) || st.tries > TRIES || st.last.len() > LAST_MAX {
            return Err(StateError::Corrupt);
        }
        Ok(st)
    }

    /// Dalsi stav (`gen + 1`).
    pub fn next(&self) -> Result<Self, StateError> {
        let generation = self.generation.checked_add(1).ok_or(StateError::Exhausted)?;
        Ok(Self { generation, ..self.clone() })
    }
}

fn unquote(v: &str) -> Result<&str, StateError> {
    v.strip_prefix('"').and_then(|s| s.strip_suffix('"')).ok_or(StateError::Corrupt)
}

fn parse_hex32(h: &[u8]) -> Option<u32> {
    let mut v = 0u32;
    for &c in h {
        let d = match c {
            b'0'..=b'9' => c - b'0',
            b'a'..=b'f' => c - b'a' + 10,
            _ => return None,
        };
        v = (v << 4) | d as u32;
    }
    Some(v)
}

/// Platna kopie s vyssim `gen`: (index kopie 0/1, stav). `None` = zadna.
pub fn current(copy0: Option<&[u8]>, copy1: Option<&[u8]>) -> Option<(usize, SlotState)> {
    let a = copy0.and_then(|d| SlotState::decode(d).ok());
    let b = copy1.and_then(|d| SlotState::decode(d).ok());
    match (a, b) {
        (Some(a), Some(b)) => Some(if b.generation > a.generation { (1, b) } else { (0, a) }),
        (Some(a), None) => Some((0, a)),
        (None, Some(b)) => Some((1, b)),
        (None, None) => None,
    }
}

/// Kam zapsat dalsi stav: do druhe kopie nez platne (`current`).
pub fn write_index(current: usize) -> usize {
    if current == 0 { 1 } else { 0 }
}

/// Rozhodnuti zavadece.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Boot {
    /// Slot, ktery se spusti.
    pub slot: Slot,
    /// Zkusebni start (`BootInfo` `TRIAL`).
    pub trial: bool,
    /// Novy stav, ktery zavadec zapise **pred** skokem do jadra
    /// (`None` = beze zmeny).
    pub write: Option<SlotState>,
}

/// Rozhodnuti zavadece podle stavu. `slot_ok` = soubory slotu existuji
/// a nejsou prazdne. Pokus se spotrebuje v `write` (zavadec ho zapise
/// drive, nez preda rizeni jadru).
pub fn decide(st: &SlotState, slot_ok: impl Fn(Slot) -> bool) -> Boot {
    let fallback = |st: &SlotState| -> Boot {
        let slot = if slot_ok(st.active) { st.active } else { st.active.other() };
        Boot { slot, trial: false, write: None }
    };
    let Some(t) = st.trial else { return fallback(st) };
    if st.tries > 0 && slot_ok(t) {
        return match st.next() {
            Ok(mut n) => {
                n.tries = st.tries - 1;
                n.last = alloc::format!("pokus {} ({} zbyva)", t.name(), n.tries);
                Boot { slot: t, trial: true, write: Some(n) }
            }
            // `gen` nejde zvysit: nic nezkouset.
            Err(_) => fallback(st),
        };
    }
    // Pokusy dosly (nebo slot chybi): navrat na potvrzeny slot.
    match st.next() {
        Ok(mut n) => {
            n.trial = None;
            n.tries = 0;
            n.last = alloc::format!("navrat {}", st.active.name());
            let b = fallback(&n);
            Boot { write: Some(n), ..b }
        }
        Err(_) => fallback(st),
    }
}
