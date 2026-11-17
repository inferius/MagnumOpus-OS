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
<text class="m" x="222" y="72">list get set watch</text>
<rect class="acc" x="290" y="60" width="200" height="80" rx="6"/><text class="t b" x="390" y="85" text-anchor="middle">init: služba nastavení</text><text class="m" x="390" y="104" text-anchor="middle">klíče, oprávnění po klíči,</text><text class="m" x="390" y="120" text-anchor="middle">ELEVATE pro systémové</text>
<path class="ln" d="M490 100 L568 100" marker-end="url(#sn1)"/>
<rect class="ok" x="570" y="60" width="180" height="80" rx="6"/><text class="t b" x="660" y="85" text-anchor="middle">moduly initu</text><text class="m" x="660" y="104" text-anchor="middle">vzhled (appearance.rs),</text><text class="m" x="660" y="120" text-anchor="middle">kompozitor, soubory</text>
<path class="ln" d="M570 130 L492 130" marker-end="url(#sn1)"/><text class="m" x="500" y="150">changed (lišta, shell)</text>
</svg>

## Protokol settingsproto

Popis v `libs/settingsproto/settingsproto.idl` ([IDL](idl.md), rámování
`legacy tagged`); kód zpráv i tabulka níž jsou vygenerované
**[implementováno]** (host `cargo test -p settingsproto`, zlaté vektory).

- **Odpovědi v pořadí požadavků** (rámování legacy nemá čísla
  požadavků). Systémový `set` čeká na dialog správy; další požadavky
  stejného klienta služba drží ve frontě za ním, jiné klienty neblokuje.
- `list` je stránkovaný (16 klíčů na zprávu, `more`), aby se největší
  zpráva vešla do limitu kanálu 64 KiB.
- Chyby: `unknown_key`, `bad_value` (jiný druh, mimo meze nebo
  možnosti), `read_only`, `refused` (správce úkon odmítl),
  `unknown_action`, `in_use`; systémové `abi` chyby jen při selhání služby
  samotné. Nikdy tichý úspěch.
- **Úkony** (`actions`, `invoke`): pevná tabulka ve službě, žádné obecné
  volání. Každý úkon má vlastní kontrolu oprávnění a `targets` = platné
  argumenty právě teď; jiný argument je `bad_value`, neznámý úkon
  `unknown_action`. Dnes jediný: `media.eject` (cíl = jméno média v
  `/media`, smí místní relace s plochou, stejná operace fsd jako Soubory,
  [Média](media.md)) **[ověřeno v QEMU]**.
- `keys_changed` (událost): klíče, úkony nebo jejich možnosti se změnily
  (zvuková karta, odpojené médium); klient zavolá `list` a `actions` znovu
  **[implementováno]**. Po připojení média ji služba pošle hned a ještě
  jednou po 1,5 s: fsd ohlásí médium jako připravené až po odpovědi procesu
  média a událost od fsd zatím není (fronta úkolů, spolu se stavem „médium
  se používá“).

<!-- idl:settingsproto -->

*Vygenerováno z `libs/settingsproto/settingsproto.idl` (`cargo xtask idl`); neupravovat ručně.*

Služba nastavení v initu: typované klíče (`appearance.scheme`, ...), které čte a mění aplikace Nastavení a shell. Klient nikdy nečte ani nepíše soubory v `/system`; oprávnění vynucuje služba (uživatelský klíč jen pro uživatele relace kanálu, systémový vždy přes úkon správy `ELEVATE`).

Verze 1 (nejstarší přijatá 1), rámování `legacy tagged`, neznámá operace: odpověď `NOT_SUPPORTED`.

| Zpráva | Číslo | Posílá | Pole | Popis |
|---|---|---|---|---|
| `list` | 1 | client | `start: u32` | Klíče, které služba zná, od pořadí `start`; `more` = další stránka od `start + počet`. |
| `get` | 2 | client | `key: str(max 64)` | Hodnota klíče. |
| `set` | 3 | client | `key: str(max 64)`, `value: Value` | Změna; odpověď nese skutečně uloženou hodnotu. Systémový klíč odpoví až po dialogu správy. |
| `watch` | 4 | client | - | Odběr změn: po odpovědi chodí `changed` při každé změně, ať ji udělal kdokoli (lišta, shell, jiné okno). |
| `actions` | 5 | client | - | Úkony, které služba zná (tabulka je malá, jedna stránka). |
| `invoke` | 6 | client | `action: str(max 64)`, `target: str(max 64)` | Provede úkon `action` s argumentem `target` (id z `ActionInfo.targets`). |
| `changed` | 110 | service | `key: str(max 64)`, `value: Value` | Změna klíče (jen po `watch`). |
| `keys_changed` | 111 | service | - | Klíče, úkony nebo jejich možnosti se změnily (připojené zařízení, médium); klient zavolá `list` a `actions` znovu (jen po `watch`). |
| `keys` | 101 | service | `keys: list<KeyInfo>(max 16)`, `more: bool` | Odpověď na `list`. |
| `value` | 102 | service | `value: Value` | Odpověď na `get`. |
| `stored` | 103 | service | `value: Value` | Odpověď na `set`. |
| `watching` | 104 | service | - | Odpověď na `watch`. |
| `action_list` | 105 | service | `actions: list<ActionInfo>(max 16)` | Odpověď na `actions`. |
| `done` | 106 | service | - | Odpověď na `invoke`. |
| `error_message` | 199 | service | `code: i32` | Chybová odpověď (kód `abi::Error` nebo vlastní chyby protokolu). |

