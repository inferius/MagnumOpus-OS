# libs/updateproto

Aktualizace systému přes síť do slotů A/B na ESP (`docs/cs/aktualizace.md`): stav slotů (`state`, dvě kopie po 512 B, CRC32, rozhodnutí zavaděče), podepsaný manifest (`manifest`, Ed25519, SHA-256 souborů, kontroly před stažením), seznam veřejných klíčů (`keys`, soubor `update-keys` v initfs). Vlastní omezený parser podmnožiny TOML (`text.rs`), ne `libs/conf`.

## Invarianty

- Manifest, podpis, seznam klíčů i stav slotů jsou vstup zvenku (síť, ESP): žádný `unwrap`, žádná indexace nad daty, pevné limity (`limits`), neznámý klíč nebo nečekaný tvar = chyba, nikdy panika. Fuzz cíle `fuzz/` (manifest, stav) to hlídají.
- Podepisují se přesné bajty manifestu s prefixem `DOMAIN`; nic se před ověřením znovu neserializuje. Ověřuje se klíči běžícího systému.
- Pokus o start nové verze se spotřebuje v `state::decide` (zavaděč zapíše `Boot::write` **před** skokem do jádra).
- Modul `state` nemá závislosti a `#![no_std]`: zavaděč bere crate s `default-features = false` (bez kryptografie). Podpis (`sign`) jen pro xtask (feature `sign`).
- Formát stavu (512 B, text, `crc` na konci) se nesmí měnit bez úpravy zavaděče a instalátoru; soubory stavu se za běhu jen přepisují na místě (velikost a cluster stejné).

## Testy

- `cargo test -p updateproto` (stav, rozhodnutí zavaděče, manifest, podpis, klíče, limity).
- Fuzz (WSL): `cd libs/updateproto/fuzz && cargo +nightly fuzz run manifest` (a `state`).
