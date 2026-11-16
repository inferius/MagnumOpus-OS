//! updated: aktualizace systemu do slotu A/B na ESP (`docs/cs/aktualizace.md`).
//!
//! Handly ve startovni zprave (kind USER, v tomto poradi): pohled na nasi
//! ESP (`block-bootesp`, jen oddil, ze ktereho se startovalo), relace FS
//! (jen `/stav` = `/system/update`, uzivatel 904) a jeji listek, kanal
//! `grants` ke sluzbe uctu, volitelne relace site (jen TCP na server
//! z nastaveni).
//!
//! Bootstrap: prvni zprava = nastaveni (radky `klic = hodnota`: `server`,
//! `arch`, `slot`, `trial`, `loader`), druha = soubor `update-keys`;
//! odpoved `ok`. Pak pozadavky `updateproto::control` (jeden po druhem).
//!
//! Nic se nezapisuje pred overenym podpisem a grantem ukonu spravy;
//! zkouseny slot prepne az zavadec po restartu.

#![no_std]
#![no_main]

extern crate alloc;

mod esp;
mod net;

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

use accountproto::elevate::{SystemUpdate, action, encode_check};
use blockproto::BlockClient;
use fsproto::FsClient;
use libos::{Channel, Startup, println, time};
use updateproto::control::{Request, Summary, reply};
use updateproto::keys::Keys;
use updateproto::manifest::{Context, Hasher, Manifest, verify};
use updateproto::state::{Slot, TRIES};

use esp::Volume;

libos::entry!(main);

/// Soubor nejvyssi zname verze v relaci FS.
const MIN_FILE: &str = "/stav/stav.toml";

struct Config {
    server: String,
    arch: String,
    /// Spusteny slot (0 = stare rozlozeni).
    slot: u32,
    trial: bool,
    loader: u32,
}

fn config(text: &str) -> Config {
    let get = |k: &str| {
        text.lines().find_map(|l| {
            let (a, b) = l.split_once('=')?;
            (a.trim() == k).then(|| String::from(b.trim().trim_matches('"')))
        })
    };
    Config {
        server: get("server").unwrap_or_default(),
        arch: get("arch").unwrap_or_default(),
        slot: get("slot").and_then(|v| v.parse().ok()).unwrap_or(0),
        trial: get("trial").as_deref() == Some("1"),
        loader: get("loader").and_then(|v| v.parse().ok()).unwrap_or(0),
    }
}

struct Svc {
    cfg: Config,
    keys: Keys,
    esp: Option<Volume>,
    fs: Option<FsClient>,
    grants: Option<Channel>,
    net: Option<netproto::Net>,
    /// Posledni overeny manifest z `check` (bajty a rozbor).
    pending: Option<(Vec<u8>, Vec<u8>, Manifest)>,
}

fn main(startup: Startup) -> i64 {
    let bootstrap = startup.bootstrap;
    let mut h = startup.handles.into_iter();
    let esp = h.next().and_then(|x| BlockClient::new(Channel::from_handle(x)).ok());
    let fs = match (h.next(), h.next()) {
        (Some(a), Some(b)) => Some(FsClient::with_lease(Channel::from_handle(a), Channel::from_handle(b))),
        _ => None,
    };
    let grants = h.next().map(Channel::from_handle);
    let net = h.next().map(|x| netproto::Net::new(Channel::from_handle(x)));
    let Ok(m) = bootstrap.read(None) else { return 1 };
    let cfg = config(core::str::from_utf8(&m.data).unwrap_or(""));
    let Ok(k) = bootstrap.read(None) else { return 1 };
    let keys = match Keys::parse(&k.data) {
        Ok(k) => k,
        Err(e) => {
            println!("updated: seznam klicu update-keys: {e}; aktualizace odmitnu");
            Keys::default()
        }
    };
    let esp = esp.and_then(|b| match fatw::Volume::open(esp::Dev(b)) {
        Ok(v) => Some(v),
        Err(e) => {
            println!("updated: oddil EFI nejde otevrit: {e:?}");
            None
        }
    });
    println!(
        "updated: bezim (slot {}{}, {} klicu, server {})",
        cfg.slot,
        if cfg.trial { ", zkusebni" } else { "" },
        keys.0.len(),
        if cfg.server.is_empty() { "-" } else { cfg.server.as_str() }
    );
    let mut svc = Svc { cfg, keys, esp, fs, grants, net, pending: None };
    if bootstrap.write(b"ok", Vec::new()).is_err() {
        return 2;
    }
    loop {
        let Ok(m) = bootstrap.read(None) else { return 0 };
        let r = match Request::decode(&m.data) {
            Some(Request::Status) => svc.status(),
            Some(Request::Check) => svc.check(),
            Some(Request::Install { token }) => svc.install(&token),
            Some(Request::RollbackInfo) => svc.rollback_info(),
            Some(Request::Rollback { token }) => svc.rollback(&token),
            Some(Request::Confirm) => svc.confirm(),
            Some(Request::Server { url }) => {
                svc.pending = None;
                svc.cfg.server = url;
                Ok(String::new())
            }
            None => Err(String::from("neznamy pozadavek")),
        };
        if let Err(e) = &r {
            println!("updated: {e}");
        }
        if bootstrap.write(&reply(&r), Vec::new()).is_err() {
            return 0;
        }
    }
}

