# IDL: jazyk popisu protokolů

**[navrženo]** Jeden zdroj pravdy pro protokoly mezi procesy: soubor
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
<rect class="ok" x="460" y="10" width="290" height="44" rx="6"/><text class="t" x="605" y="37" text-anchor="middle">src/gen.rs (no_std, jen wire)</text>
<rect class="ok" x="460" y="64" width="290" height="44" rx="6"/><text class="t" x="605" y="91" text-anchor="middle">docs/cs/protokoly/proto.md</text>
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
| generovaný kód | `libs/<proto>/src/gen.rs` (commituje se, ručně se nemění) |
| generovaná stránka | `docs/cs/protokoly/<proto>.md` (tabulky zpráv a polí; vlastnická stránka protokolu na ni odkazuje) |
| zlaté vektory | `libs/<proto>/vectors/*.bin` (bajty zpráv, host test je ověří) |
| fuzz cíl | `fuzz/<proto>/` (cargo-fuzz ve WSL, dekódování všech zpráv) |
| příkaz | `cargo xtask idl` (vygeneruje), `cargo xtask idl --check` (v `cargo xtask test`: gen.rs, stránka a vektory odpovídají `.idl`, jinak chyba) |

- Generátor je v xtasku (`xtask/src/idl/`): parser bez závislostí, chyby
  s řádkem a sloupcem (`testctl.idl:12:17: chybí limit u str`).
- Generovaný kód je `no_std` + `alloc` (jako dnešní `*proto`), jediná
  běhová závislost je `libs/wire`.
- Angličtina: generovaná stránka má strukturu připravenou na překlad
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
| `str(max N)` | `u32` délka + UTF-8 | **limit povinný**, N v bajtech; neplatné UTF-8 = chyba |
| `bytes(max N)` | `u32` délka + bajty | limit povinný |
| `list<T>(max N)` | `u32` počet + prvky | limit povinný; alokace až po kontrole počtu proti limitu a zbytku zprávy |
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

- `call` = požadavek -> odpověď | chyba. Generátor udělá pro volající
  stranu funkci, která odpověď spáruje (rámování legacy: odpovědi
  v pořadí požadavků; v1: podle čísla požadavku) a vrátí
  `Result<Odpověď, Chyba>`; pro přijímající stranu výčet příchozích
  požadavků a typ odpovědi.
- `oneway` = zpráva bez odpovědi; `event` = zpráva od strany, která
  jinak odpovídá (server), bez vyžádání.
- `error E` = typ chyby metody: `abi` (systémové `abi::Error`) nebo
  vlastní `enum` (kódy se kódují jako záporné `i32` za systémovými).
  Metoda bez `error` vrací jen `abi` chyby přenosu.
- `@N` = číslo operace (pevné navždy, generátor hlídá duplicity).
- `since N` u metody nebo pole: od které verze protokolu existuje.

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
| nové pole na konci zprávy nebo structu (`since N`) | starý příjemce: chyba (`INVALID_ARGS`) | starý příjemce zbytek přeskočí; nový příjemce od starého odesílatele: výchozí hodnota | jen na konec, vždy s `since` |
| odebrání nebo přejmenování pole | odebrání nikdy (drát); přejmenování ano | totéž | místo odebrání `deprecated` |
| změna typu pole | nikdy | nikdy | nové pole + `deprecated` |
| nová varianta `enum` / `union` | neznámá = chyba | neznámá = `Unknown(hodnota)` (union: data přeskočit) | jen s `since` |
| nová metoda (`since N`) | - | - | volající ověří verzi spojení; příjemce bez ní: `unknown_method` |
| neznámá operace u příjemce | `unknown_method close`: zavře kanál | `unknown_method reply`: odpověď `NOT_SUPPORTED` | výchozí `reply` |
| změna čísla operace `@N` | nikdy | nikdy | |
| zvýšení limitu `max` | ano, když se vejde do kanálu | ano | snížení = nikdy |
| `min_version` nahoru | lámavá změna | lámavá změna | jen s přechodem v docs |

- Verze spojení = menší z verzí stran (dnes dělá ručně `guiproto`
  `HELLO`/`WELCOME`). Generátor dá funkci `negotiate` a odesílatel
  nepošle metodu ani pole novější než verze spojení (kontrola v kódu,
  ne na drátě).
