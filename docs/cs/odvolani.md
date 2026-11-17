# Tvrdé odvolání oprávnění

Návrh **[navrženo]** (etapa Pevný základ, bod 5). Cíl: když systém nebo
uživatel aplikaci něco odebere (relaci FS, síť, okna, zvuk, povolení),
přestane to platit **hned a pro všechno, co už aplikace drží**: otevřené
handly, sdílenou paměť i namapované soubory. Dnes platí odvolání jen pro
nové žádosti.

> ⚠ **Rizika (výslovně):**
>
> - Data, která si aplikace už **přečetla nebo zkopírovala** do své
>   paměti, odvolání nevezme zpět. Žádný návrh to neumí; odvolání brání
>   jen dalšímu přístupu.
> - Aplikace, která přistoupí k odvolanému **namapovanému souboru**,
>   dostane výjimku stránky (jako dnes při smazání datasetu). Bez vlastní
>   obsluhy skončí. Je to stejné chování jako na Linuxu (`SIGBUS` po
>   zkrácení souboru) a ve Windows (`EXCEPTION_IN_PAGE_ERROR` po odpojení
>   síťového disku), ne nová třída pádů.
> - Změna jádra: nový objekt a tři syscally (83-85, rezervované),
>   nový kód chyby a důvod výjimky. Veřejné API je hotové až s ověřením na
>   x86_64 i aarch64.

## Dnešní stav

| Co | Jak se dnes odvolává | Co zůstane aplikaci |
|---|---|---|
| relace FS | `fsproto` `REVOKE` jen odebere připojení z relace (`user/fsd/src/main.rs`) | otevřené handly souborů, namapovaná okna souborů (sdílené mezi relacemi) |
| síť | `revoke <identita>` v netd zavře kanály socketů a relací s identitou | nic (sockety jsou kanály netd) |
| okna (role `Gui`) | lístky u supervisoru a `revoke <app>` v kompozitoru | vlastní VMO bufferů (neškodné, jen její paměť) |
| zvuk (role `Audio`) | lístky a `revoke` v audiod | handle **s plnými právy** na VMO kruhu a jeho mapování (mrtvý kruh) |
| povolení aplikace (`permissions`) | accountd smaže uložené rozhodnutí | živé relace o tom nevědí (audiod drží `granted` do konce relace) |
| lístky | `Supervisor::revoke_leases` (i odvozené) | nic |