impl Svc {
    fn esp(&mut self) -> Result<&mut Volume, String> {
        self.esp.as_mut().ok_or_else(|| {
            String::from(
                "oddil EFI, ze ktereho system startoval, neni k dispozici: aktualizace jdou jen ze spousteciho disku \
                 NVMe, SATA (AHCI) nebo USB; na virtio-blk (virtualni disk QEMU) ovladac pohled na ESP nenabizi",
            )
        })
    }

    /// Bezici slot (stare rozlozeni = aktualizace nejde).
    fn running(&self) -> Result<Slot, String> {
        match self.cfg.slot {
            1 => Ok(Slot::A),
            2 => Ok(Slot::B),
            _ => Err(String::from("system bezi ze stareho rozlozeni bez slotu: je potreba preinstalace")),
        }
    }

    /// Nejvyssi znama verze z relace FS (0 = neni).
    fn fs_min(&self) -> u64 {
        let Some(fs) = &self.fs else { return 0 };
        let Ok(b) = fs.read(MIN_FILE, 0, 128) else { return 0 };
        String::from_utf8_lossy(&b)
            .lines()
            .find_map(|l| l.trim().strip_prefix("min_version = ")?.trim().parse().ok())
            .unwrap_or(0)
    }

    fn save_min(&self, v: u64) {
        let Some(fs) = &self.fs else { return };
        // Pevna delka: prepis bez zmeny velikosti.
        let mut t = format!("min_version = {v}\n").into_bytes();
        t.resize(64, b' ');
        if let Some(x) = t.last_mut() {
            *x = b'\n';
        }
        let _ = fs.create(MIN_FILE, fsproto::kind::FILE);
        if let Err(e) = fs.write(MIN_FILE, 0, &t) {
            println!("updated: nejvyssi verze do /system/update: {e}");
        }
    }

    fn status(&mut self) -> Result<String, String> {
        let fs_min = self.fs_min();
        let vol = self.esp()?;
        let (_, st) = esp::read_state(vol)?;
        let mut s = format!(
            "aktivni slot {}{}\nnejvyssi verze {}\nposledni udalost: {}\n",
            st.active.name(),
            match st.trial {
                Some(t) => format!(", zkousi se {} (zbyva {} pokusu)", t.name(), st.tries),
                None => String::new(),
            },
            st.min_version.max(fs_min),
            st.last
        );
        let total = vol.total_bytes();
        let free = vol.free_bytes().map_err(esp::fat)?;
        let (a, b) = (esp::slot_bytes(vol, Slot::A), esp::slot_bytes(vol, Slot::B));
        // Misto pro slot: polovina ESP bez souboru mimo sloty.
        let other = total.saturating_sub(free).saturating_sub(a + b);
        let per_slot = total.saturating_sub(other) / 2;
        for (slot, used) in [(Slot::A, a), (Slot::B, b)] {
            let label = esp::slot_manifest(vol, slot).map_or_else(|| String::from("(bez manifestu)"), |m| format!("verze {} ({})", m.version, m.label));
            s.push_str(&format!("slot {}: {label}, {} MiB\n", slot.name(), used >> 20));
            if per_slot > 0 && used * 10 > per_slot * 8 {
                s.push_str(&format!(
                    "POZOR: slot {} zabira {} % mista pro slot; dalsi vetsi verze se nemusi vejit.\n",
                    slot.name(),
                    used * 100 / per_slot
                ));
            }
        }
        if self.keys.0.is_empty() {
            s.push_str("system nema klic aktualizaci: kazdou aktualizaci odmitne\n");
        }
        Ok(s)
    }

