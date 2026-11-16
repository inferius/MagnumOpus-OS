//! "Otevri cestu": ktera aplikace otevre soubor nebo slozku.
//!
//! Aplikace to deklaruje v manifestu (`<program>.manifest.toml`):
//!
//! ```toml
//! [open]
//! action = "editor.open"        # akce manifestu s parametrem `path` typu path
//! extensions = ["txt", "md"]    # pripony (bez tecky, bez ohledu na velikost)
//! folders = true                # otevira slozky (spravce souboru)
//! reveal = true                 # soubor bez jine aplikace ukaze (spravce)
//! ```
//!
//! Aplikace, ktera soubor otevre jako argument programu (Wine: `.exe`,
//! `.msi`), deklaruje `[[run]]` (jen aplikace z disku, `docs/cs/aplikace.md`):
//!
//! ```toml
//! [[run]]
//! extensions = ["msi"]
//! args = ["msiexec", "/i", "{path}"]   # {path} = cesta souboru
//! warn_origin = true                   # stazeny soubor: dotaz pred spustenim
//! ```
//!
//! [`Registry::resolve`]: slozka -> aplikace s `folders`; soubor -> prvni
//! aplikace s jeho priponou, jinak aplikace s `reveal` (soubor se ukaze ve
//! spravci souboru). Akce musi byt v manifestu deklarovana s povinnym
//! parametrem `path` typu `path`, jinak se `[open]` ignoruje (chyba se
//! vrati z [`parse`]). Volbu "Otevrit v..." (dialog) resi system pozdeji.

#![no_std]

extern crate alloc;

#[cfg(test)]
extern crate std;

#[cfg(test)]
mod tests;

use alloc::string::String;
use alloc::vec::Vec;

use guiproto::action::ParamType;

/// Asociace jedne aplikace.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Assoc {
    /// Program v initfs (`gui-files`).
    pub program: String,
    /// Id aplikace z manifestu (`org.magnumopus.files`).
    pub app: String,
    pub action: String,
    /// Pripony malymi pismeny.
    pub extensions: Vec<String>,
    pub folders: bool,
    pub reveal: bool,
    /// `[[run]]`: spustit aplikaci s temito argumenty (`{path}` = cesta)
    /// misto volani akce; `action` je pak prazdna.
    pub run: Option<Vec<String>>,
    /// `[[run]] warn_origin`: soubor se znackou puvodu (stazeny) jen po
    /// dotazu uzivateli.
    pub warn_origin: bool,
}

/// Zastupny text cesty v argumentech `[[run]]`.
pub const PATH_ARG: &str = "{path}";

impl Assoc {
    /// Argumenty `[[run]]` s dosazenou cestou.
    pub fn run_args(&self, path: &str) -> Option<Vec<String>> {
        self.run.as_ref().map(|a| a.iter().map(|x| x.replace(PATH_ARG, path)).collect())
    }
}

/// Asociace `[[run]]` z manifestu (kazda tabulka = jedna asociace).
pub fn parse_run(program: &str, manifest: &str) -> Result<Vec<Assoc>, String> {
    let t = conf::parse(manifest).map_err(|e| alloc::format!("{program}: manifest: {e:?}"))?;
    let tables = t.tables("run");
    if tables.is_empty() {
        return Ok(Vec::new());
    }
    let app = t.get_str("app.id").ok_or_else(|| alloc::format!("{program}: [[run]] bez app.id"))?;
    let mut out = Vec::new();
    for r in tables {
        let extensions: Vec<String> =
            r.get_strs("extensions").unwrap_or_default().into_iter().map(|e| e.trim_start_matches('.').to_ascii_lowercase()).filter(|e| !e.is_empty()).collect();
        let args: Vec<String> = r.get_strs("args").unwrap_or_default().into_iter().map(String::from).collect();
        if extensions.is_empty() {
            return Err(alloc::format!("{program}: [[run]] bez extensions"));
        }
        if args.is_empty() || args.len() > 16 || args.iter().any(|a| a.len() > 256) || !args.iter().any(|a| a.contains(PATH_ARG)) {
            return Err(alloc::format!("{program}: [[run]] args: 1 az 16 argumentu, nektery s {PATH_ARG}"));
        }
        out.push(Assoc {
            program: String::from(program),
            app: String::from(app),
            action: String::new(),
            extensions,
            folders: false,
            reveal: false,
            run: Some(args),
            warn_origin: r.get_bool("warn_origin").unwrap_or(false),
        });
    }
    Ok(out)
}

/// Co s cestou udelat.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target<'a> {
    /// Otevrit v aplikaci (slozka nebo soubor s jeji priponou).
    Open(&'a Assoc),
    /// Zadna aplikace soubor neotevre: ukazat ho (spravce souboru).
    Reveal(&'a Assoc),
}

impl Target<'_> {
    pub fn assoc(&self) -> &Assoc {
        match self {
            Target::Open(a) | Target::Reveal(a) => a,
        }
    }
}

