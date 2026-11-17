# libs/settingsproto

Protokol služby nastavení (`docs/cs/nastaveni.md`), psaný v IDL: `settingsproto.idl` (jazyk `docs/cs/idl.md`, rámování `legacy tagged`). Typované klíče (`KeyInfo`: rozsah uživatel/systém, zápis, druh `Kind`), hodnota `Value` (unie bool/int/text/choice), volání `list` (po stránkách), `get`, `set`, `watch`, `actions` a `invoke` (pevná tabulka úkonů služby s cíli z živého seznamu), události `changed` a `keys_changed`, chyby `SettingsError`. Služba je v initu (`user/init/src/settings/`), klienti aplikace Nastavení (`libs/settingsview`) a shell (`user/shsess`).

## Klíčové soubory

- `settingsproto.idl` - zdroj pravdy (zprávy, limity, chyby, komentáře proč).
- `src/idl.rs`, `src/idl_tests.rs`, `vectors/`, `../../fuzz/settingsproto/` - **vygenerované** (`cargo xtask idl`), ručně neupravovat; tabulka zpráv v `docs/cs/nastaveni.md` mezi značkami `idl:settingsproto` taky.
- `src/lib.rs` - jen ruční doplňky: `Kind::accepts`, `Failure` (kód `error_message` <-> vlastní/systémová chyba), `to_bytes`/`from_bytes` bez handlů, zkratky `Value::bool`/`choice`.

## Invarianty

- Změna protokolu = změna `.idl` + `cargo xtask idl` ve stejném commitu (`cargo xtask idl --check` hlídá shodu). Čísla operací a chyb se nemění; nová operace jen s odsouhlasením.
- Odpovědi v pořadí požadavků (klient páruje podle pořadí); služba drží pořadí i za systémovým `set`, který čeká na dialog.
- `Kind::accepts` je jediná kontrola hodnoty proti druhu; používá ji služba i klient. Limit textu je v bajtech (jako `str(max N)`).
- Největší zpráva se musí vejít do 64 KiB (generátor to hlídá): proto `list` po stránkách `MAX_PAGE`.
- Neplatná zpráva = `INVALID_ARGS`, neznámá operace `NOT_SUPPORTED`, nikdy panika.

## Testy

- `cargo test -p settingsproto` (`src/tests.rs` ruční část, `src/idl_tests.rs` vygenerované: zlaté vektory, smetí).
