//! Registr aplikaci z disku (`/apps/<id>/`, docs/cs/aplikace.md): init
//! adresare projde svou relaci FS, overi vlastnika (jen system) a seznam
//! posle launchd (ridici zprava `apps`) a sluzbe "otevri cestu". Tady je
//! polozka a format zpravy (kontrola manifestu je v initu, `appdisk.rs`).

use alloc::string::String;
use alloc::vec::Vec;

use crate::{Reader, Result, Writer};

/// Koren aplikaci z disku.
pub const APPS_DIR: &str = "/apps";
/// Manifest aplikace v jejim adresari.
pub const APP_MANIFEST: &str = "app.manifest.toml";
/// Nejvic aplikaci v jedne zprave.
pub const MAX_APPS: usize = 256;

/// Aplikace z disku.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiskApp {
    pub id: String,
    pub name: String,
    /// Adresar aplikace (`/apps/<id>`).
    pub dir: String,
    /// Hlavni program (absolutni cesta v adresari aplikace).
    pub program: String,
    /// Argumenty pri spusteni ze spoustece.
    pub args: Vec<String>,
    /// Text manifestu (launchd z nej bere limity, sit a JIT).
    pub manifest: String,
}

impl DiskApp {
    /// Program prikazu `[[command]] program` (jmeno v adresari aplikace).
    pub fn command_path(&self, program: &str) -> String {
        alloc::format!("{}/{program}", self.dir)
    }
}

pub fn encode(apps: &[DiskApp]) -> Vec<u8> {
    let mut w = Writer::new();
    w.u32(apps.len().min(MAX_APPS) as u32);
    for a in apps.iter().take(MAX_APPS) {
        w.str(&a.id).str(&a.name).str(&a.dir).str(&a.program).u32(a.args.len() as u32);
        for x in &a.args {
            w.str(x);
        }
        w.str(&a.manifest);
    }
    w.finish()
}

pub fn decode(b: &[u8]) -> Result<Vec<DiskApp>> {
    let mut r = Reader::new(b);
    let n = r.u32()? as usize;
    if n > MAX_APPS {
        return Err(abi::Error::OutOfRange);
    }
    let mut out = Vec::with_capacity(n);
    for _ in 0..n {
        let (id, name, dir, program) = (r.str()?, r.str()?, r.str()?, r.str()?);
        let k = r.u32()? as usize;
        if k > 32 {
            return Err(abi::Error::OutOfRange);
        }
        let mut args = Vec::with_capacity(k);
        for _ in 0..k {
            args.push(r.str()?);
        }
        out.push(DiskApp { id, name, dir, program, args, manifest: r.str()? });
    }
    Ok(out)
}