**`SettingsError`** (výčet, `i32`, strict) Chyby protokolu (vlastní, -1000..-1999). Systémové chyby (`abi`) jen pro selhání služby samotné (zápis souboru, kompozitor).

| Hodnota | Jméno | Pole | Popis |
|---|---|---|---|
| -1000 | `unknown_key` | - | Služba klíč nezná. |
| -1001 | `bad_value` | - | Hodnota jiného druhu, mimo meze nebo mimo možnosti klíče. |
| -1002 | `read_only` | - | Klíč jen pro čtení. |
| -1003 | `refused` | - | Správce úkon odmítl (nebo ho relace nesmí žádat). |
| -1004 | `unknown_action` | - | Služba úkon `invoke` nezná. |
| -1005 | `in_use` | - | Cíl úkonu se právě používá (médium s otevřenými soubory). |

**`Scope`** (výčet, `u8`, strict) Komu nastavení patří.

| Hodnota | Jméno | Pole | Popis |
|---|---|---|---|
| 1 | `user` | - | Uživatel relace kanálu (změna bez dotazu). |
| 2 | `system` | - | Celý počítač (změna jen po potvrzení správcem, `ELEVATE`). |

**`Value`** (unie, `u8`, strict) Hodnota klíče.

| Hodnota | Jméno | Pole | Popis |
|---|---|---|---|
| 1 | `bool` | `v: bool` |  |
| 2 | `int` | `v: i64` |  |
| 3 | `text` | `v: str(max 256)` |  |
| 4 | `choice` | `v: str(max 64)` | Id možnosti volby. |

**`ChoiceOpt`** (struktura, strict) Možnost volby: id (hodnota) a popis pro člověka.

| Pole | Typ | Popis |
|---|---|---|
| `id` | `str(max 64)` |  |
| `label` | `str(max 120)` |  |

**`Kind`** (unie, `u8`, strict) Druh hodnoty klíče (rozhraní podle něj volí ovládací prvek a nic nehádá).

| Hodnota | Jméno | Pole | Popis |
|---|---|---|---|
| 1 | `bool` | - |  |
| 2 | `int` | `min: i64`, `max: i64`, `step: i64` | Celé číslo v mezích s krokem. |
| 3 | `text` | `max: u32` | Text nejvýš `max` bajtů. |
| 4 | `choice` | `options: list<ChoiceOpt>(max 16)` | Jedna z možností. |

**`KeyInfo`** (struktura, strict) Popis klíče.

| Pole | Typ | Popis |
|---|---|---|
| `key` | `str(max 64)` |  |
| `label` | `str(max 120)` |  |
| `scope` | `Scope` |  |
| `writable` | `bool` |  |
| `kind` | `Kind` |  |

**`ActionInfo`** (struktura, strict) Úkon služby (ne nastavení: odpojit médium, ...). Tabulka úkonů je pevná ve službě, každý má vlastní kontrolu oprávnění; `targets` = platné argumenty právě teď (živý seznam), jiný argument služba odmítne (`bad_value`).

| Pole | Typ | Popis |
|---|---|---|
| `id` | `str(max 64)` |  |
| `label` | `str(max 120)` |  |
| `targets` | `list<ChoiceOpt>(max 16)` |  |
<!-- /idl:settingsproto -->

## Služba v initu

- **Kanál patří relaci.** Dostane ho jen aplikace Nastavení (při spuštění,
  `gui::launch_app`) a shell relace (`powerproto::Request::Settings`); jiné
  aplikace ne **[implementováno]**.
- **Oprávnění vynucuje služba**, ne klient: uživatelský klíč platí pro
  uživatele relace kanálu, systémový jde vždy přes úkon správy `ELEVATE`
  za tuto relaci (systémový dialog s potvrzením). Úkon běží ve vlákně, odpověď
  přijde až po něm a další požadavky klienta čekají za ním
  **[implementováno]** (host
  `settingsview::replies_pair_in_order_behind_pending_system_set`).
- **Jedna cesta:** změny z lišty (kanál `launcher`), shellu i aplikace
  jdou přes stejné funkce initu a odběratelé dostanou `changed`
  **[ověřeno v QEMU]** (test `gui: compd: Nastaveni: motiv pres sluzbu
  nastaveni, ucinek a zmena odjinud`).

