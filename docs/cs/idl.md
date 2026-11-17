# IDL: jazyk popisu protokolů

**[implementováno]** generátor pro `framing legacy tagged`
**[ověřeno v QEMU]** (testctl, x86_64 i aarch64) a `framing v1`
**[ověřeno v QEMU]** (netproto, x86_64 i aarch64); `legacy status`
a `legacy signed` **[navrženo]**. Jeden zdroj pravdy pro protokoly mezi procesy: soubor
`.idl` popíše metody, zprávy, typy, limity, handly a pravidla evoluce;
generátor v xtasku z něj udělá kód v Rustu, stránku dokumentace, testy
round-trip, zlaté vektory a fuzz cíl. Dnes je 21 crate `*proto` (asi
35 000 řádků) psaných ručně nad `libs/wire`: párování odpovědí, typ chyby,
limity i verze řeší každý protokol jinak a dokumentace se rozchází
s kódem.

## Přehled

<figure class="diagram">
<svg viewBox="0 0 760 230" xmlns="http://www.w3.org/2000/svg" role="img" aria-label="Tok od souboru .idl ke kódu, docs a testům">
<defs><marker id="idl1" viewBox="0 0 10 10" refX="9" refY="5" markerWidth="7" markerHeight="7" orient="auto"><path class="arrow" d="M0,0 L10,5 L0,10 z"/></marker></defs>
<rect class="acc" x="10" y="80" width="150" height="60" rx="6"/><text class="t b" x="85" y="105" text-anchor="middle">proto.idl</text><text class="m" x="85" y="124" text-anchor="middle">komentáře česky</text>
<rect class="box" x="220" y="80" width="170" height="60" rx="6"/><text class="t b" x="305" y="105" text-anchor="middle">cargo xtask idl</text><text class="m" x="305" y="124" text-anchor="middle">parser, kontroly</text>
<path class="ln" d="M160 110 L218 110" marker-end="url(#idl1)"/>
<rect class="ok" x="460" y="10" width="290" height="44" rx="6"/><text class="t" x="605" y="37" text-anchor="middle">src/idl.rs (no_std, jen wire)</text>
<rect class="ok" x="460" y="64" width="290" height="44" rx="6"/><text class="t" x="605" y="91" text-anchor="middle">oddíl ve vlastnické stránce docs</text>
<rect class="ok" x="460" y="118" width="290" height="44" rx="6"/><text class="t" x="605" y="145" text-anchor="middle">testy round-trip + zlaté vektory</text>
<rect class="ok" x="460" y="172" width="290" height="44" rx="6"/><text class="t" x="605" y="199" text-anchor="middle">fuzz cíl (cargo-fuzz, WSL)</text>
<path class="ln" d="M390 100 L458 32" marker-end="url(#idl1)"/>
<path class="ln" d="M390 106 L458 86" marker-end="url(#idl1)"/>
<path class="ln" d="M390 114 L458 140" marker-end="url(#idl1)"/>
<path class="ln" d="M390 120 L458 194" marker-end="url(#idl1)"/>
</svg>
<figcaption>Jeden soubor .idl, z něj kód, dokumentace a testy; <code>--check</code> v testech hlídá, že výstup odpovídá zdroji.</figcaption>
</figure>

| Co | Kde |
|---|---|
| zdroj | `libs/<proto>/<proto>.idl` (komentáře česky) |
| generovaný kód | `libs/<proto>/src/idl.rs` (commituje se, ručně se nemění; komentáře v ASCII bez diakritiky) a host testy `libs/<proto>/src/idl_tests.rs` |
| generovaný oddíl docs | ve vlastnické stránce protokolu (`docs/cs/*.md`) mezi značkami `<!-- idl:<proto> -->` a `<!-- /idl:<proto> -->`: tabulky zpráv, polí a typů (samostatná stránka by potřebovala anglickou dvojici) |
| zlaté vektory | `libs/<proto>/vectors/*.bin` (bajty zpráv, host test je ověří) |
| fuzz cíl | `fuzz/<proto>/` (cargo-fuzz ve WSL, dekódování všech zpráv) |
| příkaz | `cargo xtask idl` (vygeneruje), `cargo xtask idl --check` (v `cargo xtask test`: gen.rs, stránka a vektory odpovídají `.idl`, jinak chyba) |