Cesty pro okna, zvuk, síť a lístky jsou dnes **jen v testech**
(`#[cfg(feature = "tests")]` v initu). Mezera u souborů je popsaná
v [Souborový systém](souborovy-system.md#soubory-jako-paměť).

Klíčové fakty jádra: kanál odvolat jde (služba zavře svůj konec, klient
dostane `PEER_CLOSED`). Handle na **paměť** (VMO), který služba klientovi
dala, ale nevezme: jádro nemá seznam držitelů a odvolat jde jen fyzický
objekt (`VMO_REVOKE`, ovladače). Zmenšení okna (`VMO_SET_SIZE` na 0) zasáhne
všechny relace najednou, protože okno je sdílené.

## Co přesně se odvolává

1. **Relace FS** celá nebo jedno připojení: další požadavky `ACCESS_DENIED`,
   otevřené handly souborů a adresářů v relaci neplatí (`REVOKED`),
   namapovaná okna souborů relace se odmapují.
2. **Relace sítě** (identita): sockety a odvozené relace zavřené (dnes
   už tak), nově i v produkčním sestavení.
3. **Relace oken** a **zvuku**: okna zmizí, kruh zvuku se klientovi
   odmapuje a jeho handle neplatí.
4. **Lístky** (role pro potomky): jako dnes, nově i v produkci.
5. **Povolení aplikace** (mikrofon, kamera, ...): smazání rozhodnutí se
   promítne do živých relací (služba dostane od accountd zprávu a relaci
   zúží nebo zavře).
6. **Celá aplikace** (odebrání, zablokování, odhlášení uživatele): všechno
   výše najednou, pak ukončení jobu, když aplikace nepřestane (eskalace).

Neodvolává se: jednorázový grant `ELEVATE` (platí jednou a má krátkou
dobu), paměť, kterou si aplikace vytvořila sama.

## Varianty

### A (doporučuji): odvolávač v jádře pro sdílenou paměť, kanály službou

<figure class="diagram">
<svg viewBox="0 0 760 230" xmlns="http://www.w3.org/2000/svg" role="img" aria-label="Odvolavac">
<defs><marker id="rv1" viewBox="0 0 10 10" refX="9" refY="5" markerWidth="7" markerHeight="7" orient="auto"><path class="arrow" d="M0,0 L10,5 L0,10 z"/></marker></defs>
<rect class="acc" x="10" y="20" width="170" height="70" rx="6"/><text class="t b" x="95" y="45" text-anchor="middle">služba (fsd)</text><text class="m" x="95" y="64" text-anchor="middle">odvolávač na relaci</text><text class="m" x="95" y="80" text-anchor="middle">okno souboru (VMO)</text>
<path class="ln" d="M180 55 L278 55" marker-end="url(#rv1)"/>
<text class="m" x="186" y="47">VMO_ALIAS</text>
<rect class="box" x="280" y="20" width="190" height="70" rx="6"/><text class="t b" x="375" y="45" text-anchor="middle">alias okna</text><text class="m" x="375" y="64" text-anchor="middle">stejné stránky, svá práva</text><text class="m" x="375" y="80" text-anchor="middle">seznam mapujících procesů</text>
<path class="ln" d="M470 55 L568 55" marker-end="url(#rv1)"/>
<text class="m" x="476" y="47">handle</text>
<rect class="box" x="570" y="20" width="180" height="70" rx="6"/><text class="t b" x="660" y="45" text-anchor="middle">aplikace</text><text class="m" x="660" y="64" text-anchor="middle">mapuje alias</text><text class="m" x="660" y="80" text-anchor="middle">jiné relace: jiný alias</text>
<path class="ln dash" d="M95 90 L95 140 L375 140 L375 92" marker-end="url(#rv1)"/>
<text class="m" x="110" y="132">REVOKER_REVOKE (nebo zavření všech handlů) = odvolání všech aliasů relace</text>
<text class="m" x="10" y="175">Po odvolání: mapování aliasu zmizí ve všech procesech (přístup = výjimka REVOKED), operace s handlem = chyba REVOKED.</text>
<text class="m" x="10" y="195">Okno samo i aliasy jiných relací zůstávají. Kanály odvolává služba zavřením svého konce (jako dnes).</text>
</svg>
<figcaption>Odvolávač: služba dává klientovi paměť jen přes alias vázaný na odvolávač relace.</figcaption>
</figure>

- **Nový objekt jádra `Revoker`** (odvolávač), typicky jeden na relaci
  klienta. Vytvoří ho služba, duplikát drží **init** (aby přežil pád
  služby, viz [Pád služby](#pád-služby-a-odvolání)). Odvolání je
  **výslovné** (`REVOKER_REVOKE`, právo `REVOKE`); zavření všech handlů
  odvolává také (bezpečný výchozí stav: nikdo ho nedrží = nic neplatí).
- **`VMO_ALIAS(vmo, revoker, rights) -> handle`**: nový objekt paměti nad
  **stejnými stránkami** jako `vmo` (ne kopie, sdílené mapování dál funguje),
  s nejvýš danými právy. Alias si jako dnes fyzický objekt pamatuje
  procesy, které ho mapují (`register_mapper`). Při odvolání jádro použije
  existující cestu `VMO_REVOKE`: odmapuje alias ve všech procesech
  (`unmap_vmo`, sestřelení TLB) a nastaví `revoked`.
- Alias nejde připnout pro DMA (`VMO_PHYS_ADDR` = `ACCESS_DENIED`), takže
  odvolání nikdy nenarazí na zařízení, které do stránek píše.
- **Handle na odvolaný alias:** každá operace vrátí nový kód
  `REVOKED`. Kontrola je jen v operacích nad aliasem (jedno čtení
  příznaku), běžné objekty se nemění.
- **Přístup přes staré mapování:** výjimka stránky s novým důvodem
  `Report::reason = REVOKED` (vedle `BEYOND_END`).
- **Kanály** (relace FS, sockety, okna, zvuk) se odvolávají jako dnes:
  služba zavře svůj konec, klient dostane `PEER_CLOSED`. Nový kód není
  potřeba; std a cstd ho převedou na srozumitelnou chybu (níže).

Cena na běžnou cestu: **žádná**. Tabulka handlů, `VM_MAP`, výpadky stránek
a kanály se nemění; seznam mapujících procesů a příznak mají jen aliasy.
Odvolání samo stojí jedno sestřelení TLB na proces, který alias mapoval.

### B: jen služby, bez změny jádra

Služba dává každé relaci vlastní kopii okna (`VMO_CLONE`) a odvolá ji
zmenšením na 0. Kanály jako v A.

- Plus: žádná změna jádra.
- Minus: **sdílené zapisovatelné mapování přestane být sdílené** (klon má
  vlastní stránky): dva procesy se stejným souborem by se neviděly, zápis
  by se musel slučovat. Pro soubory nepoužitelné; pro kruh zvuku by stačilo.
- Minus: dvojí paměť u čtení velkých souborů.

### C: jen ukončení aplikace

Odvolání = `JOB_KILL` jobu aplikace (existuje).

- Plus: jednoduché, nic nezůstane.
- Minus: aplikace nemá šanci uložit práci ani hlásit chybu; odvolání
  jednoho povolení (mikrofon) by zabilo celou aplikaci. Vhodné jen jako
  eskalace v A.

**Doporučení:** A s C jako eskalací (aplikace, která po odvolání do
nastavené doby neskončí s relací, jen když se odvolává celá aplikace).

## Pád služby a odvolání

Pád služby nesmí odvolat paměť klientů: relace FS a otevřené handly
dnes pád fsd přežijí (recept relace, `REOPEN`), namapovaná okna také
(stránky drží jádro, klient má handle okna). Proto:

- Odvolávač relace **drží i init** jako `Kept` u receptu relace (stejný
  vzor jako poskytovatel render uzlu nebo konec kanálu volfs): služba při
  založení relace pošle duplikát initu spolu s receptem. Init má jen právo
  `REVOKE` (aliasy vytvářet nemůže), služba `BIND | REVOKE`.
- **Restart služby:** nová instance dostane od initu při obnově relace
  (stejná cesta jako lístky a `ADOPT`) duplikát odvolávače a dál ho
  používá pro nové aliasy. Staré aliasy platí dál: klient je má namapované,
  stránky patří původnímu oknu.
- **Mapování, která nová instance nepřevezme** (okno, které nová fsd
  nezná): zůstávají jako dnes do `munmap` nebo konce relace; zápisy do
  nich se do souboru nedostanou (dnešní omezení obnovy fsd, beze změny).
  Když se relace po restartu neobnoví (recept zanikl, uživatel se mezitím
  odhlásil) do lhůty pro sirotky (30 s, stejná jako úklid sirotků fsd),
  init odvolávač výslovně odvolá.
- **Odvolání:** `REVOKER_REVOKE(handle)` (syscall 85, právo `REVOKE`)
  odvolá okamžitě bez ohledu na další držitele. Zavření posledního handlu
  odvolá také (služba i init zmizely = není kdo by relaci obsloužil).

## Alias a zbytek správy paměti

Alias je objekt paměti s odkazem na **originál**, rozsahem, nejvyššími
právy a odvolávačem. Vlastní stránky nemá.

| Operace | Chování |
|---|---|
| výpadek stránky přes alias | jde na originál (stejné hledání a slib stránky jako u originálu, i stránky na vyžádání; dnešní okna fsd plní služba, pager jádra zatím není - až bude, výpadek aliasu ho použije stejně) |
| `VMO_CLONE` z aliasu (`MAP_PRIVATE`) | povolen, **klon je vázaný na stejný odvolávač**; při odvolání se odmapuje a jeho soukromé stránky (CoW) se uvolní. Jinak by klon byl díra (nesahané stránky ukazují na rámce originálu) |
| `VMO_SET_SIZE`, `VMO_SEAL` přes alias | `ACCESS_DENIED` (alias nemá `RESIZE` ani `SEAL`); velikost řídí originál a alias ji sleduje: zmenšení originálu odmapuje i mapování aliasů (originál drží seznam svých aliasů) |
| `VMO_DIRTY` | jen originál (služba); alias právo nemá. Sledování zápisů odmapuje i mapování aliasů. Tím zmizí i dnešní riziko „klient ukradne fsd špinavé stránky“ |
| alias z aliasu | `NOT_SUPPORTED` (v1 není potřeba; řetězy odvolání by zdražily kontrolu) |
| předání handlu aliasu jinému procesu | vazba je na **objektu**, ne na handlu: alias zůstane vázaný, odvolá se i u nového držitele **(potvrzeno)** |
| `VM_PROTECT`, W^X | beze změny; nejvyšší práva mapování = práva aliasu. Alias nejde zapečetit, takže spuštění kódu z něj platí stejná pravidla jako pro nezapečetěnou paměť (jen s JIT) |
| `PROCESS_MEMORY` (Wine) | čte cizí adresní prostor pod jeho zámkem; odvolané mapování už neexistuje = stejná chyba jako u nenamapované adresy |
| futex na stránce aliasu | futexy jsou klíčované adresou v procesu; odvolání v každém mapujícím procesu probudí čekající v rozsahu mapování a `FUTEX(WAIT)` vrátí `REVOKED` |
| `VMO_PHYS_ADDR` (DMA) | `ACCESS_DENIED`: alias nejde připnout |
| syscall jádra, který čte nebo píše paměť aliasu | kopie (`copy_from_user`, `copy_to_user`, `with_user_range`) běží **pod zámkem adresního prostoru** přes přímou mapu stránky; odmapování potřebuje týž zámek pro zápis. Kopie proto doběhne celá, nebo začne až po odvolání a skončí chybou. Zpráva kanálu se skládá do bufferu jádra a zařadí se až celá; čtení zprávy ji odebere až po úspěšné kopii |

## Souběh a cena

Zámky a pořadí (stejné jako dnešní `VMO_REVOKE` u fyzických objektů):

1. **Odvolání:** pod zámkem aliasu nastaví `revoked` a vezme seznam
   mapujících procesů; zámek aliasu pustí. Pak pro každý proces: zámek
   adresního prostoru (zápis) -> odebrat mapování -> sestřelit TLB ->
   probudit futexy v rozsahu.
2. **`VM_MAP` aliasu:** zámek adresního prostoru (zápis) -> zámek aliasu ->
   `register_mapper` (po `revoked` = `REVOKED`) -> vložit mapování. Pořadí
   adresní prostor -> alias; odvolání ty dva zámky nikdy nedrží naráz, takže
   nevznikne uváznutí. Mapování zapsané před odvoláním je v jeho seznamu
   (odmapuje se), po něm se nezapíše vůbec.
3. **Výpadek stránky na jiném CPU:** zámek adresního prostoru (čtení) ->
   najít mapování -> u aliasu přečíst `revoked` -> vložit PTE -> pustit.
   Odvolání nastaví `revoked` dřív, než si vezme zámek pro zápis; výpadek,
   který vloží PTE, to stihne jen před odmapováním, a to PTE pak odebere.
   Výpadek po nastavení příznaku dostane výjimku `REVOKED`. Mapování po
   odvolání tedy vzniknout nemůže.

**Měření (dodat s implementací):** mikrotest v self-testech jádra,
10 000 opakování `VM_MAP` + `VM_UNMAP` běžného objektu, výpadků nových
stránek a výměny zpráv kanálem tam a zpět; před změnou a po ní, x86_64
i aarch64, QEMU TCG i WHPX na x86_64, s revizí a podmínkami. Cíl: rozdíl
v rozptylu měření (do 3 %). Běžná cesta se nemění: aliasy mají vlastní
typ objektu a kontrola `revoked` je jen v jejich větvích.

## Co se stane s ... (varianta A)

| Co aplikace drží | Po odvolání |
|---|---|
| kanál relace FS, socket, okno, relace zvuku | `PEER_CLOSED` na další operaci; čekání (`wait`) se probudí |
| handle souboru v relaci FS | `REVOKED` (fsd zahodí handly relace, ne až při zavření kanálu) |
| namapovaný soubor (alias okna) | stránky zmizí; čtení i zápis = výjimka `REVOKED`; neuložené změny v mapování se zahodí, zapsané (`msync`, `VMO_DIRTY`) zůstanou |
| kruh zvuku (alias) | odmapován; audiod už do něj nepíše |
| buffer okna, který si aplikace vytvořila | zůstane její (je to její paměť) |
| rozpracovaná operace ve službě | dokončí se nebo skončí `REVOKED`; odpověď už klient nedostane (kanál je zavřený) |
| rozpracovaný syscall nad aliasem (např. kopie do kanálu) | dokončí se celý, nebo vrátí `REVOKED`; nikdy napůl (zámek mapujících procesů) |

Pořadí ve službě: (1) přestat přijímat požadavky relace, (2) zavřít
odvolávač relace (paměť), (3) zahodit stav relace (handly, zámky),
(4) zavřít kanál. Tak klient nikdy nevidí platný kanál s odvolanou pamětí
ani naopak.

## Kdo co vynucuje

- **Jádro:** paměť (alias, mapování, `REVOKED`). Bez jádra nejde, protože
  handle a mapování jsou v tabulkách klienta.
- **Služby** (fsd, netd, kompozitor, audiod): stav relace a kanály.
- **init** drží odvolávače relací (přežijí pád služby) a řídí odvolání celé aplikace nebo relace (dnešní testovací cesty
  `revoke` pro okna, zvuk a síť přejdou do produkce) a eskalaci.
- **accountd** oznámí změnu povolení službám, které rozhodnutí drží
  (kanál `permissions`), místo „platí do konce relace“.

## Chování pro aplikaci

| Prostředí | Handle / kanál | Namapovaná paměť |
|---|---|---|
| libos, Rust bez std | `Error::Revoked` / `PeerClosed` | výjimka, `libos::exception` (třída `Bus`) |
| std | `io::Error` s `ErrorKind::PermissionDenied` a textem „přístup odvolán“; `PEER_CLOSED` jako dnes `BrokenPipe` | `SIGBUS` (výchozí obsluha proces ukončí, jako dnes po smazání datasetu) |
| C (`cstd`) | `errno = EACCES` | `SIGBUS` se `si_code = BUS_ADRERR` |
| Wine | `STATUS_ACCESS_DENIED` / `ERROR_ACCESS_DENIED` | `EXCEPTION_IN_PAGE_ERROR` (jako po odpojení síťového disku) |

Shell a okna systému hlásí odvolání česky („přístup k … byl odebrán“);
aplikace nedostane pád tam, kde jde o chybu operace.

## Syscally a čísla (rezervuje koordinátor)

| Číslo | Jméno | Popis |
|---|---|---|
| 83 | `REVOKER_CREATE` | `() -> handle` nový odvolávač (práva `BIND`, `REVOKE`, `DUPLICATE`, `TRANSFER`) |
| 84 | `VMO_ALIAS` | `(vmo, revoker, rights) -> handle` alias paměti vázaný na odvolávač (na odvolávači právo `BIND`) |
| 85 | `REVOKER_REVOKE` | `(revoker)` výslovné odvolání (právo `REVOKE`) |

Rezervováno koordinátorem; píše se proti `COUNT` po sloučení `HANDLE_INFO`
(82) z větve Plánovače. Kód chyby `REVOKED = -41`,
`exception::reason::REVOKED = 2`.

## Testy (obě architektury)

- **Jádro (self-testy):** alias sdílí stránky s originálem; zavření
  odvolávače odmapuje alias ve dvou procesech; přístup = výjimka s důvodem
  `REVOKED`; operace s handlem = `REVOKED`; originál a alias jiného
  odvolávače dál fungují; `VMO_PHYS_ADDR` na alias = `ACCESS_DENIED`;
  souběh výpadku stránky a odvolání (smyčka na dvou CPU).
- **Výkon:** mikrotest `VM_MAP` a výpadků běžného VMO před a po změně
  (čísla s revizí), cíl beze změny.
- **Userspace (QEMU):** FS (otevřený soubor -> `REVOKED`, namapovaný soubor
  -> `SIGBUS` v programu se std i C, druhá relace se stejným souborem
  pracuje dál), síť (socket -> chyba), okna a zvuk (okno zmizí, kruh
  odmapován), povolení (mikrofon odebraný za běhu), eskalace (aplikace,
  která neskončí, je ukončena), Wine (`ERROR_ACCESS_DENIED`,
  `EXCEPTION_IN_PAGE_ERROR`); vše s `--repeat`.

## Postup

0. **Bez jádra** **[ověřeno v QEMU]**: produkční cesty odvolání pro okna,
   zvuk, síť a lístky s testy v produkční cestě; handle kruhu audiod jen
   s potřebnými právy (kruh `BASIC | READ | WRITE | MAP`, událost
   `BASIC | SIGNAL`). Popis níže v [Krok 0](#krok-0-služba-odvolání-v-initu).
1. Jádro: `Revoker`, `VMO_ALIAS`, `REVOKER_REVOKE`, `REVOKED`, self-testy
   a měření na obou architekturách.
2. fsd: odvolávač na relaci, okna souborů jen přes alias, `REVOKE` relace
   zahodí handly.
3. audiod (kruh přes alias), init drží odvolávače relací (`Kept`)
   a obnovuje je po restartu služby.
4. accountd: oznámení změny povolení službám.
5. std, cstd, Wine: převod chyb a výjimky.

Nalezeno při návrhu: audiod dává klientovi handle kruhu s plnými právy
(`duplicate(None)`); oprava v kroku 0.

## Krok 0: služba odvolání v initu

**[ověřeno v QEMU]** (bez změny jádra). Jedna služba `user/init/src/revoke.rs`
odebere aplikaci v relaci uživatele síť, okna a zvuk. Volající jdou všichni
přes ni:

| Volající | Cesta | Oprávnění |
|---|---|---|
| příkaz `app revoke <aplikace> [net\|gui\|audio\|all] [--session N]` | `powerproto` `APP_REVOKE` (19), seznam `app` = `APP_LIST` (20) | vlastní relace bez dotazu, cizí relace úkon správy `APP_REVOKE` (10) |
| Nastavení (vlákno GUI, dávka D3) | služba nastavení v initu volá `revoke::run` a `revoke::apps` přímo | jen vlastní relace |
| odhlášení, konec vzdálené relace | `revoke::session_ended` | systém |
| `permissions revoke` (mikrofon) | `revoke::permission_revoked` | uživatel relace |

- **Relace v identitě:** odvolání platí jen v jedné relaci uživatele. Relaci
  nese síť (`Restriction::scope`), okno (`ConnectInfo::session`) i zvuk
  (`Recipe::session`); `*` = všechny aplikace relace, jen s relací.
- **Chráněné:** služby systému z initfs (`revoke::PROTECTED`: init, fsd,
  compd, netd, audiod, accountd, launchd, ...) odvolat nejde
  (`ACCESS_DENIED`).
- **Lístky** drží supervisor, proto žádost provede jeho kolo (fronta,
  probuzení kanálem); vlákna žádost jen zařadí.
- **Eskalace:** u `all` se aplikace po **5 s** ukončí (job programu ze
  shellu: launchd ho initu vrátí s příznakem `RETURN_JOB`, aplikace
  plochy: job aplikace). Při odhlášení se všechno odvolá hned a job
  relace skončí po **1 s** (člověk odchází, aplikace už nemají okna;
  krátká lhůta, aby po odhlášení nic dlouho neběželo).
- **Programy Windows (Wine):** všechny programy jednoho prefixu sdílejí
  identitu `org.winehq.wine` a server prefixu (`wineserver`, proces bez
  okna). Po `all` zmizí okna hned, program okna (ovladač `winemo.drv`)
  sám skončí, jakmile mu kompozitor odmítne obnovu spojení, a po 5 s
  skončí celý job aplikace i se serverem prefixu. Po odvolání jen sítě
  (`net`) server prefixu běží dál s odvolanou sítí: síť nemají všechny
  programy prefixu, dokud neskončí a server se nespustí znovu (Winsock
  hlásí `WSAECONNRESET`) **[ověřeno v QEMU]**.
- **Audit:** každé odvolání (i odmítnuté) jde do logu: kdo, komu, co,
  kolik lístků, oken, zvukových relací a kanálů sítě.

Testy (produkční cesta, ne `feature = "tests"`): `ucty: tvrde odvolani
aplikace (app revoke)` (seznam, chráněná služba, cizí relace, běžící
program ukončený po lhůtě), `ucty: tvrde odvolani v cizi relaci (ELEVATE APP_REVOKE)` (správkyně odvolá aplikaci v Bobově relaci: dialog ukáže aplikaci, uživatele a co se odebírá; zrušení nic nezmění, potvrzení odvolá jen v Bobově relaci), `sit: odvolani v jedne relaci uzivatele`,
`role Gui: odvolani identity zavre okna i potomkum` (sada `gui`), `sdl: role Audio - odvolani zvuku zastavi potomka` a `sdl: zvuk - ... odvolani` (mikrofon),
`wine: tvrde odvolani bezici aplikace` (sada `wine` jen s diskem Wine,
`--wine`; zatím nespuštěno).
