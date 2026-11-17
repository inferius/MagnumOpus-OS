//! Testy aplikace Nastaveni (na hostiteli: `cargo test -p settingsview`).

use alloc::string::String;
use alloc::vec::Vec;

use guiproto::a11y::{Role, actions, state};
use settingsproto::{Reply, Request, Value};
use ui::App;

use crate::*;

fn sw() -> Swatches {
    let l = theme::Theme::builtin(theme::Mode::Light).color.bg;
    let d = theme::Theme::builtin(theme::Mode::Dark).color.bg;
    Swatches { light: l, dark: d }
}

fn app() -> Settings<TestBackend> {
    Settings::new(TestBackend::default(), sw())
}

fn ui_for(s: &Settings<TestBackend>) -> ui::Ui<Msg> {
    let mut u = ui::Ui::new(ui::Look::ui_fonts(), 900, 620);
    u.refresh(s);
    u
}

fn nodes(u: &ui::Ui<Msg>, role: Role) -> Vec<guiproto::a11y::Node> {
    u.a11y().into_iter().filter(|n| n.role == role).collect()
}

fn act(s: &mut Settings<TestBackend>, u: &mut ui::Ui<Msg>, role: Role, name: &str) {
    let n = nodes(u, role).into_iter().find(|n| n.name == name).unwrap_or_else(|| panic!("{role:?} {name}: {:?}", u.a11y().iter().map(|n| n.name.clone()).collect::<Vec<_>>()));
    let r = u.a11y_action(n.id, actions::ACTIVATE, "");
    for m in r.msgs {
        s.update(m);
    }
    u.refresh(s);
}

#[test]
fn loads_keys_and_values_from_service() {
    let s = app();
    // Odber zmen a seznam klicu hned na zacatku, hodnoty kazdeho klice.
    assert!(matches!(s.backend.sent[0], Request::Watch { .. }));
    assert!(matches!(s.backend.sent[1], Request::List { .. }));
    assert_eq!(s.value("appearance.scheme"), Some(&Value::Choice("auto".into())));
    assert_eq!(s.pages(), alloc::vec![Page::Look, Page::Accessibility]);
    let u = ui_for(&s);
    let cats: Vec<String> = nodes(&u, Role::Row).into_iter().map(|n| n.name).collect();
    assert_eq!(cats, ["Vzhled", "Přístupnost"]);
    // Karty motivu: vybrana podle hodnoty sluzby.
    let radios = nodes(&u, Role::Radio);
    assert_eq!(radios.iter().map(|n| n.name.as_str()).collect::<Vec<_>>(), ["Podle denní doby", "Světlý", "Tmavý"]);
    assert!(radios[0].state & state::CHECKED != 0);
}

#[test]
fn theme_card_sets_value_and_shows_stored_value() {
    let mut s = app();
    let mut u = ui_for(&s);
    act(&mut s, &mut u, Role::Radio, "Tmavý");
    assert!(s.backend.sent.iter().any(|r| matches!(r, Request::Set { key, value: Value::Choice(c), .. } if key == "appearance.scheme" && c == "dark")));
    assert_eq!(s.value("appearance.scheme"), Some(&Value::Choice("dark".into())), "ulozena hodnota od sluzby");
    assert!(nodes(&u, Role::Radio).iter().any(|n| n.name == "Tmavý" && n.state & state::CHECKED != 0));
}

#[test]
fn accessibility_switches_and_external_changes() {
    let mut s = app();
    s.update(Msg::Page(1));
    let mut u = ui_for(&s);
    assert!(nodes(&u, Role::Label).iter().any(|n| n.name == "Čtečka obrazovky"), "radek z navrhu jako zatim neni");
    act(&mut s, &mut u, Role::Switch, "Omezit pohyb");
    assert_eq!(s.value("appearance.reduce_motion"), Some(&Value::Bool(true)));
    // Zmena odjinud (lista, shell): udalost CHANGED.
    assert!(s.external(&Reply::Changed { key: "appearance.contrast".into(), value: Value::Bool(true) }.encode()));
    u.refresh(&s);
    assert!(nodes(&u, Role::Switch).iter().any(|n| n.name == "Vysoký kontrast" && n.state & state::CHECKED != 0));
}

