# Psaní dokumentace

Pravidla, aby dokumentace odpovídala kódu: jasně odlišený cíl od
současného stavu, jedna stránka jako zdroj pravdy pro každou věc,
tvrzení podložená testy a měření s podmínkami.

## Značky stavu

Každá vlastnost, u které se cíl a současný stav můžou lišit, nese značku
přímo u sebe (v textu nebo v buňce tabulky):

| Značka | Význam | Co ji opravňuje |
|---|---|---|
| **[navrženo]** | popsaný cíl, kód zatím není | návrh je odsouhlasený |
| **[implementováno]** | kód je v `main`, automatický test chybí nebo běží jen na hostiteli | commit v `main` |
| **[ověřeno v QEMU]** | prochází test v `cargo xtask test` (x86_64 i aarch64, pokud se týká obou) | jméno testu u tvrzení |
| **[ověřeno na HW]** | vyzkoušeno na skutečném stroji | stroj, revize sestavení, datum |

Značka platí pro nejbližší tvrzení, ne pro celou kapitolu. Když se mění
kód, mění se i značka ve stejném commitu. Anglická verze používá
`[designed]`, `[implemented]`, `[verified in QEMU]`, `[verified on HW]`.

Příklad:

```markdown
- `MemoryObject`: stránky se alokují hned **[implementováno]**;
  copy-on-write klony **[navrženo]**.
- Kompozitor přežije pád ovladače displeje **[ověřeno v QEMU]**
  (test `gui: compd: pad ovladace displeje`).
```

## Jazyky

**Zdroj pravdy je `docs/cs`** (rozhodnutí uživatele z 16. 11. 2026).
Angličtina se **generuje při vydání**, neudržuje se při každé změně:

- Nová nebo změněná stránka se píše jen česky. V `docs/README.md` může
  mít anglický sloupec bez odkazu; anglický web pak ukáže českou stránku
  s poznámkou. Chybějící anglická verze není chyba ani varování
  (`cargo xtask docs`, testy).
- Existující `docs/en` zůstává, ale může být starší než čeština; obnoví
  se při vydání.

### Anglická verze při vydání **[navrženo]**

- **Kdo:** koordinátor jako krok vydání, jedno vlákno pro celou knihu (ne
  po stránkách během vývoje).
- **Z čeho:** `docs/cs` v revizi vydání; překlad strojem (model) stránku
  po stránce do `docs/en`, jména souborů podle tabulky v `docs/README.md`
  (anglické jméno ze sloupce English, chybějící vymyslí a zapíše).
- **Kontrola:** `cargo xtask docs` s volbou pro vydání, kde chybějící
  anglická stránka **je** chyba; stejné kapitoly (počet `##`) a kotvy
  jako cs, značky stavu převedené (`[implementováno]` ->
  `[implemented]`), odkazy a kotvy platné, bloky kódu a cesty beze změny
  (porovnání s cs). Ručně: názvy v menu, terminologie (glosář cs-en
  v `docs/en/README.md`) a tabulky s čísly měření.
- **Výsledek:** commit „docs/en pro vydání X“; až do dalšího vydání se en
  nemění.

## Jeden zdroj pravdy

Každá věc má **jednu vlastnickou stránku** (ovladač displeje
[Nastavení obrazu](displej.md), Venus [Vulkan přes Venus](venus.md),
plánovač [Plánovač](planovac.md) atd.). Jen tam jsou podrobnosti, čísla
a stav.

- **Souhrnné tabulky** (architektura, stav GUI, rozcestníky) uvádějí jen
  jednu větu, značku stavu a **odkaz** na vlastnickou stránku. Podrobnosti
  neopakují: zastarávají jako první.
- **Čísla se neopakují.** Syscally, práva, limity a velikosti jsou
  v [Syscally](syscally.md) nebo u kódu; jinde jen odkaz.
- **Stav milníku** je jen v [Architektura](architektura.md) (kapitola
  Aktuální odchylky od návrhu) a na stránce části.
- Kdo mění chování, upraví vlastnickou stránku a projde odkazy na ni
  (`grep` jména stránky v `docs/`), jestli souhrn pořád sedí.

## Tvrzení a testy

Důležité tvrzení (bezpečnost, obnova po pádu, výkon, formát na disku)
odkazuje na test, který ho ověřuje: jméno testu v `cargo xtask test`
nebo `cargo test -p <balík> <test>`. Tvrzení bez testu má nejvýš značku
**[implementováno]**.

## Měření

Každé číslo z měření uvádí:

- **revizi sestavení** (commit z řádku `sestaveni <commit> (<datum>)`
  v logu jádra), `*` znamená neuložené změny,
- **profil** (debug, release),
- **prostředí**: hostitel, QEMU s KVM/WHPX nebo bez akcelerace (TCG),
  VMware, skutečný stroj (model),
- **velikost úlohy** (rozlišení, počet souborů, velikost dat).

Příklad: „skládání 1280x800: 2,1 ms (release, `b24c01f`, QEMU + KVM,
Ryzen 7 5800X)“. Čísla bez podmínek se neporovnávají.

## Kontrola před sloučením

- značky stavu odpovídají kódu v této větvi,
- vlastnická stránka je aktuální, souhrny jen odkazují,
- nová tvrzení mají test, nová čísla podmínky,
- česká stránka je aktuální (angličtina se generuje při vydání, viz Jazyky),
- `CLAUDE.md` složky (deník pro agenty) odpovídá změně: aktualizovat ho, když se změní její invarianty nebo klíčové soubory,
- `cargo xtask docs` projde. Kromě odkazů a kotev kontroluje značky stavu
  (neznámá značka je chyba) a vypíše varování: měření bez revize
  sestavení, existující cs a en verze s jiným počtem kapitol (stránka jen
  česky varování nedává). Varování ze staré
  dokumentace postupně odstraňuje audit po dávkách sloučení.
