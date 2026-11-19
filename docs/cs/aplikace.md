# Aplikace

Vlastnická stránka pro **aplikace a jejich manifesty**: odkud se berou,
jak je systém najde (spouštěč, služba „otevři cestu“, příkazy terminálu)
a jak se spouštějí v relaci uživatele. Dlouhodobý návrh balíčků,
aktualizací a odinstalace je v [architektuře](architektura.md#aplikace-instalace-aktualizace-odinstalace-návrh).
Oprávnění sítě z manifestu popisuje [firewall](firewall.md), hledání
programu pro `std::process` [Rust std](rust-std.md#registr-příkazů-a-instalace-aplikací).

## Odkud aplikace jsou

| Zdroj | Kde | Manifest | Stav |
|---|---|---|---|
| obraz systému | initfs (`gui::DESKTOP_APPS`, služby, nástroje) | `<program>.manifest.toml` v initfs | **[ověřeno v QEMU]** |
| aplikace z disku | `/apps/<id>/` na systémovém FS | `/apps/<id>/app.manifest.toml` | **[ověřeno v QEMU]** x86_64 i aarch64 (sada `gui`) |
| program ze souboru | libovolná cesta s právem spuštění | `<cesta>.manifest.toml` vedle programu | **[ověřeno v QEMU]** (Wine, `std procesy`) |
| vnější program (`--extra`) | initfs, sestavený mimo repozitář (prohlížeč) | `<program>.manifest.toml` v initfs | **[implementováno]** ([Rust std](rust-std.md#vnější-programy-v-obrazu---extra)) |
| balíček (archiv s podpisem) | — | v balíčku | **[navrženo]** |

## Aplikace z disku

**[ověřeno v QEMU]** x86_64 i aarch64 (test `aplikace z disku: registr
(jen system), launchd, spusteni s oknem`, sada `gui`).

Jedna aplikace = jeden adresář `/apps/<id>/` s manifestem
`app.manifest.toml`:

```toml
[app]
id = "org.magnumopus.diskprobe"   # = jméno adresáře
name = "Sonda z disku"
program = "bin/gui-probe"         # relativně k adresáři, bez ..
args = ["okno"]                    # argumenty při spuštění ze spouštěče

[limits]
memory = "32M"

[[command]]                        # příkaz terminálu (registr launchd)
name = "diskprobe"
```

- **Registr** (`user/init/src/appdisk.rs`): init projde `/apps` svou
  relací FS. Aplikaci přijme, jen když:
  - adresář, manifest i každá část cesty programu patří systému
    (vlastník 0) a nejsou to odkazy,
  - `app.id` je jméno adresáře,
  - `app.program` je relativní cesta bez `..`.

  Odmítnutou aplikaci zapíše init do logu i s důvodem.
- **Kdo registr používá:**
  - launchd (řídicí zpráva `apps`): příkazy `[[command]]` a hledání
    programu podle id aplikace;
  - spouštěč v liště (seznam aplikací);
  - služba „otevři cestu“ (asociace `[open]`).
- **Spuštění** (`appdisk::launch`) jde přes launchd s jobem relace
  a relací FS uživatele, takže program se čte s jeho právy. Aplikace
  dostane:
  - relaci okna s identitou z manifestu (role Gui); odznak důvěry nikdy
    neukáže „Systém“, to umí jen aplikace z initfs;
  - zvuk podle `[audio]`;
  - síť zúženou manifestem s identitou aplikace (role Net).

  Konec relace aplikace ukončí.
- ⚠️ **Omezení:** podpisy balíčků zatím nejsou (brána spuštění je
  **[navrženo]**). Důvěru dává vlastník souboru: do `/apps` zapisuje jen
  systém (instalátor, `xtask`). ACL granty se zatím nekontrolují, jen
  vlastník.
- Registr se načte při startu GUI. Načtení po instalaci a při změně
  `/apps` (sledování deníku FS) je **[navrženo]**.

## Otevírání souborů aplikací z disku

Aplikace z disku může otevírat soubory jako argument programu
(`[[run]]`, viz [asociace typů](spravce-souboru.md#otevírání-souborů-a-asociace-typů))
**[ověřeno v QEMU]** x86_64 (Wine a `.exe`, sada `wine`).

## Hledání programu podle jména

Jméno programu hledá **jen launchd** (operace `LOOKUP` a `LAUNCH`,
`launchproto::Source`). Pořadí:

1. `[[command]]` z initfs, pak z aplikací z disku (při stejném jménu
   vyhrává první registrace),
2. id aplikace z disku (její `[app] program`, zdroj `Source::App`),
3. `/system/bin/<jméno>` v relaci FS volajícího,
4. program v initfs.

Spouštěč, „otevři cestu“ i spouštění ze shellu používají tenhle jeden
registr.

## Skryté pomocné procesy

**[implementováno]** (host test `cargo test -p manifest`).

`[app] hidden = true` v manifestu: program není ve spouštěči ani
v paletě (spouštěč ho nedostane a init ho podle id nespustí), launchd ho
jménem spustí dál. Pro pomocné procesy aplikace, které spouští jen ona
sama (proces obsahu a proces sítě prohlížeče). Platí pro aplikace
z disku i vnější programy z `--extra`; aplikace plochy z initfs jsou
v pevném seznamu `gui::DESKTOP_APPS`. Služby systému s manifestem (`netd`,
`sshd`, `mediad`, ...) mají `hidden = true` také: nejsou příkaz terminálu
(zvýraznění a doplňování shellu, `LIST` launchd). Síť pomocného procesu se řídí jeho
manifestem ([Rust std](rust-std.md#síť-potomka-podle-manifestu)).

## Testy

- Host: `cargo test -p manifest -p launchproto` (`[app] program`/`args`,
  kódování seznamu aplikací a `Source::App`).
- QEMU, sada `gui`:
  - `gui-probe` se zkopíruje z initfs do `/apps/org.magnumopus.diskprobe`;
  - tři podvrhy se do registru nedostanou (manifest cizího vlastníka,
    jiné id, program mimo adresář);
  - `LOOKUP` najde aplikaci podle id i podle příkazu;
  - spuštění s rolí Gui otevře okno;
  - seznam spouštěče aplikaci obsahuje.