#[test]
fn rejected_and_pending_changes() {
    let mut s = app();
    // Neznamy klic ani spatny druh se neposle.
    let before = s.backend.sent.len();
    s.update(Msg::Set("neni.klic".into(), Value::Bool(true)));
    s.update(Msg::Set("appearance.contrast".into(), Value::Text("ano".into())));
    assert_eq!(s.backend.sent.len(), before);
    // Systemovy klic: ceka na potvrzeni, pak zamitnuti.
    s.backend.confirm = None;
    s.update(Msg::Set("appearance.system.scheme".into(), Value::Choice("dark".into())));
    assert!(s.is_pending("appearance.system.scheme"));
    assert_eq!(s.status, "Čekám na potvrzení správcem…");
    let req = match s.backend.sent.last() {
        Some(Request::Set { req, .. }) => *req,
        _ => panic!(),
    };
    s.reply(&Reply::Result { req, result: Err(settingsproto::Error::AccessDenied) });
    assert!(!s.is_pending("appearance.system.scheme"));
    assert!(s.status.contains("zamítnuta"), "{}", s.status);
    assert_eq!(s.value("appearance.system.scheme"), Some(&Value::Choice("auto".into())), "beze zmeny");
}

#[test]
fn search_and_show_action() {
    let mut s = app();
    s.update(Msg::Search("kontrast".into()));
    assert_eq!(s.pages(), alloc::vec![Page::Accessibility]);
    s.update(Msg::Search("nic takoveho".into()));
    assert!(s.pages().is_empty());
    let args = alloc::vec![(String::from("page"), guiproto::action::Value::Text("a11y".into()))];
    assert!(s.action("settings.show", &args).is_ok());
    assert_eq!((s.page(), s.search.as_str()), (Page::Accessibility, ""));
    let bad = alloc::vec![(String::from("page"), guiproto::action::Value::Text("neni".into()))];
    assert!(s.action("settings.show", &bad).is_err());
}

/// Snimky stranek Vzhled a Pristupnost (svetly, tmavy) do
/// `target/shots/nastaveni-*.png` (porovnani s design/nastaveni.html).
#[test]
fn shots_pages() {
    for (mode, mname) in [(theme::Mode::Light, "svetly"), (theme::Mode::Dark, "tmavy")] {
        for (page, pname) in [(0usize, "vzhled"), (1, "pristupnost")] {
            let mut s = app();
            s.update(Msg::Page(page));
            let (w, h) = (900u32, 620u32);
            let mut u = ui::Ui::new(ui::Look::ui_fonts(), w, h);
            u.look.set_mode(mode);
            u.refresh(&s);
            let mut px = alloc::vec![0u32; (w * h) as usize];
            let mut c = gfx::Canvas::new(&mut px, w, h, w).unwrap();
            u.draw(&mut c, 0);
            drop(c);
            // Posouvane oblasti jsou vlastni vrstvy: slozit je do snimku.
            for a in u.scroll_areas() {
                let (aw, ah) = (a.rect.w.max(1), a.content_h.max(1));
                let mut sub = alloc::vec![0u32; (aw * ah) as usize];
                let mut sc = gfx::Canvas::new(&mut sub, aw, ah, aw).unwrap();
                sc.fill(gfx::Rect::new(0, 0, aw, ah), u.look.theme.color.surface);
                u.draw(&mut sc, a.index + 1);
                for y in 0..a.rect.h.min(ah) {
                    let sy = y as i32 + a.offset;
                    let dy = a.rect.y + y as i32;
                    if sy < 0 || sy >= ah as i32 || dy < 0 || dy >= h as i32 {
                        continue;
                    }
                    for x in 0..aw {
                        let dx = a.rect.x + x as i32;
                        if dx >= 0 && dx < w as i32 {
                            px[(dy as u32 * w + dx as u32) as usize] = sub[(sy as u32 * aw + x) as usize];
                        }
                    }
                }
            }
            let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/shots");
            let _ = std::fs::create_dir_all(&dir);
            let _ = std::fs::write(dir.join(alloc::format!("nastaveni-{pname}-{mname}.png")), gfx::png::encode(&px, w, h, w));
        }
    }
}
