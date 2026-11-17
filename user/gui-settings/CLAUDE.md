# user/gui-settings

Proces aplikace Nastavení (jedna instance, systémová aplikace). Logika je v `libs/settingsview`; tady jen kanály: okno, lístek, kanál služby nastavení od initu (`gui::launch_app`, `settings::connect`). Akce `settings.show` (parametr `page`) otevře stránku (tlačítka „Nastavení …“ v panelech lišty, `comp::launch::system_action`).

## Testy

- Logika `cargo test -p settingsview`; v QEMU `cargo xtask test --only gui`.
