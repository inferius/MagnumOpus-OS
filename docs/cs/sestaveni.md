# Sestavení, spuštění, testy, ladění

## Nástroje

- **Rust přes rustup.** Nightly, komponenty a targety jsou v
  `rust-toolchain.toml`; rustup je stáhne při prvním buildu sám.
- **QEMU** (`qemu-system-x86_64`, pro aarch64 `qemu-system-aarch64`)
  s firmwarem edk2 (OVMF, pro aarch64 AAVMF):
  - Windows: `winget install SoftwareFreedomConservancy.QEMU` (obě
    architektury i firmware)
  - Debian/Ubuntu: `apt install qemu-system-x86 ovmf qemu-system-arm qemu-efi-aarch64`
  - Fedora: `dnf install qemu-system-x86 edk2-ovmf qemu-system-aarch64 edk2-aarch64`
  - Arch: `pacman -S qemu-desktop edk2-ovmf edk2-aarch64`
  - macOS: `brew install qemu`
- **clang a llvm-ar** (LLVM 17+) pro převzatý kód v C (ACPICA, viz
  [Překlad C](preklad-c.md)): Windows `winget install LLVM.LLVM`,
  Debian/Ubuntu `apt install clang llvm`, Fedora `dnf install clang llvm`,
  Arch `pacman -S clang llvm`, macOS `brew install llvm`. Jiné místo:
  proměnná `CLANG`.
- **CMake 3.24+ a Ninja 1.10+** pro porty v C se CMake (SDL, viz
  [Porty v C](porty-c.md)): Windows `winget install Kitware.CMake` a
  `winget install Ninja-build.Ninja`, Debian/Ubuntu `apt install cmake
  ninja-build`, macOS `brew install cmake ninja`. xtask verze kontroluje
  (`cmake --version`, `ninja --version`) a při chybějícím nebo starém
  nástroji skončí s radou k instalaci. Ověřeno s CMake 4.4.4 a Ninja
  1.13.2 (Windows, winget). Jiné místo: proměnné `CMAKE`, `NINJA`.
- **sh, make, nasm 2.14+, Meson a pkgconf** pro porty FFmpeg a dav1d
  ([Multimédia](multimedia.md), [Porty v C](porty-c.md)): na Windows
  z **MSYS2** (`winget install MSYS2.MSYS2`, pak v MSYS2 `pacman -S make
  nasm meson`; pkgconf, ninja a python přijdou se závislostmi), jen
  z oficiálních repozitářů MSYS2. xtask nástroje MSYS2 (`C:\msys64\usr\bin`,
  jiné místo proměnná `MSYS2_ROOT`) bere přednostně a spouští je v režimu
  `MSYSTEM=MSYS`; chybějící nástroj = chyba s radou k instalaci.
  Debian/Ubuntu `apt install make nasm meson pkgconf`, macOS `brew install
  nasm meson pkgconf`. Ověřeno s MSYS2 2026-09-27 (nasm 3.02, Meson 1.12.1,
  Ninja 1.13.2). Proměnné `SH`, `MAKE`, `NASM`, `MESON`, `PKG_CONFIG` určí
  nástroj přímo.
- **WSL Ubuntu 24.04 s LLVM 23** jen pro Windows vrstvu (`cargo xtask
  wine`, [Windows vrstva](windows-vrstva.md)): Wine se staví ve WSL, protože
  jeho `configure` a nástroje chtějí unixového hostitele. Ve WSL oficiální
  repozitář LLVM `apt.llvm.org` (`llvm-toolchain-noble-23` s jeho
  podpisovým klíčem) a `sudo apt install clang-23 lld-23 llvm-23 flex
  bison make gcc pkg-config libfreetype-dev` (FreeType hostitele pro nástroj
  `sfnt2fon`, bitmapová písma Wine). LLVM 23 má stejné hlavní vydání jako clang hostitele
  (ABI hlaviček a sysrootu C). xtask nástroje ve WSL kontroluje
  (`clang-23 --version`, aspoň 23.1) a jinak skončí s radou. Ověřeno
  2026-11-15 s clang a LLD 23.1.6 (Ubuntu 24.04.4). Jiná distribuce:
  proměnná `WINE_WSL_DISTRO` (výchozí `Ubuntu`). Sestavení běží na ext4
  WSL v `~/.cache/magnumopus-wine`, výsledek v `target/wine/<arch>`.
