//! Upravy pro aktualizace na ESP (`docs/cs/aktualizace.md`): prepis dat
//! souboru na miste (stav slotu: delka, cluster ani adresar se nemeni),
//! smazani souboru, zapis proudem (soubor se nedrzi cely v pameti), volne
//! misto a uvolneni unikleho mista po prerusenem zapisu.
//!
//! Poradi zapisu jako jinde ve `fatw`: preruseni nanejvys ztrati misto,
//! nikdy neposkodi jiny soubor (smazani: nejdriv polozka adresare, pak
//! FAT; novy soubor: data, FAT, polozka).

use alloc::vec;
use alloc::vec::Vec;

use crate::{ATTR_ARCHIVE, ATTR_DIR, ATTR_LFN, ATTR_VOLUME, Device, Error, Result, SECTOR, Stamp, Volume, short_name, u32_at};

/// Rozepsany soubor zapisovany proudem ([`Volume::begin_stream`]).
pub struct Stream {
    dir_c: u32,
    fname: [u8; 11],
    size: u32,
    t: Stamp,
    cs: Vec<u32>,
    runs: Vec<(u32, usize)>,
    run: usize,
    buf: Vec<u8>,
    written: u64,
}

/// Nejhlubsi vnoreni slozek pri pruchodu stromem (ochrana pred smyckou).
const MAX_DEPTH: usize = 16;

impl<D: Device> Volume<D> {
    /// Polozka souboru podle cesty: (cluster adresare, index, polozka).
    fn lookup(&mut self, path: &str) -> Result<Option<(u32, usize, [u8; 32])>> {
        let mut parts: Vec<&str> = path.split('/').filter(|p| !p.is_empty()).collect();
        let Some(file) = parts.pop() else { return Ok(None) };
        let mut dir = self.root;
        for p in parts {
            match self.find_entry(dir, &short_name(p)?)? {
                Some((_, _, e)) if e[11] & ATTR_DIR != 0 => dir = Self::first_cluster(&e),
                _ => return Ok(None),
            }
        }
        self.find_entry(dir, &short_name(file)?)
    }

    /// Velikost a prvni cluster souboru (`None` = neni nebo je slozka).
    pub fn file_info(&mut self, path: &str) -> Result<Option<(u32, u32)>> {
        Ok(self.lookup(path)?.filter(|(_, _, e)| e[11] & ATTR_DIR == 0).map(|(_, _, e)| (u32_at(&e, 28), Self::first_cluster(&e))))
    }

    /// Prepise data existujiciho souboru na miste: `data` musi mit presne
    /// jeho delku. Zapisuji se jen sektory souboru; adresar ani FAT se
    /// nemeni (vypadek poskodi nanejvys data tohoto souboru).
    pub fn overwrite_in_place(&mut self, path: &str, data: &[u8]) -> Result<()> {
        let (_, _, e) = self.lookup(path)?.ok_or(Error::BadName)?;
        if e[11] & ATTR_DIR != 0 || u32_at(&e, 28) as usize != data.len() || data.is_empty() {
            return Err(Error::Corrupted);
        }
        let chain = self.chain(Self::first_cluster(&e))?;
        let cb = self.cluster_bytes();
        if chain.len() != data.len().div_ceil(cb) {
            return Err(Error::Corrupted);
        }
        for (k, chunk) in data.chunks(cb).enumerate() {
            let c = *chain.get(k).ok_or(Error::Corrupted)?;
            // Jen sektory s daty (posledni doplnit nulami na sektor).
            let mut b = vec![0u8; chunk.len().div_ceil(SECTOR) * SECTOR];
            b.get_mut(..chunk.len()).ok_or(Error::Corrupted)?.copy_from_slice(chunk);
            self.dev.write(self.cluster_lba(c), &b)?;
        }
        self.dev.flush()
    }

    /// Smaze soubor (ne slozku). Nejdriv polozka adresare, pak retez ve
    /// FAT: preruseni zanecha nanejvys unikle clustery ([`Volume::reclaim`]).
    /// `Ok(false)` = soubor neni.
    pub fn remove_file(&mut self, path: &str) -> Result<bool> {
        let Some((c, i, e)) = self.lookup(path)? else { return Ok(false) };
        if e[11] & ATTR_DIR != 0 {
            return Err(Error::Corrupted);
        }
        let mut dead = e;
        dead[0] = 0xE5;
        self.put_entry(c, i, &dead)?;
        let first = Self::first_cluster(&e);
        if self.valid(first) {
            let chain = self.chain(first)?;
            self.free_chain(&chain)?;
        }
        self.invalidate_fsinfo()?;
        self.dev.flush()?;
        Ok(true)
    }

