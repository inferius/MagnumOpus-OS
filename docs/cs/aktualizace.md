# Aktualizace systému přes síť (A/B, podepsané)

Etapa Pevný základ, bod 3. Navazuje na rozhodnutí uživatele z 9. 11.
([Systém a aktualizace](navrh-fs-v3.md#systém-a-aktualizace-odsouhlaseno-2026-11-09),
krok 1) se změnou z 16. 11.: **podpis hned**, ne jen SHA-256. **Návrh
schválen 16. 11.** (všech šest rozhodnutí varianta A, s podmínkami
zapracovanými níže). Značky stavu jsou u jednotlivých částí.

Cíl: na nainstalovaném systému (dnes v QEMU, později na stroji) nahrát
novou verzi bez psaní flashky. Příkaz `update` stáhne podepsanou verzi
z vývojového PC (`cargo xtask serve-update`) do neaktivního slotu na ESP,
po restartu se zkusí a když třikrát nenastartuje, zavaděč se vrátí na
předchozí slot.

> **Schválená rozhodnutí** (všude varianta A):
> 1. [kde je počítadlo pokusů](#počítadlo-pokusů-a-stav-slotů) - soubor na ESP ve dvou kopiích,
> 2. [kdo aktualizaci provádí](#služba-a-oprávnění) - nová služba `updated`,
> 3. [přístup na ESP](#přístup-na-esp-diskguard) - pohled jen na naši ESP, ze které se startovalo,
> 4. [aktualizace zavaděče](#zavaděč-se-síťovou-aktualizací-nemění) - zavaděč se síťovou aktualizací nemění,
> 5. [číslo verze](#číslo-verze-a-ochrana-proti-návratu) - čas sestavení,
> 6. [kdy je start úspěšný](#kdo-a-kdy-potvrdí-start-se-povedl) - init po startu základních služeb.

## Přehled

<figure class="diagram">
<svg viewBox="0 0 760 250" xmlns="http://www.w3.org/2000/svg" role="img" aria-label="Prubeh aktualizace">
<defs><marker id="ak1" viewBox="0 0 10 10" refX="9" refY="5" markerWidth="7" markerHeight="7" orient="auto"><path class="arrow" d="M0,0 L10,5 L0,10 z"/></marker></defs>
<rect class="box" x="10" y="20" width="170" height="80" rx="6"/><text class="t b" x="95" y="44" text-anchor="middle">vývojové PC</text><text class="m" x="95" y="64" text-anchor="middle">xtask serve-update</text><text class="m" x="95" y="82" text-anchor="middle">podpis klíčem mimo repo</text>
<rect class="acc" x="250" y="20" width="210" height="80" rx="6"/><text class="t b" x="355" y="44" text-anchor="middle">updated (stroj)</text><text class="m" x="355" y="64" text-anchor="middle">ověří podpis, verzi, otisky</text><text class="m" x="355" y="82" text-anchor="middle">zapíše neaktivní slot</text>
<rect class="ok" x="530" y="20" width="220" height="80" rx="6"/><text class="t b" x="640" y="44" text-anchor="middle">ESP: sloty A a B</text><text class="m" x="640" y="64" text-anchor="middle">stav: zkusit B, 3 pokusy</text><text class="m" x="640" y="82" text-anchor="middle">(dvě kopie stavu)</text>
<path class="ln" d="M180 60 L248 60" marker-end="url(#ak1)"/><text class="m" x="214" y="52" text-anchor="middle">HTTP</text>
<path class="ln" d="M460 60 L528 60" marker-end="url(#ak1)"/>
<rect class="warn" x="250" y="150" width="210" height="80" rx="6"/><text class="t b" x="355" y="174" text-anchor="middle">zavaděč po restartu</text><text class="m" x="355" y="194" text-anchor="middle">pokus -1, start B</text><text class="m" x="355" y="212" text-anchor="middle">0 pokusů = zpět na A</text>
<rect class="ok" x="530" y="150" width="220" height="80" rx="6"/><text class="t b" x="640" y="174" text-anchor="middle">init: start se povedl</text><text class="m" x="640" y="194" text-anchor="middle">updated potvrdí B</text><text class="m" x="640" y="212" text-anchor="middle">B je aktivní, min. verze</text>
<path class="ln" d="M640 100 L640 120 L355 120 L355 148" marker-end="url(#ak1)"/><text class="m" x="500" y="114" text-anchor="middle">restart (uživatel)</text>
<path class="ln" d="M460 190 L528 190" marker-end="url(#ak1)"/>
</svg>
<figcaption>Aktualizace: stažení a ověření za běhu, přepnutí až zavaděčem při restartu, potvrzení až běžícím systémem.</figcaption>
</figure>

1. Správce (role správy) spustí `update`. Je to úkon správy:
   `ELEVATE` s dialogem (nový úkon 7 `SYSTEM_UPDATE`), grant ověří služba
   `updated` ([Účty: správa počítače](ucty.md#správa-počítače)).
2. `updated` stáhne z adresy v nastavení podepsaný manifest, ověří podpis,
   architekturu a verzi a teprve pak stáhne soubory do **neaktivního
   slotu** a ověří jejich otisky (SHA-256).
3. Do stavu slotů zapíše „zkusit druhý slot, 3 pokusy“. Nic dalšího se
   nemění; restart je na uživateli (`update` se zeptá, `reboot`).
4. Zavaděč při startu sníží počet pokusů a spustí zkoušený slot. Když
   pokusy dojdou, spustí předchozí slot a zapíše návrat.
5. Běžící systém potvrdí, že start se povedl: zkoušený slot je od té
   chvíle aktivní a jeho verze je nové minimum.

## Rozložení ESP

ESP má od instalátoru 1 GiB (`installplan::ESP_BYTES`, rozhodnutí
uživatele 17. 11.; dřív 512 MiB, takové instalace mimo testy nejsou). Názvy 8.3 kvůli `libs/fatw`.

```text
EFI/BOOT/BOOTX64.EFI      zavadec (BOOTAA64.EFI na aarch64), jeden, ne ve slotech
os/boot.cfg               volby zavadece (nvram, vychozi system) - beze zmeny
os/stav0.cfg              stav slotu, kopie 0 (512 B)
os/stav1.cfg              stav slotu, kopie 1 (512 B)
os/a/kernel.elf           slot A: jadro
os/a/initfs.img           slot A: initfs
os/a/manifest             slot A: manifest verze (text), presne bajty, ktere byly podepsane
os/a/manifest.sig         slot A: podpis Ed25519 (64 B)
os/b/...                  slot B: totez
os/kernel.elf, os/initfs.img   stare rozlozeni (bez slotu): zavadec ho bere jako slot A bez manifestu
```

- **Kopie manifestu a podpisu ve slotu** dnes slouží jen k výpisu
  (`update status`) a k ochraně proti návratu po přeinstalaci ESP. Se
  Secure Bootem je zavaděč použije k ověření jádra a initfs
  ([Navazuje Secure Boot](#navazuje-secure-boot)).
- ⚠️ **Místo:** slot = jádro + initfs. Instalovaný initfs (`instfs`, bez
  vývojového profilu) měl 15. 11. se zavaděčem a jádrem 108-114 MiB
  (debug, [Rychlost instalace](instalace.md#rychlost-instalace)), tedy
  asi pětinu místa pro slot. Initfs ale roste (FFmpeg, SDL, C++): **slot
  pojme nejvýš 504 MiB** (`updateproto::limits::SLOT_BYTES`: polovina ESP
  1 GiB bez zavaděče, stavu a rezervy FAT 16 MiB; dřív s ESP 512 MiB
  248 MiB). Větší verzi `xtask serve-update` odmítne a `updated` odmítne
  už manifest (součet souborů); nad 80 % slotu oba varují. Řešení
  růstu přijde s krokem 2 návrhu (systém jako dataset, na ESP jen malý
  initfs).
- **`updated` ověří místo před stažením:** volné místo na ESP po
  smazání neaktivního slotu musí pokrýt součet `size` z manifestu
  (+ zaokrouhlení na clustery). Jinak odmítne hláškou „Aktualizace
  potřebuje N MiB, na oddílu EFI je volných M MiB (slot B). Systém se
  nezměnil.“ a nic nesmaže.
- **`update status` varuje**, když slot (jádro + initfs) zabírá víc než
  80 % místa, které na ESP pro slot zbývá (polovina ESP bez zavaděče
  a stavu): „Slot A zabírá 85 % místa pro slot; další větší verze se
  nemusí vejít.“

## Manifest a podpis

Manifest je text (UTF-8, LF, syntaxe TOML jako ostatní nastavení,
parser `libs/conf`). Podepisují se **přesné bajty souboru**, ne
rozebraná data - nic se znovu neserializuje, takže podpis nemůže
záviset na pořadí klíčů ani mezerách.

```toml
format = 1
system = "MagnumOpus"
arch = "x86_64"              # aarch64; jina architektura = odmitnuto
version = 1763290000         # cislo verze u64, vzdy roste (ochrana proti navratu)
label = "0.1.0 cf963f2"      # jen pro cloveka (vypis, log)
key = "vyvoj-pc-2026-11"     # id klice, kterym je podepsany
min_loader = 2               # starsi zavadec sloty nezna -> odmitnuto
built = "2026-11-16T10:00:00Z"

[[file]]
name = "kernel.elf"
size = 4194304
sha256 = "9f2c..."            # 64 hex znaku

[[file]]
name = "initfs.img"
size = 118489088
sha256 = "41ab..."
```

- **Podpis:** Ed25519 (`ed25519-dalek`, `verify_strict`; knihovna už je
  v `libs/tls`, `libs/ssh`, `libs/accountproto`). Podepsaná zpráva =
  `b"MagnumOpus aktualizace v1\0"` + bajty manifestu. Doménový prefix
  brání tomu, aby se podpis z jiného použití klíče dal použít tady.
- **Vstup ze sítě:** rozbor manifestu a podpisu nepoužívá `unwrap` ani
  indexaci nad daty, má pevné limity (manifest nejvýš 16 KiB, řádek
  nejvýš 512 B, nejvýš 8 souborů, jméno souboru 8.3, `size` nejvýš
  velikost ESP) a fuzz cíl `libs/updateproto/fuzz` (cargo-fuzz, vzor
  `libs/ssh/fuzz`), který hlídá, že žádný vstup nespadne.
- **Pořadí kontrol** (`updated`, nová knihovna `libs/updateproto` s host
  testy): velikost manifestu (nejvýš 16 KiB) -> podpis klíčem podle `key`
  -> `format`, `system`, `arch` -> `version` > nejvyšší známá ->
  `min_loader` <= verze běžícího zavaděče -> seznam souborů (právě
  `kernel.elf` a `initfs.img`, velikost se vejde do volného slotu). Teprve
  pak se stahují soubory; každý se hashuje při zápisu a porovná s
  `sha256`, po zápisu se ještě jednou přečte zpět z ESP.
- **Nepodepsaná, špatně podepsaná, cizí klíč, jiná architektura, stejná
  nebo starší verze = odmítnuto** s důvodem v hlášení příkazu a v logu;
  neaktivní slot se nezmění.
- Přenos je HTTP bez TLS (místní síť, vývojové PC bez certifikátu).
  Integritu a původ zajišťuje podpis; obsah aktualizace tajný není.
  ⚠️ Na cestě jde vidět, kterou verzi stroj stahuje. HTTPS přes `libs/web`
  půjde přidat bez změny formátu.

### Klíče

- **Veřejné klíče jsou součástí systému:** soubor `update-keys` v initfs
  (seznam `id` + 32 B veřejný klíč). Ověřuje se vždy klíči **běžícího**
  systému, ne klíčem z nové verze.
- **Vývojový klíč** vytvoří `cargo xtask update-key` mimo repozitář
  (`%APPDATA%\MagnumOpus\update-key` na Windows, `~/.config/magnumopus/update-key`
  jinde; cesta jde přepsat proměnnou `MO_UPDATE_KEY`). Soukromý klíč se do
  repozitáře ani do obrazu nikdy nedostane; xtask při sestavení vloží do
  initfs jen veřejnou část. Bez klíče sestavení projde, ale systém
  nemá žádný klíč a **každou aktualizaci odmítne** (výchozí bezpečné).
- **Výměna klíče:** verze N podepsaná starým klíčem nese v initfs nový
  seznam klíčů (starý + nový). Verze N+1 už je podepsaná novým; po ní
  může N+2 starý klíč ze seznamu vyřadit. Kompromitovaný klíč se
  vyřadí stejně (nejdřív se musí nainstalovat verze, která ho nemá).
  Stroj, který mezitím nedostal N, potřebuje přeinstalaci (dnes
  přijatelné; později podpis více klíči).
- Každý vývojář má vlastní klíč: obraz sestavený na jednom PC přijme
  jen aktualizace z téhož PC. Pro sdílený klíč (koordinátor, CI) stačí
  stejný soubor přes `MO_UPDATE_KEY`.

### Číslo verze a ochrana proti návratu

| Varianta | Číslo `version` | Proti |
|---|---|---|
| **A (schváleno)** | čas sestavení v sekundách (UTC) | závisí na hodinách PC; dvě PC s různými klíči to neřeší, ale každé má vlastní řadu |
| B | počet commitů (`git rev-list --count`) | sestavení s neuloženými změnami má stejné číslo, každá oprava by vyžadovala commit |
| C | ruční číslo v souboru | zapomene se zvýšit |

- ⚠️ **Co ochrana proti návratu (verze = čas sestavení) chrání:**
  znovu sestavený starší commit dostane **vyšší** číslo. Ochrana tedy
  brání jen přehrání starého podepsaného balíčku (útočník v síti nebo
  na serveru podá starší manifest), **ne podpisu starého kódu** - kdo
  má klíč, podepíše cokoli. Platí pro vývojový režim; pro vydání se
  číslo změní na číslo vydání.
- **Nejvyšší známá verze** se drží na dvou místech: ve stavu slotů na ESP
  (`min_version`) a v `/system/update/stav.toml` (náš FS, složka patří
  jen uživateli služby `updated`, 904). Platí vyšší z nich, takže přepsání jednoho místa
  ochranu nezruší.
- Návrat zavaděče na předchozí slot po neúspěšných startech **není**
  návrat verze ve smyslu ochrany: předchozí slot byl potvrzený a minimum
  se zvedá až potvrzením nové verze.
- Ruční návrat na starší verzi: `update rollback` přepne na druhý slot,
  jen když je potvrzený a stejně nový jako minimum (tj. hned po
  aktualizaci, dokud se minimum nezvedlo). Jinak přeinstalace.

## Počítadlo pokusů a stav slotů

Stav slotů zapisuje **zavaděč** (při každém startu zkoušeného slotu) a
**`updated`** (nová verze, potvrzení). Musí fungovat stejně na x86_64
i aarch64.

| Varianta | Kde | Proti |
|---|---|---|
| **A (schváleno)** | soubor na ESP ve dvou kopiích (`os/stav0.cfg`, `os/stav1.cfg`) | zápis přes UEFI Simple File System; zavaděč už takto zapisuje `boot.cfg` |
| B | proměnná UEFI (vlastní GUID výrobce) | zápis do NVRAM při každém zkušebním startu (opotřebení, plná NVRAM umí desku zablokovat - proto dnes `MIN_FREE` 16 KiB); běžící systém by potřeboval službu runtime proměnných UEFI, kterou jádro nemá (a na aarch64 ji část desek nemá vůbec) |
| C | obojí | dvojí logika, výhoda jen proti přepsání ESP, což bez Secure Bootu stejně nic nezastaví |

**Formát kopie stavu** (pevných 512 B = jeden sektor, text pro čitelnost):

```text
gen = 17                  # roste s kazdym zapisem; plati platna kopie s vyssim gen
active = "a"              # potvrzeny slot
trial = "b"               # zkouseny slot, "" = zadny
tries = 2                 # zbyvajici pokusy zkouseneho slotu
min_version = 1763200000  # nejvyssi potvrzena verze
last = "navrat b"         # posledni udalost zavadece (log pri startu)
crc = 0x1a2b3c4d          # CRC32 vseho pred timto radkem; doplneno mezerami na 512 B
```

- Zápis vždy **do starší kopie** (nižší `gen` nebo neplatná) s `gen + 1`.
  Přerušený zápis poškodí jen kopii, která se právě píše; druhá je platná
  a starší o jeden krok.
- **Soubory stavu vytváří instalátor předem v plné velikosti** (512 B,
  jeden cluster) a za běhu se **jen přepisují na místě**: zavaděč i
  `updated` zapisují do už přiděleného sektoru, nikdy nemění délku,
  cluster ani položku adresáře. Výpadek při zápisu tak poškodí jen data
  jedné kopie, nikdy FAT ani adresář. Zavaděč zapisuje přes UEFI
  `File::write` na pozici 0 se stejnou délkou (firmware mění jen data;
  datum změny v adresáři může firmware aktualizovat - proto test
  hlídá, že **velikost a první cluster** se po zápisu nemění),
  `updated` přes `libs/fatw` nová funkce „přepsat data souboru na
  místě“ (zápis jen do sektorů souboru, adresář a FAT beze změny).
  Chybějící soubor stavu zavaděč ani `updated` nevytvoří (vytvoření =
  zápis FAT a adresáře); bez něj se aktualizace odmítne („ESP bez stavu
  slotů, přeinstalujte“).
- Žádná platná kopie (oba poškozené, staré rozložení) = zavaděč spustí
  slot A, nebo staré rozložení `os/kernel.elf` (dnešní instalace).

### Rozhodnutí zavaděče

<figure class="diagram">
<svg viewBox="0 0 760 230" xmlns="http://www.w3.org/2000/svg" role="img" aria-label="Rozhodnuti zavadece o slotu">
<defs><marker id="ak2" viewBox="0 0 10 10" refX="9" refY="5" markerWidth="7" markerHeight="7" orient="auto"><path class="arrow" d="M0,0 L10,5 L0,10 z"/></marker></defs>
<rect class="box" x="10" y="80" width="150" height="60" rx="6"/><text class="t b" x="85" y="104" text-anchor="middle">platný stav</text><text class="m" x="85" y="122" text-anchor="middle">(vyšší gen)</text>
<rect class="warn" x="230" y="20" width="230" height="70" rx="6"/><text class="t b" x="345" y="44" text-anchor="middle">trial a tries &gt; 0</text><text class="m" x="345" y="62" text-anchor="middle">tries - 1, zapsat stav,</text><text class="m" x="345" y="78" text-anchor="middle">spustit zkoušený slot</text>
<rect class="warn" x="230" y="110" width="230" height="70" rx="6"/><text class="t b" x="345" y="134" text-anchor="middle">trial a tries = 0</text><text class="m" x="345" y="152" text-anchor="middle">trial = "", last = návrat,</text><text class="m" x="345" y="168" text-anchor="middle">spustit active</text>
<rect class="ok" x="530" y="80" width="220" height="60" rx="6"/><text class="t b" x="640" y="104" text-anchor="middle">bez trial</text><text class="m" x="640" y="122" text-anchor="middle">spustit active</text>
<path class="ln" d="M160 100 L228 60" marker-end="url(#ak2)"/>
<path class="ln" d="M160 120 L228 140" marker-end="url(#ak2)"/>
<path class="ln" d="M160 110 C 300 200, 450 200, 528 120" marker-end="url(#ak2)"/>
<text class="m" x="10" y="215">Soubor slotu chybí nebo je prázdný: totéž jako tries = 0 (žádný pokus se nespotřebuje na rozbitý slot).</text>
</svg>
<figcaption>Zavaděč rozhoduje jen podle stavu na ESP; pokus spotřebuje dřív, než předá řízení jádru.</figcaption>
</figure>

- **Pokus se odečte a zapíše před skokem do jádra** (zavaděč nejdřív
  zapíše `tries - 1`, teprve pak načte jádro a předá řízení). Pád jádra,
  zaseknutí i vypnutí uprostřed startu se tak vždy počítá jako
  spotřebovaný pokus.
- Zavaděč předá jádru v `BootInfo` (nová verze struktury, pole
  `boot_slot`, `boot_flags::TRIAL`), který slot spustil a jestli je
  zkušební. Init to zaloguje a `updated` podle toho potvrzuje.
- Volba **R** v okně zavaděče (vedle L a D): ručně spustit druhý
  potvrzený slot jednou, bez změny stavu (záchrana bez flashky)
  **[navrženo]**.
- ⚠️ **Zaseknutí bez pádu:** pokus je spotřebovaný už při startu, ale
  zaseknutý systém sám nerestartuje (hlídací časovač, watchdog, zatím
  nemáme). Další pokus tedy proběhne, až člověk stroj vypne nebo
  resetuje. V QEMU test restart vynutí sám.

## Kdo a kdy potvrdí „start se povedl“

| Varianta | Kdy | Proti |
|---|---|---|
| **A (schváleno)** | init, až běží základní služby a 30 s žádná z nich nespadla | nezachytí chybu, která se projeví až po přihlášení |
| B | po prvním přihlášení uživatele | stroj bez přihlášení (server, SSH) by nikdy nepotvrdil |
| C | pevně 60 s po startu jádra | potvrdí i systém, který jen visí bez pádu |

**Základní služby** podle profilu:

- **s GUI** (běžný počítač): FS připojený, `accountd`, `netd`, **`compd`
  a přihlašovací obrazovka** (kompozitor ohlásí, že ji vykreslil). Verze,
  ve které padá jen GUI, se nepotvrdí - záložní konzole po pádu `compd`
  se **nepočítá**.
- **server** (bez displeje nebo s `profil = "server"` v `system.toml`):
  FS, `accountd`, `netd`; bez `compd`.

Init pošle `updated` událost „start zdravý“; ten zapíše `active = trial`,
`trial = ""`, `min_version = verze slotu` a totéž do
`/system/update/stav.toml`. Implementace (`user/init/src/update.rs`,
`health`): každé kolo supervisoru se kontroluje FS, `accountd` a `netd`
bez restartu a s GUI kompozitor bez restartu, který už vykreslil obrazovku
(stav `presented > 0`, bez startovního obrazu); `HEALTHY_FOR` = 30 s. Bez potvrzení (služba spadla, systém
restartoval) pokus zůstane spotřebovaný. V testovacím běhu (jádro
s `qemu-test`) supervisor neběží stále: init před testy točí kola
supervisoru se stejnou kontrolou (`update::test_health`), dokud se start
nepotvrdí (nejdéle 3x lhůta + 30 s); lhůtu jde jen v testovacím běhu
zkrátit řádkem `zdravi = <s>` v souboru `update-test` v initfs.

## Výpadek proudu v každém kroku

| Krok | Výpadek uprostřed | Výsledek po startu |
|---|---|---|
| stažení manifestu, ověření podpisu | nic se nezapsalo | starý systém, `update` znovu |
| zneplatnění neaktivního slotu (stav: slot B se zapisuje -> soubory slotu B smazat) | stav platný v jedné ze dvou kopií | starý systém; slot B neplatný, nikdy se nespustí |
| zápis souborů slotu B (FAT: data, pak FAT, pak adresář) | částečný soubor nebo uniklé místo ve FAT | starý systém; další `update` slot B smaže a zapíše znovu. `libs/fatw` k tomu dostane mazání souboru, zápis proudem (bez celého souboru v paměti) a uvolnění uniklých clusterů (clustery ve FAT bez položky v adresáři) **[navrženo]** |
| ověření zpět, zápis manifestu do slotu | slot B bez manifestu = neúplný | starý systém, slot se nepoužije |
| zápis stavu „zkusit B, 3 pokusy“ | jedna kopie poškozená, druhá platí | buď starý stav (A), nebo nový (zkusit B) - obojí je správně |
| restart, zavaděč odečítá pokus | stejné jako výše | pokus spotřebovaný nebo ne; nejhůř o jeden pokus méně |
| start B, potvrzení | stav „zkoušet B“ zůstane | další start zkusí B znovu (zbývající pokusy) |
| potvrzení zapsané na ESP, ne do FS | minimum v FS je nižší | při dalším startu `updated` minimum srovná (vyšší z obou) |

Zavaděč a jádro jsou ve slotu A i B celé; žádný krok nepřepisuje soubor,
ze kterého běží systém, ani zavaděč.

## Služba a oprávnění

| Varianta | Kdo | Proti |
|---|---|---|
| **A (schváleno)** | nová služba `updated` | další proces; ale dostane jen to, co potřebuje |
| B | rozšířit `installd` | `installd` drží raw kanály celých disků (zápis do GPT), to je pro aktualizaci zbytečně moc; běží jen na živém USB |
| C | init sám | init drží kořenová práva; síť a parsování dat ze sítě do něj nepatří |

`updated` (`user/updated`, manifest v initfs) dostane od initu:

- **síť:** relaci netd s právem `tcp` jen na adresu a port z nastavení
  (`[[network.connect]]` v manifestu; adresu doplní init při spuštění
  z `/system/config/aktualizace.toml`),
- **ESP:** pohled jen na naši ESP, ze které se startovalo (níže),
- **FS:** jen `/system/update` (připojené jako `/stav`, vlastník uživatel
  `updated` 904; nejvyšší známá verze) - jiné soubory nevidí. Složku
  a právo průchodu `/` a `/system` pro 904 zakládá init při každém startu
  hned po FS (`update::prepare`, jako u logd), ne až se spuštěním služby:
  popis oprávnění kořene je tak stejný, ať aktualizace běží, nebo ne; nastavení
  `aktualizace.toml` čte init a pošle ho službě ve startovní zprávě,
- **kanál `grants`** ke službě účtů (ověření grantu úkonu `SYSTEM_UPDATE`),
- kanál od initu (příkaz `update` ze shellu, událost „start zdravý“).

Nastavení `/system/config/aktualizace.toml` (mění správce přes
[`system write`](ucty.md#systémové-soubory)):

```toml
zapnuto = false                      # vychozi vypnuto
server = "http://192.168.1.20:8740"  # vyvojove PC
```

S `zapnuto = false` init `updated` nespustí (`update` hlásí
„aktualizace jsou vypnuté“) - kromě zkušebního startu: tehdy ho spustí bez
sítě jen kvůli potvrzení startu. Změna adresy bez restartu služby:
požadavek `server <url>` (síť ale pustí jen host a port ze startu).

### Přístup na ESP (diskguard)

Zápis na ESP běžný systém nemá ([diskguard](disky.md#riziko-a-ochrana-cizích-disků)).

| Varianta | Jak | Proti |
|---|---|---|
| **A (schváleno)** | nový druh pohledu `Kind::BootEsp`: ovladač disku nabídne zapisovatelný pohled **jen na oddíl s typem ESP, jménem `MagnumOpus EFI` a jedinečným GUID oddílu, ze kterého zavaděč startoval** (GUID předá zavaděč v `BootInfo`, zjistí ho z `LoadedImageDevicePath`, uzel HD) | nová položka `BootInfo` a pravidlo v `diskguard` (host testy) |
| B | znovu použít raw kanál instalátoru | celý disk včetně GPT; raw kanály si bere `installd` a jen jednou |
| C | ESP připojit jako FS přes službu FAT | služba FAT pro zápis zatím není; obecný přístup k ESP pro víc procesů je víc, než je potřeba |

Pravidlo diskguard: cizí ESP (Windows) **nikdy**; naše ESP jiného disku
(druhá instalace) také ne - jen ta, ze které systém běží. Pohled dostane
jen init a předá ho jen `updated`. Implementace: ovladač disku nabídne
pohled na každou naši ESP na disku s naším oddílem
(`diskguard::boot_esp`, zpráva `block-bootesp <sektor> <GUID oddílu hex>
<model>`); init si nechá jen tu s GUID ze zavaděče (`BOOT_SLOT`), ostatní
kanály zavře.

**Omezení: spouštěcí disk na `virtio-blk`** **[implementováno]**:
ovladač `virtio-blk` (jeden kanál od správce zařízení) pohled
`block-bootesp` nenabízí, nabízí ho jen NVMe, AHCI a USB. Na virtuálním
disku QEMU `virtio-blk` proto `updated` ESP nemá a `update`
i `update status` skončí srozumitelnou chybou („aktualizace jdou jen ze
spouštěcího disku NVMe, SATA (AHCI) nebo USB; na virtio-blk ... ovladač
pohled na ESP nenabízí“, v shellu kód `IO_ERROR`); ověřeno startem 7 testu
`--only aktualizace`. Skutečné stroje startují z NVMe, AHCI nebo USB.

### Zavaděč se síťovou aktualizací nemění

| Varianta | Jak | Proti |
|---|---|---|
| **A (schváleno)** | aktualizace mění jen jádro a initfs; zavaděč je mimo sloty a nový zavaděč přinese přeinstalace (nebo pozdější samostatný krok) | změna zavaděče = přeinstalace; `min_loader` brání nekompatibilní kombinaci |
| B | dva zavaděče a dvě položky `Boot####` (A/B i pro zavaděč) | firmware vybírá podle `BootOrder`, zápis NVRAM při každé aktualizaci, záložní cesta `EFI/BOOT` umí jen jeden soubor |
| C | přepsat zavaděč na místě | výpadek proudu při zápisu = stroj nenastartuje; bez flashky nejde opravit |

Zavaděč je malý a mění se zřídka; jeho chyba je jediná, kterou A/B
neopraví. Proto ho aktualizace nemění vůbec. **Oprava zavaděče jde jen
přeinstalací nebo ručně** (přepsat `EFI/BOOT/BOOTX64.EFI` z flashky).
Varianta **B (dva zavaděče a dvě položky `Boot####`) je cesta, až bude
Secure Boot**: podepsaný zavaděč se pak bude aktualizovat stejně jako
sloty a firmware vybere podle `BootOrder`.

## Příkazy

Na stroji (shell, anglická jména jako ostatní příkazy):

| Příkaz | Co dělá |
|---|---|
| `update` | zkontroluje server, ukáže verzi a velikost, po potvrzení (úkon správy, dialog) stáhne a připraví; zeptá se na restart |
| `update status` | aktivní a zkoušený slot, verze a štítky obou slotů, zbývající pokusy, poslední událost zavaděče, nejvyšší známá verze |
| `update rollback` | přepnout na druhý slot při dalším startu (jen potvrzený slot s verzí >= minimum; úkon správy) |

Na vývojovém PC:

| Příkaz | Co dělá |
|---|---|
| `cargo xtask update-key` | vytvoří vývojový klíč mimo repozitář (jednou), vypíše cestu a id |
| `cargo xtask serve-update [--arch ...] [--release] [--port 8740]` | sestaví systém **bez vývojového profilu** (jako `instfs`, bez režimu vývojáře), připraví `manifest`, podpis a soubory a podává je po HTTP na všech rozhraních; vypíše adresu pro `aktualizace.toml`. Velikost slotu zkontroluje |

Cesty na serveru: `/<arch>/manifest`, `/<arch>/manifest.sig`,
`/<arch>/kernel.elf`, `/<arch>/initfs.img`. Server jen čte z adresáře
`target/update/<arch>`; nic jiného nepodává.

## Vztah k instalátoru

- `installd` zapíše rozložení se sloty: systém do slotu A (`os/a/...`),
  stav `active = "a"`, `min_version` z manifestu živého USB. Manifest
  a podpis vznikají při sestavení obrazu USB stejně jako pro
  `serve-update` (`xtask usb`).
- Instalace z obrazu bez klíče: systém bez klíčů, aktualizace odmítne.
- Staré instalace (`os/kernel.elf` bez slotů, zavaděč bez slotů):
  `min_loader` je odmítne -> přeinstalace. Instalace na skutečném stroji
  zatím žádné nejsou.
- Ověření po instalaci (`verify`) navíc zkontroluje podpis manifestu ve
  slotu A klíčem z instalovaného initfs.

## Navazuje Secure Boot

Do rozsahu nepatří; návrh mu nepřekáží:

1. Zavaděč se podepíše (vlastní klíče v `db`, nebo shim) a dostane
   zabudovaný veřejný klíč aktualizací (stejný seznam jako `update-keys`).
2. Před startem slotu ověří **manifest a podpis uložené ve slotu**
   a otisky jádra a initfs proti manifestu - stejná data, jaká dnes
   ověřuje `updated`. Nepodepsaný slot nespustí.
3. Ochranu proti návratu převezme zavaděč (`min_version` z NVRAM
   s atributem jen pro boot služby, které systém nepřepíše), protože
   stav na ESP jde přepsat.
4. Stav slotů na ESP zůstane neautentizovaný; ovlivní jen výběr mezi
   dvěma podepsanými sloty.

## Testy

**Na hostiteli:** `cargo test -p updateproto` (rozbor manifestu, podpis:
platný, špatný, cizí klíč, změněný bajt, bez doménového prefixu; verze;
velikosti a místo; stav slotů: dvě kopie, poškozená kopie, přetečení
`gen`, CRC, rozhodnutí zavaděče a návrat po 3 pokusech; zprávy init <->
`updated`), fuzz cíle `libs/updateproto/fuzz` (manifest, stav),
`cargo test -p fatw` (přepis na místě nezmění velikost, cluster, FAT ani
adresář - změní se jen 512 B dat; mazání, zápis a čtení proudem, úklid
uniklých clusterů), `cargo test -p diskguard` (`boot_esp`: jen naše ESP
na disku s naším oddílem, cizí ESP ani dvě naše ne), `cargo test -p
accountproto` (parametry `SYSTEM_UPDATE`), `cargo test -p abi`
(`SlotInfo`), `cargo test -p xtask update::` (klíč, server podává jen
soubory balíčku).

**V QEMU od konce do konce** **[ověřeno v QEMU]** (`cargo xtask test
--only aktualizace`, `xtask/src/updatetest.rs` a sada `aktualizace`
v `user/init/src/tests/update.rs`; běží i v plné sadě): spouštěcí disk
NVMe jako po instalaci (GPT s naší ESP 1 GiB: zavaděč, slot A = verze 1
s podepsaným manifestem, oba soubory stavu; náš oddíl s FS), dočasný
klíč jen pro běh, pomocný server s balíčky `good` (verze 2), `broken`
(verze 3: v initfs je místo `accountd` program `echo`, takže služba účtů
nenaběhne, a lhůta zdraví 10 s), `badsig`, `old` a `badhash`.

1. Start 1 (slot A): podvržený podpis a stejná verze se odmítnou už při
   kontrole (bez dialogu); správně podepsaný manifest se změněným souborem
   se po dialogu odmítne otiskem a stav se nezmění. Verze 2 se instaluje
   **příkazem v shellu** (termd a `shsess` s relací uživatele, kanál
   napájení jako od initu do `power::request_from_shell`): `update status`
   (aktivní slot a, bez dialogu), `update` se zrušeným dialogem správy
   (úkon `SYSTEM_UPDATE` neprovedený, chyba `CANCELED`, stav beze změny),
   `update` s heslem správce (test hraje kompozitor) zapíše slot B, stav
   „zkouší se b, 3 pokusy“.
2. Start 2: zavaděč spustí slot B zkušebně (`BOOT_SLOT`, značka verze 2
   v initfs); init start **potvrdí sám** podle zdraví služeb
   (`update::health`) po výchozí lhůtě 30 s, test nic nevolá a ověří jen
   výsledek (potvrzeno, ne dřív než po 30 s, stav „aktivní slot b“). Pak
   se nefunkční verze 3 zapíše do slotu A.
3. Starty 3-5: verze 3 se spustí, ale `accountd` nenaběhne: init start
   **nepotvrdí** (sada `aktualizace` to ověří), každý start spotřebuje
   pokus.
4. Start 6: zavaděč spustil zpět slot B, stav „návrat b“.
5. Start 7: stejný disk na `virtio-blk`: `status` hlásí srozumitelnou
   chybu (viz [Přístup na ESP](#přístup-na-esp-diskguard)). xtask pak na
   hostiteli přečte stav z ESP (aktivní b, „návrat b“, soubory stavu pořád
   512 B).

Omezení testu: větev zdraví s GUI (kompozitor s vykreslenou obrazovkou)
testovací běh bez displeje neprochází. Spouštěcí disk startů 1-6 je
NVMe, protože `virtio-blk` pohled na ESP nenabízí.

## Rizika

- ⚠️ **Klíč na vývojovém PC:** kdo ho ukradne (malware na PC, záloha
  složky), podepíše aktualizaci, kterou stroj přijme. Klíč je mimo
  repozitář, ale na disku nešifrovaný. Vyšší ochrana (klíč s heslem,
  bezpečnostní klíč FIDO2) **[navrženo]** později.
- ⚠️ **Bez Secure Bootu jde ESP přepsat z jiného systému** (flashka,
  druhý OS na stejném disku): podepsaný manifest chrání jen cestu přes
  síť a `updated`, ne fyzický přístup k disku. Stav slotů i ochranu proti
  návratu na ESP jde ručně přepsat.
- ⚠️ **HTTP bez TLS:** útočník v síti nepodvrhne obsah (podpis), ale
  může aktualizaci zablokovat nebo vidět, kterou verzi stroj chce.
- ⚠️ **Zaseknutí bez pádu** pokus nespotřebuje bez resetu (bez
  watchdogu).
- ⚠️ **Chyba v zavaděči** A/B neopraví (zavaděč není ve slotech).
- ⚠️ **Data služeb:** návrat slotu nevrací nastavení a data, která nová
  verze už přepsala do nového formátu (řeší až krok 2 návrhu FS,
  [zkušební start včetně dat služeb](navrh-fs-v3.md#další-vlastnosti)).
- Velikost initfs vs. ESP (viz [Rozložení ESP](#rozložení-esp)).

## Stav

| Část | Stav |
|---|---|
| tento návrh | schválen 16. 11. |
| manifest, podpis, klíče, stav slotů a rozhodnutí zavaděče (`libs/updateproto`) | **[implementováno]**, testy na hostiteli (`cargo test -p updateproto`), fuzz cíle `libs/updateproto/fuzz` |
| `xtask update-key`, `update-keys` v initfs, balíček a server `xtask serve-update` (`xtask/src/update.rs`) | **[implementováno]**, testy na hostiteli (`cargo test -p xtask update::`) |
| sloty a stav na ESP, zavaděč (`loader/src/slots.rs`, `BootInfo` 6, `BOOT_SLOT`) | **[ověřeno v QEMU]** (`--only aktualizace`, x86_64 i aarch64); volba R **[navrženo]** |
| `updated`, pohled `BootEsp` v diskguard, úkon `SYSTEM_UPDATE` | **[ověřeno v QEMU]** (`--only aktualizace`) |
| příkaz `update` (shell: `status`, zrušený a povolený úkon `SYSTEM_UPDATE`) | **[ověřeno v QEMU]** (`--only aktualizace`, start 1) |
| potvrzení startu podle zdraví služeb (`update::health`, výchozí lhůta 30 s), nepotvrzení při nefunkční základní službě | **[ověřeno v QEMU]** (`--only aktualizace`, starty 2-5); větev s GUI **[implementováno]** |
| spouštěcí disk na `virtio-blk`: aktualizace nejdou, srozumitelná chyba | **[implementováno]** omezení, hláška **[ověřeno v QEMU]** (start 7) |
| instalátor se sloty (slot A, manifest z `xtask usb`, soubory stavu) | **[ověřeno v QEMU]** (`--only instalace` x86_64 i aarch64, `--only instalace-gui` x86_64): první start nainstalovaného systému ze slotu A (zavaděč i init), na hostiteli stav „aktivní a, nic se nezkouší, instalace“, s klíčem aktualizací podepsaný manifest slotu A ověřený klíči z instalovaného initfs a nejvyšší verze = verze slotu A |
| test `--only aktualizace` | **[ověřeno v QEMU]** (x86_64 i aarch64) |
