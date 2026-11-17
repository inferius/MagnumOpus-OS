# user/systest

Testy userspace mimo init (Pevný základ bod 2, varianta A). Jen testovací initfs (`cargo xtask test`); produkční sestavení ho mít nesmí (`xtask/src/testcode.rs`, tvrdá chyba). Popis: `docs/cs/init.md`, kapitola Testy mimo init.

## Klíčové soubory

- `src/main.rs` - smyčka testovacího kanálu (`libs/testctl/testctl.idl`, generované zprávy `FromInit`/`FromSystest`, bootstrap kanál): `Run` -> spustí sadu, `Done` nebo `ErrorMessage` (`RunError::UnknownSuite`).
- `src/suites/mod.rs` - `SUITES` systestu (jména stejná jako v `SUITES` initu, kde mají `Where::Systest`), běh sady s výpisem `[ok]`/`[SELHAL]`/`[pomaly]`, makra `check!`/`check_eq!`.
- `src/suites/*.rs` - sady přestěhované z `user/init/src/tests/` (celé, beze změny testů).

## Invarianty

- Capability jen ty, které init předá výslovně (`user/init/src/tests/systest.rs`, štítky `testctl::tag`, seznam i v docs): dnes `testctl`, initfs, řídicí relace FS, relace sítě jen ke hostiteli slirp (`net`) a relace libd; kanály launchd přes háček `ctl::launch`. `suites::devices()` vrací jen to, co systest dostal (stejné jméno jako v initu, testy se stěhují beze změny).
- `Restore`/`Reap`, `stdapp`, `nettest` jsou v `libs/testkit` (sdílené s initem); nekopírovat do systestu. Nová capability = důvod a zápis do docs.
- Formát řádků `[ok] <sada>: <test>` / `[SELHAL] ...` / `[pomaly] ...`, jména sad a značky QMP se nesmí změnit (xtask, QMP, souhrn CI).
- Sady se stěhují celé, každá samostatný commit s `--only <sada>` na x86_64 (aarch64 po dávkách). V initu se sada změní na `Where::Systest`.
- Háčky do stavu initu jdou jen přes `testctl` s komentářem, proč nejde veřejný protokol; nad ~20 operací zastavit a probrat (logika patří do knihovny).

## Testy

- `cargo xtask test --only <sada>` (sady systestu: `zaklad`, `pamet`, `ipc`, `ploty`, `joby`, `souborovy system`, `historie FS`, `data FS`, `vykon FS`, `procesy`, `std*`, `cstd`, `cstd porty`, `cstd dyn`, `cpp`; `cstd sit` zůstává v initu kvůli profilu firewallu); host testy protokolu `cargo test -p testctl`.

## Pasti

- Pád testu = pád systestu: init napíše `[SELHAL] <sada>: systest spadl` a pro další sadu spustí nový. Proces `systest` se do kontroly stavu po sadě nepočítá (`state.rs`).
- Sada v systestu má limit 20 min (`SUITE_LIMIT` v initu), pak ji init ukončí jako zaseknutou.
- Supervisor řídí init, zatímco systest běží: test nesmí volat `SUPERVISOR` (je v jiném procesu); místo `step()` stačí `sleep`. Háčky v `src/ctl.rs` (`generation`, `kill`, `hold`/`release`, `launch`). Po `hold` vždy `release`, i po chybě (closure jako v `libd_crash_before_adopt`).