### Klíče

| Klíč | Rozsah | Druh | Kde je hodnota |
|---|---|---|---|
| `appearance.scheme` | uživatel | `auto`, `light`, `dark` | `/system/config/vzhled/<uid>.toml` (init), kompozitor |
| `appearance.contrast` | uživatel | ano/ne | totéž |
| `appearance.reduce_motion` | uživatel | ano/ne | totéž |
| `appearance.large_targets` | uživatel | ano/ne (Větší cíle kliknutí: nejmenší cíl oken `size.hit_min_touch` místo `size.hit_min_fine`, kompozitor pošle oknům nový kontext) | totéž |
| `appearance.system.*` | systém (`ELEVATE APPEARANCE_SYSTEM`) | totéž | `/system/config/vzhled/system.toml` (přihlašovací obrazovka) |
| `audio.volume`, `audio.muted` | uživatel | 0-100, ano/ne | audiod (živý stav); [odběr změn](zvuk.md) `WATCH`, sloučeně (500 ms) do `/system/config/zvuk/<uid>.toml` uživatele relace na obrazovce, po přihlášení a po restartu audiod zpět |
| `audio.output`, `audio.input` | uživatel | zařízení jménem (vstup i `auto`), možnosti = připojená zařízení | totéž; chybí-li uložené zařízení, hraje výchozí a uložená volba se nepřepíše (vrátí se, až se zařízení objeví), přepíše ji jen výslovná jiná volba |
| `storage.system.total`, `storage.system.free` | systém, jen pro čtení | bajty | `FsClient::info` systémového svazku |
| `keyboard.layout` | systém (`ELEVATE SYSTEM_SETTING`) | rozložení z `keymap::LayoutId` (`cz`, `us`) | `/system/config/system.toml` (`klavesnice`, první = hlavní, další přepíná levý Alt + levý Shift); hned do `inputd` |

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
  kontrast, omezit pohyb, čtečka obrazovky „Zatím není“; Ovládání: větší
  cíle kliknutí) **[implementováno]** (host `cargo test -p settingsview`),
  větší cíle od přepínače po větší řádky okna **[ověřeno v QEMU]** (test
  `gui: compd: Nastaveni: motiv pres sluzbu nastaveni ...`).
- **Zařízení** (D2): Zvuk (hlavní hlasitost a ztlumení, výstup, vstup),
  Klávesnice (rozložení pro celý počítač přes úkon správy), Úložiště
  (systémový disk, vyměnitelná média s Odpojit). Návrh
  [nastaveni.html#dev](../../design/nastaveni.html), snímky návrhu
  `design/snimky/nastaveni/zarizeni-{svetly,tmavy}.png`, aplikace
  `target/shots/nastaveni-zarizeni-*.png` **[implementováno]** (host
  `devices_page_sound_keyboard_storage`); služba pod ní
  **[ověřeno v QEMU]** (sady `zvuk`, `vymenna media`, `gui`).
- Další stránky po dávkách: Účty, Síť a O systému, Zabezpečení
  **[navrženo]**.

## Shell

`theme` jde přes službu nastavení (klíče `appearance.*`,
s `--system` `appearance.system.*`) **[implementováno]**; dřívější
`powerproto::Request::Appearance` už není (číslo operace se nepoužije
znovu).

Všechno, co jde v aplikaci Nastavení, jde i z terminálu (i přes SSH a bez
grafiky) stejnou službou a se stejnými oprávněními **[ověřeno v QEMU]**
(test `shell: settings a keyboard pres sluzbu nastaveni`):

- **Obecný příkaz** `settings`: `settings list` (tabulka klíčů s rozsahem,
  druhem a hodnotou), `settings get <klíč>`, `settings set <klíč>
  <hodnota>` (vrátí uloženou hodnotu; `on`/`off`, čísla, id možnosti),
  `settings actions` a `settings invoke <úkon> <cíl>` ([Příkazy
  shellu](prikazy-shellu.md#settings)).
- **Pohodlné zkratky** pro časté věci: `theme` (vzhled), `audio volume`,
  `mute`, `device` (zvuk; čtení stavu přímo z audiod), `keyboard layout
  [cz|us]` (rozložení pro celý počítač, potvrdí správce).
- Proč obecný příkaz a jen pár zkratek: nový klíč služby je hned
  dostupný i v terminálu bez nového příkazu; zkratky jen tam, kde se píšou
  často.
- Vzdálená relace (SSH) dostane kanál služby jen s uživatelskými klíči
  vzhledu (čtení i změna): `list` jí vrátí jen je, ostatní klíče jsou pro
  ni neznámé, úkony žádné. Zvuk mění fyzický počítač a systémové klíče
  chtějí úkon správy, který vzdálená relace nemá **[ověřeno v QEMU]** (test
  `sluzba nastaveni: vzdalena relace jen klice vzhledu`).
