//! Testy aplikace Nastaveni (na hostiteli: `cargo test -p settingsview`).

use alloc::string::String;
use alloc::vec::Vec;

use guiproto::a11y::{Role, actions, state};
use settingsproto::{FromClient, FromService, Value};
use ui::App;

use crate::*;

fn sw() -> Tokens {
    Tokens::builtin()
}

fn app() -> Settings<TestBackend> {
    Settings::new(TestBackend::default(), sw())
}

/// Testovaci sluzba s klici a ukonem stranky Zarizeni (zvuk, klavesnice,
/// uloziste, jedno medium).
fn devices_backend() -> TestBackend {
    use settingsproto::{ActionInfo, ChoiceOpt, KeyInfo, Kind, Scope};
    let mut b = TestBackend::default();
    let key = |k: &str, label: &str, scope, writable, kind| KeyInfo { key: k.into(), label: label.into(), scope, writable, kind };
    let opts = |v: &[(&str, &str)]| Kind::Choice { options: v.iter().map(|(i, l)| ChoiceOpt::new(i, l)).collect() };
    let size = Kind::Int { min: 0, max: i64::MAX, step: 1 };
    b.keys.extend([
        key("audio.volume", "Hlavní hlasitost", Scope::User, true, Kind::Int { min: 0, max: 100, step: 1 }),
        key("audio.muted", "Ztlumit", Scope::User, true, Kind::Bool {}),
        key("audio.output", "Výstup", Scope::User, true, opts(&[("HDA Intel", "HDA Intel"), ("USB sluchátka", "USB sluchátka")])),
        key("audio.input", "Vstup", Scope::User, true, opts(&[("auto", "Automaticky"), ("HDA Intel", "HDA Intel")])),
        key("keyboard.layout", "Rozložení klávesnice", Scope::System, true, opts(&[("us", "Anglická (US)"), ("cz", "Česká (QWERTZ)")])),
        key("storage.system.total", "Systémový disk: velikost (B)", Scope::System, false, size.clone()),
        key("storage.system.free", "Systémový disk: volno (B)", Scope::System, false, size),
    ]);
    for (k, v) in [
        ("audio.volume", Value::Int { v: 60 }),
        ("audio.muted", Value::bool(false)),
        ("audio.output", Value::choice("HDA Intel")),
        ("audio.input", Value::choice("auto")),
        ("keyboard.layout", Value::choice("cz")),
        ("storage.system.total", Value::Int { v: 256_000_000_000 }),
        ("storage.system.free", Value::Int { v: 182_000_000_000 }),
    ] {
        b.values.insert(k.into(), v);
    }
    b.actions.push(ActionInfo {
        id: "media.eject".into(),
        label: "Odpojit médium".into(),
        targets: alloc::vec![ChoiceOpt::new("KINGSTON", "exFAT, volno 12,4 GB z 29,8 GB")],
    });
    b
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
    assert!(matches!(s.backend.sent[0], FromClient::Watch {}));
    assert!(matches!(s.backend.sent[1], FromClient::List { start: 0 }));
    assert_eq!(s.value("appearance.scheme"), Some(&Value::choice("auto")));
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
    assert!(s.backend.sent.iter().any(|r| matches!(r, FromClient::Set { key, value: Value::Choice { v } } if key == "appearance.scheme" && v == "dark")));
    assert_eq!(s.value("appearance.scheme"), Some(&Value::choice("dark")), "ulozena hodnota od sluzby");
    assert!(nodes(&u, Role::Radio).iter().any(|n| n.name == "Tmavý" && n.state & state::CHECKED != 0));
}

#[test]
fn accessibility_switches_and_external_changes() {
    let mut s = app();
    s.update(Msg::Page(1));
    let mut u = ui_for(&s);
    assert!(nodes(&u, Role::Label).iter().any(|n| n.name == "Čtečka obrazovky"), "radek z navrhu jako zatim neni");
    act(&mut s, &mut u, Role::Switch, "Omezit pohyb");
    assert_eq!(s.value("appearance.reduce_motion"), Some(&Value::bool(true)));
    // Zmena odjinud (lista, shell): udalost changed.
    let ev = FromService::Changed { key: "appearance.contrast".into(), value: Value::bool(true) };
    assert!(s.external(&ev.to_bytes().unwrap()));
    u.refresh(&s);
    assert!(nodes(&u, Role::Switch).iter().any(|n| n.name == "Vysoký kontrast" && n.state & state::CHECKED != 0));
}

