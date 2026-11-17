//! Stranka Zarizeni (design/nastaveni.html#dev): zvuk (volba uzivatele),
//! klavesnice (cely pocitac, ukon spravy) a uloziste (misto, odpojeni
//! media pres ukon sluzby `media.eject`). Sekce se ukaze jen s klici nebo
//! ukonem od sluzby.

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

use settingsproto::{Kind, Value};
use ui::{Node, button, column, label, progress, row, select, setting_row, slider};

use crate::page::{h2, h3, note};
use crate::{Backend, Msg, Settings};

pub const VOLUME: &str = "audio.volume";
pub const MUTED: &str = "audio.muted";
pub const OUTPUT: &str = "audio.output";
pub const INPUT: &str = "audio.input";
pub const LAYOUT: &str = "keyboard.layout";
pub const TOTAL: &str = "storage.system.total";
pub const FREE: &str = "storage.system.free";
pub const EJECT: &str = "media.eject";

/// Klice stranky (dostupnost, hledani).
pub const KEYS: &[&str] = &[VOLUME, MUTED, OUTPUT, INPUT, LAYOUT, TOTAL, FREE];

/// Velikost pro cloveka (`12,4 GB`), stejne jako sluzba.
pub fn size(bytes: u64) -> String {
    let gb = bytes as f64 / 1e9;
    if gb >= 10.0 {
        format!("{:.0} GB", gb)
    } else if gb >= 1.0 {
        format!("{:.1} GB", gb).replace('.', ",")
    } else {
        format!("{} MB", bytes / 1_000_000)
    }
}

fn int<B: Backend>(s: &Settings<B>, key: &str) -> Option<i64> {
    match s.value(key) {
        Some(Value::Int { v }) => Some(*v),
        _ => None,
    }
}

/// Vyber z moznosti klice `key` (Choice); `None` = klic neni.
fn choice_select<B: Backend>(s: &Settings<B>, key: &'static str) -> Option<Node<Msg>> {
    let info = s.info(key)?;
    let Kind::Choice { options } = &info.kind else { return None };
    let ids: Vec<String> = options.iter().map(|o| o.id.clone()).collect();
    let sel = match s.value(key) {
        Some(Value::Choice { v }) => ids.iter().position(|i| i == v).unwrap_or(0),
        _ => 0,
    };
    Some(
        select(options.iter().map(|o| o.label.clone()), sel)
            .on_pick(move |k| Msg::Set(String::from(key), Value::Choice { v: ids.get(k).cloned().unwrap_or_default() }))
            .disabled(s.value(key).is_none() || !info.writable || s.is_pending(key))
            .key(key),
    )
}

fn sound<B: Backend>(s: &Settings<B>, v: &mut Vec<Node<Msg>>) {
    if s.info(VOLUME).is_none() {
        return;
    }
    v.push(h3("Zvuk"));
    let vol = int(s, VOLUME).unwrap_or(0).clamp(0, 100) as i32;
    let muted = matches!(s.value(MUTED), Some(Value::Bool { v: true }));
    let mut ctl: Vec<Node<Msg>> = Vec::new();
    if s.info(MUTED).is_some() {
        let (icon, tip) = if muted { ("volume-off", "Zrušit ztlumení") } else { ("volume", "Ztlumit") };
        ctl.push(button("").icon(icon).ghost().tooltip(tip).on_click(Msg::Set(String::from(MUTED), Value::bool(!muted))).key("ztlumit"));
    }
    // Posuvnik se pri cekani na odpoved nezakazuje (tah posila zmeny
    // prubezne; sluzba vraci ulozenou hodnotu).
    ctl.push(slider(vol, 0, 100).on_value(|p| Msg::Set(String::from(VOLUME), Value::Int { v: p as i64 })).disabled(s.value(VOLUME).is_none()).key(VOLUME));
    ctl.push(label(&format!("{vol} %")).lines(1));
    v.push(setting_row(
        if muted { "volume-off" } else { "volume" },
        "Hlavní hlasitost",
        "Ukládá se k tvému účtu a po přihlášení se obnoví. Stejnou hlasitost mění lišta i klávesy médií.",
        row(ctl),
    ));
    if let Some(sel) = choice_select(s, OUTPUT) {
        v.push(setting_row("audio-output", "Výstup", "Když zvolené zařízení chybí, hraje výchozí; volba se vrátí, až se zařízení připojí.", sel));
    }
    if let Some(sel) = choice_select(s, INPUT) {
        v.push(setting_row("mic", "Vstup", "Mikrofon pro aplikace, kterým jsi ho povolil.", sel));
    }
}

fn keyboard<B: Backend>(s: &Settings<B>, v: &mut Vec<Node<Msg>>) {
    let Some(sel) = choice_select(s, LAYOUT) else { return };
    v.push(h3("Klávesnice"));
    v.push(setting_row(
        "keyboard-layout",
        "Rozložení klávesnice",
        "Platí pro celý počítač, změnu potvrdí správce. Další rozložení přepíná levý Alt + levý Shift.",
        sel,
    ));
}

fn storage<B: Backend>(s: &Settings<B>, v: &mut Vec<Node<Msg>>) {
    let space = int(s, TOTAL).zip(int(s, FREE)).filter(|(t, _)| *t > 0);
    let eject = s.service_action(EJECT);
    if space.is_none() && eject.is_none() {
        return;
    }
    v.push(h3("Úložiště"));
    if let Some((total, free)) = space {
        let used = ((total - free.min(total)) * 100 / total) as u32;
        v.push(setting_row(
            "ssd",
            "Systémový disk",
            &format!("Volno {} z {}", size(free as u64), size(total as u64)),
            row([progress(used).key("misto"), label(&format!("{used} % obsazeno")).lines(1)]),
        ));
    }
    let Some(a) = eject else { return };
    if a.targets.is_empty() {
        v.push(note("Žádné vyměnitelné médium."));
    }
    for t in &a.targets {
        let busy = s.is_invoking(EJECT, &t.id);
        let msg = Msg::Invoke(String::from(EJECT), t.id.clone());
        v.push(setting_row("flash-drive", &t.id, &t.label, button("Odpojit").icon("eject").on_click(msg).disabled(busy)));
    }
}

pub(crate) fn view<B: Backend>(s: &Settings<B>) -> Node<Msg> {
    let mut v: Vec<Node<Msg>> = alloc::vec![h2("Zařízení")];
    sound(s, &mut v);
    keyboard(s, &mut v);
    storage(s, &mut v);
    column(v)
}
