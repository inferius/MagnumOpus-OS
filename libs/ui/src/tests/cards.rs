//! Karty vyberu (`choice_cards`) a radek volby (`setting_row`): skupina
//! radio v pristupnosti, klik a sipky meni volbu, prepinac v radku volby
//! prepne klik kamkoli do radku.

use alloc::string::String;
use alloc::vec;

use guiproto::a11y::{Role, actions, state};
use guiproto::window::InputEvent;
use inputproto::code::*;

use crate::*;

#[derive(Clone, Debug, PartialEq)]
enum M {
    Pick(usize),
    Toggle(bool),
}

fn view(sel: usize, on: bool) -> Node<M> {
    column([
        choice_cards(vec![Card::new("Auto").swatch(0xFFFF_FFFF, 0xFF00_0000), Card::new("Světlý"), Card::new("Tmavý").desc("Tmavé barvy")], sel).on_pick(M::Pick),
        switch("Omezit pohyb", on).on_toggle(M::Toggle).setting_row("gauge", "Bez animací."),
    ])
}

fn ui(sel: usize, on: bool) -> Ui<M> {
    let mut u: Ui<M> = Ui::new(crate::Look::ui_fonts(), 520, 320);
    u.rebuild(String::new(), view(sel, on));
    u
}

#[test]
fn cards_are_radio_group_and_pick_by_click_and_keys() {
    let mut u = ui(0, false);
    let n = u.a11y();
    let radios: alloc::vec::Vec<_> = n.iter().filter(|x| x.role == Role::Radio).collect();
    assert_eq!(radios.iter().map(|x| x.name.as_str()).collect::<alloc::vec::Vec<_>>(), ["Auto", "Světlý", "Tmavý"]);
    assert!(radios[0].state & state::CHECKED != 0 && radios[1].state & state::CHECKED == 0);
    assert!(n.iter().any(|x| x.role == Role::Segmented && x.value == "Auto"));
    // Akce pristupnosti na karte.
    assert_eq!(u.a11y_action(radios[2].id, actions::ACTIVATE, "").msgs, vec![M::Pick(2)]);
    // Klik mysi na druhou kartu.
    let b = radios[1].bounds;
    let (x, y) = (b.x + b.w as i32 / 2, b.y + b.h as i32 / 2);
    let r = u.event(InputEvent::Button { code: BTN_LEFT, pressed: true, x, y }, 0);
    let r2 = u.event(InputEvent::Button { code: BTN_LEFT, pressed: false, x, y }, 0);
    assert!(r.msgs.contains(&M::Pick(1)) || r2.msgs.contains(&M::Pick(1)), "{:?} {:?}", r.msgs, r2.msgs);
    // Sipka vpravo s fokusem na kartach.
    let mut u = ui(0, false);
    let seg = u.a11y().into_iter().find(|x| x.role == Role::Segmented).unwrap();
    u.a11y_action(seg.id, actions::FOCUS, "");
    assert_eq!(u.event(InputEvent::Key { code: KEY_RIGHT, action: 1, ch: None }, 0).msgs, vec![M::Pick(1)]);
}

#[test]
fn setting_row_switch_toggles_from_whole_row() {
    let mut u = ui(0, false);
    let sw = u.a11y().into_iter().find(|x| x.role == Role::Switch).unwrap();
    assert_eq!(sw.name, "Omezit pohyb");
    // Klik na nazev (vlevo v radku) prepne.
    let b = sw.bounds;
    let (x, y) = (b.x + 60, b.y + b.h as i32 / 2);
    u.event(InputEvent::Button { code: BTN_LEFT, pressed: true, x, y }, 0);
    let r = u.event(InputEvent::Button { code: BTN_LEFT, pressed: false, x, y }, 0);
    assert_eq!(r.msgs, vec![M::Toggle(true)]);
    // Radek volby je vyssi nez bezny prepinac (dlazdice a odsazeni s4).
    let th = &u.look.theme;
    assert!(b.h >= th.size.control_h + 2 * th.space[4], "vyska radku {}", b.h);
}

/// Dlouhy popis radku volby se zalomi do sirky textu a radek roste (design
/// `.opt .h`); v uzkem okne vic radku nez v sirokem, zadne `...`.
#[test]
fn setting_row_description_wraps() {
    let desc = "Když zvolené zařízení chybí, hraje výchozí; volba se vrátí, až se zařízení připojí. Stejnou hlasitost mění lišta i klávesy médií.";
    let height = |w: u32, row_fn: bool| {
        let v: Node<M> = if row_fn {
            column([setting_row("audio-output", "Výstup", desc, button("Vybrat")).key("r")])
        } else {
            column([switch("Omezit pohyb", false).on_toggle(M::Toggle).setting_row("gauge", desc).key("r")])
        };
        let mut u: Ui<M> = Ui::new(crate::Look::ui_fonts(), w, 600);
        u.rebuild(String::new(), v);
        let n = u.a11y();
        let name = if row_fn { "Výstup" } else { "Omezit pohyb" };
        n.iter().find(|x| x.name == name).map(|x| x.bounds.h).unwrap()
    };
    let th = theme::Theme::builtin(theme::Mode::Light);
    let one = th.text.body_strong.line + th.text.caption.line;
    // Prepinac s popisem: cely radek je prvek.
    let (wide, narrow) = (height(1600, false), height(420, false));
    assert!(narrow > wide, "uzky {narrow} > siroky {wide}");
    assert!(narrow >= one + th.text.caption.line, "aspon dva radky popisu");
    // `setting_row(..)` s prvkem vpravo: stitek roste s popisem.
    let (wide, narrow) = (height(1600, true), height(420, true));
    assert!(narrow > wide, "radek s prvkem: uzky {narrow} > siroky {wide}");
}