    /// Zacne zapis noveho souboru `size` B proudem (data postupne pres
    /// [`Volume::stream_write`], konec [`Volume::finish_stream`]). Clustery
    /// se vyhradi hned (malo mista = chyba pred zapisem dat); FAT a polozka
    /// adresare se zapisou az na konci, takze preruseni zanecha nanejvys
    /// unikle clustery a stary soubor stejneho jmena zustane.
    pub fn begin_stream(&mut self, dir: &str, name: &str, size: u64, t: Stamp) -> Result<Stream> {
        let size = u32::try_from(size).map_err(|_| Error::Full)?;
        let dir_c = self.ensure_dir(dir, t)?;
        let fname = short_name(name)?;
        if let Some((_, _, e)) = self.find_entry(dir_c, &fname)?
            && e[11] & ATTR_DIR != 0
        {
            return Err(Error::Corrupted);
        }
        let cb = self.cluster_bytes();
        let n = (size as usize).div_ceil(cb);
        let cs = if n > 0 { self.find_free(n)? } else { Vec::new() };
        let runs = self.runs(&cs);
        Ok(Stream { dir_c, fname, size, t, cs, runs, run: 0, buf: Vec::new(), written: 0 })
    }

    /// Dalsi data souboru (celkem nejvys `size` z [`Volume::begin_stream`]).
    pub fn stream_write(&mut self, st: &mut Stream, mut data: &[u8]) -> Result<()> {
        if st.written + data.len() as u64 > st.size as u64 {
            return Err(Error::Full);
        }
        st.written += data.len() as u64;
        let cb = self.cluster_bytes();
        while !data.is_empty() {
            let &(c, k) = st.runs.get(st.run).ok_or(Error::Corrupted)?;
            let len = k * cb;
            let take = (len - st.buf.len()).min(data.len());
            let (head, rest) = data.split_at(take);
            st.buf.extend_from_slice(head);
            data = rest;
            if st.buf.len() == len {
                self.dev.write(self.cluster_lba(c), &st.buf)?;
                st.buf.clear();
                st.run += 1;
            }
        }
        Ok(())
    }

    /// Dokonci soubor: posledni beh (doplneny nulami), FAT, polozka
    /// adresare (stary soubor stejneho jmena se pak uvolni).
    pub fn finish_stream(&mut self, mut st: Stream) -> Result<()> {
        if st.written != st.size as u64 {
            return Err(Error::Corrupted);
        }
        if !st.buf.is_empty() {
            let &(c, k) = st.runs.get(st.run).ok_or(Error::Corrupted)?;
            st.buf.resize(k * self.cluster_bytes(), 0);
            self.dev.write(self.cluster_lba(c), &st.buf)?;
        }
        self.link(&st.cs)?;
        let first = st.cs.first().copied().unwrap_or(0);
        let e = Self::entry(&st.fname, ATTR_ARCHIVE, first, st.size, st.t);
        match self.find_entry(st.dir_c, &st.fname)? {
            Some((c, i, olde)) => {
                self.put_entry(c, i, &e)?;
                let old_first = Self::first_cluster(&olde);
                if self.valid(old_first) {
                    let chain = self.chain(old_first)?;
                    self.free_chain(&chain)?;
                }
            }
            None => {
                let (c, i) = self.free_slot(st.dir_c)?;
                self.put_entry(c, i, &e)?;
            }
        }
        self.invalidate_fsinfo()?;
        self.dev.flush()
    }

