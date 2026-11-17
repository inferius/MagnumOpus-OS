//! Aplikace Nastaveni od konce do konce (sada `gui`): okno nad sluzbou
//! nastaveni v initu, zmena motivu kartou, ucinek v kompozitoru (okno se
//! prekresli tmave) i v ulozene volbe, zmena odjinud (jiny klient sluzby,
//! jako shell) se v okne ukaze; nakonec vse zpet (stav po sade beze zmeny).

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use core::time::Duration;

use guiproto::a11y::{Role, actions, state};
use guiproto::control::InspectRequest;
use libos::spawn::StartHandle;
use libos::{Startup, time};
use theme::{Mode, Scheme, Theme};

use super::gui::{ask, node, pixel, settle, wait_tree, wait_window, with};
use super::{TestResult, fail};
use crate::check;

/// Testovaci uzivatel a relace (jen pro tento test).
const UID: u64 = 1_000_321;
const SESSION: u64 = 0x5e_7701;

pub fn settings_app(startup: &Startup) -> TestResult {
    with(|s| {
        *crate::gui::TEST_COMPD.lock() = Some(s.gui.shared.clone());
        // Relace v kompozitoru: plati volba vzhledu uzivatele UID.
        let open = format!("session open {SESSION} {UID} nastaveni");
        s.gui.command(open.as_bytes(), Vec::new()).map_err(|e| fail("session open", e))?;
        let before = s.gui.apps.len();
        let r = (|| -> TestResult {
            let ch = crate::settings::connect_test(SESSION, UID).map_err(|e| fail("kanal nastaveni", e))?;
            s.gui.launch_extra(startup, "gui-settings", alloc::vec![StartHandle::user(ch.into_handle())]).map_err(|e| fail("spusteni gui-settings", e))?;
            let w = wait_window(&s.inspect, "org.magnumopus.settings")?;
            // Sluzbu v testu obsluhuje test (smycka supervisoru nebezi).
            let pump = || crate::settings::poll();
            let t = wait_tree(&s.inspect, w.id, "karty motivu", |t| {
                pump();
                t.iter().any(|n| n.role == Role::Radio && n.name == "Tmavý")
            })?;
            check!(t.iter().any(|n| n.role == Role::Row && n.name == "Vzhled"), "kategorie Vzhled");
            // Karta Tmavy: sluzba ulozi volbu uzivatele a kompozitor
            // prekresli okno tmave.
            let dark = node(&t, Role::Radio, "Tmavý")?;
            ask(&s.inspect, InspectRequest::Act { window: w.id, node: dark.id, action: actions::ACTIVATE, value: String::new() })?;
            wait_tree(&s.inspect, w.id, "tmava karta vybrana (hodnota sluzby)", |t| {
                pump();
                t.iter().any(|n| n.role == Role::Radio && n.name == "Tmavý" && n.state & state::CHECKED != 0)
            })?;
            check!(crate::appearance::user(UID).scheme == Scheme::Dark, "ulozena volba uzivatele");
            let bg = Theme::builtin(Mode::Dark).color.surface;
            let (x, y) = (w.rect.x + w.rect.w as i32 - 6, w.rect.y + w.rect.h as i32 - 6);
            let end = time::deadline_after(Duration::from_secs(15));
            loop {
                pump();
                if pixel(&s.inspect, x, y)? == bg {
                    break;
                }
                check!(time::now() < end, "okno Nastaveni se neprekreslilo tmave");
                time::sleep(Duration::from_millis(50));
            }
            // Zmena odjinud (jiny klient sluzby, jako shell `theme light`):
            // okno ji ukaze (odber zmen).
            let other = crate::settings::connect_test(SESSION, UID).map_err(|e| fail("druhy klient", e))?;
            let set = settingsproto::FromClient::Set { key: String::from("appearance.scheme"), value: settingsproto::Value::choice("light") };
            other.write(&set.to_bytes().map_err(|e| fail("kodovani", e))?, Vec::new()).map_err(|e| fail("zapis", e))?;
            wait_tree(&s.inspect, w.id, "zmena z listy v okne", |t| {
                pump();
                t.iter().any(|n| n.role == Role::Radio && n.name == "Světlý" && n.state & state::CHECKED != 0)
            })?;
            // Druhy klient dostal ulozenou hodnotu (odpoved v poradi).
            let m = other.read(Some(time::deadline_after(Duration::from_secs(5)))).map_err(|e| fail("odpoved druhemu klientovi", e))?;
            let r = settingsproto::FromService::from_bytes(&m.data).map_err(|e| fail("odpoved", e))?;
            check!(r == settingsproto::FromService::Stored { value: settingsproto::Value::choice("light") }, "odpoved na set: {r:?}");
            // Vetsi cile kliknuti (Pristupnost): kompozitor posle oknum novy
            // nejmensi cil a radky seznamu kategorii se zvetsi.
            let size = Theme::builtin(Mode::Light).size;
            let t = wait_tree(&s.inspect, w.id, "kategorie", |t| t.iter().any(|n| n.role == Role::Row && n.name == "Přístupnost"))?;
            let row_h = |t: &[guiproto::a11y::Node]| t.iter().find(|n| n.role == Role::Row && n.name == "Vzhled").map_or(0, |n| n.bounds.h);
            let h0 = row_h(&t);
            check!(h0 > 0 && h0 < size.hit_min_touch, "radek kategorie pred zmenou: {h0}");
            let a11y = node(&t, Role::Row, "Přístupnost")?;
            ask(&s.inspect, InspectRequest::Act { window: w.id, node: a11y.id, action: actions::ACTIVATE, value: String::new() })?;
            let t = wait_tree(&s.inspect, w.id, "prepinac Vetsi cile", |t| {
                pump();
                t.iter().any(|n| n.role == Role::Switch && n.name == "Větší cíle kliknutí")
            })?;
            let sw = node(&t, Role::Switch, "Větší cíle kliknutí")?;
            ask(&s.inspect, InspectRequest::Act { window: w.id, node: sw.id, action: actions::ACTIVATE, value: String::new() })?;
            wait_tree(&s.inspect, w.id, "vetsi radky po zmene", |t| {
                pump();
                row_h(t) >= size.hit_min_touch
            })?;
            check!(crate::appearance::user(UID).large_targets, "ulozena volba vetsich cilu");
            settle(&s.inspect)?;
            Ok(())
        })();
        // Zpet: okno, volba uzivatele, relace v kompozitoru.
        for a in s.gui.apps.drain(before..) {
            let _ = a.process.kill();
            let _ = a.process.wait_exit(Some(time::deadline_after(Duration::from_secs(5))));
        }
        crate::settings::close_session(SESSION);
        let _ = crate::appearance::remove_user(UID);
        let _ = s.gui.command(format!("session close {SESSION}").as_bytes(), Vec::new());
        *crate::gui::TEST_COMPD.lock() = None;
        r
    })
}
