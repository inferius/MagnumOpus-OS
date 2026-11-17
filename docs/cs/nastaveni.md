# Nastavení: služba nastavení a aplikace Nastavení

Aplikace **Nastavení** (`user/gui-settings`, model a rozhraní
`libs/settingsview`) mění to, co systém skutečně umí. Hodnoty čte a mění
jen přes **službu nastavení** v initu (`user/init/src/settings/`, protokol
`libs/settingsproto`), kterou používá i shell. Nikdy nesahá na soubory
v `/system` ani nevolá shell.

Vlastnická stránka pro: protokol `settingsproto`, službu nastavení v initu,
aplikaci Nastavení. Vzhled stránek je v [Vzhled](vzhled.md), komponenty
karty výběru a řádek volby v [Komponenty](komponenty.md), úkon správy
`ELEVATE` v [Účty](ucty.md#správa-počítače).

## Přehled

<svg viewBox="0 0 760 250" xmlns="http://www.w3.org/2000/svg" role="img" aria-label="Cesta nastaveni">
<defs><marker id="sn1" viewBox="0 0 10 10" refX="9" refY="5" markerWidth="7" markerHeight="7" orient="auto"><path class="arrow" d="M0,0 L10,5 L0,10 z"/></marker></defs>
<rect class="box" x="10" y="20" width="200" height="70" rx="6"/><text class="t b" x="110" y="45" text-anchor="middle">aplikace Nastavení</text><text class="m" x="110" y="64" text-anchor="middle">kanál relace od initu</text>
<rect class="box" x="10" y="110" width="200" height="70" rx="6"/><text class="t b" x="110" y="135" text-anchor="middle">shell (theme, ...)</text><text class="m" x="110" y="154" text-anchor="middle">kanál přes powerproto Settings</text>
<path class="ln" d="M210 55 L288 85" marker-end="url(#sn1)"/><path class="ln" d="M210 145 L288 115" marker-end="url(#sn1)"/>
<text class="m" x="222" y="72">LIST GET SET WATCH</text>
<rect class="acc" x="290" y="60" width="200" height="80" rx="6"/><text class="t b" x="390" y="85" text-anchor="middle">init: služba nastavení</text><text class="m" x="390" y="104" text-anchor="middle">klíče, oprávnění po klíči,</text><text class="m" x="390" y="120" text-anchor="middle">ELEVATE pro systémové</text>
<path class="ln" d="M490 100 L568 100" marker-end="url(#sn1)"/>
<rect class="ok" x="570" y="60" width="180" height="80" rx="6"/><text class="t b" x="660" y="85" text-anchor="middle">moduly initu</text><text class="m" x="660" y="104" text-anchor="middle">vzhled (appearance.rs),</text><text class="m" x="660" y="120" text-anchor="middle">kompozitor, soubory</text>
<path class="ln" d="M570 130 L492 130" marker-end="url(#sn1)"/><text class="m" x="500" y="150">CHANGED (lišta, shell)</text>
</svg>

## Protokol settingsproto

Zpráva = kód operace `u32` + pole (`libs/wire`). Klient pošle číslo
požadavku `req`, odpověď ho vrátí **[implementováno]** (host
`cargo test -p settingsproto`).

| Požadavek | Odpověď | Význam |
|---|---|---|
| `LIST` (1) | `KEYS` (100) | klíče: jméno, popis, rozsah (uživatel, systém), zda jde zapisovat, druh hodnoty (`Bool`, `Int` s mezemi a krokem, `Text` s délkou, `Choice` s možnostmi) |
| `GET` (2) klíč | `VALUE` (101) nebo `RESULT` (102) s chybou | hodnota |
| `SET` (3) klíč, hodnota | `VALUE` se **skutečně uloženou** hodnotou nebo `RESULT` s chybou | změna |
| `WATCH` (4) | `RESULT`, pak `CHANGED` (110) klíč, hodnota | změny, ať je udělal kdokoli (lišta, shell, jiné okno) |

Chyby: neznámý klíč `NOT_FOUND`, špatný druh nebo hodnota mimo možnosti
`INVALID_ARGS`, klíč jen pro čtení nebo zamítnutý úkon správy
`ACCESS_DENIED`. Nikdy tichý úspěch.

## Služba v initu

- **Kanál patří relaci.** Dostane ho jen aplikace Nastavení (při spuštění,
  `gui::launch_app`) a shell relace (`powerproto::Request::Settings`); jiné
  aplikace ne **[implementováno]**.
- **Oprávnění vynucuje služba**, ne klient: uživatelský klíč platí pro
  uživatele relace kanálu, systémový jde vždy přes úkon správy `ELEVATE`
  za tuto relaci (systémový dialog s potvrzením). Úkon běží ve vlákně, odpověď
  přijde až po něm **[implementováno]**.
- **Jedna cesta:** změny z lišty (kanál `launcher`), shellu i aplikace
  jdou přes stejné funkce initu a odběratelé dostanou `CHANGED`
  **[ověřeno v QEMU]** (test `gui: compd: Nastaveni: motiv pres sluzbu
  nastaveni, ucinek a zmena odjinud`).

### Klíče

| Klíč | Rozsah | Druh | Kde je hodnota |
|---|---|---|---|
| `appearance.scheme` | uživatel | `auto`, `light`, `dark` | `/system/config/vzhled/<uid>.toml` (init), kompozitor |
| `appearance.contrast` | uživatel | ano/ne | totéž |
| `appearance.reduce_motion` | uživatel | ano/ne | totéž |
| `appearance.system.*` | systém (`ELEVATE APPEARANCE_SYSTEM`) | totéž | `/system/config/vzhled/system.toml` (přihlašovací obrazovka) |

## Aplikace Nastavení

- Samostatný proces, jedna instance, systémová aplikace (odznak „Systém“).
  Spustí ji spouštěč, ikona Nastavení v patě spouštěče a tlačítko
  „Nastavení vzhledu“ v panelu Vzhled; tlačítka panelů otevřou příslušnou
  stránku akcí `settings.show` (`page`) **[ověřeno v QEMU]** (spuštění;
  tlačítko panelu host `settings_button_opens_settings_page`).
- Kategorie vlevo jsou jen ty, pro které služba má klíče. Volby, za
  kterými není služba, se nezobrazí; výjimka je řádek, který návrh výslovně
  má a uživatel by ho hledal (čtečka obrazovky jako „Zatím není“).
- Hodnoty jsou vždy ze služby: po změně okno ukáže uloženou hodnotu, změny
  odjinud přijdou událostí **[ověřeno v QEMU]**.
- Stránky: **Vzhled** (motiv: karty Podle denní doby, Světlý, Tmavý
  s náhledem; písmo systému jako informace) a **Přístupnost** (vysoký
  kontrast, omezit pohyb, čtečka obrazovky „Zatím není“)
  **[implementováno]** (host `cargo test -p settingsview`).
- Další stránky po dávkách: Zařízení (zvuk, klávesnice, úložiště), Účty,
  Síť a O systému, Zabezpečení **[navrženo]**.

## Shell

`theme` jde přes službu nastavení (klíče `appearance.*`,
s `--system` `appearance.system.*`) **[implementováno]**; dřívější
`powerproto::Request::Appearance` už není (číslo operace se nepoužije
znovu).