- Generátor je v xtasku (`xtask/src/idl/`): parser bez závislostí, chyby
  s řádkem a sloupcem (`testctl.idl:12:17: chybí limit u str`).
- Generovaný kód je `no_std` + `alloc` (jako dnešní `*proto`), jediná
  běhová závislost je `libs/wire`.
- Angličtina: generovaný oddíl má strukturu připravenou na překlad
  (popisy v samostatných polích); anglické stránky se budou generovat při
  vydání.

## Jazyk

### Soubor a protokol

```idl
/// Testovací kanál init <-> systest (Pevný základ, bod 2).
protocol testctl {
    version 1;              // aktuální verze
    min_version 1;          // nejstarší, kterou strana ještě přijme
    framing legacy;         // rámování (viz Rámování)
    unknown_method reply;   // neznámá operace: odpověď UNKNOWN (ne zavření)

    side init;              // strany kanálu; metody říkají, kdo volá
    side systest;
    ...
}
```

- Komentář `//` se zahodí, `///` je dokumentace (jde do stránky i do
  kódu). Identifikátory ASCII (`snake_case` pro pole a metody,
  `CamelCase` pro typy).
- Jeden soubor = jeden protokol; sdílené typy přes `import "wirecommon.idl";`
  (jen typy a konstanty, ne metody).

### Typy

| Typ | Drát (`wire`, little-endian) | Poznámka |
|---|---|---|
| `u8 u16 u32 u64 i32 i64` | pevná šířka | |
| `bool` | `u8` 0/1 | jiná hodnota = chyba dekódování |
| `str(max N)` | `u16` délka + UTF-8 (jako dnešní `wire::str`) | **limit povinný**, N v bajtech, nejvýš 65 535; neplatné UTF-8 = chyba |
| `bytes(max N)` | `u32` délka + bajty | limit povinný |
| `bytes(rest)` | zbytek zprávy (bez délky) | jen poslední pole; dnešní `wire::bytes` na konci zprávy |
| `list<T>(max N)` | `u32` počet + prvky; `list<T>(max N, count u16)` / `count u8` = užší počet | limit povinný (u užšího počtu se do něj musí vejít); alokace až po kontrole počtu proti limitu a zbytku zprávy |
| `array<u8, N>` | přesně N bajtů bez délky | MAC, oktety adresy IP; N 1 až 4096, v Rustu `[u8; N]` |
| `opt<T>` | `u8` 0/1 + hodnota | |
| `struct S { ... }` | pole za sebou | `strict` / `flexible` (viz Evoluce) |
| `enum E : u8 { a = 1; b = 2; }` | celé číslo | `strict` / `flexible` |
| `union U : u16 { a = 1 (pole...); }` | tag + pole varianty | varianty s daty (události vstupu) |
| `handle<Druh, práva>` | nic v datech; handle ve zprávě | viz Handly |
| `const MAX_TITLE = 120;` | - | konstanty pro limity a kód |

Velké pole bez limitu se nepřeloží (`chybí limit`). Generátor spočítá
**největší velikost** každé zprávy (data i počet handlů) a selže, když
překročí limit kanálu (`CHANNEL_MAX_DATA` = 64 KiB,
`CHANNEL_MAX_HANDLES` = 64). Velká data patří do `handle<vmo, ...>`, ne
do zprávy.

### Metody, zprávy a události

```idl
/// Spusť všechny testy sady.
call run @1 from init (suite: str(max 64)) -> (passed: u32, failed: u32)
    error RunError;

/// Konec běhu.
oneway quit @2 from init ();

/// Událost serveru (žádná odpověď).
event progress @3 from systest (done: u32, total: u32);
```

