# user/updated

Služba aktualizací systému do slotů A/B na ESP (`docs/cs/aktualizace.md`). Spouští ji init (`user/init/src/update.rs`), když jsou aktualizace zapnuté v `/system/config/aktualizace.toml`, nebo při zkušebním startu (jen potvrzení). Formát manifestu, podpis a stav slotů jsou v `libs/updateproto`.

## Klíčové soubory

- `src/main.rs` - start (handly: pohled `block-bootesp` na ESP, ze které se startovalo; relace FS jen `/system/update` = `/stav`, uživatel 904; kanál `grants`; volitelně síť jen TCP na server), smyčka požadavků `updateproto::control` (`status`, `check`, `install`, `rollback-info`, `rollback`, `confirm`, `server`).
- `src/esp.rs` - ESP přes `libs/fatw`: stav slotů (přepis na místě do starší kopie), soubory slotu, manifest ve slotu.
- `src/net.rs` - HTTP bez TLS (vlastní `httpc::Connector`), stažení proudem rovnou na ESP s SHA-256 (`fatw::Volume::begin_stream`).

## Invarianty

- Nic se nezapisuje před ověřeným podpisem (`check`) a grantem úkonu správy `SYSTEM_UPDATE` (`install`, `rollback`; parametry = verze, štítek, velikost, SHA-256 manifestu přesně jako u initu).
- Zapisuje se jen neaktivní slot; běžící slot ani zavaděč nikdy. Zkoušený slot přepne až zavaděč po restartu.
- Soubory stavu se jen přepisují na místě (`overwrite_in_place`); chybějící = aktualizace odmítnuta (staré rozložení, přeinstalace).
- Žádný soubor se nedrží celý v paměti (stažení i ověření zpět po úsecích); limit paměti v manifestu 24 MiB.

## Testy

- Host testy logiky: `cargo test -p updateproto`, `cargo test -p fatw`. V QEMU: `cargo xtask test --only aktualizace` (6 startů nad diskem se sloty).

## Pasti

- `virtio-blk` pohled `block-bootesp` nenabízí (jeden kanál od devmgr): na virtio spouštěcím disku `updated` ESP nemá a každý požadavek na ESP vrátí srozumitelnou chybu (`Svc::esp`, ověřuje start 7 testu); starty 1-6 testu jsou z NVMe.
