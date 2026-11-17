# libs/settingsview

Aplikace Nastavení (`user/gui-settings`): model (`Settings`) a rozhraní nad `libs/ui`, stránky v `page.rs` (Vzhled, Přístupnost) a `devices.rs` (Zařízení: zvuk, klávesnice, úložiště s Odpojit přes úkon `media.eject`), testovací služba `TestBackend`. Na `keys_changed` model načte klíče (`list` od 0 nahradí seznam) i úkony znovu. Popis `docs/cs/nastaveni.md`, návrh `design/nastaveni.html`.

## Invarianty

- Hodnoty jen ze služby nastavení (`get`, uložená hodnota z `set`, událost `changed`); žádná vlastní kopie pravdy, žádný přístup k souborům ani shellu.
- Stránka se ukáže jen s klíči od služby; volba bez služby se nezobrazí (výjimka: řádek z návrhu, který by uživatel hledal, jako „Zatím není“).
- Kategorie a stránky z návrhu (`Page`), nové stránky jen podle `design/nastaveni.html`; volby navíc nepřidávat.

## Testy

- `cargo test -p settingsview` (`src/tests.rs`, snímky `target/shots/nastaveni-*.png`); v QEMU `cargo xtask test --only gui` (test `Nastaveni: motiv pres sluzbu nastaveni ...`).

## Pasti

- Obsah stránky je v posuvné oblasti (vlastní vrstva): snímek na hostiteli ji skládá zvlášť (`shots_pages`).
- Odpovědi služby chodí v pořadí požadavků (`legacy tagged`, bez čísel požadavků): model páruje přes frontu `inflight` (`Expect`); každý odeslaný požadavek do ní musí, událost `changed` ji nepoužívá. `TestBackend` drží odpovědi za čekajícím systémovým `set` (`held`, `release`) jako služba v initu.
