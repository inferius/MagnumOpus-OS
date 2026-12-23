//! Cesty: normalizace a porovnani.

use alloc::string::String;
use alloc::vec::Vec;

/// Absolutni normalizovana cesta z `p` vzhledem k `cwd` a domovske slozce
/// `home` (`~` jen na zacatku). Vysledek zacina `/`, nema `.`, `..` ani
/// dvojita lomitka.
pub fn resolve(cwd: &str, home: &str, p: &str) -> String {
    let full: String = if p == "~" {
        home.into()
    } else if let Some(rest) = p.strip_prefix("~/") {
        alloc::format!("{home}/{rest}")
    } else if p.starts_with('/') {
        p.into()
    } else {
        alloc::format!("{cwd}/{p}")
    };
    normalize(&full)
}

pub fn normalize(p: &str) -> String {
    let mut parts: Vec<&str> = Vec::new();
    for c in p.split('/') {
        match c {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            other => parts.push(other),
        }
    }
    let mut out = String::new();
    for c in parts {
        out.push('/');
        out.push_str(c);
    }
    if out.is_empty() {
        out.push('/');
    }
    out
}

/// Klic pro porovnani (FS nerozlisuje velikost pismen).
pub fn key(p: &str) -> String {
    p.to_lowercase()
}

/// Nadrazena slozka (`/a/b` -> `/a`, `/a` -> `/`, `/` -> `None`).
pub fn parent(p: &str) -> Option<&str> {
    if p == "/" {
        return None;
    }
    match p.rfind('/') {
        Some(0) => Some("/"),
        Some(i) => Some(&p[..i]),
        None => None,
    }
}

/// Posledni cast cesty.
pub fn file_name(p: &str) -> &str {
    p.rsplit('/').next().unwrap_or(p)
}

pub fn join(dir: &str, name: &str) -> String {
    if dir == "/" { alloc::format!("/{name}") } else { alloc::format!("{dir}/{name}") }
}

/// Presune cestu `p` (lezi v `from`) pod `to` po celych castech:
/// `rebase("/a/b", "/a", "/c")` = `/c/b`.
pub fn rebase(p: &str, from: &str, to: &str) -> String {
    let skip = from.split('/').filter(|s| !s.is_empty()).count();
    let mut out = String::from(to);
    for part in p.split('/').filter(|s| !s.is_empty()).skip(skip) {
        out = join(&out, part);
    }
    out
}

/// Je `p` rovno `prefix` nebo lezi uvnitr (po celych castech, bez ohledu
/// na velikost pismen)?
pub fn within(p: &str, prefix: &str) -> bool {
    let (p, prefix) = (key(p), key(prefix));
    if prefix == "/" {
        return true;
    }
    p == prefix || (p.starts_with(&prefix) && p.as_bytes().get(prefix.len()) == Some(&b'/'))
}

/// Pripona souboru bez tecky (`a.tar.gz` -> `gz`, `.bashrc` -> ``).
pub fn ext(name: &str) -> &str {
    match name.rfind('.') {
        Some(0) | None => "",
        Some(i) => &name[i + 1..],
    }
}

/// Shoda jmena se vzorem (`*`, `?`, `[abc]`, `[a-z]`, `[!a]`), bez ohledu
/// na velikost pismen.
pub fn glob_match(pat: &str, name: &str) -> bool {
    let p: Vec<char> = pat.to_lowercase().chars().collect();
    let n: Vec<char> = name.to_lowercase().chars().collect();
    fn go(p: &[char], n: &[char]) -> bool {
        match p.first() {
            None => n.is_empty(),
            Some('*') => (0..=n.len()).any(|i| go(&p[1..], &n[i..])),
            Some('?') => !n.is_empty() && go(&p[1..], &n[1..]),
            Some('[') => {
                let Some(close) = p.iter().position(|&c| c == ']') else {
                    return n.first() == Some(&'[') && go(&p[1..], &n[1..]);
                };
                let Some(&c) = n.first() else { return false };
                let set = &p[1..close];
                let (neg, set) = match set.first() {
                    Some('!') | Some('^') => (true, &set[1..]),
                    _ => (false, set),
                };
                let mut hit = false;
                let mut i = 0;
                while i < set.len() {
                    if i + 2 < set.len() && set[i + 1] == '-' {
                        if set[i] <= c && c <= set[i + 2] {
                            hit = true;
                        }
                        i += 3;
                    } else {
                        if set[i] == c {
                            hit = true;
                        }
                        i += 1;
                    }
                }
                hit != neg && go(&p[close + 1..], &n[1..])
            }
            Some(&c) => n.first() == Some(&c) && go(&p[1..], &n[1..]),
        }
    }
    go(&p, &n)
}

/// Absolutni normalizovana cesta `p` se jmeny tak, jak jsou ulozena ve FS
/// (FS nerozlisuje velikost pismen: `cd stazene` projde, ale cwd a vyzva
/// maji ukazat `Stazene`). `list` vrati jmena polozek slozky; slozka,
/// kterou nejde vypsat (jen pravo pruchodu), nebo jmeno, ktere v ni neni,
/// zustane od toho mista, jak bylo napsane. Shoda presna, jinak podle
/// [`key`] (diakritika se nesrovnava - jako ve FS).
pub fn stored(p: &str, mut list: impl FnMut(&str) -> Option<Vec<String>>) -> String {
    let mut out = String::from("/");
    let mut parts = p.split('/').filter(|s| !s.is_empty());
    for part in parts.by_ref() {
        let found = list(&out).and_then(|names| {
            if names.iter().any(|n| n == part) {
                return Some(String::from(part));
            }
            let k = key(part);
            names.into_iter().find(|n| key(n) == k)
        });
        match found {
            Some(name) => out = join(&out, &name),
            None => {
                out = join(&out, part);
                break;
            }
        }
    }
    for part in parts {
        out = join(&out, part);
    }
    out
}
