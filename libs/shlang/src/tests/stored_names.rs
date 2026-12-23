//! Jmena cest tak, jak jsou ulozena ve FS: FS nerozlisuje velikost pismen,
//! ale pracovni slozka (vyzva, `pwd`) a doplnovani ukazuji ulozeny tvar.
//! Diakritika se nesrovnava (`stazene` neni `Stažené`).

use super::host::{TestHost, interp};
use crate::complete::{Ctx, complete};
use crate::sig::Builtins;
use crate::vfs::path;

fn host() -> TestHost {
    let mut h = TestHost::new();
    h.fs.put("/home/Stažené/Dokumenty/a.txt", b"");
    h.fs.put("/home/Stažené/x.txt", b"");
    h.fs.put("/Data/Fotky/b.jpg", b"");
    h
}

/// Radky po sobe nad `host()`; vrati cwd po poslednim.
fn cwd_after(lines: &[&str]) -> String {
    let mut h = host();
    let mut it = interp();
    for l in lines {
        let o = it.run_line(&mut h, l);
        if let Err(e) = &o.result {
            panic!("{l}: {}", e.report(l));
        }
    }
    it.cwd
}

#[test]
fn cd_with_other_case_shows_stored_name() {
    assert_eq!(cwd_after(&["cd stažené"]), "/home/Stažené");
    assert_eq!(cwd_after(&["cd STAŽENÉ"]), "/home/Stažené");
    // `pwd` (a tim vyzva) bere totez.
    let mut h = host();
    let mut it = interp();
    it.run_line(&mut h, "cd stažené").result.unwrap();
    it.run_line(&mut h, "pwd").result.unwrap();
    assert_eq!(h.out.last().map(|v| v.to_text()), Some("/home/Stažené".into()));
}

#[test]
fn cd_nested_dotdot_home_and_absolute_paths() {
    assert_eq!(cwd_after(&["cd stažené/dokumenty"]), "/home/Stažené/Dokumenty");
    assert_eq!(cwd_after(&["cd ~/stažené/DOKUMENTY"]), "/home/Stažené/Dokumenty");
    assert_eq!(cwd_after(&["cd stažené/dokumenty/../dokumenty"]), "/home/Stažené/Dokumenty");
    assert_eq!(cwd_after(&["cd /data/fotky"]), "/Data/Fotky");
    assert_eq!(cwd_after(&["cd stažené/dokumenty", "cd .."]), "/home/Stažené");
    // Historie slozek vraci ulozeny tvar.
    assert_eq!(cwd_after(&["cd /data/fotky", "cd ~", "cd -"]), "/Data/Fotky");
}

#[test]
fn cd_without_diacritics_does_not_match() {
    let mut h = host();
    let mut it = interp();
    let o = it.run_line(&mut h, "cd stazene");
    assert!(o.result.is_err());
    assert_eq!(it.cwd, "/home");
}

/// Slozka, kterou nejde vypsat, nebo neznamy zbytek: od toho mista cesta
/// zustane, jak byla napsana.
#[test]
fn stored_keeps_rest_when_listing_fails() {
    let list = |dir: &str| match dir {
        "/" => Some(vec!["Home".into()]),
        _ => None,
    };
    assert_eq!(path::stored("/home/alice/docs", list), "/Home/alice/docs");
    // Presna shoda ma prednost pred shodou bez velikosti pismen.
    let list = |_: &str| Some(vec!["A".into(), "a".into()]);
    assert_eq!(path::stored("/a", list), "/a");
    assert_eq!(path::stored("/", |_: &str| None), "/");
}

fn complete_in(line: &str) -> Vec<String> {
    let mut h = host();
    let mut ctx = Ctx { sigs: &Builtins, vars: vec![], fns: vec![], fs: &mut h.fs, cwd: "/home".into(), home: "/home".into() };
    let (_, c) = complete(line, line.len(), &mut ctx);
    c.into_iter().map(|c| c.text).collect()
}

#[test]
fn completion_ignores_case_and_uses_stored_name() {
    assert_eq!(complete_in("cd st"), vec!["Stažené/"]);
    assert_eq!(complete_in("cd STA"), vec!["Stažené/"]);
    assert_eq!(complete_in("cd Stažené/do"), vec!["Stažené/Dokumenty/"]);
    assert_eq!(complete_in("ls /data/fo"), vec!["/Data/Fotky/"]);
    assert_eq!(complete_in("cd stažené/do"), vec!["Stažené/Dokumenty/"]);
    assert_eq!(complete_in("ls ~/STAŽENÉ/"), vec!["~/Stažené/Dokumenty/", "~/Stažené/x.txt"]);
    // S `..` zustane napsana cast beze zmeny.
    assert_eq!(complete_in("cd stažené/../st"), vec!["stažené/../Stažené/"]);
    // Bez diakritiky se neshoduje.
    assert!(complete_in("cd staz").is_empty());
    assert!(complete_in("cd stazene").is_empty());
}