- Volitelně **GDB** pro ladění.

xtask hledá QEMU v `PATH` a na obvyklých místech, firmware vedle QEMU nebo
v `/usr/share/...`. Jinak proměnné prostředí `QEMU_X86_64` (nebo `QEMU`),
`QEMU_AARCH64`, `X86_64_FW_CODE`/`X86_64_FW_VARS` (nebo `OVMF_CODE`/`OVMF_VARS`)
a `AARCH64_FW_CODE`/`AARCH64_FW_VARS`.

## Příkazy

| Příkaz | Co dělá |
|---|---|
| `cargo xtask build` | přeloží jádro, loader a programy userspace, sestaví initfs |
| `cargo xtask image` | build + obraz disku `target/os-<arch>-<profil>.img` (GPT, ESP FAT32) |
| `cargo xtask run` | image + QEMU s oknem; sériová linka v terminálu. Init testy nespouští a běží jako supervisor ([Init](init.md)). Bez `--gpu` GUI kreslí přes framebuffer firmwaru (`--gpu none`, [GUI](gui.md)), aby bylo vidět v okně. Konzoli Windows xtask přepne na UTF-8 |
| `cargo xtask test` | testy knihoven na hostiteli (`abi`, `initfs`, `fs`), kontrola překladu jádra pro ostatní architektury, dokumentace, pak jádro a userspace v QEMU bez okna |
| `cargo xtask test --group sit` | jen skupina sad (`zaklad`, `sit`, `gui`, `konec`; víc oddělených čárkou) v jednom startu QEMU, bez dalších kroků plného běhu; tak se po červeném běhu pustí jen to, co selhalo (viz [Skupiny a limity](#skupiny-sad-a-limity-testů)) |
| `cargo xtask test --only sit --repeat 20` | jen vybrané sady testů userspace (jména jako v logu, oddělená čárkou), n-krát za sebou – hledání nestabilních testů; limit platí pro každé kolo sady zvlášť. Vstup přes QMP (klávesy, myš, snímky) xtask posílá v každém kole znovu: značky testů hledá v logu jen za poslední nalezenou. Test delší než 20 s se v logu označí `[pomaly]` |
| `cargo xtask test --only napajeni` | jen zvláštní běhy testu napájení (vypnutí tlačítkem přes ACPI, restart; po hlavním běhu se spouští vždy, vypne je `--no-power`), viz [ACPI](acpi.md#testy) |
| `cargo xtask test --net-online` | navíc testy proti skutečné síti hostitele (resolver hostitele přes slirp); bez volby se přeskočí |
| `cargo xtask usb` | živé USB: obraz `target/usb-<arch>-<profil>.img`; `--list`, `--write <disk>`, `--run`, `--test`, `--size <MiB>`, `--out <soubor>`, viz [Živé USB](zive-usb.md) |
| `cargo xtask vmware` | obraz živého USB jako disk VMware Workstation: sestaví, převede na VMDK (`qemu-img`), zazálohuje (poslední 3) a nahradí `<složka>/magnumopus.vmdk`; složka `--dir <složka>` nebo proměnná `MO_VMWARE_DIR`; běžící VM (zámky `*.lck`) odmítne. VM: firmware UEFI bez Secure Boot, disk SATA nebo NVMe, síť `e1000e` |
| `cargo xtask update-key` | vývojový klíč aktualizací mimo repozitář (`%APPDATA%\MagnumOpus\update-key`, jinde `~/.config/magnumopus/update-key`, jiná cesta `MO_UPDATE_KEY`); obrazy sestavené potom mají v initfs jeho veřejnou část (`update-keys`), viz [Aktualizace systému](aktualizace.md#klíče) |
| `cargo xtask serve-update [--port 8740]` | sestaví systém bez vývojového profilu, připraví podepsaný balíček verze do `target/update/<arch>` (manifest, podpis, jádro, initfs; kontrola velikosti slotu) a podává ho po HTTP pro příkaz `update` |
| `cargo xtask test --only release` | jen start v release profilu (jádro, init, služby, ACPI a restart; po hlavním běhu se spouští vždy, pokud test sám neběží s `--release`) – release mění optimalizace a časování a ukáže chyby, které debug skryje |
| `cargo xtask test --only zaznam-padu` | jen test záznamu pádu: panika jádra, restart QEMU se stejnou RAM, uložení záznamu službou logu a balíček pro vývojáře ([Živé USB](zive-usb.md#diagnostika)); po hlavním běhu se spouští vždy |
| `cargo xtask test --only opakovany-start` | jen opakovaný start: systém 3× po sobě nad jedním datovým diskem, každý start zapíše a commitne a ověří data z minulého; po posledním xtask disk zkontroluje na hostiteli. Chytá chyby „první start vs. další“ (běžné testy mají vždy nový disk); po hlavním běhu se spouští vždy |
| `cargo xtask symbolize <soubor>` | adresy v záznamu pádu, balíčku nebo logu na jména funkcí (jádro i programy) |
| `cargo xtask test --only zive-usb` | jen start z obrazu USB jako flash disk (po hlavním běhu se spouští vždy) |
| `cargo xtask test --driver edu` | jen jeden ovladač z manifestu: jeho testy na hostiteli (simulace) a v QEMU sada `ovladace z manifestu` jen pro něj; bez kontroly jader ostatních architektur a dokumentace (rychlá smyčka, viz [Ovladače](ovladace.md)) |
| `cargo xtask new-driver <jméno> --pci <vendor:device>` | kostra ovladače na driverkitu: kód, manifest, model zařízení a test v simulaci, stránka dokumentace cs+en ([Ovladače](ovladace.md#první-ovladač-krok-za-krokem)) |
| `cargo xtask check` | jen kontrola, že se jádro přeloží pro danou architekturu; viz [rozhraní architektury](architektura.md#rozhraní-architektury) |
| `cargo xtask docs` | HTML dokumentace z `docs/` do `target/docs` (viz níže) |

Přepínače: `--arch <x86_64|aarch64>` (všechny příkazy, výchozí `x86_64`;
aarch64 = QEMU `virt`, viz [implementace aarch64](architektura.md#implementace-aarch64-qemu-virt)),
`--release`, `--headless` (bez okna), `--iommu <typ>` (emulovaná IOMMU:
x86_64 `intel` (výchozí), `amd`, `none`; aarch64 `smmu` (výchozí), `none`; `none` ověří běh bez překladu DMA - test
„IOMMU: zarizeni nezapise mimo prideleny DMA“ a testy „IOMMU chrani pamet mimo DMA“ sady `disky` pak podle očekávání selžou),
`--data-disk <virtio|nvme|nvme4k|ahci|usb>` (řadič datového disku, výchozí `virtio`; `nvme4k` = NVMe se sektorem 4 KiB; `usb` = flash disk
na xHCI; na NVMe, AHCI a USB dostane disk GPT s naším oddílem, viz [Disky](disky.md)), `--gdb` (QEMU čeká na
GDB), `--accel <tcg|kvm|whpx|hvf>` (na Windows `whpx` = Platforma hypervisoru Windows, výrazně rychlejší než výchozí emulace), `--res <SxV>` (x86_64: výchozí rozlišení, např. `--res 1920x1080`; ukazatel je při běhu s oknem tablet, takže sedí i po roztažení okna), `-- <argumenty QEMU>` (např.
`-- -smp 8`, `-- -cpu max,-x2apic`).

Souborový systém má vlastní testy na hostiteli (rychlé, bez QEMU):

```text
cargo test -p fs --features std                                   # vše, výchozí počet náhodných případů
PROPTEST_CASES=150000 cargo test -p fs --features std --release   # důkladně
cargo test -p fs --features std --release -- --ignored --nocapture perf   # výkon a režie
```

## Vývojové sestavení a režim vývojáře

**[implementováno]** (`xtask/src/devmode.rs`). Obraz s vývojovým profilem
(soubor `accounts-dev` v initfs: `cargo xtask run`, `cargo xtask usb`,
`cargo xtask vmware`) se překládá s cargo feature `dev-mode` programů
`accountd`, `compd`, `shsess` a `init` (zapne i feature protokolů).
Ta přidá [režim vývojáře](ucty.md#režim-vývojáře): úkony správy bez
dialogu, pilulku a pruh v liště a příkaz `devmode`. Obraz pro uživatele
(`cargo xtask image`), testy (`cargo xtask test`) a initfs pro instalaci
na disk se překládají bez ní - kód režimu v nich vůbec není.

- **Obraz USB = dvě sestavení:** živé `os/initfs.img` s feature
  a `os/instfs.img` (to installd kopíruje na disk) ze samostatného
  sestavení bez vývojového profilu a bez souboru odpovědí testu
  (`usb::install_initfs`). Cargo drží obě varianty programů vedle sebe;
  první obraz po změně kódu přeloží dotčené crate dvakrát, další běh je
  jen přečte.
- **Pojistka vydání:** sestavení bez vývojového profilu prohledá své
  programy (Rust, ne porty C) na texty, které existují jen v kódu za
  feature (`devmode::MARKERS`: log accountd, text pruhu, podpis příkazu
  `devmode`). Nález = chyba sestavení. Hlídá tak i `instfs.img`.
- Host testy feature: `cargo test -p comp --features dev-mode`,
  `cargo test -p shlang --features dev-mode`, `cargo test -p accountproto
  --features dev-mode`.

## Testy jen v testovacím sestavení

**[implementováno]** (`xtask/src/testcode.rs`). Testy userspace
(`user/init/src/tests`) a háčky initu pro ně jsou za cargo feature
`tests` programu `init`. Zapíná ji jen `cargo xtask test` (i zvláštní běhy
napájení, release, záznamu pádu); `cargo xtask image`, `run`, živé USB,
`instfs.img` pro instalaci a všechno ostatní se překládá bez ní.

- **Pojistka:** sestavení bez testů prohledá programy initfs na texty,
  které existují jen v kódu testů (`testcode::MARKERS`: souhrn běhu,
  kontrola stavu po sadě, úklid sad). Nález = **chyba sestavení**, ne
  varování. Platí pro každý initfs postavený přes `build`, tedy i pro živé
  USB, instalátor a balíček aktualizace.
- `cargo xtask test` přepíná mezi sestavením s testy a bez nich (živé USB,
  instalace): po změně initu se init přeloží v obou variantách.

**Jeden xtask na `target`** **[implementováno]** (`xtask/src/runlock.rs`):
příkazy, které v `target` staví nebo spouštějí QEMU, drží zámek
`target/xtask.lock`. Druhý `cargo xtask` ve stejném worktree skončí hned
s hláškou (pid a příkaz běžícího): dva běhy by si přepsaly jádro a obrazy.
Jiný worktree nebo `CARGO_TARGET_DIR` (i `xtask ci`) má vlastní zámek.

## Skupiny sad a limity testů

**[implementováno]** (`xtask/src/testgroups.rs`, `xtask/src/testwatch.rs`,
`xtask/src/testrun.rs`).

- **Skupiny:** plný běh pustí sady testů userspace po skupinách, každou
  ve vlastním startu QEMU (nový obraz i datový disk): `zaklad` (jádro
  procesů, ovladače, FS, účty, zařízení a média, „vykon FS“), `sit` (síť,
  std/cstd/cpp, supervisor, obnova služeb, shell), `gui` (vulkan,
  displej, agent AI, gui, sdl, prohlizec), `konec` (sit potomka, ssh, obnova zvuku, obnova fsd).
  Selhaná skupina nezastaví další; na konci řádek
  `xtask: skupina <x>: proslo|SELHALO (s)` a chyba s příkazem
  `cargo xtask test --arch <a> --group <selhané>`. Sady, které závisí na
  stavu z dřívější sady stejného startu, musí být ve stejné skupině; host
  test (`testgroups_tests.rs`) hlídá, že každá sada ze `SUITES` initu je
  právě v jedné skupině (kromě sad na vyžádání, `wine`) a pořadí odpovídá
  `SUITES`. Nová sada = zapsat i do skupiny.
- **`--only`** vybere starty sám: sady rozdělí podle skupin (jen
  skupiny, ve kterých vybrané sady jsou, a jen ty sady) a sady na
  vyžádání (`wine`) pustí jako další start. Neznámé jméno sady = chyba
  se seznamem skupin.
- **Kroky:** každý běh QEMU je krok - skupiny sad i zvláštní běhy
  (`napajeni`, `release`, `opakovany-start`, `aktualizace`,
  `zaznam-padu`, `zive-usb`, `instalace`, `instalace-gui`). Selhání kroku
  nezastaví další; na konci `xtask: souhrn kroku` s řádky
  `xtask: krok <x>: proslo|SELHALO (<s> s)` a chyba s příkazy, které
  pustí znovu jen selhané (`--group`, `--only`). `cargo xtask ci` je dá
  do souhrnu (`## Behy QEMU`, `test_steps` v JSON).
- **Limit podle postupu**, ne pevný limit celého běhu: init vypíše
  `init: sada <x> zacatek` a `init: sada <x> konec <ms> ms`, xtask čte
  sériovou linku. Start QEMU -> první sada nejvýš 300 s, každá sada svůj
  limit (výchozí 300 s, `gui` 1200 s, `sdl` a `vymenna media` 600 s,
  `wine` 1800 s; tabulka s důvody v `testgroups.rs`), mezi sadami a po
  poslední 120 s, celkový strop = start + součet limitů vybraných sad.
  Vypršení ohlásí, **která sada běžela**, jak dlouho a poslední hotový
  test (`testy se zasekly: sada 'ssh' bezi 301 s (limit 300 s); posledni
  hotovy test: ...`).
- **Časy sad:** po každém startu xtask vypíše
  `xtask: cas sady <x>: <ms> ms` od nejdelší; `cargo xtask ci` je dá do
  souhrnu (`## Casy sad`, `suite_times` v JSON) pro každou architekturu.
  Měření aarch64 pod TCG (17. 11., zatížený hostitel): `gui` 252 s,
  `vymenna media` 38 s, `sdl` 35 s, `ucty` 24 s, ostatní sady pod 20 s;
  celý hlavní běh ~510 s, proto dřívější pevných 600 s nestačilo.
- Skupiny běží za sebou. Souběh dvou skupin by potřeboval oddělené porty
  pomocných serverů a QMP v jednom xtasku **[navrženo]**: nejdřív změřit
  cenu startu skupiny a zátěž hostitele.

## Automatický běh (`cargo xtask ci`)

**[implementováno]** (`xtask/src/ci/`). Plná sada nad čistou revizí, bez
vlivu na pracovní kopie a bez souběhu:

- **Adresář CI** `MO_CI_DIR` (výchozí `<hlavní checkout>-ci` vedle
  repozitáře, mimo něj): `target/` (vlastní `CARGO_TARGET_DIR`, trvalý
  kvůli rychlosti; plný překlad i s porty C desítky GB), `wt` (čistý
  worktree revize, po běhu se smaže), `runs/<datum>-<rev>/` (souhrny),
  `ci.lock`, `ci.log`, `bin/`.
- Příkaz se hned přenese do kopie xtask v `bin/` a běží **na pozadí**
  (`--wait` = v popředí). Hodinový běh tak nezamkne `xtask.exe` hlavního
  checkoutu.
- **Zámek:** jeden běh naráz. Druhý start skončí hláškou s běžící
  revizí, s `--queue` počká ve frontě. Revize, která už souhrn má, se
  znovu nespustí (`--force`).
- **Kroky:** `cargo xtask test --arch x86_64` (host testy celého
  seznamu, kontrola jader ostatních architektur, docs, QEMU) a `cargo
  xtask test --arch aarch64 --no-host` (jen QEMU; host testy, check a docs
  nezávisí na architektuře). Souhrn ukáže fáze kroku s časy (řádky
  `xtask: cas faze ...`, QEMU = zbytek kroku). Měření (x86_64, teplá
  mezipaměť, 2026-11-16): host testy 31 s, check 0 s, docs 1 s. Žádné opakování
  „do zelena“. `--repeat-failed 1` je jen rozbor: selhané sady se pustí
  ještě jednou samostatně (`--only`), prošlé se zapíšou jako
  **nestabilní** vedle selhání a běh zůstane červený. Krok QEMU běží po
  skupinách ([Skupiny sad a limity](#skupiny-sad-a-limity-testů)).
- **Souhrn** `souhrn.md` a `souhrn.json` se dají přečíst bez logů.
  Obsahují revizi (`git describe`, předmět), začátek a dobu, zátěž
  hostitele na začátku (cizí QEMU, procenta CPU, s varováním), kroky
  s počty testů, selhání s cestou k logu a řádkem, nestabilní sady
  zvlášť, zaseknutí firmwaru (`bootwatch.rs`), pomalé testy, časy sad
  (nejdelší, pro každou architekturu) a velikost `MO_CI_DIR`. Návratový kód je 0 jen pro zelenou.
- **Úklid:** u zeleného běhu se logy smažou a zůstane souhrn, u červeného
  zůstanou logy kroků i sériové linky (přesunuté z targetu). Drží se
  posledních 20 běhů (`--keep`, `MO_CI_KEEP`).
- **Spouštění po změně main:** `cargo xtask ci --install-hook` nainstaluje
  hooky `post-merge` a `post-commit` (`tools/git-hooks`). Spustí
  `ci --queue` jen na větvi `main`, větve vláken ne. Cizí hook se
  nepřepíše.
- `--only <sady>`, `--arch` slouží k rozboru (běh s `--only` není plný
  a neblokuje plný běh téže revize).

**Past: target nesdílet s jiným checkoutem.** Build skripty si v targetu
pamatují absolutní cesty (jádro: linker skript). Proto má worktree CI
pevnou cestu `wt` a `MO_CI_TARGET` nesmí ukazovat do targetu jiného
checkoutu. Ze stejného důvodu se nesdílí ani cache portů C s hlavním
targetem: první běh CI je plný překlad.

## Dokumentace jako web

`cargo xtask docs` (a také `cargo xtask test`) vytvoří web se dvěma knihami: **Příručka**
pro uživatele (`docs/prirucka`, rozcestník `docs/prirucka/README.md`, výchozí stránka)
a **Pro vývojáře** (níže). Vývojářská kniha převede `docs/cs` a `docs/en`
na statický web v `target/docs`: navigace podle tabulky v `docs/README.md`,
obsah stránky, fulltextové hledání, přepínání jazyka, světlý a tmavý motiv,
diagramy (vložené SVG) a zvýraznění syntaxe bloků kódu s jazykem `rust`,
`c`, `cpp`, `toml` a `bash` (generuje `xtask/src/highlight.rs`, bez
skriptů v prohlížeči). Generátor kontroluje odkazy a kotvy mezi stránkami;
chybný odkaz je chyba sestavení.

Prohlížení (hledání potřebuje server, ne `file://`):

```bash
python -m http.server 8765 --directory target/docs
```

## Obsah disku

```text
EFI/BOOT/BOOTX64.EFI   UEFI loader
os/kernel.elf          jádro (ELF s ladicími symboly)
os/initfs.img          initfs: init, echo, devmgr, virtio-blk, virtio-input, inputd, ps2, xhci, usb-hub, usb-hid, fsd, timed, termd, shsess, console,
                       virtio-net, virtio-rng, netd, fwd, netprobe, manifesty, firewall.toml
                       (+ net-test u `cargo xtask test`: porty pomocných serverů)
```

QEMU dostane emulovanou IOMMU (`intel-iommu`, s `--iommu amd`
`amd-iommu,dma-remap=on`; bez překladu přerušení) a tři disky (všechny
virtio-blk v moderním režimu s `iommu_platform=on`; pod AMD-Vi systémový
disk bez něj, protože z něj firmware OVMF jinak nenabootuje). Každý režim
IOMMU má vlastní kopii NVRAM firmwaru (`target/ovmf-x86_64-vars-<režim>.fd`):
AMD IOMMU zabere slot PCI a uložené bootovací položky by neseděly.

| Disk | Soubor | Obsah |
|---|---|---|
| systémový | `target/os-x86_64-<profil>.img` | GPT + ESP výše |
| testovací | `target/scratch-<pid>.img` | 1 MiB nul; testy ovladače do něj zapisují |
| datový | `target/data-<pid>.img` | 64 MiB, náš souborový systém (jméno `data`); vytvoří ho xtask knihovnou `fs` se soubory `/vitejte.txt` a `/dokumenty/navod.md`; TRIM povolen (`discard=unmap`) |

Testovací a datový disk se vytvoří znovu při každém `run`/`test`.

Dál QEMU dostane grafiku `VGA,id=video0` (místo výchozí `-vga std`),
klávesnici a myš virtio (`virtio-keyboard-pci`, `virtio-mouse-pci`,
s `iommu_platform=on`, navázané na `display=video0`), druhou grafiku
`secondary-vga,id=video1`, řadič `qemu-xhci` s klávesnicí `usb-kbd`
(navázanou na `video1`) a server QMP na náhodném portu
localhostu (`-qmp tcp:127.0.0.1:<port>`). Přes QMP xtask vkládá události
pro test vstupu, viz [Vstup](vstup.md#testy).

Zdroj náhody `virtio-rng-pci` (data z hostitele) doplňuje entropii jádra.
Síťová karta je `virtio-net-pci` (moderní režim, `iommu_platform=on`, bez
option ROM) v user-mode síti QEMU (slirp): host má 10.0.2.15, bránu
a hostitele vidí jako 10.0.2.2, DNS slirp je 10.0.2.3. `cargo xtask test`
navíc spustí na hostiteli pomocné servery pro testy sítě (echo, DNS, NTP,
na `127.0.0.1` a volných portech) a přesměruje jeden port z hostitele do
hosta (`hostfwd`). Podrobnosti: [sit.md](sit.md#testy).

## Výstup a dohledání chyb

- Sériová linka se ukládá do `target/serial-<arch>.log`, u testů do
  `target/serial-test-<arch>-<pid>.log` (cestu xtask na konci vypíše).
- Každý běh má **vlastní** testovací a datový disk (`<pid>` = číslo procesu
  xtask) a po skončení je smaže. Souběžné běhy (víc vláken na jednom stroji)
  si tak nepřepisují disky a pomocník QMP nečte značky testů z cizího logu.
  Vlastní pro běh jsou i initfs (`initfs-<arch>-<profil>-<pid>.img`),
  testovací obraz (`os-<arch>-<profil>-test-<pid>.img`) a kopie proměnných
  firmwaru (`fw-<arch>-vars-<pid>.fd`, QEMU do nich zapisuje). Společný
  sysroot std a web dokumentace (`target/docs`) připravují běhy postupně
  pod zámky `target/std.lock` a `target/docs.lock`; sysroot se přepíše jen
  při změně obsahu. Dřív si souběžné běhy mazaly sysroot
  pod rukama („Adresář není prázdný“, os error 145).
- Při panice nebo fatální výjimce xtask po skončení QEMU přeloží adresy ze
  zásobníku na jména funkcí (`llvm-nm` z komponenty `llvm-tools`).
- Úroveň logu jádra: [jadro.md](jadro.md#logování); hlášky: [hlasky.md](hlasky.md).

## Ladění přes GDB

```bash
cargo xtask run --gdb
gdb target/x86_64-unknown-none/debug/kernel -ex "target remote localhost:1234" -ex "break _start" -ex "continue"
```

Programy userspace mají vlastní ELF v `target/user/x86_64-unknown-none/<profil>/`.

**Optimalizace jádra v debug obrazu** **[implementováno]**: jádro se i v
profilu `dev` překládá s `opt-level = 2` (`[profile.dev.package.kernel]`
v kořenovém `Cargo.toml`); `debug-assertions` a ladicí symboly zůstávají.
Bez optimalizace bylo jádro úzkým hrdlem celého debug obrazu - přenos dat
zprávami kanálu (ovladač disku -> fsd) byl řádově pomalejší (tabulka). Krokování
jádra v gdb bez optimalizace (proměnné nejsou „optimized out", pořadí
řádků sedí):

```bash
cargo xtask run --gdb --kernel-opt 0
```

`--kernel-opt <0-3|s|z>` platí pro `build`, `image`, `run` i `test` (jen
pro tento běh, `cargo --config profile.dev.package.kernel.opt-level`).
`memcpy` jádra je z předpřipraveného optimalizovaného `compiler_builtins`
(jádro se nestaví přes `-Zbuild-std`): x86_64 `rep movsb`/`rep movsq`,
aarch64 smyčka po 8 B.

| Debug obraz, x86_64, QEMU TCG | `opt-level` jádra 0 | 2 |
|---|---|---|
| první mapování okna souboru 16 MiB z disku (`b2f54c3a` + virtio-blk) | 1851 ms | 160 ms |
| sada `cstd` celkem (`b2f54c3a` + virtio-blk) | 27 s | 16 s |

## Struktura repozitáře

```text
loader/          UEFI loader
kernel/          jádro
  src/arch/api/     smlouva architektury (traity), viz architektura.md
  src/arch/x86_64/  vše specifické pro x86_64
  src/arch/aarch64/ vše specifické pro aarch64 (QEMU virt)
  src/trap.rs       zpětný směr: architektura -> jádro
  src/mm/           paměť
  src/sched/        plánovač
  src/object/       objekty a handly
  src/syscall/      syscally
  src/log/          logování
  src/tests/        self-testy jádra
libs/abi/        rozhraní jádro <-> userspace (chyby, syscally, práva)
libs/boot-info/  rozhraní loader <-> jádro
libs/elf/        parser ELF
libs/initfs/     formát initfs
libs/libos/      knihovna pro programy
libs/pci/        PCI Express (ECAM, BAR, MSI-X)
libs/virtio/     virtio 1.x přes PCI (virtqueue)
libs/blockproto/ protokol blokového zařízení (klient <-> ovladač)
libs/inputproto/ protokol vstupu (ovladač -> inputd -> vlastník fokusu)
libs/keymap/     rozložení klávesnice (US, CZ), mrtvé klávesy
libs/i8042/      PS/2: scan kódy a pakety myši (bez hardwaru, testy na hostiteli)
libs/usbproto/   USB: protokol xhci <-> třídní ovladače, deskriptory, hub, HID (boot i parser reportu)
libs/usbclient/  klient kanálu USB pro třídní ovladače
libs/fs/         souborový systém (no_std; std pro nástroje)
  src/space/        volné místo: alokační skupiny, space logy
  src/fs/           soubory, adresáře, snapshoty, intent log, defrag, fsck
  src/tests/        testy FS (model, výpadky, výkon)
libs/fsproto/    protokol souborového systému (klient <-> fsd)
libs/shlang/     jazyk shellu: lexer, parsery B a C, strom, formátovač, interpret
libs/term/       chytrý terminál: protokol, služba relací, VT100, obrazovka
libs/csprng/     generátor náhodných čísel jádra (ChaCha20, BLAKE2s)
libs/wire/       společné kódování zpráv protokolů (fsproto, netproto)
libs/netproto/   protokol sítě (programy <-> netd <-> ovladač), DNS, NTP, oprávnění
libs/netfilter/  paketový filtr sítě (profily, toky UDP, omezení rychlosti)
libs/conf/       čtení a zápis konfigurace TOML
libs/manifest/   manifest aplikace (identita, rozpočet, síť)
user/init/       první proces: start služeb a testy userspace
user/echo/       testovací server pro IPC
user/devmgr/     správce zařízení (PCI, spouští ovladače)
user/virtio-blk/ ovladač disku
user/virtio-input/ ovladač klávesnice a myši
user/inputd/     služba vstupu
user/ps2/        ovladač řadiče PS/2 (klávesnice, myš)
user/xhci/       ovladač řadiče USB xHCI a jádro USB (enumerace, root hub)
user/usb-hub/    ovladač třídy hub (root hub i externí)
user/usb-hid/    ovladač klávesnice a myši USB (boot protokol)
user/fsd/        služba souborového systému
user/timed/      služba času (nastavení hodin, pásmo)
user/termd/      prostředník terminálu (směruje zprávy, registr relací)
user/shsess/     proces jedné relace shellu (interpret, koncept, undo)
user/console/    textová a záchranná konzole (framebuffer, klávesy z inputd)
user/virtio-net/ ovladač síťové karty
user/virtio-rng/ ovladač zdroje náhody (entropie pro jádro)
user/netd/       služba sítě (TCP/IP, DHCP, DNS, firewall)
user/fwd/        služba firewallu (konfigurace, dotazy uživateli)
user/netprobe/   testovací aplikace sítě s manifestem
libs/osfs-proto/ protokol rozšířeného API FS pro Windows (DeviceIoControl) + klient
tools/osfs/      nástroj pro FS na hostiteli: format, check, mount ve Windows (WinFsp)
xtask/           build, obraz disku, QEMU, testy
docs/            dokumentace (cs, en)
```

## Konvence kódu

- Soubor max. ~1500 řádků; do podmodulů dělit hned, když to dává smysl.
- Testy v oddělených souborech.
- `unsafe` jen kde je nutné, vždy s komentářem `// SAFETY:`.
- Architektura-specifický kód v `arch/<arch>/`.
- Komentáře česky; v kódu jen ASCII interpunkce (`-`, `->`, `...`).
- Nový kód chyby: přidat do `libs/abi/src/error.rs` (další volné číslo)
  a popsat v [chyby.md](chyby.md) i v anglické verzi - jinak selže test.