    fn url(&self, file: &str) -> Result<String, String> {
        if self.cfg.server.is_empty() {
            return Err(String::from("v /system/config/aktualizace.toml neni server"));
        }
        Ok(format!("{}/{}/{file}", self.cfg.server.trim_end_matches('/'), self.cfg.arch))
    }

    fn check(&mut self) -> Result<String, String> {
        self.pending = None;
        let running = self.running()?;
        if self.cfg.trial {
            return Err(String::from("system bezi zkusebne po aktualizaci; nejdriv musi start potvrdit"));
        }
        let net = self.net.as_ref().ok_or("aktualizace jsou vypnute (sit pro sluzbu neni)")?;
        let mtext = net::get(net, &self.url(esp::MANIFEST)?, updateproto::limits::MANIFEST_MAX)?;
        let sig = net::get(net, &self.url(esp::SIGNATURE)?, updateproto::limits::SIGNATURE_LEN)?;
        let m = verify(&mtext, &sig, &self.keys).map_err(|e| format!("aktualizace odmitnuta: {e}"))?;
        let fs_min = self.fs_min();
        let (loader, arch) = (self.cfg.loader, self.cfg.arch.clone());
        let vol = self.esp()?;
        let (_, st) = esp::read_state(vol)?;
        if st.trial.is_some() {
            return Err(String::from("zkusebni slot jeste neni potvrzeny; nejdriv restart"));
        }
        if st.active != running {
            return Err(String::from("bezici slot neni aktivni (rucni start druheho slotu); nejdriv restart"));
        }
        let target = running.other();
        // Misto po smazani neaktivniho slotu.
        let free = vol.free_bytes().map_err(esp::fat)? + esp::slot_bytes(vol, target);
        let cx = Context { arch: &arch, min_version: st.min_version.max(fs_min), loader_version: loader, slot_free: free, cluster: vol.cluster_size() };
        m.check(&cx).map_err(|e| match e {
            updateproto::Reject::NoSpace => format!(
                "Aktualizace potrebuje {} MiB, na oddilu EFI je volnych {} MiB (slot {}). System se nezmenil.",
                m.needed(cx.cluster) >> 20,
                free >> 20,
                target.name()
            ),
            e => format!("aktualizace odmitnuta: {e}"),
        })?;
        let summary = Summary {
            version: m.version,
            size: m.files.iter().map(|f| f.size).sum(),
            manifest_sha256: Hasher::of(&mtext),
            label: m.label.clone(),
        };
        self.pending = Some((mtext, sig, m));
        Ok(summary.encode())
    }

    /// Grant ukonu spravy u sluzby uctu (spotrebuje se).
    fn grant(&self, token: &[u8], params: &[u8]) -> Result<(), String> {
        let g = self.grants.as_ref().ok_or("kanal grants neni")?;
        g.write(&encode_check(token, action::SYSTEM_UPDATE, params), Vec::new()).map_err(|e| format!("grants: {e}"))?;
        let m = g.read(Some(time::deadline_after(core::time::Duration::from_secs(5)))).map_err(|e| format!("grants: {e}"))?;
        accountproto::parse_reply(&m.data).map(|_| ()).map_err(|_| String::from("ukon spravy nebyl potvrzen"))
    }

    fn install(&mut self, token: &[u8]) -> Result<String, String> {
        let (mtext, sig, m) = self.pending.take().ok_or("nejdriv check")?;
        let params = SystemUpdate::Install {
            version: m.version,
            label: m.label.clone(),
            size: m.files.iter().map(|f| f.size).sum(),
            manifest_sha256: Hasher::of(&mtext),
        }
        .encode();
        self.grant(token, &params)?;
        let target = self.running()?.other();
        let net = self.net.take().ok_or("sit neni")?;
        let r = self.write_slot(&net, target, &mtext, &sig, &m);
        self.net = Some(net);
        r?;
        let vol = self.esp()?;
        let (idx, st) = esp::read_state(vol)?;
        let mut n = st.next().map_err(|e| format!("stav slotu: {e:?}"))?;
        n.trial = Some(target);
        n.tries = TRIES;
        n.last = format!("nova verze {}", target.name());
        esp::write_state(vol, idx, &n)?;
        println!("updated: verze {} ({}) zapsana do slotu {}, zkusi se po restartu", m.version, m.label, target.name());
        Ok(format!("Verze {} je pripravena ve slotu {}. Pouzije se po restartu.", m.label, target.name()))
    }

