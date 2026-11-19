# libs/term

Chytrý terminál (milník 6b), `no_std` + `alloc`. Moduly: `proto` (nativní protokol okno <-> služba relací: typované hodnoty, tabulky se schématem, odkazy, průběh, výzvy, bloky výstupu; žádné escape sekvence), `session` (služba relací), `broker` (prostředník `termd`), `ctl` (řídicí zprávy termd <-> relace, registr relací), `vt` (adaptér na VT100 pro sériovou linku a převzaté programy), `screen` (textová obrazovka a vlastní písmo do framebufferu, záchranná konzole), `theme` + `render` (motiv terminálu, `theme.toml`, ANSI), `perm` (oprávnění programů z manifestu na cesty relace fsd), `select` (výběr textu myší v mřížce okna GUI), `ui/` (okno terminálu; vložení a klik do řádku `ui/pointer.rs`, nabídka doplňování kreslená oknem `ui/menu.rs`), `tasks`, `taskboard`, `activity`, `program` (program ze shellu přes službu exec initu: `Env::exec_start`, `Running`; obsluhu dělá vlákno řádku v `fg.rs`: výstup po řádcích, stdin z roury nebo výzvy po 300 ms nebo hned skrytě, když program vypne ECHO přes `ttyproto`; systémová výzva služby účtů se štítkem `program::SYSTEM_LABEL`, Ctrl+C). Výzva, kterou okno už má a která zmizí bez jeho odpovědi (program skončil), se oknu zruší zprávou `PromptClosed` (`session/line.rs`, `LineState::shown`); program s oknem (`Running::window`, `launched::WINDOW`) výzvu vstupu nedostane. Výzvy `Ask`/`Prompt` mají pole `label` (odznak zdroje, okno i VT ho kreslí odlišně; program ho výstupem nenapodobí). Surový terminál: `emu/` (emulátor xterm nad `vte`: mřížka se špinavými řádky, alternativní obrazovka, oblasti posunu, myš SGR 1006, `take_changes`, `ansi` = celá obrazovka jako sekvence), `vtwire` (kódování úseků buněk, kláves, myši), `session/vt.rs` (velikost a schopnosti okna z `Hello`, vstup okna pro řádek v popředí), `ui/vtview.rs` (mřížka v okně, `row_text` pro čtečku). Interpret je v `libs/shlang`, ne tady. Popis: `docs/cs/navrh-shell.md`, `docs/cs/prikazy-shellu.md`.

## Invarianty

- Relace a její běžící příkazy patří službě (proces `user/shsess`), ne oknu: po zavření okna běží dál a jde se k nim vrátit. Relace přežijí i pád `termd` (registr relací, `Adopt` novým termd).
- Okno ani termd interpret neobsahují; termd jen směruje zprávy.
- Prostřednictvím `perm` dostane program jen cesty povolené manifestem (capability, ne identita).
- Protokol je nativní a typovaný; escape sekvence jen v adaptéru `vt`.
- Dotaz na text (`ServerMsg::Ask`, odpověď `ClientMsg::Text`, `Host::ask`): `secret = true` okno maskuje a do výpisu bloku jde jen `***` (heslo v průvodci `install`). Řádek ve vlákně jde přes `fg.rs` (`LinePrompt.text`, `Answer::Text`, `answer_of`); `ClientMsg::Text` má tag 14.
- Nabídka doplňování: položky a výběr drží vždy `App::menu`. Okno GUI nastaví `float_menu` (snímek pak nabídku nekreslí) a kreslí ji komponentou `ui::complete` (`user/gui-term/src/compl.rs`); výběr, přijetí a zavření hlásí `menu_select` / `menu_accept` / `menu_close`, kotvu dá `menu_col` (`input_col`). Konzole kreslí nabídku řádky jako dřív.
- Pilulka složky v okně GUI (`ui/pill.rs`): šířku i posun řádku vstupu počítá jen `pill::cwd_pill` ze jména změřeného písmem, kterým se kreslí; text začíná `s3` za pilulkou (ne na buňce za výzvou). `gui-term` ji volá pro kreslení i rozvržení (`rows::cwd_pill`, `Grid::set_indent`). Test `tests_pill.rs` (skutečné písmo UI).
- Výzva: `App::cwd_lead` = buňky před složkou, do kterých okno GUI kreslí ikonu a okraj pilulky (počítá je z tokenů, `Look::cwd_lead`); konzole `0`. `input_col` i `Role::Input` s nimi počítají. Složku zkracuje `short_path` zprostředka po celých složkách.
- Instalátor přes `Env::installer_send` / `installer_recv` (krátké čekání): řádek ve vlákně volá hlavní vlákno opakovaně, to mezi voláními obsluhuje okno.
- Surový terminál (`fg.rs` `drive`): výstup programu jde vždy i do emulátoru; blok se přepne (`VtStart`), když program vypne `ICANON`, zapne alternativní obrazovku nebo to chce manifest (`Running::vt_forced`), a vrátí (`VtEnd`), když obojí skončí. Okno GUI dostane jen změněné úseky (`VtCells`, nejvýš ~1000 buněk na zprávu), okno VT (`Hello` s `hello::VT_RAW`, sshd) bajty programu (`VtRaw`); třídí `session/line.rs` `pump_one`. Klávesy kóduje relace podle režimu programu (`emu::input`), Ctrl+C s `ISIG` ukončí program, bez něj je to bajt 0x03. Nad `OUTBOX_HIGH` zpráv ve frontě vlákno nečte výstup programu (zpětný tlak).

## Testy

- `cargo test -p term` (`tests*.rs`, `tests_ui.rs`, `tests_broker.rs`, `tests_contrast.rs`, `tests_vt.rs` surový terminál s falešným programem, `emu/tests.rs`, ...). QEMU surového terminálu: `--only ucty` (`std-exec tui`, `std-exec-vt`), `--only ssh` (interaktivní ssh, měření). QEMU: `cargo xtask test --only shell,ulohy` (relace a shell), `--only gui` (okno terminálu).

## Pasti

- `ui/mod.rs` má ~1420 řádků (těsně pod limitem ~1500): nové věci jen do podmodulů (surový terminál je v `ui/vtview.rs`).
- Změna `proto` zasahuje `user/termd`, `user/shsess`, `user/gui-term` a `libs/shlang` hostitele; ověř všechny.
