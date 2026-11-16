//! Podepsany manifest verze (`docs/cs/aktualizace.md`, Manifest a podpis).
//!
//! Podepisuji se presne bajty souboru: zprava = [`crate::DOMAIN`] +
//! manifest. Poradi kontrol: limity -> rozbor -> klic podle `key` ->
//! podpis ([`verify`]) -> format, system, architektura, verze, zavadec,
//! soubory a misto ([`Manifest::check`]). Teprve potom se stahuje.

use alloc::string::String;
use alloc::vec::Vec;

use ed25519_dalek::{Signature, VerifyingKey};
use sha2::{Digest, Sha256};

use crate::keys::Keys;
use crate::limits::{FILE_SIZE_MAX, FILES_MAX, MANIFEST_MAX, SIGNATURE_LEN, SLOT_BYTES};
use crate::{DOMAIN, Reject, text};

/// Format manifestu.
pub const FORMAT: u64 = 1;
/// Hodnota `system`.
pub const SYSTEM: &str = "MagnumOpus";
/// Soubory slotu (presne tyto, v tomto poradi na ESP).
pub const FILES: [&str; 2] = ["kernel.elf", "initfs.img"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileEntry {
    pub name: String,
    pub size: u64,
    pub sha256: [u8; 32],
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Manifest {
    pub format: u64,
    pub system: String,
    pub arch: String,
    pub version: u64,
    pub label: String,
    pub key: String,
    pub min_loader: u32,
    pub built: String,
    pub files: Vec<FileEntry>,
}

/// Co o sobe vi bezici system (kontroly pred stazenim).
#[derive(Debug, Clone, Copy)]
pub struct Context<'a> {
    pub arch: &'a str,
    /// Nejvyssi znama verze (vyssi z ESP a z `/system/config`).
    pub min_version: u64,
    /// Verze bezici zavadece (`BootInfo::loader_version`).
    pub loader_version: u32,
    /// Misto pro slot na ESP po smazani neaktivniho slotu (B).
    pub slot_free: u64,
    /// Velikost clusteru ESP (zaokrouhleni).
    pub cluster: u64,
}

impl Manifest {
    /// Rozbor (bez overeni podpisu - to dela [`verify`]).
    pub fn parse(bytes: &[u8]) -> Result<Self, Reject> {
        if bytes.len() > MANIFEST_MAX {
            return Err(Reject::TooBig);
        }
        let doc = text::parse(bytes, "file", FILES_MAX)?;
        doc.top.only(&["format", "system", "arch", "version", "label", "key", "min_loader", "built"])?;
        let t = &doc.top;
        let mut files = Vec::new();
        for f in &doc.items {
            f.only(&["name", "size", "sha256"])?;
            let size = f.int("size")?;
            if size > FILE_SIZE_MAX {
                return Err(Reject::Files);
            }
            files.push(FileEntry { name: String::from(f.str("name")?), size, sha256: text::unhex::<32>(f.str("sha256")?)? });
        }
        // Verze vetsi nez slot se nikdy nevejde (soucet bez preteceni:
        // kazdy soubor <= FILE_SIZE_MAX, nejvic FILES_MAX souboru).
        if files.iter().map(|f| f.size).sum::<u64>() > SLOT_BYTES {
            return Err(Reject::Files);
        }
        Ok(Manifest {
            format: t.int("format")?,
            system: String::from(t.str("system")?),
            arch: String::from(t.str("arch")?),
            version: t.int("version")?,
            label: String::from(t.str("label")?),
            key: String::from(t.str("key")?),
            min_loader: u32::try_from(t.int("min_loader")?).map_err(|_| Reject::Syntax)?,
            built: String::from(t.str("built")?),
            files,
        })
    }

    /// Text manifestu (xtask). Rozbor textu vrati stejny manifest.
    pub fn to_text(&self) -> String {
        let mut s = alloc::format!(
            "format = {}\nsystem = \"{}\"\narch = \"{}\"\nversion = {}\nlabel = \"{}\"\nkey = \"{}\"\nmin_loader = {}\nbuilt = \"{}\"\n",
            self.format, self.system, self.arch, self.version, self.label, self.key, self.min_loader, self.built
        );
        for f in &self.files {
            s.push_str(&alloc::format!("\n[[file]]\nname = \"{}\"\nsize = {}\nsha256 = \"{}\"\n", f.name, f.size, text::hex(&f.sha256)));
        }
        s
    }

    pub fn file(&self, name: &str) -> Option<&FileEntry> {
        self.files.iter().find(|f| f.name == name)
    }

    /// Misto na ESP pro soubory slotu (zaokrouhleno na clustery).
    pub fn needed(&self, cluster: u64) -> u64 {
        let c = cluster.max(1);
        self.files.iter().map(|f| f.size.div_ceil(c).saturating_mul(c)).fold(0u64, u64::saturating_add)
    }

    /// Kontroly po overenem podpisu, pred stazenim.
    pub fn check(&self, cx: &Context) -> Result<(), Reject> {
        if self.format != FORMAT || self.system != SYSTEM {
            return Err(Reject::Format);
        }
        if self.arch != cx.arch {
            return Err(Reject::WrongArch);
        }
        if self.version <= cx.min_version {
            return Err(Reject::OldVersion);
        }
        if self.min_loader > cx.loader_version {
            return Err(Reject::LoaderTooOld);
        }
        let names: Vec<&str> = self.files.iter().map(|f| f.name.as_str()).collect();
        if names != FILES {
            return Err(Reject::Files);
        }
        if self.needed(cx.cluster) > cx.slot_free {
            return Err(Reject::NoSpace);
        }
        Ok(())
    }
}

/// Overi podpis manifestu klicem z `keys` a vrati rozebrany manifest.
pub fn verify(bytes: &[u8], sig: &[u8], keys: &Keys) -> Result<Manifest, Reject> {
    if bytes.len() > MANIFEST_MAX || sig.len() > SIGNATURE_LEN {
        return Err(Reject::TooBig);
    }
    let sig: [u8; SIGNATURE_LEN] = sig.try_into().map_err(|_| Reject::BadSignature)?;
    let m = Manifest::parse(bytes)?;
    let key = keys.find(&m.key).ok_or(Reject::UnknownKey)?;
    let vk = VerifyingKey::from_bytes(&key.public).map_err(|_| Reject::UnknownKey)?;
    let mut msg = Vec::with_capacity(DOMAIN.len() + bytes.len());
    msg.extend_from_slice(DOMAIN);
    msg.extend_from_slice(bytes);
    vk.verify_strict(&msg, &Signature::from_bytes(&sig)).map_err(|_| Reject::BadSignature)?;
    Ok(m)
}

/// Otisk souboru po castech (zapis proudem na ESP).
#[derive(Default)]
pub struct Hasher(Sha256);

impl Hasher {
    pub fn new() -> Self {
        Self(Sha256::new())
    }

    pub fn update(&mut self, data: &[u8]) {
        self.0.update(data);
    }

    pub fn finish(self) -> [u8; 32] {
        self.0.finalize().into()
    }

    /// Otisk najednou.
    pub fn of(data: &[u8]) -> [u8; 32] {
        let mut h = Self::new();
        h.update(data);
        h.finish()
    }
}

/// Podpis manifestu tajnym klicem (xtask na vyvojovem PC).
#[cfg(any(test, feature = "sign"))]
pub fn sign(bytes: &[u8], secret: &[u8; 32]) -> [u8; SIGNATURE_LEN] {
    use ed25519_dalek::Signer;
    let mut msg = Vec::with_capacity(DOMAIN.len() + bytes.len());
    msg.extend_from_slice(DOMAIN);
    msg.extend_from_slice(bytes);
    ed25519_dalek::SigningKey::from_bytes(secret).sign(&msg).to_bytes()
}

/// Verejny klic k tajnemu (xtask).
#[cfg(any(test, feature = "sign"))]
pub fn public_key(secret: &[u8; 32]) -> [u8; 32] {
    ed25519_dalek::SigningKey::from_bytes(secret).verifying_key().to_bytes()
}