    /// Zapis slotu: smazat, stahnout proudem s otiskem, overit zpet, manifest.
    fn write_slot(&mut self, net: &netproto::Net, slot: Slot, mtext: &[u8], sig: &[u8], m: &Manifest) -> Result<(), String> {
        let urls: Vec<String> = esp::FILES.iter().map(|f| self.url(f)).collect::<Result<_, _>>()?;
        let vol = self.esp()?;
        esp::clear_slot(vol, slot)?;
        let t = fatw::Stamp::default();
        for ((name, url), entry) in esp::FILES.iter().zip(urls).zip(&m.files) {
            let got = net::download(net, &url, vol, slot.dir(), name, entry.size, t)?;
            if got != entry.sha256 {
                let _ = esp::clear_slot(vol, slot);
                return Err(format!("{name}: {}", updateproto::Reject::Hash));
            }
            // Overeni zpet z ESP (po usecich, soubor se nedrzi v pameti).
            let mut h = Hasher::new();
            vol.read_file_with(&esp::path(slot, name), &mut |b| {
                h.update(b);
                Ok(())
            })
            .map_err(esp::fat)?;
            if h.finish() != entry.sha256 {
                let _ = esp::clear_slot(vol, slot);
                return Err(format!("{name}: po zapisu na oddil EFI nesedi otisk"));
            }
        }
        vol.write_file(slot.dir(), esp::MANIFEST, mtext, t).map_err(esp::fat)?;
        vol.write_file(slot.dir(), esp::SIGNATURE, sig, t).map_err(esp::fat)?;
        Ok(())
    }

    fn rollback_info(&mut self) -> Result<String, String> {
        let running = self.running()?;
        let fs_min = self.fs_min();
        let vol = self.esp()?;
        let (_, st) = esp::read_state(vol)?;
        let other = running.other();
        let m = esp::slot_manifest(vol, other).ok_or("druhy slot nema overenou verzi")?;
        if st.trial.is_some() || m.version < st.min_version.max(fs_min) {
            return Err(format!("navrat na verzi {} neni mozny (starsi nez nejvyssi znama verze)", m.label));
        }
        Ok(m.label)
    }

    fn rollback(&mut self, token: &[u8]) -> Result<String, String> {
        let label = self.rollback_info()?;
        self.grant(token, &SystemUpdate::Rollback { label: label.clone() }.encode())?;
        let other = self.running()?.other();
        let vol = self.esp()?;
        let (idx, st) = esp::read_state(vol)?;
        let mut n = st.next().map_err(|e| format!("stav slotu: {e:?}"))?;
        n.active = other;
        n.trial = None;
        n.tries = 0;
        n.last = format!("navrat rucne {}", other.name());
        esp::write_state(vol, idx, &n)?;
        Ok(format!("Pri dalsim startu se spusti verze {label} (slot {}).", other.name()))
    }

    /// Start se povedl: zkouseny slot je aktivni, jeho verze nove minimum.
    fn confirm(&mut self) -> Result<String, String> {
        if !self.cfg.trial {
            return Ok(String::from("start neni zkusebni"));
        }
        let running = self.running()?;
        let fs_min = self.fs_min();
        let vol = self.esp()?;
        let (idx, st) = esp::read_state(vol)?;
        if st.trial != Some(running) {
            return Err(String::from("stav slotu nezna tento zkusebni start"));
        }
        let version = esp::slot_manifest(vol, running).map_or(0, |m| m.version);
        let min = st.min_version.max(fs_min).max(version);
        let mut n = st.next().map_err(|e| format!("stav slotu: {e:?}"))?;
        n.active = running;
        n.trial = None;
        n.tries = 0;
        n.min_version = min;
        n.last = format!("potvrzeno {}", running.name());
        esp::write_state(vol, idx, &n)?;
        self.save_min(min);
        self.cfg.trial = false;
        println!("updated: start slotu {} potvrzen, nejvyssi verze {min}", running.name());
        Ok(format!("slot {} potvrzen", running.name()))
    }
}
