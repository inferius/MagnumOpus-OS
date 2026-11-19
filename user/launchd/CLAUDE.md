# user/launchd

Spouštěcí služba pro `std::process::Command` (protokol `libs/launchproto`, popis `docs/cs/rust-std.md`, kapitola Procesy). Spustí ji init s obrazem initfs; init drží řídicí kanál (`client` -> kanál klienta) a aplikace dostanou kanál se štítkem `LAUNCH`.

## Klíčové soubory

- `src/main.rs` - smyčka nad portem, klientské kanály, `CONNECT` (kanál pro potomka).
- `src/main.rs` řídicí zpráva `apps\0<seznam>` od initu = registr aplikací z disku (`Launchd::set_apps`, `launchproto::apps`); jediné místo, kde se hledá program podle jména (spouštěč, „otevři cestu“, shell, `std::process`), docs `docs/cs/aplikace.md`.
- `src/launch.rs` - `LIST` (`list`: jména, která by `LAUNCH` našel, bez `[app] hidden` a programů bez manifestu; `/system/bin` relací FS volajícího; pro zvýraznění a doplňování shellu přes službu exec initu) a `LAUNCH` a `LOOKUP`: registr příkazů z manifestů v initfs a aplikací z disku (`add_app_commands`, zdroj `Source::App` s manifestem z registru), hledání programu (registr -> `/system/bin` v relaci FS volajícího -> initfs; absolutní cesta = soubor s právem `EXECUTE`), manifest, podjob s limity, zúžení sítě, spuštění.

## Invarianty

- launchd nemá kořenová práva a nic nepřidává: job, relaci FS, relaci sítě a stdio dodává volající v požadavku. Jediná výjimka: síť pro potomka **stejné aplikace** (`launchproto::netgrant`) - launchd si u kanálu, který sám vyrobil pro program s manifestem, pamatuje id a původ (`Caller`, `new_client_slot`/`set_caller`); když `netgrant::check` platí a manifest potomka má `[network]`, relaci rodiče nepoužije a zeptá se initu (kanál z řídicí zprávy `netgrant`, `ask_init`); relaci od initu předá potomkovi **beze změny** (už je zúžená manifestem s identitou a `ask`, druhé zúžení netd odmítne). Kanály od initu a z `CONNECT` původ nemají. Bez sítě a s příznakem `NET_FROM_MANIFEST` (std rodiče bez relace) = `ACCESS_DENIED` s důvodem. Potomek = podjob jobu volajícího, síť = relace volajícího zúžená manifestem (netd nikdy nerozšíří), manifest bez `[network]` = bez sítě. S příznakem `NET_NEEDS_MANIFEST` (služba exec initu) program bez manifestu síť nedostane vůbec. Příznak `INITFS_ONLY` = program jen z initfs (registr, `/system/bin` ani disk); role `Agent` (kanál podpisu SSH) jen s ním, jinak `ACCESS_DENIED`. Role `Tty` = řídicí kanál terminálu (`tag::TTY`).
- Role `Gui` + `GuiLease` (relace okna a lístek, jen obě spolu) předá potomkovi beze změny se štítky `tag::GUI` a `tag::GUI_LEASE`; zúžení (stejná identita) dělá rodič přes `NARROW` u supervisoru, launchd nic nepřidává. Stejně role `Audio` + `AudioLease` (štítky `tag::AUDIO`, `tag::AUDIO_LEASE`).
- Handly zděděných fd (role `Fd`, smí se opakovat) předá potomkovi beze změny se štítkem `abi::params::tag::FD` ve stejném pořadí; položky jsou v bloku parametrů, launchd je nečte.
- Program se čte relací FS volajícího (nikdy vlastní), takže potomek nespustí nic, co by rodič sám nepřečetl.
- Program se zavaděčem ze souboru (`Source::Path`, `spawn::needs_loader`) dostane pro zavaděč novou relaci z relace volajícího (`CONNECT`) a svou cestu (`spawn::Origin`, DL-4c): knihovny z disku a `$ORIGIN` čte zavaděč s právy volajícího.
- Brána JIT (`child_job`): `jit::RUN` jen programu s `[app] jit = true` v manifestu, `jit::GRANT` podjobu vždy, když ho jádro dovolí (aplikace s JIT spouští své procesy přes launchd). Pod jobem volajícího bez `GRANT`: program s `jit = true` = chyba, ostatní bez JIT. Manifest dává i `static_tls_reserve` a `reserve` (T5) jako `init::apps`.
- Chyba nese popis pro uživatele (`launchproto::reply`), u odpojeného svazku kód `NOT_MOUNTED`.
- Odpověď `LAUNCH` nese v datech příznaky z manifestu (`launchproto::launched`, dnes `TERMINAL_VT` z `[app] terminal = "vt"`) a za nimi identitu z manifestu; init příznaky předá shellu v odpovědi exec. S příznakem `RETURN_JOB` je třetí handle job potomka (init ho drží pro eskalaci tvrdého odvolání).

## Testy

- Host: `cargo test -p launchproto -p manifest`. QEMU: `cargo xtask test --only "std procesy"` (aplikace `user/std-proc`).

## Pasti

- Požadavky se obsluhují postupně: dlouhé čtení programu z FS zdrží ostatní klienty.
- Supervisor launchd zatím jen sleduje, po pádu ho nerestartuje (aplikace dostanou `SERVICE_UNAVAILABLE`).