- `call` = požadavek -> odpověď | chyba. V `legacy tagged` má odpověď
  vlastní číslo operace (`-> done @101 (...)`) a chyby jdou jednou
  zprávou protokolu (`error_message @199 (code: i32);`); v ostatních
  režimech se odpověď píše bez čísla (`-> (...)`). Generátor udělá pro volající
  stranu funkci, která odpověď spáruje (rámování legacy: odpovědi
  v pořadí požadavků; v1: podle čísla požadavku) a vrátí
  `Result<Odpověď, Chyba>`; pro přijímající stranu výčet příchozích
  požadavků a typ odpovědi.
- `oneway` = zpráva bez odpovědi; `event` = zpráva od strany, která
  jinak odpovídá (server), bez vyžádání.
- `error E` = typ chyby metody: `abi` (systémové `abi::Error`) nebo
  vlastní `enum` protokolu. Kódy na drátě (`i32` stav odpovědi):
  `abi::Error` je **-1 až -999** (dnes -1..-40; nová systémová chyba
  nesmí rozsah opustit - test v `libs/abi`), vlastní chyby protokolu
  **-1000 až -1999** (`enum E : i32 { neznama_sada = -1000; }`;
  generátor hodnoty mimo rozsah odmítne). Metoda s vlastní chybou vrací
  `Result<_, Chyba<E>>` = vlastní nebo systémová. Metoda bez `error`
  vrací jen `abi` chyby přenosu.
- `@N` = číslo operace (pevné navždy, generátor hlídá duplicity).
- `since N` u metody nebo pole: od které verze protokolu existuje. Pole
  se `since` **musí mít výchozí hodnotu zapsanou v `.idl`** (pro
  příjemce od starší strany): `gesture: u64 = 0 since 4;`,
  `title: str(max 64) = "" since 3;`, `parent: opt<u64> = none since 2;`,
  `mode: Mode = Mode.normal since 5;`. Implicitní nula není.

### Handly

```idl
call open_buffer @5 from client (size: u64)
    -> (buffer: handle<vmo, read|write|map|transfer>);
call connect @6 from client (h: handle<channel, read|write|transfer>(1))
    -> ();
```

- `handle<Druh, práva>`: druh `channel vmo event port fence process
  thread job resource any`, práva jako `abi::object::Rights`.
- Pořadí handlů ve zprávě = pořadí polí; `(N)` za typem = přesný počet
  (výchozí 1), `list<handle<...>>(max N)` = proměnný počet.
- Dekodér ověří **počet** handlů vždy. **Druh a práva** ověří, až jádro
  umí handle popsat: dnes syscall pro dotaz na druh a práva handlu
  neexistuje - potřeba nový `HANDLE_INFO` (druh, práva; obě
  architektury). Do té doby jsou druh a práva v `.idl` dokumentace
  a kontrola v generovaném kódu je prázdná funkce (jedno místo, kam se
  syscall doplní).

### Evoluce

| Změna | `strict` | `flexible` | Pravidlo |
|---|---|---|---|
| nové pole na konci zprávy nebo structu (`since N`) | pole na drátě jen při verzi spojení >= N; jinak výchozí hodnota | zpráva: starý příjemce zbytek přeskočí; vnořená struktura: přeskočí podle délky (jen `v1` nebo `sized`); nový příjemce od starého odesílatele: výchozí hodnota | jen na konec, vždy s `since` a výchozí hodnotou z `.idl` |
| odebrání nebo přejmenování pole | odebrání nikdy (drát); přejmenování ano | totéž | místo odebrání `deprecated` |
| změna typu pole | nikdy | nikdy | nové pole + `deprecated` |
| nová varianta `enum` / `union` | neznámá = chyba | neznámá = `Unknown(hodnota)` (union: data přeskočit) | jen s `since` |
| nová metoda (`since N`) | - | - | volající ověří verzi spojení; příjemce bez ní: `unknown_method` |
| neznámá operace u příjemce | `unknown_method close`: zavře kanál | `unknown_method reply`: odpověď `NOT_SUPPORTED` | výchozí `reply` |
| změna čísla operace `@N` | nikdy | nikdy | |
| zvýšení limitu `max` | ano, když se vejde do kanálu | ano | snížení = nikdy |
| `min_version` nahoru | lámavá změna | lámavá změna | jen s přechodem v docs |
| nová vlastní chyba metody | - | - | jen v rozsahu -1000..-1999; starý volající ji vidí jako `abi` chybu `IO_ERROR` |
| nová systémová chyba (`abi::Error`) | - | - | jen v rozsahu -1..-999 |

