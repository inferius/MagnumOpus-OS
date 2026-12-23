# Architektura

Živý dokument: co stavíme, jak a proč. Každé rozhodnutí má uvedený důvod
a cenu. Když se rozhodnutí změní, upraví se tady spolu s kódem.

## Principy

1. **Čisté jádro.** Jádro o Windows ani jiném systému nic neví.
2. **Žádné ohýbání kvůli kompatibilitě.** Když Windows vrstva potřebuje něco,
   co by nativní systém sám nechtěl, řeší se to ve vrstvě, ne v jádře.
   Do jádra se přidává jen obecný mechanismus, který dává smysl i nativně.
3. **Capabilities.** Žádný root ani uživatel, který smí všechno. Proces má
   přístup jen k tomu, na co dostal handle. Uvnitř služeb mohou nad tím
   stát jemnější pravidla (oprávnění ve FS), viz [Bezpečnost](#bezpečnost).
4. **Asynchronní I/O od základu**, synchronní API je tenká vrstva nad ním.
5. **Ovladače v userspace.** Pád ovladače neshodí systém.
6. **Jen moderní platformy:** 64 bit, UEFI / device tree, ACPI, SMP.
7. **UTF-8 všude.**
8. **Přenositelnost:** architektura v `arch/<arch>/` za pevným
   [rozhraním](#rozhraní-architektury), primárně x86_64.

## Vrstvy

```
+--------------------------------------------------------------+
|  Nativní aplikace            |  Windows aplikace (.exe)      |
|                              |  Windows vrstva (sandbox)     |
|  libos (nativní API, C ABI)  |  libos                        |
+--------------------------------------------------------------+
|  Systémové služby (userspace): init, device manager,         |
|  ovladače, storage + FS, namespace, kompozitor, konfigurace  |
+--------------------------------------------------------------+
|  Mikrokernel: paměť, plánovač, IPC, přerušení, objekty,      |
|  handly + práva, asynchronní fronty                          |
+--------------------------------------------------------------+
|  arch/x86_64, arch/aarch64          |  UEFI loader          |
+--------------------------------------------------------------+
```

## Jádro

### Typ: mikrokernel

V jádře jen paměť, plánovač, IPC, přerušení a objekty s handly.

- **Proč:** ovladače v userspace a capabilities vedou přirozeně
  k mikrokernelu (seL4, Zircon, QNX). Hybrid otevírá cestu výjimkám
  "kvůli výkonu" (win32k ve Windows).
- **Cena:** víc přepínání kontextu. Řešení: zero-copy přes sdílenou paměť,
  fronty bez syscallu na operaci, rychlá cesta pro synchronní volání
  (přímé přepnutí na příjemce jako call/reply v seL4).

### Objekty, handly, práva

Vše, na co lze ukázat, je kernelový objekt. Proces k němu přistupuje přes
handle (index do své handle tabulky). Handle nese práva (bitmaska: `READ`,
`WRITE`, `EXECUTE`, `MAP`, `DUPLICATE`, `TRANSFER`, `WAIT`, `SIGNAL`, ...).
Při duplikaci lze práva jen ubírat.

| Objekt | Význam |
|---|---|
| `Process` | adresní prostor + handle tabulka |
| `Thread` | vlákno |
| `MemoryObject` | stránky paměti **[implementováno]**; lazy alokace a copy-on-write klony **[navrženo]** |
| `AddressRegion` | část adresního prostoru, mapování |
| `Channel` | obousměrná fronta zpráv (bajty + handly) |
| `Port` | fronta dokončení a událostí |
| `Event`, `Timer` | synchronizace |
| `Interrupt` | IRQ doručované ovladači |
| `MmioRange`, `IoPorts`, `DmaRegion` | přístup ovladačů k HW |
| `Job` | skupina procesů s limity |

Jádro nemá globální jmenný prostor. Jména řeší služba namespace
v userspace, každý proces vidí jen svůj strom (Plan 9).

Každý objekt má **signály** (bitmaska stavů). Čekání: `wait_one`,
`wait_many`, nebo registrace na `Port`, kam při změně signálu přijde paket.

### Asynchronní I/O

Proces si vytvoří ring: submission a completion frontu ve sdílené paměti
(styl io_uring). Syscall slouží jen k probuzení a uspání. Synchronní
funkce v libos = vložit požadavek a počkat na dokončení.

### IPC

- `Channel`: zpráva do 64 KiB dat a 64 handlů. Handly se zprávou přesouvají.
- Velká data: pošle se handle na `MemoryObject` (zero-copy).
- Rozhraní služeb popisuje jednoduchý vlastní IDL, z něj se generuje kód.

### Paměť

- Fyzická paměť: buddy alokátor nad mapou paměti od loaderu.
- Virtuální: 4úrovňové stránkování, kernel v horní polovině, přímá mapa
  fyzické paměti od `0xFFFF_8000_0000_0000`, kernel od `0xFFFF_FFFF_8000_0000`.
- `MemoryObject`: stránky se alokují hned při vytvoření **[implementováno]**;
  lazy alokace při prvním přístupu a copy-on-write klony **[navrženo]**
  (správa paměti ve frontě, viz [Aktuální odchylky od návrhu](#aktuální-odchylky-od-návrhu)).
- Kernel heap: slab pro objekty pevné velikosti + obecný heap.

### Plánovač

- Per-CPU fronty, work stealing, SMP od milníku 3.
- Tickless (APIC one-shot, později TSC deadline) kvůli spotřebě: časovač se
  nastavuje jen na konec kvanta nebo nejbližší probuzení, nečinné CPU spí
  bez přerušení.
- QoS třídy místo surových priorit: `realtime`, `interactive`, `normal`,
  `background`. Na big.LITTLE se mapují na typ jader. Zatím přísná priorita
  mezi třídami a round-robin uvnitř (kvantum 10 ms); později férovější
  algoritmus (EEVDF), aby nižší třídy nehladověly.
- Rozkládání zátěže: nová a probuzená vlákna jdou na nečinné CPU,
  vystřídané vlákno se přesune na nečinné CPU, nečinné CPU si práci bere.
- Probuzení: každé čekání má pořadové číslo, probuzení se starým číslem se
  ignoruje; plané probuzení je dovolené a čekající kód podmínku ověří znovu.
- Preempce vlákno nikdy neuspí ani neukončí, jen ho vrátí do fronty. Vlákno
  může být přerušeno kdekoli, třeba uprostřed přípravy na čekání.
- Hodiny: TSC kalibrovaný proti HPET (předpoklad: invariantní TSC
  synchronizovaný mezi CPU).

### Plynulost uživatelského rozhraní (plán)

Aby se UI nesekalo, nestačí jedno „UI vlákno“ - plynulost musí zajistit
celý řetěz od vstupu po displej:

- **QoS `interactive`** pro kompozitor a vlákna okna s fokusem: krátká
  kvanta, přednostní probuzení; práce na pozadí (commit FS, defragmentace,
  indexování, scrub) v `background`.
- **Dědění priority přes IPC:** když UI vlákno čeká na odpověď služby
  (fsd, ovladač), služba zprávu zpracuje s jeho QoS. Bez toho priorita
  končí u první služby a mikrojádro se seká právě tam.
- **Priority I/O:** požadavky na disk nesou třídu; čtení pro UI předběhne
  zápis defragmentace. fsd nikdy neblokuje čtení kvůli commitu.
- **Termíny snímků:** kompozitor plánuje podle vsync (deadline), ne podle
  pořadí ve frontě.
- **Aplikace:** UI vlákno jen kreslí a reaguje; práci dělá asynchronně
  (libos má asynchronní I/O jako základní model).

### Syscall ABI a libos

**libos** je knihovna v userspace, kterou má každý proces (obdoba `ntdll`
ve Windows nebo vDSO + libc v Linuxu).

- Stabilní ABI je funkce v libos, ne číslo syscallu. Jádro tak může syscally
  měnit bez rozbití aplikací.
- Obsahuje synchronní API nad asynchronními frontami a pomocné funkce pro IPC.
- Exportuje C ABI, interně je v Rustu. Windows vrstva je jen další klient.

## Bezpečnost

> **Změna proti dřívějšímu popisu:** úvod tvrdil „žádné ACL“ a „přístup
> k souboru = handle na adresář“. Od oprávnění FS (F1d) má souborový systém
> granty a systémovou identitu. Model níže popisuje vrstvy tak, jak opravdu
> jsou.

**Tři vrstvy, každá chrání něco jiného:**

1. **Capabilities v jádře** (základ). Proces smí jen to, na co má handle
   s právy. Jádro nezná uživatele ani ACL, žádný proces nemá „všechno“
   automaticky.
2. **Oprávnění uvnitř služeb.** Služba, která spravuje sdílená data, nad
   kanálem klienta vyhodnocuje vlastní pravidla. Ve FS jsou to vlastník,
   granty „jen povolit“ s dědičností a `PROTECTED`, skrytí nepřístupného
   (`NOT_FOUND`) a `NOEXEC` na datasetech, viz
   [Oprávnění a identita relací](souborovy-system.md#oprávnění-a-identita-relací).
   Kanál klienta nese identitu: **klient si ji nevymyslí**, dostane ji od
   toho, kdo relaci založil.
3. **Systémová identita (uživatel 0).** Kontroly FS se na ni nevztahují.
   Má ji **jen řídicí relace fsd, kterou drží init** (později správce
   sezení), a nástroje na hostiteli. Přihlásit se za ni nejde a žádná
   aplikace ji nedostane. Je to identita systému samotného, ne účet
   správce.

- Uživatel je pojem userspace: relace = identita + sada capabilities
  (připojené cesty FS, kanály služeb). Razí ji init (`CONNECT_AS`);
  přihlášení a účty řeší služba účtů.
- Aplikace jsou vždy v sandboxu; manifest říká, jaké capabilities potřebují
  (zatím síť a rozpočet, viz [Manifest aplikace](firewall.md#manifest-aplikace)).
  Soubory mimo svůj prostor dostanou jen výběrem uživatele v dialogu
  (powerbox, `GRANT`); důvěryhodné aplikace smějí bez dotazu do pracovních
  složek ([Pracovní složky](navrh-fs-v3.md#pracovní-složky-a-chráněné-oblasti)
  **[navrženo]**).
- **Rozpočet dotazů** **[navrženo]**: únava z dotazů je bezpečnostní
  problém (uživatel přestane číst a klikne „povolit“). Systém se proto ptá
  **jen u nevratného nebo neobvyklého úkonu**, dotaz je **zapamatovatelný**
  (jednou stačí) a **nikdy se neptá při spuštění aplikace** ani při přístupu
  podle záměru (dialog Otevřít/Uložit). Běžná práce proběhne bez dotazu
  a bezpečnost drží mechanismy (capabilities, snapshoty, vracení změn), ne
  klikání. Příklady: [Pracovní složky](navrh-fs-v3.md#pracovní-složky-a-chráněné-oblasti),
  [Firewall](firewall.md#dotaz-uživateli), správa počítače
  ([Správa počítače](ucty.md#správa-počítače): jen úkony pro celý počítač).
- **Správa počítače** bez roota: úkon pro celý počítač potvrdí oprávněný
  uživatel v systémovém dialogu a vznikne capability jen na ten úkon
  (návrh služby účtů). Počítače spravované organizací (zápis, firemní záloha
  klíče domova, sledování koncových bodů) popisuje
  [Správa organizace](sprava-organizace.md) **[navrženo]**.

**Kritické součásti (TCB).** Mají velkou autoritu, takže chyba v nich je
bezpečnostní chyba celého systému. Proto zůstávají malé, testované
a autoritu dál dělí:

| Součást | Autorita | Jak je omezená |
|---|---|---|
| jádro | vše | mikrojádro, ovladače a služby mimo něj |
| init (supervisor) | kořenové capabilities, řídicí relace fsd, razí identity a kanály | rozdá každé službě jen její část, sám nic neobsluhuje |
| `devmgr` | kořenový prostředek (PCI, I/O, přerušení) | ovladač dostane jen své zařízení; DMA přes IOMMU |
| `fsd` | celý disk s FS | práva vyhodnocuje podle identity kanálu, `diskguard` chrání cizí disky |
| služba účtů | ověření uživatele, žádost o relaci | hesla jen jako hash (Argon2id), relaci razí init, ne ona |
| ovladače s DMA | paměť, kam zařízení zapisuje | IOMMU; bez IOMMU je ovladač s DMA součástí TCB |
- **Prostředky:** každý proces běží v jobu s rozpočtem paměti jádra
  a uživatelské paměti v bajtech. Rodič rozdělí svůj rozpočet potomkům,
  potomek si limit nezvýší. Pevné počty (handly, vlákna, ...) nejsou, jen
  meze dané formátem (viz [Joby](syscally.md#joby-rozpočty-prostředků)).
- **Firewall** je součást služby sítě, takže ho nejde obejít. Tvoří ho
  manifest aplikace, dotazy uživateli, paketový filtr podle profilu sítě,
  audit a filtr DNS (viz [firewall.md](firewall.md)).
- **Plán:** brána spuštění (ověření podpisu programu, volnější režim podle
  nastavení) a antivir se skenováním v izolovaných procesech bez sítě.

### Profily domácnosti a politika obsahu (navrženo)

**[navrženo]** Sdílené zařízení (televize, rodinný tablet) potřebuje
**profil domácnosti**: lehký účet bez hesla, volitelně s PINem, vybraný
ovladačem nebo dotykem. Má vlastní historii, doporučení a nastavení, ale
ne vlastní šifrovaný domovský adresář; citlivá data (pošta, trezor hesel)
zůstávají v plných [účtech](ucty.md).

**Politiku obsahu** hlídá systém, ne aplikace:

| Co | Jak |
|---|---|
| hodnocení | aplikace uvádí hodnocení v manifestu, médium v metadatech; profil má nejvyšší povolené hodnocení |
| nad hodnocení | obsah se dětskému profilu **skrývá** (nezobrazí se v řadách ani ve výsledcích hledání) |
| výjimka | rodič pustí jeden titul jednou, PINem v důvěryhodném dialogu, jen z místního fyzického vstupu |
| časové limity a nákupy | systémová politika profilu; aplikace se ptá na povolení, nehlídá si je sama |

Pro dětský **účet** (ne jen profil domácnosti) platí rozšířená
[Rodičovská kontrola](rodicovska-kontrola.md): časové limity, filtr webu,
žádosti rodiči **[navrženo]**.

Aplikace dostane jen „smí / nesmí“ a důvod pro text, ne nastavení
profilu. Souvisí s [vzhledem pro televizi](vzhled.md#tablet-a-televize-návrh).

## Systémové služby

| Služba | Úkol |
|---|---|
| init / supervisor | spouští služby, předává zařízení připojená za běhu, restartuje padlé (zatím samostatné služby; viz [Init](init.md)) |
| device manager | enumerace PCI, ACPI, device tree; spouští ovladače s jejich prostředky |
| ovladače | nejdřív virtio, pak NVMe, xHCI, HDA, ... |
| ACPI | interpret AML; jádro samo parsuje jen statické tabulky (MADT, HPET, MCFG) |
| storage + FS | blokové zařízení, oddíly, souborový systém (`fsd` hotovo) |
| namespace | skládá pohled procesu na strom |
| vstup (`inputd`) | klávesnice a myš, rozložení, bezpečná zkratka (hotovo, viz [Vstup](vstup.md)) |
| kompozitor | displej, okna |
| konfigurace | čtení, validace a verzování nastavení |

## Souborový systém

Vlastní copy-on-write FS je hotový (formát v3 se zavádí po fázích - viz [verze formátu](fs-verze.md)); podrobný popis včetně
formátu na disku, algoritmů a příkladů je v [souborovy-system.md](souborovy-system.md).
Ve zkratce:

- jeden CoW B+strom pro metadata, Merkleův strom s 128bitovými součty
  (XXH3-128 nebo BLAKE3) v každém ukazateli, kruh 8 superbloků a návrat až
  o 3 generace při poškozeném nejnovějším stavu,
- extenty s odloženou alokací (souvislé zápisy), alokační skupiny se space
  logy, odložené znovupoužití bloků, TRIM, defragmentace na pozadí,
- intent log pro rychlý `fsync`, snapshoty s mazáním přes deadlisty,
  okamžité velikosti adresářů, fsck a scrub,
- služba `fsd` v userspace nad ovladačem disku, protokol `fsproto`.

Dál podle návrhu:

- Atomické A/B aktualizace: systém je read-only subvolume, aktualizace
  vytvoří novou verzi, při selhání bootu návrat ke staré (potřebuje
  zapisovatelné klony - plán).
- Cesty: oddělovač `/`, UTF-8, bez písmen disků.
- Programy při startu systému zatím nahrává loader z **initfs** (read-only
  archiv v paměti); datový disk má vlastní FS.

### Jména souborů: case-insensitive globálně

Dvě jména, která člověk čte jako stejná, jsou stejné jméno.

- **Case-preserving, case-insensitive:** soubor se jmenuje tak, jak ho
  uživatel pojmenoval, ale `Foo` a `foo` vedle sebe existovat nemohou.
- **Unicode normalizace NFC:** `é` jako jeden znak a `e` + kombinující čárka
  jsou stejné jméno.
- **Nezávislé na jazyku:** Unicode simple case folding, žádná pravidla podle
  locale (turecké `i`). Verze tabulky se ukládá do FS, aby nová verze
  Unicode nezměnila význam existujících jmen.
- **Cena:** cizí software se jmény lišícími se jen velikostí písmen (některé
  git repozitáře) nejde uložit. Případná volba case-sensitive pro jeden
  subvolume se přidá, až bude opravdu potřeba.

### Obsahově adresovaný FS a nativní verzování (návrh)

Git je v jádru jednoduchý: soubory a adresáře identifikované hashem obsahu
(Merkleho strom), commit = neměnný strom + metadata + rodiče, větev =
pojmenovaný ukazatel na commit. CoW FS s checksumy už má většinu
z toho - při každé změně stejně přepisuje cestu ke kořeni. Návrh: dotáhnout
to tak, aby verzování bylo vlastnost FS, ne programu nad ním.

- **Hash obsahu u každého souboru a adresáře**, udržovaný FS při zápisu
  (Merkleho strom, BLAKE3 - rychlý a umí hashovat po částech). Zapnutelné
  pro subvolume, protože něco stojí.
- **Snapshot = commit:** neměnný kořen + autor, zpráva, rodiče. Historie je
  DAG, větve jsou pojmenované reference, nová větev nebo klon je CoW
  (okamžitý, bez kopírování dat).
- **Rozdíl dvou snapshotů v čase úměrném změně:** stejný hash podstromu =
  není třeba do něj lézt.
- **Žurnál změn:** uspořádaný proud změn v subvolume (jako USN žurnál NTFS
  nebo FSEvents). Pro build systémy, synchronizaci, indexování, `git status`
  bez procházení disku.
- **Transakce:** atomický zápis více souborů najednou (commit nebo nic).
- **Deduplikace** zadarmo díky hashům obsahu.
- **Programové API:** vedle cest i typované IPC rozhraní: transakce, dotazy
  na metadata, hashe, reflink kopie, rozdíly snapshotů, odběr změn.

**Interoperabilita s gitem:** git počítá ID objektů vlastním formátem (SHA-1
nebo SHA-256 přes `blob <velikost>\0obsah`), ty z BLAKE3 odvodit nejde.
Služba `git` proto ID počítá líně a cachuje je v metadatech souborů. Pracovní
strom je přímo FS (žádný oddělený index - stav zná FS ze žurnálu),
objekty repozitáře jsou snapshoty, packfily jen pro síťovou výměnu. Pro
existující nástroje adaptér na úložiště objektů (např. backend libgit2).

**Pořadí:** nejdřív samotný CoW FS (milník 6), pak hashe a DAG snapshotů,
pak služba pro git. Zbytek návrhu se upřesní při implementaci.

### Metadata a vyhledávání (návrh)

Cíl: velikost, typ a časy čehokoli okamžitě, výpis velké složky bez
čekání a hledání bez procházení disku.

- **Tabulka objektů (obdoba MFT v NTFS, ale jako B-strom):** každý soubor
  a adresář je záznam s pevným ID: velikost, časy, typ, hash obsahu, seznam
  extentů. Malé soubory (do ~3 KiB) leží přímo v záznamu, takže jejich
  čtení je jedna operace. B-strom místo pevného pole jako u MFT: roste
  i zmenšuje se, nefragmentuje se a snapshoty sdílí nezměněné uzly (CoW).
- **Adresáře** jsou B-stromy klíčované normalizovaným jménem (NFC +
  case folding) - vyhledání v O(log n). Položka adresáře nese i kopii
  nejčastějších metadat (velikost, typ, čas změny), takže výpis složky
  nemusí skákat do tabulky objektů (jako indexové položky NTFS).
- **Souhrny podstromu v každém adresáři:** celková velikost, počet souborů,
  poslední změna. Velikost složky je tak k dispozici okamžitě (žádné `du`).
  Aktualizují se při CoW zápisu, který cestu ke kořeni přepisuje stejně.
- **Indexy pro hledání**, udržované v téže transakci jako změna: jméno
  (n-gramy, hledání části jména), typ/přípona, velikost, čas změny, štítky
  a typované uživatelské atributy (klíč = hodnota). Dotaz přes API, např.
  "jméno obsahuje `faktura`, velikost > 1 MiB, změněno po 1. 1." bez
  procházení disku. Indexy jsou volitelné pro subvolume (stojí zápis).
- **Fulltext** (hledání v obsahu) je služba v userspace nad žurnálem změn,
  aby nezpomalovala zápis.

Další vylepšení, se kterými se počítá:

- průhledná komprese po extentech (zstd, lz4) podle typu dat,
- šifrování subvolume (klíč jako capability, ne heslo v FS),
- samoopravné ukládání: checksumy + druhá kopie metadat (a volitelně dat),
  při chybě čtení oprava z kopie,
- víc disků v jednom poolu (zrcadlení, rozšiřování za běhu),
- kvóty a rezervace pro subvolume,
- historie souboru zadarmo z DAG snapshotů (časová osa verzí, "undo"),
- start bez kontroly disku (CoW + transakce = disk je vždy konzistentní).

## Aplikace: instalace, aktualizace, odinstalace (návrh)

Cíl: jednoduché jako přenosná aplikace ve Windows, bezpečné jako sandbox na
mobilu, bez závislostního pekla linuxových balíčkovačů.

- **Jedna aplikace = jeden adresář** `/apps/<id>/` (vlastní subvolume):
  program, jeho knihovny a data, která k němu patří. Žádné sdílené
  knihovny mezi aplikacemi, žádné zápisy jinam. Uživatelská data aplikace
  leží v `/home/<uživatel>/apps/<id>/`.
- **Odinstalace = smazání těchto dvou adresářů.** Nic jiného v systému
  nezůstane, protože aplikace nikam jinam zapisovat nemůže (dostává jen
  capabilities ke svým adresářům).
- **Balíček** je jeden soubor (archiv + manifest): jméno, verze, vydavatel,
  podpis, požadované capabilities (síť, kamera, soubory uživatele, ...).
  Instalace = ověřit podpis, ukázat požadovaná oprávnění, rozbalit. Funguje
  dvojklikem na stažený soubor stejně jako z katalogu.
- **Oficiální katalog** je jen jeden ze zdrojů: služba, která umí hledat,
  stahovat a hlídat aktualizace. Aplikace mimo katalog jdou instalovat
  taky, systém jen jasně řekne, kdo je podepsal.
- **Aktualizace jsou atomické:** nová verze se rozbalí do nového snapshotu
  subvolume a přepne se najednou; když nová verze nenaběhne, vrátí se
  předchozí. Uživatel volí: automaticky, upozornit, nebo nikdy. Žádné
  aktualizace během práce, žádné restarty kvůli aplikacím.
- **Systém se aktualizuje stejně** (A/B subvolume), jen má vlastní zdroj.
- Windows aplikace dostanou totéž: instalace do vlastního adresáře s
  virtuálním `C:`, odinstalace = smazání.


Doplněno 2026-11-09 (odsouhlaseno, **[navrženo]**):

- **Kdo smí instalovat** **[navrženo]**: bez organizace každý sám; organizace
  nebo role správy může úroveň omezit (Volně / Z katalogu / Žádné, žádost
  o aplikaci), viz [Právo instalovat aplikace](sprava-organizace.md#právo-instalovat-aplikace).
- **Žádné instalační skripty.** Při instalaci se nespouští žádný kód
  aplikace. Vše je deklarace v manifestu a zaregistruje ji systém: ikona
  v liště a spouštěči, přípony souborů, akce do palety a menu, položky
  kontextových nabídek, `window.instances`.
- **Víc vstupních bodů v jednom balíčku**: okna (GUI), **příkazy
  terminálu** a služby na pozadí. Příkazy terminálu mají stejná metadata
  jako vestavěné příkazy shellu (popis, argumenty, příklady), takže
  fungují `help`, doplňování Tabem i paleta; v terminálu se objeví samy
  (žádné ruční `PATH` ani `sudo`), s ikonou aplikace v nápovědě.
  Oprávnění jsou společná pro balíček, nebo zúžená pro jednotlivý vstupní
  bod.
- **Data aplikace**: zapisovatelná data uživatele v
  `/home/<uživatel>/apps/<id>/`, mezipaměť zvlášť (systém ji smí kdykoli
  smazat), sdílená data pro všechny uživatele jen s oprávněním. Při
  aktualizaci aplikace FS udělá snímek jejích dat; návrat aplikace vrátí
  program i data do stejného bodu (žádná nová data ve starém programu).
  Převod formátu dat na novou verzi dělá aplikace sama.
- **Běhová prostředí (runtime)** pro velké společné části (Wine, sady
  knihoven): verzované podle **hlavní verze** (např. `wine 10`),
  aplikace žádá kompatibilní rozsah. Systém drží jen poslední opravnou
  verzi každé hlavní verze, bezpečnostní opravy dostanou všechny aplikace
  najednou, nepoužívaná hlavní verze se smaže. Bloky, které si aplikace
  přibalí, FS deduplikuje.
- **Multimédia jako systémová služba**: FFmpeg je součást systému
  (izolovaný proces za službou přehrávání a dekódování, viz
  [Jednotná rozhraní](rozhrani-zarizeni.md)), aplikace ho nelinkují
  a používají stabilní API služby. Různé verze FFmpegu u aplikací tak
  nevznikají; vlastní kodeky si přibalí jen aplikace, které je opravdu
  potřebují (např. střih videa).

## Vzdálený přístup (odsouhlaseno 2026-11-09)

Celé **[navrženo]**. Přenos obrazu a vstupu je pro oba režimy stejný
(kompozitor posílá poškozené oblasti, vstup jde jako umělý vstup
s capability); liší se pravidla.

- **Asistence (servis)** - někdo pomáhá v **běžící relaci**: pokaždé ji
  povolí člověk u počítače (jednorázový kód / pozvánka, časový limit);
  výchozí jen sledování, ovládání zvlášť; trvalý indikátor „Obrazovku
  sleduje / ovládá: …“ s okamžitým ukončením; bezpečná zkratka asistenci
  vždy ukončí; systémové dialogy (zvýšení oprávnění, hesla) vzdáleně
  ovládat nejde, pokud to výslovně nepovolí.
- **Vzdálená práce** - majitel účtu na svém počítači odjinud: místo
  souhlasu na místě **přihlášení** (heslo + druhý faktor: FIDO2 nebo
  spárované zařízení); obrazovka u počítače je zamčená s textem „Počítač je
  používán vzdáleně“ **bez obsahu**; převzít jde jen přihlášením (stejný
  účet = vzdálená relace se odpojí); povolení v nastavení účtu (které účty,
  zařízení, časy; výchozí vypnuto); audit (kdy, odkud, jak dlouho - nikdy
  obsah) vidí majitel účtu a správce. Pracuje-li u počítače jiný uživatel,
  běží vzdálená relace odděleně a on vidí jen to, že je připojený vzdálený
  uživatel.
- **Etapy**: (1) vzdálený terminál - relace shellu přes TLS (jako SSH),
  hned užitečné pro vývoj na skutečném HW; (2) server VNC (RFB)
  v kompozitoru pro kompatibilitu s běžnými klienty; (3) vlastní
  efektivní protokol (strom vrstev, kódování videa na GPU, přizpůsobení
  lince), případně RDP.
- **Rozlišení**: vzdálená práce běží v samostatné relaci na virtuálním
  výstupu, jehož rozlišení, měřítko a frekvence **řídí klient** (připojení
  ze 4K monitoru = relace ve 4K; změna velikosti okna klienta = změna
  rozlišení za běhu). Místní monitor tím není dotčen. Asistence sdílí
  místní relaci, takže má místní rozlišení a klient obraz jen škáluje.
- Agenti AI vzdálený obraz nepotřebují - používají API akcí.

## Grafika

> Podrobný návrh a stav: [Grafika a okna (GUI)](gui.md).

- Kompozitor v userspace (koncept Waylandu), klienti renderují do bufferů
  a předávají je přes channel.
- Vulkan-first, HiDPI se zlomkovým škálováním, dotyk jako výchozí vstup.
- Ovladače GPU:
  - userspace část (Mesa: Vulkan driver, kompilátor shaderů) se portuje
    přes vrstvu winsys,
  - kernelovou část (v Linuxu DRM: správa GPU paměti, odesílání příkazů,
    firmware) nelze jen přeložit, je hluboce svázaná s Linuxem; u nás bude
    jako vlastní userspace ovladač psaný podle linuxového kódu.
- Postup: virtio-gpu (Venus) v QEMU, pak jedna rodina reálných GPU
  (nejspíš Intel).
- **Cesta podobná Waylandu, ne X11:** kompozitor jen skládá buffery
  klientů; aplikace nevidí cizí okna ani vstup; snímání obrazovky
  a nahrávání jen přes capability (systém ukáže, kdo právě snímá).
- **Jedna nativní knihovna UI** (deklarativní, Rust) místo dvou
  konkurenčních jako GTK a Qt: jednotný vzhled, přístupnost a lokalizace
  pro všechny; vrstva Windows (`user32`/`gdi32`) se na ni mapuje.
- **Návrhy k odsouhlasení:**
  - **Okno ukazuje oprávnění:** ikona v titulku řekne, ke kterým složkám,
    síti nebo kameře má aplikace právě přístup; jedním klikem odebrat.
  - **Systémové dialogy nepodvrhnutelné:** dialog oprávnění nebo hesla
    kreslí kompozitor v oddělené vrstvě (aplikace ho nepřekreslí ani
    nenapodobí).
  - **Rozpracovaný stav aplikací přežije restart:** aplikace ukládá stav
    UI do vlastního datasetu; po aktualizaci nebo pádu se okna vrátí.
  - **Plynulost jako požadavek:** viz [Plynulost uživatelského
    rozhraní](#plynulost-uživatelského-rozhraní-plán) - termíny snímků,
    QoS a dědění priority přes IPC.

## Rozhodnutí k milníkům 6a-6d (odsouhlaseno)

| # | Otázka | Rozhodnutí |
|---|---|---|
| 1 | protokol terminálu | [ověřeno v QEMU] |
| 2 | jazyk shellu | [ověřeno v QEMU] |
| 3 | co posílá aplikace kompozitoru | [ověřeno v QEMU] |
| 4 | dekorace oken | [ověřeno v QEMU] |
| 5 | API akcí aplikací | [ověřeno v QEMU] |
| 6 | pořadí | **6a vstup -> 6b terminál -> 6c GUI -> 6d AI**; primitiva pro AI přicházejí průběžně s FS v3 a terminálem |

### Vstup: dva proudy a umělý vstup

- Aplikace dostává **fyzické klávesy** (kód nezávislý na rozložení - hry,
  zkratky) a zvlášť **vložený text** (z rozložení a metody zadávání: mrtvé
  klávesy, čínština, emoji, diktování). Rozložení a metody zadávání jsou
  jedna systémová služba, ne kód v každé aplikaci.
- `inputd` předává události jednomu vlastníkovi stanice (konzole, později
  kompozitor), ten je rozdělí oknům; bezpečnou zkratku zachytí `inputd`
  ještě před ním.
- **Umělý vstup** (automatizace, vzdálená plocha, AI agent) jen přes
  capability „vkládat vstup“; systém viditelně ukáže, že klávesnici ovládá
  někdo jiný.

### Terminál: líné undo a relace

- **Líný snapshot:** shell si u FS vyžádá snapshot až při první změně, kterou
  proces příkazu udělá - čtecí příkazy nestojí nic, každá změna jde vrátit.
- **Relace patří službě:** běžící příkaz přežije zavření i pád okna
  terminálu a jde se k němu připojit (i vzdáleně stejným strukturovaným
  protokolem, ne SSH s escape sekvencemi).
- Roura mezi procesy nese **binární proud záznamů se schématem**; program
  v manifestu deklaruje vstup a výstup, shell zná typy předem (doplňování,
  kontrola, převod na text až na konci).

### Vlastní vzhled okna (vlastní titulek)

Aplikace někdy chce okno po svém - karty v titulku (prohlížeč), vlastní
lišta (editor, přehrávač), okno bez rámu (hra, widget). Jde to, ale
důvěryhodné prvky zůstávají systému:

| Režim | Kdo kreslí | Co si systém nechá |
|---|---|---|
| **standardní** (výchozí) | rám a titulek systém | vše |
| **vlastní titulek** | aplikace kreslí i plochu titulku (karty, tlačítka, vyhledávání) | **odznak důvěry** (identita aplikace + co právě smí: složky, síť, kamera) na pevném místě, který aplikace nepřekreslí; **tlačítka okna** (zavřít, minimalizovat) kreslí systém, aplikace jen zvolí stranu a barvu; přesun a změna velikosti přes **deklarované oblasti** (aplikace řekne „tady se okno táhne“, „tady je tlačítko“) - kompozitor tak funguje i při zaseknuté aplikaci |
| **bez rámu / celá obrazovka** | vše aplikace | odznak se ukáže při najetí k okraji a vždy při změně oprávnění; bezpečná zkratka a systémové dialogy fungují vždy |

- **Systémové dialogy** (oprávnění, heslo, platba) kreslí kompozitor ve
  zvláštní vrstvě nad všemi okny, se ztlumením zbytku obrazovky a odznakem,
  který aplikace nemůže vykreslit (vrstvu nad ztlumením smí kreslit jen
  systém). Napodobenina v okně aplikace tak vždy vypadá jinak.
- Plocha titulku nese strom přístupnosti jako zbytek okna, takže vlastní
  titulek je přístupný stejně jako standardní.
- Podobně to dělá macOS (obsah až do titulku, tlačítka kreslí systém)
  a Windows (rozšíření obsahu do rámu); navíc je u nás odznak oprávnění
  a deklarované oblasti místo testování kliknutí v aplikaci.

## Vstup: klávesnice a myš

> Hotovo v 6a (virtio-input, `inputd`, rozložení US a CZ, bezpečná
> zkratka Ctrl+Alt+Delete); podrobně v [Vstup](vstup.md).


- **Služba vstupu** (`inputd`) v userspace: ovladače zařízení posílají
  události (klávesa, pohyb, tlačítko, kolečko, dotyk) jednotným protokolem
  přes kanál; služba je převádí podle rozložení klávesnice a předává
  **jen tomu, kdo má fokus** (terminál, kompozitor). Žádná aplikace
  nečte vstup globálně (ochrana proti keyloggerům).
- **Ovladače, postup:** virtio-input (klávesnice, myš; hotovo) v QEMU -
  PS/2 (hotovo; vnitřní klávesnice notebooků a emulace USB ve firmwaru) -
  USB HID přes vlastní ovladač xHCI (fáze 1-4 hotové: řadič, huby, HID
  s parserem reportu, hotplug, ověření nového zařízení; viz [USB](usb.md)) - USB HID přes vlastní ovladač
  xHCI (USB stack je velká samostatná práce).
- **Rozložení:** česká a anglická v první verzi, skládání diakritiky
  (mrtvé klávesy), Unicode vstup.
- **Bezpečná klávesová zkratka** (jako Ctrl+Alt+Del ve Windows): zachytí ji
  jen systém, aplikace ji nepodvrhne - pro odemčení, potvrzení v dialogu
  oprávnění a správce úloh.

## Shell a chytrý terminál (návrh)

> Odsouhlasená rozhodnutí: [Rozhodnutí k milníkům 6a-6d](#rozhodnutí-k-milníkům-6a-6d-odsouhlaseno).
>
> **Stav (6b):** jazyk, líné undo, „ukaž, co se stane“, zámek nebezpečných
> operací, manifest `needs`, doplňování, historie, vysvětlení chyb, nativní
> protokol a služba relací jsou hotové. Popis je na stránce
> [Shell a terminál](navrh-shell.md#terminál-a-služba-relací), tam je i
> [stav zapojení](navrh-shell.md#stav-zapojení) (init, `inputd`, framebuffer).

Cíl: terminál, který je pohodlnější než dnešní a využívá, co umí náš FS
a capabilities.

| Funkce | Co dělá | Na čem stojí |
|---|---|---|
| **strukturovaný výstup** | příkazy vracejí tabulky a objekty (soubor, proces, síťové spojení), ne text; filtrování, řazení a sloupce bez `grep`/`awk`; převod na text jen pro výpis | protokol mezi shellem a programy (typovaný proud) |
| **undo každého příkazu** | před příkazem, který mění soubory, levný snapshot dotčeného datasetu; „vrať poslední příkaz“ | snapshoty, žurnál změn |
| **„ukaž, co se stane“** | nebezpečný příkaz (hromadné mazání, skript, instalace) běží v klonu složky, terminál ukáže diff, převezme se po potvrzení | klony, diff, převzetí změn (funkce „zkusit bokem“) |
| **oprávnění při spuštění** | shell ví z manifestu, co příkaz potřebuje (složka, síť), a předá jen to; nový nárok = dotaz | capabilities |
| **doplňování podle typů** | ví, že argument je cesta k souboru `.toml`, PID nebo jméno snapshotu, a doplňuje jen platné hodnoty | popis argumentů v manifestu programu |
| **vysvětlení chyb** | u chyby ukáže kód, význam a co dělat (z dokumentace chyb a hlášek) | `docs/chyby.md`, `hlasky.md` |
| **historie s kontextem** | historie příkazů i s pracovní složkou, výsledkem a dobou; hledání v ní i podle obsahu | žurnál, index |
| **bloky výstupu** | každý příkaz je samostatný blok (sbalit, kopírovat, znovu spustit, porovnat dva běhy) | terminál, ne shell |
| **asistent** (volitelný) | „najdi velké soubory starší než rok“ -> navržený příkaz, spustí se až po potvrzení a v náhledu | služba AI (níže) |

Návrhy navíc k odsouhlasení:

- **Zámek nebezpečných operací:** příkaz, který by smazal nebo přepsal
  víc než N souborů mimo dočasné složky, se vždy spustí přes „ukaž, co se
  stane“ - i v ostrém režimu stačí jedno potvrzení, ale nikdy naslepo.
- **Relace přežijí restart terminálu:** běžící příkaz patří službě relací,
  ne oknu; po pádu nebo zavření okna se jde vrátit (jako tmux, ale
  vestavěně).
- **Kompatibilita:** klasický textový režim pro skripty a POSIX nástroje
  (C/C++ z milníku jazyků) - strukturovaný výstup je nadstavba, ne náhrada.

## Přehled úloh (odsouhlaseno)

Všechno, co běží na pozadí, je na **jednom místě**: úlohy z terminálu
(`async`, `bg`), systémové služby, dlouhé operace FS (scrub, deduplikace,
kontrola), akce aplikací a později agentů AI. Nic neběží „ve vzduchoprázdnu“.

| Část | Co dělá | Kdo ji dělá |
|---|---|---|
| **joby v jádře** | skupina procesů s rozpočty (paměť, porty, DMA); strom „kdo spustil koho“ | hotovo (síť) |
| **služba úloh `taskd`** | jeden seznam úloh: lidsky čitelný název, **kdo spustil** (uživatel, skript, aplikace, služba, agent), stav, průběh, odhad, spotřeba z rozpočtu jobu, akce (připojit, pozastavit, zrušit, log); dokončené úlohy chvíli zůstanou i s výsledkem a chybou | hotovo (vlákno shellu 6b) |
| **příkaz `tasks`** | strukturovaná tabulka (`tasks \| where owner == "agent"`), `attach`, `cancel`; panel úloh v terminálu, upozornění na dokončení nebo chybu | hotovo (vlákno shellu 6b) |
| **správce úloh v GUI** | okno se stejnými daty, ikona „běží N úloh“ v liště | vlákno GUI (6c) |

- **Registrace:** úlohy se při vzniku registrují samy (shell, supervisor,
  služby, API akcí). Proces bez registrace se v seznamu objeví taky, jako
  „neznámý proces v jobu X“ - nic nezůstane skryté. Každá aplikace
  s manifestem (aplikace plochy, vnější a disková ze spouštěče, program
  z terminálu) má úlohu s názvem a id z manifestu a svým jobem; procesy
  jeho podjobů (pomocné procesy od launchd) jsou procesy téže úlohy, ne
  neznámé (`taskcore::Core::attribute`). Úloha skončí, až skončí všechny
  **[ověřeno v QEMU]** (sady `ucty`, `sit potomka`).
- **Oprávnění:** uživatel vidí své úlohy, cizí a systémové jen s právem.
  Úlohy spuštěné agentem AI jsou výrazně označené (viz [AI v systému](#ai-v-systému-návrh)).

### Stav implementace (hotovo)

```text
shell (shsess) ──producent──▶ taskd ◀──producent── init (služby, aplikace)
fsd (scrub, údržba) ──▶       │ ▲                   │ watch: joby aplikací
                              ▼ │ klient            ▼
             tasks, panel (Ctrl-T) · správce úloh v GUI · ikona v liště
```

- **Služba `taskd`** (`user/taskd`, jádro `libs/taskcore` s testy na
  hostiteli, protokol `libs/taskproto`): jeden seznam úloh v paměti.
  Dokončené úlohy zůstanou s výsledkem nebo chybou: nejvýš 100 posledních
  a nejdéle 30 minut. Výsledky důležitých operací zůstávají i jinde (blok
  v terminálu, log služby, žurnál FS), proto taskd hotové úlohy na disk
  nezapisuje.
- **Kanály razí jen init** (řídicí kanál taskd): klient s identitou,
  rozsahem a relací uživatele (vlastní úlohy / všechny; řídit: nic, vše
  viditelné, nebo jen své - `client <identita> <all> <0|1|own>
  [relace]`), producent s identitou a relací (`producer <identita>
  [relace]`), sledovaný job. Relace shellu dostane kanály přes termd
  a registr relací (`RegMsg::TasksReq`, init je razí s relací
  uživatele), fsd zprávou `tasks` na řídicím kanálu.
- **Vlastnictví = relace uživatele, ne řetězec identity**
  (`taskcore::Scope::session`): klient s relací vlastní právě úlohy
  producentů své relace (aplikace, programy, stahování a kopírování
  relace, shell), bez ohledu na identitu; systémové úlohy (služby, fsd,
  neznámý proces) a úlohy cizích relací řídit nesmí. Klient bez relace
  (záložní konzole, testy) vlastní úlohy producentů své identity.
  Aplikace relace hlásí init producentem vyraženým s relací
  (`tasks_apps`), každá umí Zrušit: init ukončí její job a úlohu označí
  jako zrušenou **[ověřeno v QEMU]** (test `ulohy: Spravce uloh ridi jen
  aplikace sve relace`: vlastní aplikace ano, cizí relace, systémová
  úloha a lišta bez práva řízení ne; host `taskcore`
  `session_owns_app_tasks_not_system_or_other_sessions`). Pomocný proces
  relace (`files-copy`, `tasks::AppKind::Helper`) Zrušit nemá - ruší se
  jeho jednotlivé úlohy (kopie), ne služba, bez které by aplikace relace
  do odhlášení nefungovaly (test `ulohy: pomocny proces relace nejde
  zrusit, jeho kopie ano`). Skončí-li taskd, init zavřený kanál
  producenta zahodí i s jeho úlohami (supervisor se netočí naprázdno;
  test `ulohy: zavreny kanal producenta se zahodi`; společná kontrola
  zavřeného kanálu `supervisor::peer_closed`). Ukončení aplikace relace
  tlačítkem v okně Správce úloh se skutečným kanálem taskd ověřuje test
  `compd: Spravce uloh relace ukonci aplikaci relace tlacitkem Zrusit`
  **[implementováno]**.
- **Odběr:** snímek a události s pořadovým číslem. Změnu úlohy, kterou
  klient nevidí, dostane jako `Removed(id)` - čísla jdou bez děr
  a navázání od `since` funguje (posledních 512 změn, jinak nový snímek).
- **Producenti:** shell (úlohy `async` s blokem a zrušením, `bg`),
  supervisor (stav služeb: běží, restart, vzdáno, zastaveno), init
  (aplikace s oknem i s jejich jobem), fsd (scrub s průběhem a výsledkem,
  defragmentace a deduplikace v nečinnosti). Akci (zrušit) taskd předá
  producentovi, jen když ji úloha umí a volající smí. fsd hlásí stav
  nejvýš jednou za 500 ms; scrub, který začal i skončil mezi dvěma
  hlášeními (malý svazek), pozná podle nového konce běhu a úlohu založí
  i ukončí s výsledkem dodatečně (dřív v přehledu chyběl).
  **[ověřeno v QEMU]**
- **Neznámý proces:** taskd každé 2 s projde procesy sledovaných jobů
  (syscall `JOB_PROCESSES`, čas CPU a paměť jobu). Proces v jobu, který
  žádná běžící úloha nehlásí, je úloha původu `unknown`; úloha s jobem
  bez živých procesů skončí.
- **Správce úloh v GUI** (`gui-tasks`) v běžném běhu spouští init
  s kanálem klienta své relace (`tasks::client_session`): vidí všechny
  úlohy (stejně jako ikona úloh v liště), řídit smí jen úlohy své relace
  **[ověřeno v QEMU]**. Panel Úlohy v liště jen ukazuje (lišta není
  relace; řídí Správce úloh v relaci) **[implementováno]**.
- **Shell:** `tasks` vrátí tabulku (`tasks | where owner == "service"`),
  `tasks cancel|pause|resume <id>`, `tasks log <id> -n 50`. V okně panel
  úloh (Ctrl-T: šipky, `c` zrušit, `p` pozastavit, `r` pokračovat), ve
  stavovém řádku „úlohy N“ a upozornění na dokončení nebo chybu.

⚠️ **Omezení:** pozastavení zatím žádný producent neumí (taskd vrátí
`NOT_SUPPORTED`; aplikace umí jen Zrušit); tlačítka řízení v panelu
Úlohy v liště jsou neaktivní (kompozitor zatím nemá kanál své relace);
procesy ve vnořeném
jobu aplikace jsou neznámé (patří k úloze jen procesy přímo v jejím jobu).

## AI v systému (návrh)

> Odsouhlasené pořadí a API akcí: [Rozhodnutí k milníkům 6a-6d](#rozhodnutí-k-milníkům-6a-6d-odsouhlaseno).

Jádro o AI nic neví. Systém ale dává **primitiva, díky kterým je AI agent
bezpečný**, a nad nimi volitelné služby.

| Primitivum | Proč pro agenta |
|---|---|
| capability jen ke konkrétní složce | agent nevidí nic, co mu uživatel nedal |
| práce v klonu, výsledek jako diff | změny agenta se převezmou až po kontrole, nebo zahodí jedním krokem |
| podmíněné uložení (očekávaná revize) | agent tiše nepřepíše změnu uživatele nebo jiného nástroje |
| audit a žurnál s identitou aplikace | je vidět, co agent četl a změnil; jeho změny jdou vybraně vrátit |
| kvóty a priority (QoS, I/O) | agent nezahltí disk ani CPU, UI zůstane plynulé |
| síť jen přes capability | agent nepošle data ven bez povolení |

Služby nad tím (pořadí podle užitku):

1. **Služba modelů** (`aid`): lokální inference (CPU, později GPU/NPU),
   plánování výpočetních zdrojů mezi aplikacemi, jednotné API; cloudové
   modely jen jako volba uživatele a jen přes capability sítě.
2. **Sémantické vyhledávání:** index obsahu souborů (vektory) jako služba
   nad žurnálem změn, respektuje oprávnění (agent najde jen to, co smí
   číst).
3. **Asistent** v terminálu a průzkumníku: navrhuje příkazy a akce,
   provádí je přes „ukaž, co se stane“.
4. **Agentní relace:** spuštění agenta nad projektem = automaticky klon,
   capability jen k němu, audit zapnutý, na konci diff k převzetí.

⚠️ **Rizika (řečená předem):**

- **Podvržené pokyny** ve zpracovávaných datech (dokument nebo web, který
  agentovi „přikáže“ něco udělat): proto agent nikdy nedostane víc
  oprávnění, než si uživatel výslovně vybral, a nevratné akce potvrzuje
  člověk.
- **Soukromí:** výchozí jsou lokální modely; poslání dat do cloudu je
  viditelná volba.
- **Výkon:** modely jsou velké; běží v `background` QoS a s kvótou paměti.

## Konfigurace

- Konfigurace psaná člověkem: **TOML** (komentáře, čitelnost), validace
  proti schématu v konfigurační službě.
- Verzovaná jako součást snapshotu FS, rollback zadarmo. Žádné registry.
- Stav zapisovaný programy si volí každá služba sama.

## Windows vrstva

Samostatná personalita v userspace nad libos. Dobré NT koncepty mají
nativní protějšek, protože jsou dobré samy o sobě, ne kvůli Windows:

| Windows | Nativně |
|---|---|
| HANDLE | handle (vrstva si drží vlastní tabulku kvůli NT sémantice) |
| WaitForMultipleObjects | `wait_many` |
| IOCP | `Port` |
| Section | `MemoryObject` |
| VirtualAlloc | `AddressRegion` |
| Job | `Job` |
| SEH | výjimka doručená na exception channel (obecný mechanismus i pro debuggery) |
| TEB přes GS | obecný syscall pro thread-local bázový registr (nativně TLS) |
| APC | jen ve vrstvě, přes alertable čekání |
| UTF-16 | převod na hranici vrstvy |
| `C:\...` | překlad na cestu v sandboxu |
| registry | soubor v sandboxu, obsluhuje služba vrstvy |

Každá aplikace má adresář s virtuálním `C:` a vlastními registry.
Odinstalace = smazání adresáře.

### Horní patro z Wine, spodní naše

**Stav: [navrženo]** (rozhodnuto 2026-11-13, nahrazuje původní plán
vlastních `kernel32`/`ntdll`).

<figure class="diagram">
<svg viewBox="0 0 780 300" xmlns="http://www.w3.org/2000/svg" role="img" aria-label="Vrstvy Windows vrstvy">
<defs><marker id="wv1" viewBox="0 0 10 10" refX="9" refY="5" markerWidth="7" markerHeight="7" orient="auto"><path class="arrow" d="M0,0 L10,5 L0,10 z"/></marker></defs>
<rect class="box" x="10" y="10" width="760" height="44" rx="6"/>
<text class="t b" x="390" y="37" text-anchor="middle">Windows aplikace (.exe, .dll) ve vlastní složce s virtuálním C:</text>
<rect class="ok" x="10" y="74" width="760" height="56" rx="6"/>
<text class="t b" x="390" y="97" text-anchor="middle">horní patro: DLL z Wine beze změny (PE)</text>
<text class="m" x="390" y="117" text-anchor="middle">kernel32 · kernelbase · user32 · gdi32 · comctl32 · ucrtbase · ... · DXVK (d3d9-11 -> Vulkan)</text>
<rect class="acc" x="10" y="150" width="760" height="70" rx="6"/>
<text class="t b" x="390" y="173" text-anchor="middle">spodní patro: naše (Rust)</text>
<text class="m" x="390" y="193" text-anchor="middle">PE loader · spodní část ntdll · služba vrstvy místo wineserver</text>
<text class="m" x="390" y="210" text-anchor="middle">ovladače Wine: grafika → compd, zvuk → audiod</text>
<rect class="box" x="10" y="240" width="760" height="50" rx="6"/>
<text class="t b" x="390" y="262" text-anchor="middle">libos a služby systému</text>
<text class="m" x="390" y="280" text-anchor="middle">handly · wait_many · Port · MemoryObject · AddressRegion · Job · kanál výjimek · fsd · netd · compd · audiod</text>
<line class="ln" x1="390" y1="54" x2="390" y2="70" marker-end="url(#wv1)"/>
<line class="ln" x1="390" y1="130" x2="390" y2="146" marker-end="url(#wv1)"/>
<line class="ln" x1="390" y1="220" x2="390" y2="236" marker-end="url(#wv1)"/>
</svg>
<figcaption>Win32 přebíráme z Wine, vlastní práce je jen na hranici se systémem.</figcaption>
</figure>

Win32 jsou desítky tisíc funkcí a Wine je na nich třicet let práce.
Vlastní `kernel32` nebo `user32` by byla slepá ulička. Wine dnes překládá
skoro všechny knihovny jako běžné Windows DLL (PE), které se systémem pod
sebou mluví jen přes úzké rozhraní: spodní část `ntdll` a službu
`wineserver`. **Toto rozhraní napíšeme sami v Rustu nad našimi objekty**
(tabulka výše), zbytek převezmeme beze změny:

- **horní patro (převzaté, LGPL):** DLL z Wine, `ucrtbase`, DXVK
  (Direct3D 9-11 na Vulkan); běží jako běžný proces, licence nevadí,
- **spodní patro (naše):** PE loader, spodní část `ntdll` (systémová
  volání Wine na naše handly, `wait_many`, `Port`, `MemoryObject`),
  **služba vrstvy** místo `wineserver` (sdílený stav mezi procesy jedné
  aplikace: pojmenované objekty, okna, registry), grafický ovladač Wine
  nad `compd` a zvukový nad `audiod`,
- **co neděláme:** celé Wine nad POSIX vrstvou (jako port na macOS) -
  potřebovalo by skoro úplný Unix (signály, `mmap` na pevné adresy, ptrace),
  který kvůli tomu stavět nechceme.

**Předpoklady** (bez nich Wine nenaběhne):

1. Rust std fáze 2 a C knihovna (`cstd`) - nástroje a sestavení Wine.
2. Správa paměti: rezervace adresního prostoru na pevných adresách,
   stránky na požádání, CoW, W^X s oprávněním „smí JIT“ v manifestu (.NET,
   prohlížeče).
3. TEB přes registr GS na x86_64: jádro dnes GS používá pro data CPU
   (`swapgs`), potřebuje čistý návrh.
4. Doručení výjimek (SEH) na kanál výjimek a pozastavení vlákna se čtením
   a zápisem kontextu.

Podrobný návrh s otázkami a etapami W0-W7:
[Windows vrstva](windows-vrstva.md) **[navrženo]**.

**Postup:**

1. **v1 (milník 5):** PE loader a spodní `ntdll`, konzolové .exe
   (např. `cmd` z Wine, malé nástroje), terminál přes adaptér VT.
2. Služba vrstvy (`wineserver`) - víc procesů jedné aplikace, pojmenované
   objekty, registry.
3. **v2 (milník 8):** GUI přes grafický ovladač nad `compd`, zvuk.
4. DXVK a hry (Vulkan: Venus v QEMU, na HW ovladače GPU).

**Omezení:** jen x86_64 (na ARM by bylo potřeba emulovat x86, např.
FEX nebo box64 - až výrazně později, výslovně jako omezení podle pravidla
dvou architektur); 32bitové aplikace až přes režim WoW64 nového Wine.

### Proton

Proton (Valve) není jiná vrstva než Wine, je to **distribuce Wine pro hry**:
vlastní větev Wine se záplatami, DXVK (Direct3D 9-11 na Vulkan),
VKD3D-Proton (Direct3D 12 na Vulkan) a rychlejší synchronizace (fsync nad
futexy). Pro nás: horní patro jde brát z běžného Wine (aplikace) i z Wine
od Protonu (hry), spodní patro je stejné. DXVK a VKD3D-Proton převezmeme
v obou případech, synchronizaci mapujeme na `wait_many` a futex. Steam by
běžel jako windowsový klient ve Wine. **Riziko:** hry s anti-cheatem
(EasyAntiCheat, BattlEye) na neznámém systému často nepoběží - je to
politika výrobců, ne technika.

## Převzetí cizího software: pořadí

**Stav: [navrženo]** (rozhodnuto 2026-11-14). Co musí být hotové, aby šlo
převzít hotové programy (FFmpeg, Wine/Proton, SDL, prohlížeč). Každý krok
stojí na předchozím:

| # | Krok | Proč | Stav |
|---|---|---|---|
| 1 | Rust std fáze 2: procesy, roury, síť ([Rust std](rust-std.md)) | aplikace v Rustu bez úprav, ověření na hotových crates | [ověřeno v QEMU] |
| 2 | C knihovna `cstd` a vrstva POSIX: `malloc`, `pthread`, soubory, sockety, čas, `stdio`, matematika | bez ní nic v C/C++ | [ověřeno v QEMU] |
| 3 | Správa paměti: `mmap`, rezervace adresního prostoru na pevné adresy, stránky na požádání, CoW, W^X s oprávněním „smí JIT“ | Wine, prohlížeče, .NET | [ověřeno v QEMU] |
| 4 | Dynamické linkování: zavádění sdílených knihoven (ELF `ET_DYN`) | Wine a většina C/C++ projektů | [ověřeno v QEMU] |
| 5 | Doručení výjimek (SEH, signály) a pozastavení vlákna se čtením a zápisem kontextu | Wine, ladicí nástroje | [ověřeno v QEMU] |
| 6 | SDL 3 nad kompozitorem a `audiod` ([SDL](sdl.md)) | jeden port otevře hry a multimediální aplikace | [ověřeno v QEMU] |
| 6a | Grafické a video základy v jádře: objekt plotu, sdílený buffer, DMA po kusech s mapováním do IOMMU, třída render ([Grafika NVIDIA a AMD](gpu-amd-nvidia.md#vlivy-na-základy), body 1, 2, 4, 8) | ploty a buffery bez kopie pro video (FFmpeg), kompozitor, Vulkan a ovladače GPU; `dma-fence` z Linuxu je GPL, potřebujeme vlastní | [ověřeno v QEMU] |
| 7 | FFmpeg jako izolovaný proces (LGPL), pak přehrávač | multimédia | [navrženo] |
| 7a | Běhové prostředí C++: libc++, libc++abi, libunwind, výjimky C++ (LLVM, Apache-2.0 s výjimkou LLVM) nad `cstd` a výjimkami | Wine, prohlížeče (Ladybird, SpiderMonkey v Servo), LLVM a rustc v systému | [navrženo] |
| 8 | Windows vrstva (Wine/Proton nad naším spodním patrem, viz výše) | aplikace a hry pro Windows | [navrženo] |
| 9 | Vulkan na skutečném HW: Intel nativně, NVIDIA vlastním ovladačem pro GSP ([návrh](gpu-amd-nvidia.md)), AMD přes LinuxKPI | DXVK/VKD3D a hry na železe (v QEMU zatím Venus) | [navrženo] |

Kroky 2-5 se dají částečně souběžně (paměť je jádro, `cstd` userspace),
ale `cstd` potřebuje `mmap` z kroku 3 pro většinu reálných programů.

## Chyby a logování

Cíl: každou chybu jde dohledat - co se stalo, kde, na kterém CPU a kdy.

- **Chyby:** jeden typ pro jádro i userspace (`libs/abi`), stabilní
  číselné kódy, které jsou zároveň návratovými kódy syscallů. Kontext se
  loguje v místě vzniku. Všechny kódy: [chyby.md](chyby.md).
- **Log jádra:** úrovně, čas, CPU, modul, místo ve zdrojáku; filtr globálně
  i pro moduly; kruhový buffer; bez alokace. Podrobnosti:
  [jadro.md](jadro.md#logování), hlášky: [hlasky.md](hlasky.md).
- **Fatální chyby:** panika i výjimka vypíšou zprávu, registry a zásobník;
  xtask adresy přeloží na jména funkcí.
- Později: služba logu v userspace, strukturované záznamy (klíč = hodnota),
  persistentní log na disku, úrovně z příkazové řádky jádra.

## Text a konce řádků (odsouhlaseno 2026-11-08)

Konec řádku je v celém systému **LF (`
`)** - výstupy služeb, logy,
konfigurace, protokoly, zdrojáky. Je to standard Rustu, gitu, webu, JSONu
a Unixů; CRLF by znamenal převody všude jinde.

1. **Uvnitř systému jen `
`.** **[navrženo]** jako pravidlo; nové kódy ho
   dodržují.
2. **Tolerantní čtení**: nástroje přijmou i `
` (soubor z Windows,
   vložený text) jako jeden konec řádku a osamocené `
` na konci řádku
   nezobrazují jako smetí.
3. **Soubory se nikdy tiše nepřepisují**: editor zachová styl otevřeného
   souboru; převod jen na požádání (příkaz, volba při uložení).
4. **Terminál**: `
` = nový řádek a návrat na začátek (jako moderní
   terminály); samotné `
` vrátí kurzor na začátek řádku (průběžný
   ukazatel postupu).
5. **Výměna se světem**: `osfs` (sdílení FS s Windows) ani git konce řádků
   nepřevádějí; převod je volitelný v nástroji.
6. **Strukturovaný výstup shellu** (tabulky, záznamy) konce řádků nenese;
   vznikají až při převodu hodnoty na text pro zobrazení.

### Kódování textu

Kódování textu v celém systému je **UTF-8 bez BOM** (Rust, jména souborů -
normalizovaná na NFC, protokoly, logy, konfigurace, terminál).
**[implementováno]** pro jména a vnitřní text, pravidla čtení
**[navrženo]**:

- **Tolerantní čtení**: BOM na začátku UTF-8 se přeskočí; UTF-16 (podle
  BOM, např. soubory z Windows) se při čtení převede; neplatné bajty se
  zobrazí náhradním znakem `U+FFFD`, nic nespadne.
- **Soubory se nikdy tiše nepřevádějí**: editor zachová kódování
  otevřeného souboru; převod jen na požádání (`convert`).

## Konvence kódu

Viz [sestaveni.md](sestaveni.md#konvence-kódu). Komentáře v kódu česky,
dokumentace česky i anglicky (`docs/cs`, `docs/en`).

## Cizí kód a licence

- Licence projektu `MIT OR Apache-2.0`.
- **Kód pod GPL** (rozhodnuto 2026-11-14, **[navrženo]**) smí být převzat
  i přeložen do Rustu, ale jen v oddělené složce `gpl/` (licence
  GPL-2.0-only) a jen jako samostatný proces ovladače, který mluví se
  systémem zprávami přes veřejný protokol. Nikdy v jádře, `libs/`,
  službách ani aplikacích; ovladač z `gpl/` smí používat naše knihovny, ne
  naopak. Podle FAQ FSF jsou procesy komunikující jen přes IPC samostatná
  díla. ⚠️ Výklad není soudně vyzkoušen; před komerčním šířením ho nechat
  posoudit právníkem. Pravidla: [Ovladače](ovladace.md#pravidla-zdrojů-a-licencí).
- Převzít smíme cokoli (Mesa, DXVK, VKD3D, ...), kde psaní vlastního
  nedává smysl. Dlouhodobě směřujeme k vlastním komponentám.
- Písmo systému Tuffy (Thatcher Ulrich) je public domain
  (`libs/font/fonts/Tuffy.ttf`); písmo terminálu Noto Sans Mono je
  pod licencí OFL (crate `noto-sans-mono-bitmap`).

## Platformy

1. QEMU x86_64 + OVMF (hlavní vývoj)
2. reálné x86_64 PC
3. QEMU aarch64 `virt`
4. Raspberry Pi, PinePhone (Pro)

aarch64 běží v QEMU `virt` (milník 9, viz [implementace
aarch64](#implementace-aarch64-qemu-virt)); Raspberry Pi přijde později
jako další platforma téže architektury.

## Rozhraní architektury

Cíl: **port na jinou architekturu = napsat novou implementaci jednoho
rozhraní**, ne přepisovat půlku jádra. Všechno, co závisí na procesoru nebo
na jeho okolí (přerušení, časovače, stránkování, start CPU, IOMMU), je
v `kernel/src/arch/<arch>/` a zbytek jádra s tím mluví jen přes pevnou
smlouvu. Stav: rozhraní implementují **x86_64 a aarch64** (QEMU `virt`),
obě architektury projdou všemi testy.

> **Změna (2026-11-06):** dřív jádro volalo funkce `arch::*`, které
> existovaly jen pro x86_64, a několik míst mimo `arch/` znalo x86 přímo
> (ACPI tabulky MADT/HPET/DMAR/IVRS v obecném `Platform`, start CPU přes
> stránky pod 1 MiB, vektory přerušení 48..239, srovnání TSC, obsluha
> přerušení volala přímo plánovač). **Proč:** bez explicitní smlouvy by
> port na aarch64 znamenal hledat skryté závislosti po celém jádře. Teď je
> smlouva v traitech, překladač hlídá úplnost a `cargo xtask test`
> ověřuje, že se jádro přeloží i pro aarch64.

<figure class="diagram">
<svg viewBox="0 0 760 360" xmlns="http://www.w3.org/2000/svg" role="img" aria-label="Rozhrani architektury">
<defs>
<marker id="ar1" viewBox="0 0 10 10" refX="9" refY="5" markerWidth="7" markerHeight="7" orient="auto"><path class="arrow" d="M0,0 L10,5 L0,10 z"/></marker>
<marker id="ar2" viewBox="0 0 10 10" refX="9" refY="5" markerWidth="7" markerHeight="7" orient="auto"><path class="arrow-acc" d="M0,0 L10,5 L0,10 z"/></marker>
</defs>
<rect class="box" x="10" y="10" width="560" height="56" rx="6"/>
<text class="t b" x="290" y="33" text-anchor="middle">obecné jádro</text>
<text class="m" x="290" y="53" text-anchor="middle">sched, mm, object, syscall, smp, acpi (RSDP, XSDT, MCFG), log</text>
<path class="ln" d="M290 66 L290 96" marker-end="url(#ar1)"/>
<rect class="acc" x="10" y="98" width="560" height="50" rx="6"/>
<text class="t b" x="290" y="119" text-anchor="middle">fasáda crate::arch</text>
<text class="m mono" x="290" y="138" text-anchor="middle">arch::now_ns(), arch::context::switch, arch::paging::PageTable, ...</text>
<path class="ln" d="M290 148 L290 176" marker-end="url(#ar1)"/>
<text class="m" x="300" y="167">statický dispatch na arch::Current</text>
<rect class="box" x="10" y="178" width="560" height="62" rx="6"/>
<text class="t b" x="290" y="198" text-anchor="middle">smlouva arch::api (traity, impl Architecture)</text>
<text class="m mono" x="290" y="216" text-anchor="middle">Cpu, Interrupts, Threads, Time, Ipi, Memory,</text>
<text class="m mono" x="290" y="232" text-anchor="middle">DeviceIrq, LegacyIo, Iommu, Smp, PlatformInfo, Diagnostics</text>
<rect class="ok" x="10" y="276" width="270" height="62" rx="6"/>
<text class="t b" x="145" y="298" text-anchor="middle">arch/x86_64 (hotové)</text>
<text class="m" x="145" y="318" text-anchor="middle">GDT/IDT, APIC, TSC+HPET, VT-d, AMD-Vi, SIPI</text>
<rect class="ok" x="300" y="276" width="270" height="62" rx="6"/>
<text class="t b" x="435" y="298" text-anchor="middle">arch/aarch64 (QEMU virt)</text>
<text class="m" x="435" y="318" text-anchor="middle">GICv3 + ITS, generic timer, SMMUv3, PSCI</text>
<path class="ln dash" d="M145 276 L145 242" marker-end="url(#ar1)"/>
<path class="ln dash" d="M435 276 L435 242" marker-end="url(#ar1)"/>
<text class="m" x="152" y="262">implementuje</text>
<text class="m" x="442" y="262">implementuje</text>
<rect class="acc" x="600" y="98" width="150" height="142" rx="6"/>
<text class="t b" x="675" y="122" text-anchor="middle">crate::trap</text>
<text class="m" x="675" y="145" text-anchor="middle">přerušení, IPI,</text>
<text class="m" x="675" y="162" text-anchor="middle">syscall, výjimka</text>
<text class="m" x="675" y="179" text-anchor="middle">v userspace</text>
<text class="m" x="675" y="205" text-anchor="middle">jediná cesta</text>
<text class="m" x="675" y="222" text-anchor="middle">arch -&gt; jádro</text>
<path class="ln-acc" d="M145 338 L145 350 L675 350 L675 242" marker-end="url(#ar2)"/>
<path class="ln-acc" d="M435 338 L435 350"/>
<path class="ln-acc" d="M675 98 L675 38 L572 38" marker-end="url(#ar2)"/>
</svg>
<figcaption>Jádro volá architekturu jen přes fasádu (dolů), architektura jádro jen přes <code>crate::trap</code> (nahoru).</figcaption>
</figure>

### Tři části

1. **Smlouva** `kernel/src/arch/api/` - traity, které každá architektura
   implementuje na prázdném typu (`X86_64`, `Aarch64`). Souhrnný trait
   `Architecture` vyžaduje všechny skupiny, takže chybějící funkce nebo jiná
   signatura je chyba překladu, ne chyba za běhu.
2. **Fasáda** `kernel/src/arch/mod.rs` - volné funkce a typové aliasy
   (`arch::now_ns()`, `arch::context::Context`, `arch::paging::PageTable`,
   `arch::iommu::Domain`), které volání staticky přepošlou na
   `arch::Current` (vybírá `cfg(target_arch)`). Žádná dynamika, žádná režie.
3. **Zpětný směr** `kernel/src/trap.rs` - jediné místo, kam kód
   architektury volá do jádra: časovač, IPI, přerušení zařízení, syscall,
   výjimka v userspace, návrat do userspace.

| trait | co dodává architektura | x86_64 | aarch64 |
|---|---|---|---|
| `Cpu` | start CPU, HW ID, per-CPU ukazatel, zastavení, breakpoint | GDT/TSS/IDT, ID lokálního APIC, GS báze | VBAR_EL1, MPIDR_EL1, TPIDR_EL1 |
| `Interrupts` | zapnout/vypnout přerušení, uspat do přerušení | `sti`/`cli`/`hlt` | DAIF, `wfi` |
| `Threads` | kontext vlákna, přepnutí, zásobník jádra, vstup do userspace | callee-saved + XSAVE/FXSAVE, `iretq` | x19-x30 + v0-v31, `eret` |
| `Time` | hodiny v ns, čítač cyklů, jednorázový časovač, navázání času firmwaru (`ns_from_counter_to_start`), hardwarové hodiny ([reálný čas](cas.md)) | TSC (kalibrace HPET), APIC timer, CMOS RTC | CNTVCT_EL0, CNTP; hodiny zatím jen z UEFI |
| `Ipi` | přeplánuj, zastav, vyprázdni TLB | APIC IPI | GICv3 SGI |
| `Memory` | tabulky stránek (`PageTableOps`), TLB, cache pro DMA | 4 úrovně, CR3, IPI shootdown | TTBR0/TTBR1, `TLBI ... IS` bez IPI |
| `DeviceIrq` | rozsah čísel přerušení zařízení, zpráva MSI | vektory 48..239, 0xFEE.. | LPI od 8192 přes ITS |
| `LegacyIo` | I/O porty a staré linky přerušení (ISA IRQ) pro zařízení na desce bez PCI ([PS/2](vstup.md#ovladač-ps2)) | `in`/`out`, IOAPIC (přepisy z MADT) | `NOT_SUPPORTED` |
| `Iommu` | domény překladu DMA (`IommuDomain`) | VT-d, AMD-Vi | SMMUv3 |
| `Smp` | start dalších CPU (`CpuStarter`; `abandon` = neohlášené CPU přeskočit) | INIT-SIPI, trampolína pod 1 MiB; neohlášené CPU dostane INIT, další CPU novou trampolínu | PSCI CPU_ON; neohlášené CPU si nechá stránku parametrů, další CPU novou |
| `PlatformInfo` | ACPI tabulky, které obecná část nezná | MADT, HPET, DMAR, IVRS | MADT (GICC/GICD/ITS), GTDT, IORT, SPCR |
| `Diagnostics` | ladicí sériová linka, výpis zásobníku, konec QEMU, vlastní testy | COM1, `rbp`, isa-debug-exit | PL011, `x29`, semihosting |

### Pravidla

- **Zbytek jádra** používá jen fasádu `crate::arch` (a typy z
  `arch::api`). Nikdy `arch::x86_64::...` - ten modul je soukromý, takže to
  ani nejde.
- **Kód architektury** volá do jádra jen `crate::trap` a obecné služby:
  `log`, `sync`, `error`, `fatal`, `mm` (alokátor fyzické paměti, přímá
  mapa, mapování MMIO) a čtení ACPI (`crate::acpi::read`). Plánovač,
  objekty ani syscally přímo ne.
- Vše v `trap` se volá se zakázanými přerušeními a s už potvrzeným
  přerušením v řadiči; výjimkou je `trap::syscall`, který běží
  s povolenými přerušeními na zásobníku jádra.
- Společné typy (`MapFlags`, `PageSize`, `MapError`, `PAGE_SIZE`) jsou
  v `arch::api::paging` jednou pro všechny architektury.
- Platí pro všechny architektury (část ABI nebo rozložení jádra):
  rámec jádra 4 KiB, stejné rozložení adresního prostoru (přímá mapa od
  `0xFFFF_8000_0000_0000`, jádro v posledních 2 GiB, společný
  `kernel/linker.ld`), per-CPU struktura s ukazatelem na sebe na offsetu 0
  a daty architektury na offsetu `CPU_LOCAL_OFFSET`, čísla chyb CPU pro
  ukončený proces = čísla vektorů x86 (aarch64 na ně mapuje své výjimky:
  abort 14, nedefinovaná instrukce 6, ...), vstupní body s `extern "C"`.
- Pozor na typové aliasy: `arch::paging::PageTable` je na x86_64 přímo
  typ z `arch/x86_64`, takže by šly volat i jeho vlastní metody mimo
  smlouvu. Na x86 to projde, ale `cargo xtask check --arch aarch64` (součást
  `cargo xtask test`) to odhalí.

### Příklady

Obecný kód (plánovač) - jen fasáda, žádná znalost x86:

```rust
use crate::arch::{self, interrupts};
use crate::arch::context::{self, Context, ThreadContext};

// nové vlákno: kontext připraví architektura
let ctx = unsafe { Context::new(stack.top(), thread_start) };

// přepnutí: adresní prostor, zásobník pro vstup z userspace, registry
unsafe {
    arch::switch_user_space(root); // Some(tabulky procesu) / None
    arch::set_kernel_stack(&cpu.arch, top);
    context::switch(from, to);
}
arch::set_timer(Some(1_000_000)); // přerušení za 1 ms
```

Implementace jedné skupiny v architektuře (x86_64):

```rust
impl api::Ipi for X86_64 {
    fn send_reschedule(cpu_hw_id: u32) {
        apic::send_ipi(cpu_hw_id, apic::VECTOR_RESCHEDULE);
    }
    fn send_halt(cpu_hw_id: u32) {
        apic::send_ipi(cpu_hw_id, apic::VECTOR_HALT);
    }
    fn send_tlb_flush(cpu_hw_id: u32) {
        apic::send_ipi(cpu_hw_id, apic::VECTOR_TLB_FLUSH);
    }
}
```

Cesta přerušení časovače (zpětný směr):

```text
APIC timer -> vektor 32 -> idt::trap_dispatch (x86)
           -> apic::eoi()                    (potvrzení v řadiči)
           -> trap::timer_interrupt()        (smlouva)
           -> sched::on_timer_interrupt()    (obecné jádro)
           -> trap::after_interrupt()        (případné přeplánování)
```

Kontrola, že se jádro přeloží pro jinou architekturu (je i součástí
`cargo xtask test`):

```bash
cargo xtask check --arch aarch64
```

### Implementace aarch64 (QEMU virt)

> **Změna (2026-11-07):** z kostry s `todo!` je funkční implementace pro
> QEMU `virt`. **Proč:** milník 9 - druhá architektura ověří, že rozhraní
> opravdu stačí; obecná část jádra se kvůli portu nezměnila (jen testy
> v `init` dostaly větve pro aarch64 a programy se linkují jedním skriptem
> z xtask).

Systém na aarch64 běží celý: loader pod UEFI (edk2), jádro na 4 CPU,
přerušení zařízení přes ITS, překlad DMA přes SMMUv3, ovladače, souborový
systém i všechny testy (`cargo xtask test --arch aarch64`). Moduly
v `kernel/src/arch/aarch64/`:

| modul | obsah |
|---|---|
| `exceptions` | tabulka vektorů (VBAR_EL1), rámec registrů, ESR -> číslo chyby ABI, syscall `svc #0` |
| `gic` | GICv3: distributor, redistributor každého CPU, SGI (IPI), PPI časovače, tabulky LPI |
| `its` | ITS: fronta příkazů (MAPD, MAPC, MAPTI, INV, SYNC), zpráva MSI = GITS_TRANSLATER + událost |
| `timer` | generic timer: CNTVCT_EL0 jako hodiny, virtuální časovač EL1 (PPI 27) jednorázově |
| `mmu` | 4 úrovně, granule 4 KiB, TTBR1 jádro / TTBR0 proces (EPD0 pro vlákna jádra), ASID 0 + nG |
| `context` | x19-x30, sp a celý stav FPU/SIMD (q0-q31, FPCR, FPSR); vstup do EL0 přes `eret` |
| `smp` | start CPU přes PSCI CPU_ON (HVC/SMC podle FADT), stub zapne MMU s tabulkami jádra |
| `smmu` | SMMUv3: dvouúrovňová tabulka streamů, STE stage 1 s CD a vlastním ASID na zařízení |
| `acpi` | MADT (GICC, GICD, GICR, GIC ITS), FADT (PSCI), IORT (SMMUv3, RID -> StreamID) |
| `pl011`, `semihosting` | ladicí sériová linka (adresa z SPCR od loaderu), konec testu v QEMU |

Start na aarch64:

1. **Loader** (`loader/src/arch/aarch64`) běží pod UEFI v EL1 nebo EL2
   (skutečný hardware), najde PL011 v ACPI SPCR (identicky ji namapuje jako
   zařízení) a zapíše cache obrazu jádra do paměti. Z EL1 vypne MMU,
   nastaví MAIR, TCR, TTBR0 = TTBR1 a skočí do jádra v horní polovině;
   z EL2 nastaví registry EL1 přímo, EL2 připraví bez pastí (EL1 v AArch64,
   časovač, FPU, GIC, bez stage 2) a do jádra v EL1 sestoupí přes `eret`.
2. **Jádro** nastaví tabulku výjimek, převezme tabulky (TTBR1), vypne
   spodní polovinu, přečte ACPI a zapne GICv3, ITS a časovač.
3. **Další CPU**: PSCI CPU_ON na fyzickou adresu stubu `__ap_entry`
   (stránka je dočasně identicky namapovaná); stub případně sestoupí z EL2
   do EL1, načte parametry, zapne MMU a skočí do jádra.
4. **IOMMU**: SMMUv3 z IORT; od zapnutí jsou všechny streamy zablokované,
   doménu dostane až omezený Resource se zařízením (jako VT-d na x86).

Spuštění a testy:

```bash
cargo xtask run --arch aarch64
```

```bash
cargo xtask test --arch aarch64
```

QEMU: stroj `virt` s GICv3 a ITS, `-cpu cortex-a76` (stejné jádro jako
Raspberry Pi 5), s EL2 (`virtualization=on`: firmware běží v EL2 jako na
skutečném hardwaru a loader i další CPU sestupují do EL1), SMMUv3 (`--iommu smmu`,
výchozí; `--iommu none` bez překladu DMA). Testy končí přes semihosting
(kód 33 = úspěch jako na x86; nula se nepoužívá, tu vrací QEMU i při obyčejném vypnutí). V emulaci TCG běží zhruba 2x pomaleji než x86 s TCG.

Rozdíly proti x86, o kterých je dobré vědět:

- **Programy mají FPU a NEON** (cíl `aarch64-unknown-magnumopus`,
  hard-float, stejně jako x86 s SSE); jádro zůstává bez FPU a stav FPU
  vláken ukládá při přepnutí (testy `FPU: ...` v sadě `procesy`).
- **MSI potřebuje identitu zařízení** (DeviceID pro ITS): `INTERRUPT_CREATE`
  bez zařízení vrátí `INVALID_ARGS`. Stránka ITS (GITS_TRANSLATER) se
  mapuje do domény SMMU zařízení, jinak by jeho MSI SMMU zablokovala.
- **Hardwarové hodiny nejsou** (PL031 není v ACPI, EFI RTC za běhu jádro
  nevolá): čas je jen z UEFI při startu a `set` hodiny nezapíše.
- **IORT**: čte se jen jedno mapování kořenového komplexu (segment 0);
  ITS předpokládá DeviceID = RID (na QEMU virt platí).
- **Přetečení zásobníku jádra** se zacyklí na ochranné stránce (x86 má pro
  double fault vlastní zásobník IST); projeví se zaseknutím, ne poškozením
  paměti.

Mimo jádro port změnil: `loader` (část `arch/aarch64`), `xtask` (`--arch`,
`arch.rs`, `qemu.rs`), `libs/elf` (přijímá stroj podle cíle buildu),
`libs/libos` (`svc` a vstup `_start`), `libs/boot-info` (verze 4: PL011
a device tree od loaderu).

### Závazná omezení a jak jsou vyřešená

Port na ARM přináší věci, které na x86 neexistují. Rozhraní a jádro je řeší
předem, aby se při portu neměnila obecná část:

- **Jádro nesmí používat FPU/SIMD.** Stav FPU programu se ukládá jen při
  přepnutí vlákna, ne při každém vstupu do jádra. Jádro se proto překládá
  bez FPU: x86_64 bez SSE, aarch64 pro cíl `aarch64-unknown-none-softfloat`
  (s obyčejným `aarch64-unknown-none` by překladač použil registry NEON
  např. pro kopírování a přepsal je programu).
- **Nekoherentní DMA (Raspberry Pi 4).** Paměť pro DMA
  (`VMO_CREATE_CONTIGUOUS`) se do procesu mapuje s `MapFlags::DMA`:
  architektura podle platformy zvolí normální cache (koherentní platforma)
  nebo mapování bez cache (Normal Non-cacheable). Kde jádro samo sahá na
  tuto paměť přes přímou mapu (vynulování, `VMO_READ`/`VMO_WRITE`, vrácení
  stránek), volá `arch::dma_sync_for_device` / `dma_sync_for_cpu`.
  Ovladače nic řešit nemusí; na x86 jsou funkce prázdné.
- **Pořadí zápisů vůči zařízení.** Ovladače používají bariéry
  `libos::barrier` (`dma_wmb`, `dma_rmb`, `mmio_wmb`) místo `fence`; na ARM
  jsou to `dmb osh*` a `dsb st`, na x86 stejná instrukce jako dřív. Viz
  [libos](libos.md#bariéry-pro-ovladače).
- **MSI na GICv3 potřebuje identitu zařízení.** `INTERRUPT_CREATE` předá
  architektuře zařízení z omezeného Resource a `msi_message` může vrátit
  chybu: bez zařízení dostane program `INVALID_ARGS` (místo pádu jádra).
  Ovladače od `devmgr` mají prostředek omezený na zařízení vždy.
- **Tabulky jádra a procesu jsou na ARM v různých registrech** (TTBR1
  a TTBR0). Proto `PageTableOps::activate_kernel` (jen tabulky jádra)
  a `arch::switch_user_space(Option<root>)` pro proces (`None` = vlákno
  jádra, spodní polovina nic nemapuje).
- **Adresa instrukce v logu** se jmenuje podle architektury
  (`arch::PC_NAME`: `rip` / `pc`); symbolizace v `cargo xtask` přijímá obě.

Co vyřešit nejde nebo je to vědomé rozhodnutí:

- **Raspberry Pi 4 nemá IOMMU (SMMU).** DMA ovladačů tam nebude omezené -
  stejné riziko jako x86 bez IOMMU (chybný ovladač může přes DMA přepsat
  jádro); jádro to při startu zaloguje jako varování. Je to vlastnost
  hardwaru. RPi 5 sice IOMMU má (BCM2712), ale překládá jen displej
  a multimédia v jednom okně 4 GB a vše mimo okno projde bez kontroly -
  ochranu DMA ovladačů nedává, takže backend `Iommu` pro ni nedává smysl.
- **Velikost stránky procesu není konstanta ABI.** Jádro samo pracuje
  s rámcem 4 KiB, ale stránka procesu je vlastnost jeho adresního prostoru
  (`VM_PAGE_SIZE`, `libos::vm::page_size()`, mez 4 KiB až 64 KiB
  v `abi::vm`). Dnes je všude 4 KiB. Na aarch64 jde granuli nastavit pro
  každý adresní prostor zvlášť (TTBR0), takže nativní procesy mohou dostat
  16 KiB (o jednotky procent méně výpadků TLB) a procesy Windows vrstvy
  4 KiB (PE sekce s různými právy po 4 KiB). Programy jsou linkované se
  segmenty zarovnanými na 64 KiB (`user/user.ld`), takže fungují s každou
  velikostí. Apple M1/M2: procesor 4 KiB umí, jejich IOMMU (DART) ale jen
  16 KiB - backend by zarovnával paměť pro DMA na 16 KiB.


## Jazyky a překladače (plán)

Dohodnutý postup (2026-11-06):

1. **Rust:** vlastní cíl `x86_64-unknown-magnumopus` a port `std` nad
   libos (vlákna, TLS, synchronizace, soubory, procesy, čas);
   [Rust std](rust-std.md): fáze 1 (alokace, vlákna, TLS, soubory, stdio)
   **[ověřeno v QEMU]**, síť a procesy **[navrženo]**.
2. **C:** vlastní libc nad libos (pod naší kontrolou, bez POSIX dědictví,
   kde není potřeba); překlad clangem na hostiteli.
3. **C++:** libc++, libc++abi a libunwind nad naší libc, překlad clangem.
4. **Překladač běžící v systému:** nejdřív port TinyCC (malý, rychlý
   překlad C), později clang/LLVM.

### Vlastní překladač (dlouhodobý cíl)

Do budoucna chceme produkovat **optimální kód pro naši platformu**, proto
je v plánu i vlastní překladač. Není potřeba pro start (výše uvedené pokryje
C, C++ i Rust), ale dává smysl jako samostatný projekt:

- znalost našeho ABI, syscallů a formátu binárek - kód bez vrstev navíc
  (přímá volání libos, volání IPC bez obalů),
- optimalizace pro naše vzory: kanály a zprávy, capability handly, async I/O,
- nezávislost na cizím toolchainu (self-hosting),
- rozumný postup: nejdřív backend (vlastní IR + generování x86_64 a
  aarch64), který může používat i existující frontend (např. jako backend
  pro C nebo jako cranelift-like backend pro Rust), teprve pak vlastní
  frontend jazyka.

## Dočasná řešení

| Co | Proč | Kdy pryč |
|---|---|---|
| sériový ovladač v jádře | ladicí výstup před existencí userspace | zůstává jen jako early console |
| konzole na framebufferu v jádře | totéž | kreslí, dokud obrazovku nepřevezme vlastník (`FB_CONTROL` `CLAIM`): bez virtio-gpu `fbdisplay` pod kompozitorem ([Grafika](gui.md#displeje-virtio-gpu-a-fbdisplay)), jinak záchranná konzole; po `RELEASE` nebo pádu vlastníka kreslí zase, panika vždy |
| `fbdisplay` (framebuffer GOP) | GUI na strojích bez virtio-gpu (VMware, Hyper-V, VirtualBox, PC) | pevné rozlišení z firmwaru, bez akcelerace a vsync; nahradí ho nativní ovladače GPU |

## Milníky

1. Boot: UEFI loader, kernel vypíše text (hotovo)
2. Základ jádra: GDT/IDT, výjimky, alokátor fyzické paměti, stránkování, heap (hotovo)
3. Procesy: plánovač, SMP, vlákna, objekty, handly, capabilities (hotovo)
4. Userspace: syscally, první proces, IPC, libos, initfs (hotovo)
5. Windows vrstva v1: PE loader a spodní `ntdll` pod DLL z Wine, konzolové .exe
   (po std fázi 2, `cstd` a správě paměti - viz [Windows vrstva](#windows-vrstva))
6. Systém: userspace ovladače (virtio - hotovo), FS (hotovo), síť (virtio-net,
   TCP/IP, DHCP, DNS, synchronizace času `ntpd`, přístup přes capability,
   firewall, TLS 1.3 a klient HTTP/1.1 a HTTP/2 hotové - viz
   [sit.md](sit.md), [firewall.md](firewall.md) a [tls-http.md](tls-http.md);
   zbývá IPv6, vlastní stack), joby s rozpočty prostředků (hotovo)
   - **6a Vstup (hotovo):** služba vstupu, klávesnice a myš (virtio-input;
     PS/2, USB HID), rozložení US a CZ, bezpečná zkratka - viz
     [Vstup](vstup.md)
   - **6b Shell a chytrý terminál:** konzole, strukturovaný výstup, undo
     příkazů, „ukaž, co se stane“, oprávnění při spuštění - viz [Shell](#shell-a-chytrý-terminál-návrh)
     (jazyk, služba relací a test v QEMU hotové; vstup a framebuffer čekají)
   - **6c GUI:** virtio-gpu, kompozitor, nativní knihovna UI, systémové
     dialogy, API akcí - viz [Grafika a okna](gui.md) (softwarové skládání
     nad virtio-gpu 2D, kompozitor, knihovna UI, písmo, dialogy, akce
     a testy v QEMU hotové; zbývá backend virgl 3D)
   - **6d AI-ready:** primitiva pro bezpečné agenty (většina z FS v3),
     služba modelů, sémantické vyhledávání, asistent - viz [AI v systému](#ai-v-systému-návrh)
7. Jazyky a překladač (viz [Jazyky a překladače](#jazyky-a-překladače-plán)):
   Rust (`std` pro náš OS), C (vlastní libc nad libos), C++ (libc++/libunwind
   nad libc), překlad clangem z hostitele, pak TinyCC v systému
8. Windows vrstva v2: GUI (user32/gdi32 z Wine) přes ovladač nad `compd`, zvuk,
   DirectX přes DXVK na Vulkan
9. Port na aarch64 a první ARM zařízení (rozhraní architektury a QEMU
   `virt` hotové, Raspberry Pi zbývá)

## Aktuální odchylky od návrhu

Co zatím funguje jednodušeji, než návrh popisuje (a proč to nevadí teď):

- **Syscally jsou synchronní** a protokoly ovladačů a FS (`blockproto`,
  `fsproto` v1) kopírují data zprávou kanálu; fronty požadavků ve sdílené
  paměti (styl io_uring) přijdou, až je bude potřebovat výkon.
- **Objekty paměti alokují stránky hned** (žádné lazy alokace ani CoW klony).
- **Odmapování jen celých mapování.**
- **Návrat ze syscallu přes `iretq`** místo rychlejšího `sysret`.
- **Programy mají FPU a SIMD** **[ověřeno v QEMU]** (FPU-1): všechny
  služby, ovladače i aplikace se překládají pro cíle
  `x86_64-unknown-magnumopus` (základní úroveň x86-64-v2) a
  `aarch64-unknown-magnumopus` (NEON) s hard-float ABI; core a alloc
  z rust-src (`-Zbuild-std`), kód v C stejné ABI (`cbuild`). Jádro zůstává
  soft-float a stav FPU vláken ukládá (FPU-2: XSAVE s AVX a AVX-512, bez
  XSAVE FXSAVE; [jadro.md](jadro.md)). Starší CPU jádro zastaví při startu
  ([pozadavky-hw.md](pozadavky-hw.md)). AMX zatím zapnuté není.
- **Vyměnitelná média bez vlastníků a práv** **[ověřeno v QEMU]**: soubory
  na FAT, exFAT i NTFS patří přihlášenému uživateli relace a ACL NTFS se
  ignorují; dočasně jako „Pracovní složky“. Mapování vlastníků a práv,
  rozšířené atributy a zápis podle volby uživatele v přísném profilu jsou
  **[navrženo]** ([media.md](media.md#vlastník-a-oprávnění)).
- **IOMMU (Intel VT-d, AMD-Vi) jen pro překlad DMA:** chybí překlad
  přerušení a oblasti RMRR/IVMD; na stroji bez IOMMU DMA omezené není
  (jádro to zaloguje).
- **Stack TCP/IP je smoltcp** (za modulem `stack` služby `netd`), vlastní
  stack ho nahradí později - viz [sit.md](sit.md#plán).
- **Náhled změn shellu je překryv v paměti shellu**, ne klon datasetu:
  `fsproto` zatím klony a diff neumí. Programy proto v `preview` neběží
  a undo jejich změn stojí na snapshotu celého svazku.
- **Úlohy na pozadí shellu běží kooperativně** (když je shell volný),
  ne ve vlastních vláknech.
- **Mezi třídami QoS přísná priorita** (nižší třídy mohou hladovět).
- **Paměť po ukončených vláknech** (zásobníky jádra) se používá znovu, ale
  nevrací se do volných rámců: zásobník (a rozpočet jobu) se uvolní hned po
  konci vlákna a další vlákno dostane jeho slot i se stránkami.
