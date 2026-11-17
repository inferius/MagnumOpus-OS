# Fuzz parserů cizích dat

Vstupy z cizích rukou (flashka, síť, stažený program, písmo z balíčku) čte
kód, který nesmí spadnout: panika, nekonečná smyčka nebo vyčerpání paměti
v procesu média nebo v knihovně služby je chyba, i když se nic nepřepíše.
Fuzz cíle tyto parsery krmí náhodně měněnými vstupy (libFuzzer přes
cargo-fuzz) **[implementováno]**. Cílem není úplné pokrytí, ale aby žádný
vstup nespadl.

## Spuštění

```
cargo xtask fuzz --list
cargo xtask fuzz volfs-fat --time 600
cargo xtask fuzz all --time 600
cargo xtask fuzz volfs-ntfs --repro target/fuzz/artifacts/volfs-ntfs/crash-...
```

- Běží ve WSL (`WINE_WSL_DISTRO`, výchozí Ubuntu) s Rust nightly
  a cargo-fuzz 0.13; xtask jen připraví semena a spustí `cargo fuzz run`.
- Semena (malý korpus z našich formátovačů a testovacích obrazů) vytvoří
  xtask do `target/fuzz/seeds/<cíl>` (`xtask/src/fuzz/seeds.rs`).
- Rostoucí korpus a překlad jsou ve WSL (`~/fuzz-corpus/<cíl>`,
  `~/fuzz-target`), ne v repozitáři.
- Nálezy: `target/fuzz/artifacts/<cíl>/`, log `target/fuzz/<cíl>.log`.
  Souhrn vypíše počet běhů, pokrytí a korpus; nález tohoto běhu = chyba
  příkazu.
- Limity: jedna alokace nejvýš `malloc_mb` z registru (pro proces média
  64 MiB, jeho job má 16 MiB s rezervou na libFuzzer), vstup nejvýš
  `max_len`, jeden běh nejvýš 10 s.
- Každý cíl je bin v samostatném workspace `<crate>/fuzz` (není v hlavním;
  převzaté crates s opravami přes `[patch.crates-io]` jako v hlavním).

## Postup při nálezu

1. `--repro <soubor>` potvrdí pád, `cargo fuzz tmin` ho zmenší.
2. Oprava u kořene (u převzatého crate jeho kopie v `third_party/crates`
   se značkou `MagnumOpus:`).
3. Regresní test na hostiteli s minimalizovaným vstupem (u volfs
   `user/volfs/src/tests_fuzz.rs`).
4. Znovu běh cíle aspoň 10 minut.

## Cíle a výsledky

Měření: WSL Ubuntu na hostiteli Windows, 10 minut na cíl, revize
`83386dcb`.

| Cíl | Co | Běhy za 10 min (`83386dcb`) | Nálezy |
|---|---|---|---|
| `volfs-fat` | FAT12/16/32 z flashky (fatfs pod volfs), čtení stromu i zápis | 38 901 | žádný |
| `volfs-exfat` | exFAT (vlastní implementace), čtení i zápis | 113 221 | žádný |
| `volfs-ntfs` | NTFS jen pro čtení (crate ntfs pod volfs) | 15 861 po opravě | 2 opravené (níže) |
| `fs-mount` | náš FS z cizího disku: připojení, strom, kontrola, zápis s commitem | 381 854 | žádný |
| `httpc-h1` | odpověď HTTP/1.1 (hlavičky, chunked, délka těla) | 5 111 964 | žádný |
| `httpc-h2` | odpověď HTTP/2 (rámce, HPACK, okna) | 10 800 114 | žádný |
| `httpc-hpack` | dekodér HPACK a Huffman | 6 764 210 | žádný |
| `tls-x509` | certifikát X.509 a volný DER (kontrola odvolání) | 31 993 477 po opravě | 1 opravený (níže) |
| `tls-crl` | CRL ze sítě | 90 777 268 po opravě | stejná chyba jako `tls-x509` |
| `tls-ocsp` | odpověď OCSP | 24 641 471 | žádný |
| `gfx-png` | obrázek PNG včetně deflate | 1 512 950 | žádný |
| `font` | písmo TTF/OTF: tabulky, kerning, obrysy, rasterizace | 282 072 | žádný |
| `elf` | program a knihovna ELF: segmenty, dynamická sekce, relokace, symboly | 10 730 321 | žádný |
| `initfs` | obraz initfs | 102 238 973 | žádný |
| `manifest` | manifest aplikace | 10 771 455 | žádný |
| `ssh-*`, `update-*` | cíle z dřívějška (sshd, SFTP, klíče, aktualizace) | v registru, tento běh je nespouštěl | - |

Nálezy v crate `ntfs` 0.4.0 (převzatý do `third_party/crates/ntfs-0.4.0`,
`THIRD-PARTY.md`), oba **pád procesu média** (`panic = abort`):

- Každá chyba I/O uvnitř čtené struktury (krátké médium, odkaz za konec
  disku, vadný sektor) končila `unreachable!` (převod chyby binrw).
  Stačilo prázdné médium.
- Položka indexu s délkou menší než hlavička: čtení mimo rozsah; s délkou
  0 nekonečná smyčka.

Dřívější test `ntfs_damaged_does_not_hang` paniky schovával přes
`catch_unwind`; v systému to nejde (programy mají `panic = abort`), test
ho už nepoužívá.

Nález v `libs/tls/src/x509.rs` (`time`): čas certifikátu nebo CRL
s vícebajtovým znakem UTF-8 na místě číslice - řez řetězce podle bajtů
panikařil, takže upravený certifikát nebo CRL ze sítě **shodil klienta
TLS** (stažení, prohlížeč). Oprava: před řezem jen ASCII číslice; regrese
`libs/tls/src/tests/fuzz.rs` se vstupy z fuzzeru v `libs/tls/testdata/fuzz/`.

## Kde fuzz zatím není a proč

| Parser | Stav | Co je potřeba |
|---|---|---|
| zavaděč PE, import a relokace (`.exe` dvojklikem) | kód je v C ve Wine (`ntdll`), ne v Rustu | harness v C proti zdrojům Wine ve WSL, nebo vlastní kontrola hlaviček PE v Rustu před spuštěním (launchd, služba „otevři cestu“) - ta by se dala fuzzovat a odmítla by poškozené soubory dřív, než je načte Wine **[navrženo]** |
| ikony a obrázky z PE | nečteme je (Soubory ukazují ikonu podle přípony) | až vznikne čtení zdrojů PE, cíl rovnou s ním |
| WOFF | nečteme (jen TTF/OTF) | - |
| záznamy TLS a handshake | rustls (fuzzovaný upstream); naše je kontrola odvolání (`tls-x509`, `tls-crl`, `tls-ocsp`) | - |
| BMP (náhledy v Souborech) | `libs/filesview` táhne GUI knihovny | vytáhnout `bmp_info`/`bmp_pixels` do malé knihovny obrázků vedle `gfx::png` |