- Verze spojení = menší z verzí stran (dnes dělá ručně `guiproto`
  `HELLO`/`WELCOME`). Generátor dá funkci `negotiate` a odesílatel
  nepošle metodu ani pole novější než verze spojení (kontrola v kódu,
  ne na drátě).
- `flexible` je výchozí pro `struct`, `enum` a `union` ve zprávách od
  aplikací; `strict` pro řídicí protokoly, kde neznámé = chyba volajícího.
- **Flexible uvnitř zprávy nese délku.** Přeskočit neznámý zbytek umí
  příjemce jen tam, kde zná jeho konec: na konci celé zprávy. Vnořená
  `flexible struct` (v `list`, `opt`, jiné struktuře) a `flexible union`
  s daty se proto kódují s `u32` délkou před obsahem - to **není dnešní
  drát**.
- **Pravidlo pro `framing legacy`:** flexible smí být jen zpráva jako
  celek (pole na konci) a `enum` (neznámá hodnota = `Unknown(n)`, nic se
  nepřeskakuje). Vnořené struktury a unie jsou v legacy `strict`, dokud
  protokol nepřejde na `v1` - nebo dokud dnešní kód délku už nenese; pak
  to popíše atribut `sized` (`struct S flexible sized`), aby převod
  zůstal bajtově shodný. Generátor jiné kombinace odmítne.
- **`since` ve `strict` struktuře:** pole je na drátě, jen když verze
  spojení >= N (obě strany verzi znají z vyjednání). Tak dnes ručně roste
  `guiproto` (`InputRecord.gesture` od verze 4) - vnořená strict
  struktura se tím dá rozšiřovat i v legacy, bez délky.

### Rámování

- **`framing legacy`** **[navrženo]**: dnešní drát - požadavek = `u32`
  číslo operace + pole. Jak příjemce odliší odpověď od události, dnes
  protokoly řeší třemi způsoby (prošlo `fsproto`, `volproto`,
  `accountproto`, `netproto`, `guiproto`, `notifyproto`, `taskproto`,
  `audioproto`); legacy je pojmenuje a generátor je hlídá:

  | Režim | Odpověď | Událost | Dnes |
  |---|---|---|---|
  | `legacy status` | `i32` stav (0 nebo kód chyby) + pole, v pořadí požadavků | žádná (stejným směrem nesmí jít) | `fsproto`, `volproto` (navíc `id`), `accountproto`, `netproto` relace |
  | `legacy signed` | `i32` stav **<= 0** + pole | `u32` číslo operace **> 0** (< 2^31) | agent kanál `netproto` / `fwd` |
  | `legacy tagged` | vlastní zpráva s číslem operace z jiného rozsahu: `call hello @1 -> welcome @100 (...)`, chyba jako zpráva `error_message @112 (code: i32)` | `u32` číslo operace | `guiproto`, `notifyproto`, `taskproto`, `audioproto` |

  Zápis: `framing legacy status;` / `legacy signed;` / `legacy tagged;`.
  Odpovědi se ve všech režimech párují podle pořadí (jeden kanál,
  odpovědi v pořadí požadavků; `volproto` nese `id` jako pole).
  Textové protokoly (řídicí kanál `inputproto`, dřívější testctl)
  legacy nepopíše - převedou se až s přechodem na `v1`. Převod
  existujícího protokolu do `.idl` nemění bajty (ověří zlaté vektory
  proti dnešnímu kódu).