/// Asociace z manifestu programu; `Ok(None)` = manifest `[open]` nema.
pub fn parse(program: &str, manifest: &str) -> Result<Option<Assoc>, String> {
    let t = conf::parse(manifest).map_err(|e| alloc::format!("{program}: manifest: {e:?}"))?;
    if t.get_table("open").is_none() {
        return Ok(None);
    }
    let app = t.get_str("app.id").ok_or_else(|| alloc::format!("{program}: [open] bez app.id"))?;
    let action = t.get_str("open.action").ok_or_else(|| alloc::format!("{program}: [open] bez action"))?;
    let actions = guiproto::action::parse_table(&t).map_err(|e| alloc::format!("{program}: {}", e.0))?;
    let decl = actions.iter().find(|a| a.id == action).ok_or_else(|| alloc::format!("{program}: [open] action {action} neni deklarovana"))?;
    if !decl.params.iter().any(|p| p.name == "path" && p.ty == ParamType::Path && p.required) {
        return Err(alloc::format!("{program}: akce {action} nema povinny parametr path typu path"));
    }
    let extensions: Vec<String> = t
        .get_strs("open.extensions")
        .unwrap_or_default()
        .into_iter()
        .map(|e| e.trim_start_matches('.').to_ascii_lowercase())
        .filter(|e| !e.is_empty())
        .collect();
    Ok(Some(Assoc {
        program: String::from(program),
        app: String::from(app),
        action: String::from(action),
        extensions,
        folders: t.get_bool("open.folders").unwrap_or(false),
        reveal: t.get_bool("open.reveal").unwrap_or(false),
        run: None,
        warn_origin: false,
    }))
}

/// Pripona souboru malymi pismeny (`""` bez pripony; jmeno zacinajici
/// teckou bez dalsi tecky priponu nema).
pub fn extension(path: &str) -> String {
    let name = path.rsplit('/').next().unwrap_or("");
    match name.rfind('.') {
        Some(i) if i > 0 => name[i + 1..].to_ascii_lowercase(),
        _ => String::new(),
    }
}

/// Asociace vsech aplikaci (poradi = poradi manifestu, prvni vyhrava).
#[derive(Debug, Clone, Default)]
pub struct Registry {
    pub list: Vec<Assoc>,
}

impl Registry {
    /// Z manifestu `(program, text)`; vadne `[open]` se preskoci a vrati
    /// jako chyby (do logu).
    pub fn build<'a>(manifests: impl IntoIterator<Item = (&'a str, &'a str)>) -> (Self, Vec<String>) {
        let mut list = Vec::new();
        let mut errors = Vec::new();
        for (p, text) in manifests {
            match parse(p, text) {
                Ok(Some(a)) => list.push(a),
                Ok(None) => {}
                Err(e) => errors.push(e),
            }
            match parse_run(p, text) {
                Ok(v) => list.extend(v),
                Err(e) => errors.push(e),
            }
        }
        (Self { list }, errors)
    }

    pub fn resolve(&self, path: &str, is_dir: bool) -> Option<Target<'_>> {
        if is_dir {
            return self.list.iter().find(|a| a.folders).map(Target::Open);
        }
        let ext = extension(path);
        if !ext.is_empty()
            && let Some(a) = self.list.iter().find(|a| a.extensions.iter().any(|e| *e == ext))
        {
            return Some(Target::Open(a));
        }
        self.list.iter().find(|a| a.reveal).map(Target::Reveal)
    }
}

/// Zpravy sluzby "otevri cestu" (v initu, kanal relace): zadost
/// `open <cesta>` nebo `open-app <cesta>` s jednim handlem (kanal pro
/// odpoved), odpoved [`Reply`]. Text UTF-8; cesta muze obsahovat mezery.
pub mod msg {
    use alloc::string::String;
    use alloc::vec::Vec;

    /// Otevrit jako dvojklik: bez aplikace soubor ukaze spravce souboru.
    pub fn request(path: &str) -> Vec<u8> {
        alloc::format!("open {path}").into_bytes()
    }

    /// Jen aplikace s asociaci (hola cesta v shellu): bez ni odpoved
    /// [`Reply::NoApp`], nic se neotevre.
    pub fn request_app(path: &str) -> Vec<u8> {
        alloc::format!("open-app {path}").into_bytes()
    }

    /// Cesta ze zadosti a zda jen aplikace (`open-app`); `None` = neplatna
    /// zprava.
    pub fn parse_request(b: &[u8]) -> Option<(&str, bool)> {
        let s = core::str::from_utf8(b).ok()?;
        let (p, app_only) = match s.strip_prefix("open-app ") {
            Some(p) => (p, true),
            None => (s.strip_prefix("open ")?, false),
        };
        p.starts_with('/').then_some((p, app_only))
    }

    #[derive(Debug, Clone, PartialEq, Eq)]
    pub enum Reply {
        /// Otevreno v aplikaci (id).
        Opened(String),
        /// Zadna aplikace soubor neotevre; ukazan ve spravci (id).
        Revealed(String),
        /// Zadna aplikace cestu neotevre (zadost `open-app`, nebo neni
        /// spravce souboru s `reveal`); nic se neotevrelo. Pripona malymi
        /// pismeny ([`super::extension`], `""` = bez pripony, slozka).
        NoApp(String),
        /// Chyba (text pro cloveka).
        Failed(String),
    }

    impl Reply {
        pub fn encode(&self) -> Vec<u8> {
            match self {
                Reply::Opened(a) => alloc::format!("ok {a}"),
                Reply::Revealed(a) => alloc::format!("reveal {a}"),
                Reply::NoApp(ext) => alloc::format!("none {ext}"),
                Reply::Failed(m) => alloc::format!("err {m}"),
            }
            .into_bytes()
        }

        pub fn decode(b: &[u8]) -> Option<Self> {
            let s = core::str::from_utf8(b).ok()?;
            let (k, rest) = s.split_once(' ')?;
            let rest = String::from(rest);
            match k {
                "ok" => Some(Reply::Opened(rest)),
                "reveal" => Some(Reply::Revealed(rest)),
                "none" => Some(Reply::NoApp(rest)),
                "err" => Some(Reply::Failed(rest)),
                _ => None,
            }
        }
    }
}