    /// Zapise soubor `size` B proudem: `fill` naplni kazdy dalsi usek
    /// (presne jeho delku) daty souboru.
    pub fn write_file_stream(
        &mut self,
        dir: &str,
        name: &str,
        size: u64,
        t: Stamp,
        fill: &mut dyn FnMut(&mut [u8]) -> Result<()>,
    ) -> Result<()> {
        let mut st = self.begin_stream(dir, name, size, t)?;
        let mut buf = vec![0u8; 64 * 1024];
        let mut left = size;
        while left > 0 {
            let n = left.min(buf.len() as u64) as usize;
            let chunk = buf.get_mut(..n).ok_or(Error::Corrupted)?;
            fill(chunk)?;
            self.stream_write(&mut st, chunk)?;
            left -= n as u64;
        }
        self.finish_stream(st)
    }

    /// Precte soubor po usecich (`each` dostane postupne cela data);
    /// `Ok(false)` = soubor neni. Soubor se nedrzi cely v pameti.
    pub fn read_file_with(&mut self, path: &str, each: &mut dyn FnMut(&[u8]) -> Result<()>) -> Result<bool> {
        let Some((_, _, e)) = self.lookup(path)? else { return Ok(false) };
        if e[11] & ATTR_DIR != 0 {
            return Ok(false);
        }
        let size = u32_at(&e, 28) as usize;
        let mut left = size;
        if size > 0 {
            let chain = self.chain(Self::first_cluster(&e))?;
            for (c, n) in self.runs(&chain) {
                if left == 0 {
                    break;
                }
                let mut b = vec![0u8; n * self.cluster_bytes()];
                self.dev.read(self.cluster_lba(c), &mut b)?;
                let take = left.min(b.len());
                each(b.get(..take).ok_or(Error::Corrupted)?)?;
                left -= take;
            }
        }
        if left != 0 {
            return Err(Error::Corrupted);
        }
        Ok(true)
    }

    /// Velikost datove oblasti svazku (B).
    pub fn total_bytes(&self) -> u64 {
        self.clusters as u64 * self.cluster_bytes() as u64
    }

    /// Volne misto (B): pocet volnych clusteru ve FAT.
    pub fn free_bytes(&mut self) -> Result<u64> {
        let mut free = 0u64;
        for c in 2..self.clusters + 2 {
            if self.fat_get(c)? == 0 {
                free += 1;
            }
        }
        Ok(free * self.cluster_bytes() as u64)
    }

    /// Velikost clusteru (B).
    pub fn cluster_size(&self) -> u64 {
        self.cluster_bytes() as u64
    }

    /// Uvolni unikle clustery: obsazene ve FAT, ale nepatrici zadnemu
    /// souboru ani slozce (po prerusenem zapisu nebo mazani). Vraci pocet
    /// uvolnenych clusteru. Poskozeny strom = chyba, nic se neuvolni.
    pub fn reclaim(&mut self) -> Result<u32> {
        let total = self.clusters as usize + 2;
        let mut used = vec![false; total];
        let mut stack = vec![(self.root, 0usize)];
        while let Some((dir, depth)) = stack.pop() {
            if depth > MAX_DEPTH {
                return Err(Error::Corrupted);
            }
            let chain = self.chain(dir)?;
            for &c in &chain {
                *used.get_mut(c as usize).ok_or(Error::Corrupted)? = true;
            }
            for c in chain {
                let b = self.read_cluster(c)?;
                for e in b.chunks(32) {
                    let first_byte = *e.first().ok_or(Error::Corrupted)?;
                    if first_byte == 0 {
                        break;
                    }
                    let attr = *e.get(11).ok_or(Error::Corrupted)?;
                    if first_byte == 0xE5 || attr == ATTR_LFN || attr & ATTR_VOLUME != 0 || first_byte == b'.' {
                        continue;
                    }
                    let fc = Self::first_cluster(e);
                    if !self.valid(fc) {
                        continue;
                    }
                    if attr & ATTR_DIR != 0 {
                        stack.push((fc, depth + 1));
                    } else {
                        for x in self.chain(fc)? {
                            *used.get_mut(x as usize).ok_or(Error::Corrupted)? = true;
                        }
                    }
                }
            }
        }
        let mut leaked = Vec::new();
        for c in 2..self.clusters + 2 {
            if !used.get(c as usize).copied().unwrap_or(true) && self.fat_get(c)? != 0 {
                leaked.push((c, 0u32));
            }
        }
        if !leaked.is_empty() {
            self.fat_set_many(&leaked)?;
            self.invalidate_fsinfo()?;
            self.dev.flush()?;
        }
        Ok(leaked.len() as u32)
    }
}
