//! gui-settings: aplikace Nastaveni (model a rozhrani `libs/settingsview`,
//! testuje se na hostiteli).
//!
//! Startovni zprava (kind USER): 1. kanal okna ke kompozitoru, 2. listek
//! k supervisoru (obnova okna po padu kompozitoru), 3. kanal sluzby
//! nastaveni v initu (relace uzivatele; bez nej okno rekne, ze sluzba
//! neni).

#![no_std]
#![no_main]

extern crate alloc;

use guiproto::window::Mode;
use libos::{Channel, Startup, println};
use settingsview::{ChannelBackend, Settings, Swatches};

libos::entry!(main);

fn main(startup: Startup) -> i64 {
    let mut handles = startup.handles.into_iter();
    let Some(link) = ui::client::Link::from_handles(&mut handles) else {
        println!("gui-settings: chybi kanal okna");
        return 1;
    };
    let Some(service) = handles.next().map(Channel::from_handle) else {
        println!("gui-settings: chybi kanal sluzby nastaveni");
        return 3;
    };
    // Zapis pres druhy handle stejneho kanalu (cteni zustane run_with).
    let writer = match service.handle().duplicate(None) {
        Ok(d) => Channel::from_handle(d),
        Err(e) => {
            println!("gui-settings: kanal sluzby: {e}");
            return 3;
        }
    };
    let backend = ChannelBackend::new(move |data| {
        let _ = writer.write(&data, alloc::vec::Vec::new());
    });
    // Nahled motivu: pozadi svetleho a tmaveho rezimu z tokenu.
    let sw = Swatches { light: theme::Theme::builtin(theme::Mode::Light).color.bg, dark: theme::Theme::builtin(theme::Mode::Dark).color.bg };
    let app = Settings::new(backend, sw);
    match ui::client::run_with(link, app, Mode::Standard, 900, 620, Some(service)) {
        Ok(()) => 0,
        Err(e) => {
            println!("gui-settings: {e}");
            2
        }
    }
}
