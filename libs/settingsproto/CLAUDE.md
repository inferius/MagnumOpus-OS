# libs/settingsproto

Protokol služby nastavení (`docs/cs/nastaveni.md`): typované klíče (`KeyInfo`: rozsah uživatel/systém, zápis, druh `Bool`/`Int`/`Text`/`Choice`), požadavky `LIST`, `GET`, `SET`, `WATCH` a odpovědi `KEYS`, `VALUE`, `RESULT`, `CHANGED`. Služba je v initu (`user/init/src/settings/`), klienti aplikace Nastavení (`libs/settingsview`) a shell (`user/shsess`).

## Invarianty

- Protokol je malý a pravidelný (kandidát do IDL): nová operace jen s odsouhlasením, existující čísla se nemění.
- `Kind::accepts` je jediná kontrola hodnoty proti druhu; používá ji služba i klient.
- Neplatná zpráva = `INVALID_ARGS`, nikdy panika; texty nad limity (`MAX_*`) se odmítnou.

## Testy

- `cargo test -p settingsproto` (`src/tests.rs`).