- **`framing v1`** **[ověřeno v QEMU]** (netproto): dnešní hlavička
  `netproto` bajt po bajtu (první protokol v1 se tak převedl bajtově
  shodně, test `libs/netproto/src/tests_idl.rs` porovná generovaný kód
  s ručním kódováním):
  - požadavek: `u32` číslo operace, `u32` číslo požadavku (id, nenulové),
    `u64` termín, pak pole;
  - odpověď: `u32` id, `i32` stav (0 nebo kód chyby), pak pole (jen při
    stavu 0);
  - událost serveru: `u32` id = **0**, `u32` číslo operace, pole;
  - zrušení: číslo operace `0xFFFF_FFFF`, v hlavičce id rušeného
    požadavku; vlastní odpověď nemá, rušený požadavek odpoví `CANCELED`.

  Odpovědi se párují podle id: víc souběžných dotazů na jedné relaci,
  odpovědi v libovolném pořadí. Generovaný klient nikdy nepošle id 0
  a id jsou v rámci relace jedinečná, dokud nepřijde odpověď (hlídá
  generovaný kód). **Termín** je v monotónních hodinách systému (ns od
  startu, `libos::time::now()`, stejné na obou stranách kanálu;
  `u64::MAX` = bez termínu, 0 = zkus jednou); příjemce po termínu smí
  požadavek zahodit a odpovědět `TIMED_OUT`. **Zrušení** je žádost, ne
  záruka - odpověď ještě může přijít a volající ji podle id zahodí.
- **Verze ve v1:** každý protokol v1 má vyhrazenou operaci `VERSION`
  (`0xFFFF_FFFE`) -> `(version: u32, min_version: u32)`, generovanou
  automaticky; neznámá (`NOT_SUPPORTED`) = verze 1. Protokoly si tak
  nevymýšlejí vlastní `HELLO`; protokol může verzi navíc vracet i ve své
  operaci (netproto `INFO`), zdroj pravdy je `version` v `.idl`.
- **Pravidla v1** (kontrola generátoru): právě dvě strany; požadavky
  (`call`, `oneway`) posílá jen jedna (klient), události jen druhá
  (server); `error_message` ani číslo odpovědi (`-> jmeno @N`) v1 nemá
  (chyba je stav v hlavičce); jména `version`/`cancel` a čísla od
  `0xFFFF_FFF0` jsou vyhrazená; vnořená `flexible` struktura nebo unie
  (nesla by délku) zatím není. Pole `since N` na konci zprávy: chybí-li
  (starší odesílatel), platí výchozí hodnota.
- **Generovaný kód v1** (`<proto>::idl`):
  - `FromKlient` - výčet požadavků klienta + `Version {}` a `Cancel {}`;
    `encode(id, termín, ver)` (id 0 = `INVALID_ARGS`), `decode` vrátí
    `(Header, požadavek)`; neznámá operace = `NOT_SUPPORTED` a její id dá
    `request_header` (server odpoví `encode_abi_error`);
  - `<Metoda>Reply` - odpověď každého `call`: `encode(id, ver)`,
    `decode` vrátí odpověď, nebo chybu ze stavu (`abi::Error`, u vlastní
    chyby metody `Failure<E>`);
  - `FromServer` - události (`encode`, `decode` hlídá id 0);
    `reply_id` odliší událost (0) od odpovědi;
  - `Ids` - čísla požadavků: nikdy 0, nikdy číslo, které je ještě
    rozpracované (`take(|id| rozpracované)`); `VersionReply`
    (`CURRENT`, `decode`: `NOT_SUPPORTED` = verze 1).
