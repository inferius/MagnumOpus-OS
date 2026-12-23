//! Aktualizace systemu (`docs/cs/aktualizace.md`): vyvojovy klic mimo
//! repozitar (`cargo xtask update-key`), podepsany balicek verze
//! a jednoduchy HTTP server (`cargo xtask serve-update`).
//!
//! Klic: soubor s tajnym semenem Ed25519 (hex). Cesta: promenna
//! `MO_UPDATE_KEY`, jinak `%APPDATA%\MagnumOpus\update-key` (Windows) nebo
//! `~/.config/magnumopus/update-key`. Do initfs jde jen verejna cast
//! (`update-keys`, [`initfs_keys`]); bez klice system kazdou aktualizaci
//! odmitne.

use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use updateproto::keys::{Key, Keys};
use updateproto::manifest::{FileEntry, Hasher, Manifest, public_key, sign};

use crate::{Artifacts, Options, Result, target_dir};

/// Vychozi port serveru aktualizaci.
pub const PORT: u16 = 8740;
/// Jmeno souboru s verejnymi klici v initfs.
pub const KEYS_FILE: &str = "update-keys";
/// Kolik mista ma jeden slot na ESP 1 GiB (stejny limit jako `updated`
/// pri rozboru manifestu).
pub const SLOT_BYTES: u64 = updateproto::limits::SLOT_BYTES;

/// Cesta k vyvojovemu klici.
pub fn key_path() -> PathBuf {
    if let Some(p) = std::env::var_os("MO_UPDATE_KEY") {
        return PathBuf::from(p);
    }
    if let Some(a) = std::env::var_os("APPDATA") {
        return PathBuf::from(a).join("MagnumOpus").join("update-key");
    }
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
    home.join(".config").join("magnumopus").join("update-key")
}

/// Vyvojovy klic: (tajne semeno, id). `None` = klic neni.
pub fn load_key(path: &Path) -> Result<Option<([u8; 32], String)>> {
    let text = match std::fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("klic aktualizaci {}: {e}", path.display()).into()),
    };
    let hex = text
        .lines()
        .find_map(|l| l.trim().strip_prefix("secret = \"").and_then(|r| r.strip_suffix('"')))
        .ok_or_else(|| format!("klic aktualizaci {}: chybi radek secret", path.display()))?;
    let secret = unhex32(hex).ok_or_else(|| format!("klic aktualizaci {}: spatne semeno", path.display()))?;
    Ok(Some((secret, key_id(&public_key(&secret)))))
}

/// Id klice: `vyvoj-` + prvni 4 B verejneho klice.
fn key_id(public: &[u8; 32]) -> String {
    format!("vyvoj-{}", public.iter().take(4).map(|b| format!("{b:02x}")).collect::<String>())
}

fn unhex32(s: &str) -> Option<[u8; 32]> {
    if s.len() != 64 {
        return None;
    }
    let mut out = [0u8; 32];
    for (i, o) in out.iter_mut().enumerate() {
        *o = u8::from_str_radix(s.get(2 * i..2 * i + 2)?, 16).ok()?;
    }
    Some(out)
}