#[test]
fn rejected_and_pending_changes() {
    let mut s = app();
    // Neznamy klic ani spatny druh se neposle.
    let before = s.backend.sent.len();
    s.update(Msg::Set("neni.klic".into(), Value::bool(true)));
    s.update(Msg::Set("appearance.contrast".into(), Value::Text { v: "ano".into() }));
    assert_eq!(s.backend.sent.len(), before);
    // Systemovy klic: ceka na potvrzeni, pak zamitnuti.
    s.backend.confirm = None;
    s.update(Msg::Set("appearance.system.scheme".into(), Value::choice("dark")));
    assert!(s.is_pending("appearance.system.scheme"));
    assert_eq!(s.status, "Čekám na potvrzení správcem…");
    for r in s.backend.release(false, "appearance.system.scheme", Value::choice("dark")) {
        s.reply(&r);
    }
    assert!(!s.is_pending("appearance.system.scheme"));
    assert!(s.status.contains("zamítnuta"), "{}", s.status);
    assert_eq!(s.value("appearance.system.scheme"), Some(&Value::choice("auto")), "beze zmeny");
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

/// Snimky stranek Vzhled, Pristupnost a Zarizeni (svetly, tmavy) do
/// `target/shots/nastaveni-*.png` (porovnani s design/nastaveni.html).
#[test]
fn shots_pages() {
    for (mode, mname) in [(theme::Mode::Light, "svetly"), (theme::Mode::Dark, "tmavy")] {
        for (page, pname) in [(0usize, "vzhled"), (1, "pristupnost"), (2, "zarizeni")] {
            let mut s = Settings::new(devices_backend(), sw());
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

/// Odpovedi v poradi: zmena uzivatelskeho klice za cekajicim systemovym
/// `set` dostane svou odpoved az po nem a model je nesplete.
#[test]
fn replies_pair_in_order_behind_pending_system_set() {
    let mut s = app();
    s.backend.confirm = None;
    s.update(Msg::Set("appearance.system.scheme".into(), Value::choice("dark")));
    s.update(Msg::Set("appearance.contrast".into(), Value::bool(true)));
    assert!(s.is_pending("appearance.system.scheme") && s.is_pending("appearance.contrast"));
    // Udalost mezi tim frontu nepouzije.
    s.reply(&FromService::Changed { key: "appearance.reduce_motion".into(), value: Value::bool(true) });
    for r in s.backend.release(true, "appearance.system.scheme", Value::choice("dark")) {
        s.reply(&r);
    }
    assert_eq!(s.value("appearance.system.scheme"), Some(&Value::choice("dark")));
    assert_eq!(s.value("appearance.contrast"), Some(&Value::bool(true)));
    assert_eq!(s.value("appearance.reduce_motion"), Some(&Value::bool(true)));
    assert!(!s.is_pending("appearance.contrast") && s.status.is_empty());
}

/// Seznam klicu po strankach (`more`): model si dalsi stranky vyzada.
#[test]
fn list_is_paged() {
    let mut b = TestBackend::default();
    b.page = 3;
    let s = Settings::new(b, sw());
    assert_eq!(s.keys.len(), 4);
    assert!(s.backend.sent.iter().any(|r| matches!(r, FromClient::List { start: 3 })));
    assert_eq!(s.value("appearance.system.scheme"), Some(&Value::choice("auto")));
}

/// Vetsi cile kliknuti (Pristupnost, sekce Ovladani): prepinac meni klic
/// sluzby, popis bere velikosti z tokenu.
#[test]
fn large_targets_row_sets_key() {
    let mut b = TestBackend::default();
    b.keys.push(settingsproto::KeyInfo {
        key: "appearance.large_targets".into(),
        label: "Větší cíle kliknutí".into(),
        scope: settingsproto::Scope::User,
        writable: true,
        kind: settingsproto::Kind::Bool {},
    });
    b.values.insert("appearance.large_targets".into(), Value::bool(false));
    let mut s = Settings::new(b, sw());
    s.update(Msg::Page(1));
    let mut u = ui_for(&s);
    let t = Tokens::builtin();
    let hint = alloc::format!("Nejmenší cíl {} px místo {} px.", t.hit_touch, t.hit_fine);
    assert!(u.a11y().iter().any(|n| n.name == hint || n.value == hint), "popis z tokenu: {:?}", u.a11y().iter().map(|n| (n.name.clone(), n.value.clone())).collect::<Vec<_>>());
    act(&mut s, &mut u, Role::Switch, "Větší cíle kliknutí");
    assert_eq!(s.value("appearance.large_targets"), Some(&Value::bool(true)));
    // Hledani najde stranku podle popisu klice.
    s.update(Msg::Search("cíle".into()));
    assert_eq!(s.pages(), alloc::vec![Page::Accessibility]);
}

/// Stranka Zarizeni: zvuk, klavesnice a uloziste z klicu a ukonu sluzby;
/// posuvnik a vyber meni klice, Odpojit vola ukon a medium zmizi.
#[test]
fn devices_page_sound_keyboard_storage() {
    let mut s = Settings::new(devices_backend(), sw());
    assert_eq!(s.pages(), alloc::vec![Page::Look, Page::Accessibility, Page::Devices]);
    s.update(Msg::Page(2));
    let mut u = ui_for(&s);
    let a = u.a11y();
    for name in ["Hlavní hlasitost", "Výstup", "Vstup", "Rozložení klávesnice", "Systémový disk", "KINGSTON"] {
        assert!(a.iter().any(|n| n.name == name), "{name}: {:?}", a.iter().map(|n| n.name.clone()).collect::<Vec<_>>());
    }
    assert!(a.iter().any(|n| n.name.contains("Volno 182 GB z 256 GB") || n.value.contains("Volno 182 GB z 256 GB")), "misto na disku");
    // Hlasitost a vystup jdou do sluzby, okno ukaze ulozenou hodnotu.
    s.update(Msg::Set("audio.volume".into(), Value::Int { v: 35 }));
    s.update(Msg::Set("audio.output".into(), Value::choice("USB sluchátka")));
    assert_eq!(s.value("audio.volume"), Some(&Value::Int { v: 35 }));
    assert_eq!(s.value("audio.output"), Some(&Value::choice("USB sluchátka")));
    // Odpojit: ukon sluzby, hlaska a medium zmizi ze seznamu.
    u.refresh(&s);
    act(&mut s, &mut u, Role::Button, "Odpojit");
    assert!(s.backend.sent.iter().any(|r| matches!(r, FromClient::Invoke { action, target } if action == "media.eject" && target == "KINGSTON")));
    assert!(s.status.contains("KINGSTON je odpojené"), "{}", s.status);
    u.refresh(&s);
    assert!(nodes(&u, Role::Label).iter().any(|n| n.name == "Žádné vyměnitelné médium."));
    // Neplatny cil se vubec neposle.
    let before = s.backend.sent.len();
    s.update(Msg::Invoke("media.eject".into(), "KINGSTON".into()));
    assert_eq!(s.backend.sent.len(), before);
}

/// Udalost `keys_changed` (pripojene zarizeni): klice i ukony se nactou
/// znovu a nahradi (zadne zdvojeni).
#[test]
fn keys_changed_reloads_keys_and_actions() {
    let mut s = Settings::new(devices_backend(), sw());
    let n = s.keys.len();
    s.backend.keys.retain(|k| k.key != "audio.input");
    s.reply(&FromService::KeysChanged {});
    assert_eq!(s.keys.len(), n - 1, "seznam nahrazen");
    assert!(s.info("audio.input").is_none());
    assert!(s.service_action("media.eject").is_some());
}