- **Rozšíření hlavičky** (id rodiče pro trasování, příznaky, kontext) je
  **nová verze rámování** (`framing v2`), ne další operace ani druhá
  zpráva se stejným id. Až budou všichni klienti na generovaném kódu, je
  to jedna regenerace a jeden commit; udělá se s prvním skutečným
  uživatelem trasování.

### Dekódování a testy

- Dekódování **nikdy nepanikaří** a **nealokuje podle neověřeného čísla**:
  délka a počet se nejdřív porovnají s limitem a se zbytkem zprávy.
  Chyba = `INVALID_ARGS` (stejně jako dnes).
- Pro každý protokol generátor vytvoří:
  - host test round-trip každé zprávy (náhodné hodnoty v limitech,
    největší zpráva, prázdné seznamy);
  - **zlaté vektory**: bajty vzorových zpráv v `vectors/` - host test je
    dekóduje a znovu zakóduje; změna generátoru, která by změnila drát,
    test shodí. Stejné vektory ověří test v QEMU na obou architekturách;
  - **fuzz cíl** (`cargo fuzz run <proto>` ve WSL): libovolné bajty
    a počty handlů do dekodérů všech zpráv - nesmí panikařit ani
    alokovat nad limit.

## Příklad: testctl

```idl
/// Testovací kanál mezi initem a procesem systest (jen testovací
/// sestavení). Init řídí pořadí sad, systest je spouští; během sady
/// systest volá háčky do stavu initu.
protocol testctl {
    version 1;
    min_version 1;
    framing legacy tagged;  // obe strany posilaji pozadavky i odpovedi
    unknown_method reply;
    side init;
    side systest;

    const MAX_SUITE = 64;
    const MAX_SERVICE = 32;

    enum RunError : i32 strict {
        /// Systest sadu nemá.
        unknown_suite = -1000;
    }

    struct ServiceState strict {
        generation: u64;
        running: bool;
    }

    /// Chybová odpověď (legacy tagged): kód `abi::Error` nebo vlastní.
    error_message @199 (code: i32);

    /// Spusť všechny testy sady (jméno ze SUITES initu).
    call run @1 from init (suite: str(max MAX_SUITE))
        -> done @101 (passed: u32, failed: u32) error RunError;

    /// Konec běhu (systest skončí s kódem 0).
    oneway quit @2 from init ();

    /// Generace služby v registru supervisoru (testy obnovy). Veřejný
    /// protokol ji nemá: klienti ji nepotřebují, lístek ji zakryje.
    call generation @10 from systest (service: str(max MAX_SERVICE))
        -> generation_ok @110 (state: opt<ServiceState>) error abi;

    /// Záměrný pád služby (jen KILLABLE v initu); vrátí generaci před.
    call kill @11 from systest (service: str(max MAX_SERVICE))
        -> kill_ok @111 (generation: u64) error abi;

    /// Init přestane / začne řídit supervisor (test pořadí ADOPT).
    call hold @12 from systest () -> hold_ok @112 () error abi;
    call release @13 from systest () -> release_ok @113 () error abi;

    /// Nový klientský kanál launchd (každý program testu vlastní).
    call launch @14 from systest ()
        -> launch_ok @114 (client: handle<channel, read|write|transfer>) error abi;
}
```

Dnešní textový drát testctl se tím změní na binární `legacy`; používají
ho jen init a systest ze stejného sestavení, kompatibilita se starým
textem není potřeba.

## Náčrt: okno v guiproto (jen ověření jazyka, nepřevádí se)

