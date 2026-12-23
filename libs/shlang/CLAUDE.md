# libs/shlang

Jazyk shellu MagnumOpus: jeden jazyk, dva zápisy (`no_std` + `alloc`). **B** (příkazový, výchozí): `ls ~/Dok -r | where size > 100MB`; **C** (výrazový, blízký Rustu). Oba parsery (`parse/`) dělají stejný strom (`ast.rs`); formátovač (`fmt/`) umí strom zapsat v obou zápisech, interpret (`eval/`) ho vyhodnotí. Dál `lex.rs`, `highlight.rs`, `complete`, `explain`, `history`, `vfs/` (koncept v klonu, undo, náhled). Návrh a gramatika: `docs/cs/navrh-shell.md`, příkazy `docs/cs/prikazy-shellu.md`.

## Invarianty

- Nic nemá vlastní chování podle zápisu: B i C vedou na stejný strom a stejnou sémantiku. Změna jazyka = oba parsery + formátovač + interpret + docs.
- Prostředí (soubory, programy, čas, přerušení) dodává hostitel přes `host::Host`; interpret sám nic nedělá. V OS ho dodává `user/termd`/`user/shsess`, v testech `vfs::mem::MemFs` a testovací hostitel.
- Příkaz `install` (`eval/builtins/install.rs`) je jen průvodce: rozhodnutí a texty jsou v `libs/installplan`, zápis dělá služba `installd` (hostitel dává kanál přes `Host::installer`). Nové kroky instalace patří do `installplan`, ne sem.
- Jména příkazů, přepínačů a slov voleb jsou anglicky (`theme dark`, `permissions revoke`, `acl add bob edit`), popisy, nápověda a hlášení česky; bez českých aliasů. Do uloženého tvaru jiné služby (`schema tmavy`) převádí příkaz, ne služba.
- `acl` (`eval/builtins/acl.rs`, typy `acl.rs`) mění oprávnění hned přes `Fs::set_acl`, ne v konceptu řádku: v náhledu změn ho odmítne a `undo` ho nevrací. Bity práv a příznaky grantů jsou kopie `fsproto::perm` (shlang na fsproto nezávisí; převod `user/shsess/src/fs.rs`).
- Pracovní složka (`Interp::cwd`) je vždy ve tvaru uloženém ve FS (FS nerozlišuje velikost písmen, `cd stažené` -> `/home/x/Stažené`): novou složku dává jen `enter_dir` (`eval/builtins/fs.rs`, `cd` i `cd -N`/`+`) přes `Interp::stored_path` / `vfs::path::stored`; ostatní (výzva, `pwd`, programy, úlohy) ji jen kopírují. Nové místo, které mění cwd, jde přes `enter_dir`. Doplňování cest (`complete.rs`) hledá bez ohledu na velikost písmen a dává uložená jména (i složek před jménem, `stored_dir_part`); diakritika se nesrovnává (jako `fs::fold_name`). Testy `tests/stored_names.rs`.
- Chyby shellu jsou hodnoty (kód, popis, místo, příčina, rada; kódy `SH_*` nebo názvy chyb systému), ne panic. Hlášení jsou česky. `ShError::report`: chyba systému s příčinou stejného kódu je jedna věta „Co: proč (KÓD)“; místo ve zdroji jen u `SH_PARSE` nebo u části delšího řádku. Důvod operací se soubory dává `eval/fsctx.rs` (`sys_op`).

## Testy

- `cargo test -p shlang`. QEMU: `cargo xtask test --only shell,ulohy`.

## Pasti

- Změna syntaxe se promítne do zvýrazňování, doplňování i formátovače; zapomenuté místo se projeví až jako špatně obarvený nebo špatně formátovaný příkaz.
- Gramatika a rozhodnutí jsou ve schváleném návrhu; nejasnost řeš dotazem (A/B/C), neměň ji z vlastní hlavy.