/// `cargo xtask update-key`: vytvori klic (jen kdyz neni).
pub fn command_key() -> Result<()> {
    let path = key_path();
    if let Some((secret, id)) = load_key(&path)? {
        println!("xtask: klic aktualizaci uz je: {} (id {id})", path.display());
        println!("xtask: verejny klic {}", hex(&public_key(&secret)));
        return Ok(());
    }
    let mut secret = [0u8; 32];
    ring::rand::SecureRandom::fill(&ring::rand::SystemRandom::new(), &mut secret).map_err(|_| "nahodna data pro klic")?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let text = format!(
        "# Vyvojovy klic aktualizaci MagnumOpus (Ed25519, tajne semeno). Nedavat do repozitare.\nsecret = \"{}\"\n",
        hex(&secret)
    );
    let mut f = std::fs::OpenOptions::new().write(true).create_new(true).open(&path)?;
    f.write_all(text.as_bytes())?;
    let id = key_id(&public_key(&secret));
    println!("xtask: klic aktualizaci vytvoren: {} (id {id})", path.display());
    println!("xtask: obrazy sestavene od ted prijmou aktualizace podepsane timto klicem");
    Ok(())
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// Soubor `update-keys` pro initfs (`None` = bez klice).
pub fn initfs_keys() -> Result<Option<Vec<u8>>> {
    let Some((secret, id)) = load_key(&key_path())? else { return Ok(None) };
    Ok(Some(Keys(vec![Key { id, public: public_key(&secret) }]).to_text().into_bytes()))
}

/// Cas sestaveni (s) = cislo verze (vyvojovy rezim, `docs/cs/aktualizace.md`).
pub fn build_version() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// Datum a cas UTC (ISO 8601) z poctu sekund.
fn iso(secs: u64) -> String {
    let (days, rem) = (secs / 86_400, secs % 86_400);
    // Obcanske datum z poctu dni (algoritmus H. Hinnanta).
    let z = days as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z", rem / 3600, rem / 60 % 60, rem % 60)
}

/// Balicek verze do `dir`: soubory slotu, manifest a podpis. Vraci manifest.
pub fn package(artifacts: &Artifacts, arch: &str, version: u64, dir: &Path) -> Result<Manifest> {
    let kernel = std::fs::read(&artifacts.kernel).map_err(|e| format!("{}: {e}", artifacts.kernel.display()))?;
    let initfs = std::fs::read(&artifacts.initfs).map_err(|e| format!("{}: {e}", artifacts.initfs.display()))?;
    let m = manifest_for(arch, version, &kernel, &initfs)?;
    write_package(dir, &m, &kernel, &initfs)?;
    Ok(m)
}

/// Manifest verze pro jadro a initfs (podpis az [`write_package`]).
pub fn manifest_for(arch: &str, version: u64, kernel: &[u8], initfs: &[u8]) -> Result<Manifest> {
    let (_, id) = load_key(&key_path())?
        .ok_or_else(|| format!("chybi klic aktualizaci ({}): nejdriv cargo xtask update-key", key_path().display()))?;
    let files: Vec<FileEntry> = [("kernel.elf", kernel), ("initfs.img", initfs)]
        .iter()
        .map(|(name, data)| FileEntry { name: String::from(*name), size: data.len() as u64, sha256: Hasher::of(data) })
        .collect();
    let total: u64 = files.iter().map(|f| f.size).sum();
    if total > SLOT_BYTES {
        return Err(format!(
            "verze ma {} MiB, slot na ESP {} MiB pojme nejvic {} MiB; aktualizace by se nevesla",
            total >> 20,
            installplan::ESP_BYTES >> 20,
            SLOT_BYTES >> 20
        )
        .into());
    }
    if total * 10 > SLOT_BYTES * 8 {
        println!("xtask: POZOR: verze zabira {} % mista slotu", total * 100 / SLOT_BYTES);
    }
    Ok(Manifest {
        format: updateproto::manifest::FORMAT,
        system: String::from(updateproto::manifest::SYSTEM),
        arch: String::from(arch),
        version,
        label: crate::build_info().0.replace('"', ""),
        key: id,
        min_loader: updateproto::LOADER_WITH_SLOTS,
        built: iso(version),
        files,
    })
}

/// Podpis manifestu vyvojovym klicem: (text manifestu, podpis).
pub fn signed(m: &Manifest) -> Result<(String, [u8; 64])> {
    let (secret, _) = load_key(&key_path())?.ok_or("chybi klic aktualizaci")?;
    let text = m.to_text();
    let sig = sign(text.as_bytes(), &secret);
    Ok((text, sig))
}

/// Balicek do `dir`: soubory slotu, manifest a podpis.
pub fn write_package(dir: &Path, m: &Manifest, kernel: &[u8], initfs: &[u8]) -> Result<()> {
    std::fs::create_dir_all(dir)?;
    std::fs::write(dir.join("kernel.elf"), kernel)?;
    std::fs::write(dir.join("initfs.img"), initfs)?;
    let (text, sig) = signed(m)?;
    std::fs::write(dir.join("manifest"), text)?;
    std::fs::write(dir.join("manifest.sig"), sig)?;
    Ok(())
}

/// Adresar balicku architektury (`target/update/<arch>`).
pub fn dir(arch: &str) -> PathBuf {
    target_dir().join("update").join(arch)
}

/// `cargo xtask serve-update`: sestavi system bez vyvojoveho profilu
/// (jako instalovany), pripravi balicek a podava `target/update` po HTTP.
pub fn command_serve(opts: &mut Options, port: u16) -> Result<()> {
    opts.extra_initfs.retain(|(n, _)| n != crate::usb::DEV_PROFILE.0 && n != crate::usb::INSTALL_ANSWERS);
    let artifacts = crate::build(opts)?;
    let arch = opts.arch.name;
    let m = package(&artifacts, arch, build_version(), &dir(arch))?;
    println!("xtask: verze {} ({}), {} MiB", m.version, m.label, m.files.iter().map(|f| f.size).sum::<u64>() >> 20);
    let listener = TcpListener::bind(("0.0.0.0", port)).map_err(|e| format!("port {port}: {e}"))?;
    println!("xtask: server aktualizaci: do /system/config/aktualizace.toml na stroji dej");
    println!("  zapnuto = true");
    println!("  server = \"http://{}:{port}\"", local_ip().unwrap_or_else(|| String::from("<adresa tohoto PC>")));
    println!("xtask: v QEMU (slirp) je to http://10.0.2.2:{port}; konec Ctrl+C");
    serve(listener, target_dir().join("update"))
}

/// Adresa tohoto PC v mistni siti (UDP "spojeni" nic neposle).
fn local_ip() -> Option<String> {
    let s = std::net::UdpSocket::bind("0.0.0.0:0").ok()?;
    s.connect("192.168.0.1:9").ok()?;
    Some(s.local_addr().ok()?.ip().to_string())
}

/// Podava soubory z `root` (jen `/<arch>/<soubor balicku>`), vlakno na spojeni.
pub fn serve(listener: TcpListener, root: PathBuf) -> Result<()> {
    for conn in listener.incoming() {
        let Ok(stream) = conn else { continue };
        let root = root.clone();
        std::thread::spawn(move || {
            if let Err(e) = handle(stream, &root) {
                println!("xtask: server aktualizaci: spojeni skoncilo chybou: {e} ({:?})", e.raw_os_error());
            }
        });
    }
    Ok(())
}

/// Soubory, ktere server podava.
const SERVED: [&str; 4] = ["manifest", "manifest.sig", "kernel.elf", "initfs.img"];

/// Soubor pro cestu `/[slozka/...]<arch>/<soubor balicku>` (slozky jen
/// `[a-z0-9-]`, bez `..`; testy maji pod jednim serverem vic balicku).
fn served(root: &Path, path: &str) -> Option<PathBuf> {
    let parts: Vec<&str> = path.strip_prefix('/')?.split('/').collect();
    let (name, rest) = parts.split_last()?;
    let (arch, dirs) = rest.split_last()?;
    let dir_ok = |d: &&str| !d.is_empty() && d.bytes().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-');
    if !SERVED.contains(name) || crate::arch::by_name(arch).is_none() || dirs.len() > 2 || !dirs.iter().all(dir_ok) {
        return None;
    }
    let mut p = root.to_path_buf();
    for d in dirs {
        p.push(d);
    }
    Some(p.join(arch).join(name))
}

fn handle(mut stream: TcpStream, root: &Path) -> std::io::Result<()> {
    stream.set_read_timeout(Some(Duration::from_secs(10)))?;
    let mut line = String::new();
    let mut rd = BufReader::new(stream.try_clone()?);
    rd.read_line(&mut line)?;
    // Hlavicky precist a zahodit.
    loop {
        let mut h = String::new();
        if rd.read_line(&mut h)? == 0 || h.trim().is_empty() {
            break;
        }
    }
    let path = line.split_whitespace().nth(1).unwrap_or("");
    match served(root, path).and_then(|f| std::fs::read(&f).ok()) {
        Some(data) if line.starts_with("GET ") => {
            println!("xtask: server aktualizaci: {path} ({} B)", data.len());
            write!(stream, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nContent-Type: application/octet-stream\r\nConnection: close\r\n\r\n", data.len())?;
            stream.write_all(&data)
        }
        _ => stream.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn datum_iso() {
        assert_eq!(iso(0), "1970-01-01T00:00:00Z");
        assert_eq!(iso(1_763_290_000), "2025-11-16T10:46:40Z");
        assert_eq!(iso(951_782_400), "2000-02-29T00:00:00Z");
    }

    #[test]
    fn server_podava_jen_soubory_balicku() {
        use std::io::Read;
        let root = std::env::temp_dir().join(format!("mo-update-srv-{}", std::process::id()));
        std::fs::create_dir_all(root.join("x86_64")).unwrap();
        std::fs::write(root.join("x86_64").join("manifest"), b"format = 1\n").unwrap();
        std::fs::write(root.join("tajne"), b"x").unwrap();
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap();
        let r = root.clone();
        std::thread::spawn(move || {
            let _ = serve(l, r);
        });
        let get = |path: &str| {
            let mut s = TcpStream::connect(addr).unwrap();
            write!(s, "GET {path} HTTP/1.1\r\nHost: x\r\n\r\n").unwrap();
            let mut out = String::new();
            s.read_to_string(&mut out).unwrap();
            out
        };
        let ok = get("/x86_64/manifest");
        assert!(ok.starts_with("HTTP/1.1 200") && ok.ends_with("format = 1\n"), "{ok}");
        std::fs::create_dir_all(root.join("good").join("x86_64")).unwrap();
        std::fs::write(root.join("good").join("x86_64").join("manifest.sig"), b"podpis").unwrap();
        assert!(get("/good/x86_64/manifest.sig").ends_with("podpis"));
        for bad in ["/tajne", "/x86_64/../tajne", "/../x86_64/manifest", "/Good/x86_64/manifest", "/x86_64/jiny", "/mips/manifest", "/", "/a/b/c/x86_64/manifest"] {
            assert!(get(bad).starts_with("HTTP/1.1 404"), "{bad}");
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn klic_ze_souboru() {
        let dir = std::env::temp_dir().join(format!("mo-update-key-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let p = dir.join("k");
        assert!(load_key(&p).unwrap().is_none());
        std::fs::write(&p, format!("# x\nsecret = \"{}\"\n", "07".repeat(32))).unwrap();
        let (s, id) = load_key(&p).unwrap().unwrap();
        assert_eq!(s, [7; 32]);
        assert!(id.starts_with("vyvoj-") && id.len() == 14);
        std::fs::write(&p, "secret = \"zz\"\n").unwrap();
        assert!(load_key(&p).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