```idl
protocol gui_window {
    version 7;
    min_version 6;
    framing legacy tagged;  // odpovedi jsou vlastni zpravy (WELCOME 100)
    unknown_method reply;
    side client;      // aplikace
    side compd;       // kompozitor

    const MAX_PX = 16384;
    const MAX_NODES = 1024;

    // Vnorene v seznamu: v legacy strict (bez delky); nove varianty
    // a pole jen podle verze spojeni (`since`).
    union InputEvent : u16 strict {
        key = 1 (code: u16, down: bool, mods: u32);
        pointer = 2 (x: i32, y: i32, buttons: u32);
        pointer_relative = 3 (dx: i32, dy: i32) since 5;
    }

    struct InputRecord strict {
        window: u64;
        time_ns: u64;
        event: InputEvent;
        gesture: u64 = 0 since 4;
    }

    struct Node strict {
        id: u32;
        role: u8;
        name: str(max 256);
        bounds: Rect;
    }

    error_message @112 (code: i32);
    call hello @1 from client (version: u32)
        -> welcome @100 (version: u32, width: u32, height: u32) error abi;
    call buffer_create @5 from client (width: u32, height: u32,
        pixels: handle<vmo, read|map|transfer>) -> (buffer: u64) error abi;
    /// Strom přístupnosti: generátor spočítá největší zprávu
    /// (1024 uzlů x 280 B = 287 KiB > 64 KiB) a odmítne ji. Návrh tak
    /// vynutí stránkování (`list<Node>(max 200)` + `more: bool`) nebo VMO.
    oneway a11y_tree @14 from client (window: u64, nodes: list<Node>(max 200),
        more: bool);
    oneway set_cursor @25 from client (shape: u8) since 5;
    event input @100 from compd (records: list<InputRecord>(max 64));
}
```

S `framing v1` by `InputEvent` a `InputRecord` mohly být `flexible`
(nesly by délku); v legacy zůstávají strict a rostou přes verzi spojení.

Ověřuje: verze s `since` u pole i metody, události serveru, `union`
s variantou novější verze, handle s právy, výpočet největší zprávy
(strom přístupnosti by dnešní limit kanálu přesáhl - jazyk to odhalí při
překladu, ne za běhu).

## Plán

1. Tento návrh (schválení).
2. Generátor v xtasku: parser a kontroly (limity, velikost zprávy,
   duplicitní `@N`), Rust pro `framing legacy`, stránka docs, round-trip
   testy, zlaté vektory, fuzz cíl, `cargo xtask idl --check` v testech.
3. testctl v `.idl`, init a systest na generovaném kódu, QEMU obě
   architektury.
4. Druhý protokol: `settingsproto` (nový, píše se rovnou v `.idl`), pak
   netproto v2 s `framing v1` **[ověřeno v QEMU]**: klient (`Net`, `Mux`)
   a compd na generovaném kódu; netd zatím kóduje ručně (stejný drát,
   hlídá `tests_idl.rs`) a z generovaného kódu odpovídá jen na `VERSION`.

**Závislost:** ověření druhu a práv handlů potřebuje nový syscall
`HANDLE_INFO` (číslo přidělí koordinátor, obě architektury). Bez něj
generátor ověřuje jen počet handlů.

## Klíčové soubory

- `xtask/src/idl/` - `lex.rs`, `parse.rs` (bez závislostí, chyby
  s řádkem a sloupcem), `check.rs` (pravidla a největší zpráva),
  `gen_rust.rs` (typy a kód `legacy tagged`), `gen_v1.rs` (kód
  `framing v1`), `gen_extra.rs` a `gen_v1_extra.rs` (oddíl docs, zlaté
  vektory a testy, fuzz cíl), `tests.rs` **[implementováno]**
- `libs/testctl/testctl.idl` - první protokol; `src/idl.rs`,
  `src/idl_tests.rs`, `vectors/`, `fuzz/testctl/` vygenerované
  **[ověřeno v QEMU]**
- `libs/netproto/netproto.idl` - první protokol v1 (relace a sockety
  netd); převody na veřejné typy `src/idl_conv.rs`, shoda s ručním
  kódováním `src/tests_idl.rs` **[ověřeno v QEMU]**
- Generování `legacy status`, `legacy signed`, atribut `sized`
  **[navrženo]**: jazyk je zná, generátor je zatím odmítne s hláškou
  (přijdou s prvním protokolem, který je potřebuje).