- `flexible` je výchozí pro `struct`, `enum` a `union` ve zprávách od
  aplikací; `strict` pro řídicí protokoly, kde neznámé = chyba volajícího.

### Rámování

- **`framing legacy`** **[navrženo]**: dnešní drát - požadavek = `u32`
  číslo operace + pole; odpověď = `i32` stav (0 nebo kód chyby) + pole;
  událost = `u32` číslo operace + pole. Odpovědi se párují podle pořadí
  (jeden kanál, odpovědi v pořadí požadavků). Převod existujícího
  protokolu do `.idl` tak nemění bajty (ověří zlaté vektory proti
  dnešnímu kódu).
- **`framing v1`** **[navrženo]**: hlavička před poli -
  `u32` číslo operace, `u16` příznaky (požadavek, odpověď, událost,
  oneway, chyba, zrušení), `u16` délka hlavičky, `u64` číslo požadavku,
  pak kontext operace: `u64` termín (absolutní ns, 0 = bez), `u64` id
  rodiče pro trasování, místo pro další pole kontextu (délka hlavičky).
  Odpovědi se párují podle čísla požadavku: víc souběžných dotazů na
  jedné relaci (netproto v2). Zrušení = zpráva `cancel` s číslem
  požadavku. Termín a zrušení předává generovaný kód aplikaci (volitelně
  obslouží). Klíčové slovo jazyk zná od začátku; implementace přijde
  s prvním protokolem, který ji potřebuje.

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
    framing legacy;
    unknown_method reply;
    side init;
    side systest;

    const MAX_SUITE = 64;
    const MAX_SERVICE = 32;

    enum RunError : u8 strict {
        /// Systest sadu nemá.
        unknown_suite = 1;
    }

    struct ServiceState strict {
        generation: u64;
        running: bool;
    }

    /// Spusť všechny testy sady (jméno ze SUITES initu).
    call run @1 from init (suite: str(max MAX_SUITE))
        -> (passed: u32, failed: u32) error RunError;

    /// Konec běhu (systest skončí s kódem 0).
    oneway quit @2 from init ();

    /// Generace služby v registru supervisoru (testy obnovy). Veřejný
    /// protokol ji nemá: klienti ji nepotřebují, lístek ji zakryje.
    call generation @10 from systest (service: str(max MAX_SERVICE))
        -> (state: opt<ServiceState>) error abi;

    /// Záměrný pád služby (jen KILLABLE v initu); vrátí generaci před.
    call kill @11 from systest (service: str(max MAX_SERVICE))
        -> (generation: u64) error abi;

    /// Init přestane / začne řídit supervisor (test pořadí ADOPT).
    call hold @12 from systest () -> () error abi;
    call release @13 from systest () -> () error abi;

    /// Nový klientský kanál launchd (každý program testu vlastní).
    call launch @14 from systest ()
        -> (client: handle<channel, read|write|transfer>) error abi;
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
    framing legacy;
    unknown_method reply;
    side client;      // aplikace
    side compd;       // kompozitor

    const MAX_PX = 16384;
    const MAX_NODES = 1024;

    union InputEvent : u16 flexible {
        key = 1 (code: u16, down: bool, mods: u32);
        pointer = 2 (x: i32, y: i32, buttons: u32);
        pointer_relative = 3 (dx: i32, dy: i32) since 5;
    }

    struct InputRecord flexible {
        window: u64;
        time_ns: u64;
        event: InputEvent;
        gesture: u64 since 4;
    }

    struct Node flexible {
        id: u32;
        role: u8;
        name: str(max 256);
        bounds: Rect;
    }

    call hello @1 from client (version: u32) -> (version: u32) error abi;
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
   netproto v2 s `framing v1`.

**Závislost:** ověření druhu a práv handlů potřebuje nový syscall
`HANDLE_INFO` (číslo přidělí koordinátor, obě architektury). Bez něj
generátor ověřuje jen počet handlů.

## Klíčové soubory

- `xtask/src/idl/` - parser, kontroly, generátor **[navrženo]**
- `libs/<proto>/<proto>.idl`, `libs/<proto>/src/gen.rs` **[navrženo]**
- `docs/cs/protokoly/` - generované stránky **[navrženo]**
