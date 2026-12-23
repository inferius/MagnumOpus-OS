//! init: prvni proces v userspace.
//!
//! Spusti sluzbu casu, spravce zarizeni (ten spusti ovladace), sluzbu
//! souboroveho systemu (s ulozistem korenovych certifikatu), sluzbu uctu
//! (`accounts.rs`, spravce sezeni `session.rs`), sluzbu vstupu,
//! sluzbu site s firewallem a synchronizaci casu a GUI (kompozitor
//! a ukazkove aplikace, `gui.rs`) a zvukovou sluzbu (`audio.rs`). Pak bezi
//! jako supervisor (`supervisor.rs`: zarizeni pripojena za behu, restart
//! spadlych sluzeb). V testovacim behu (priznak `TEST_RUN` od jadra) misto
//! toho spusti testy userspace (`tests/`) a skonci s jejich vysledkem.
//! Pozdeji bude spoustet systemove sluzby podle konfigurace.

#![no_std]
#![no_main]

extern crate alloc;

mod accounts;
mod agent;
mod appearance;
mod appdisk;
mod extra;
mod netgrant;
mod apps;
mod audio;
mod certs;
mod desktop;
mod exec;
mod display_native;
mod files;
mod open;
mod splash;
mod dns;
mod downloads;
mod fsd;
mod gui;
mod input;
mod install;
mod launch;
mod libd;
mod logd;
mod media;
mod notify;
mod ntp;
mod perms;
mod power;
mod remote;
mod render;
mod removable;
mod rescue;
mod revocation;
mod revoke;
mod session;
mod settings;
mod sshd;
mod supervisor;
mod system;
mod sysfiles;
mod tasks;
mod tasks_apps;
mod terminal;
// Testy userspace jen v testovacim sestaveni (`testrun.rs`).
#[cfg(feature = "tests")]
mod tests;
mod testrun;
mod update;

use libos::{Error, Startup, println};

libos::entry!(main);

fn main(startup: Startup) -> i64 {
    println!("init: bezim v userspace");
    // Startovni obraz z loaderu: od ted ho kresli init (krok "jadro" hotov).
    splash::start(&startup);
    let mut sup = supervisor::SUPERVISOR.lock();
    if let Ok(f) = libos::initfs::Initfs::open(&startup) {
        install::STARTUP_INITFS.call_once(|| f);
    }
    if let Some(v) = startup.initfs.as_ref()
        && let Ok(h) = v.handle().duplicate(None)
    {
        install::STARTUP_INITFS_VMO.call_once(|| libos::Vmo::from_handle(h));
    }
    if let Some(r) = startup.root_resource.as_ref()
        && let Ok(h) = r.handle().duplicate(Some(libos::Rights::BASIC | libos::Rights::DIAG))
    {
        system::ROOT.call_once(|| libos::hw::Resource::from_handle(h));
    }
    match system::start_time(&startup) {
        Ok(t) => {
            sup.watch("timed", &t.process, Some(system::TIME_RESTART));
            *system::TIME.lock() = Some(t);
        }
        Err(e) => println!("init: sluzbu casu nelze spustit: {e}"),
    }
    // Sluzba knihoven hned po case (jen initfs): od ted jde spoustet
    // programy se zavadecem ld.so; po padu ji supervisor spusti znovu
    // a klienti se pripoji pres listky.
    match libd::start(&startup) {
        Ok(p) => sup.register(
            supervisor::Spec { name: libd::NAME, deps: &[], service: Some(alloc::boxed::Box::new(libd::LibdService)) },
            Some(&p),
        ),
        Err(e) => println!("init: sluzbu knihoven (libd) nelze spustit: {e}"),
    }
    // Prehled uloh hned po case: FS nepotrebuje a sluzby (fsd, okna,
    // relace) se v nem pri startu registruji.
    match tasks::start(&startup) {
        Ok(()) => {
            if let Some(t) = tasks::TASKS.lock().as_ref() {
                sup.watch("taskd", &t.process, None);
            }
        }
        Err(e) => println!("init: sluzbu uloh (taskd) nelze spustit: {e}"),
    }
    // Oznameni: jen initfs; aplikace a kompozitor dostanou kanaly pozdeji.
    match notify::start(&startup) {
        Ok(()) => {
            if let Some(n) = notify::NOTIFY.lock().as_ref() {
                sup.watch("notifyd", &n.process, None);
            }
        }
        Err(e) => println!("init: sluzbu oznameni (notifyd) nelze spustit: {e}"),
    }
    // Spousteci sluzba pro aplikace (std::process): jen initfs, nic dalsiho
    // nepotrebuje.
    match launch::start(&startup) {
        Ok(()) => {
            if let Some(l) = launch::LAUNCH.lock().as_ref() {
                sup.watch("launchd", &l.process, None);
            }
            // Sit pro potomka stejne aplikace (launchd se pta initu).
            if let Err(e) = netgrant::start(&startup) {
                println!("init: kanal site pro potomky (launchd): {e}");
            }
        }
        Err(e) => println!("init: spousteci sluzbu (launchd) nelze spustit: {e}"),
    }
    // Spusteny slot aktualizaci (log, potvrzeni startu, vyber ESP).
    update::load(&startup);
    // Sluzba ACPI (napajeni, tlacitka): co nejdriv, inicializace ACPICA
    // bezi soubezne se startem ostatnich sluzeb.
    match power::start(&startup) {
        Ok(()) => {
            if let Some(p) = power::POWER.lock().as_ref() {
                sup.watch("acpid", &p.process, None);
            }
        }
        Err(Error::NotFound) => println!("init: ACPI neni (jadro nepredalo udaje), napajeni jen pres firmware"),
        Err(e) => println!("init: sluzbu ACPI nelze spustit: {e}"),
    }
    let crash_test = startup.flags & libos::abi::bootstrap::flags::TEST_RUN != 0 && testrun::crash_mode(&startup);
    let power_test = if startup.flags & libos::abi::bootstrap::flags::TEST_RUN != 0 {
        testrun::power_mode(&startup)
    } else {
        None
    };
    match system::start_devices(&startup) {
        Ok(mut devices) => {
            splash::step(2);
            match system::start_fs(&startup, &mut devices) {
                Ok(Some((process, adapter))) => {
                    // Po padu ho supervisor spusti znovu nad stejnym diskem;
                    // relace initu se obnovi pres listek.
                    sup.register(
                        supervisor::Spec {
                            name: "fsd",
                            deps: &[],
                            service: Some(alloc::boxed::Box::new(adapter)),
                        },
                        Some(&process),
                    );
                    match sup.session("fsd", fsd::Recipe::System.encode()) {
                        Ok((ch, lease)) => devices.fs = Some(fsproto::FsClient::with_lease(ch, lease)),
                        Err(e) => println!("init: relace FS nelze vytvorit: {e}"),
                    }
                    // Media nahlasena pri startu (flashka zasunuta pred zapnutim).
                    if devices.fs.is_some() {
                        removable::attach_pending(&devices);
                    }
                    // Trvaly log a zaznamy padu co nejdriv po FS.
                    if devices.fs.is_some() {
                        match logd::start(&startup, &devices, &mut sup) {
                            Ok(boot) => println!("init: logd bezi, boot cislo {boot}"),
                            Err(e) => println!("init: sluzbu logu (logd) nelze spustit: {e}"),
                        }
                    }
                    // Adresar stavu aktualizaci a pruchod pro uzivatele 904:
                    // soucast rozlozeni FS pri kazdem startu (jako logd), ne
                    // az pri spusteni updated.
                    if devices.fs.is_some()
                        && let Err(e) = update::prepare(&devices)
                    {
                        println!("init: adresar aktualizaci nelze pripravit: {e}");
                    }
                    if devices.fs.is_some()
                        && let Err(e) = certs::seed(&startup, &devices)
                    {
                        // Bez uloziste se spojeni TLS nenavazou (zadna duveryhodna CA).
                        println!("init: uloziste certifikatu nelze pripravit: {e}");
                    }
                    // Ucty hned po FS: vlastni dataset DB a domovy. Test
                    // zaznamu padu je nepotrebuje (druhy start nad stejnym
                    // diskem zatim konci IO_ERROR v accountd - nahlaseno).
                    if devices.fs.is_some()
                        && !crash_test
                        && let Err(e) = accounts::start(&startup, &devices, &mut sup)
                    {
                        println!("init: sluzbu uctu nelze spustit: {e}");
                    }
                }
                Ok(None) => {}
                Err(e) => println!("init: souborovy system nelze spustit: {e}"),
            }
            splash::step(3);
            sup.watch("devmgr", &devices.devmgr, None);
            if startup.flags & libos::abi::bootstrap::flags::RESCUE_LOGS != 0 {
                // Rezim "vytahni logy": jen kopie, bez GUI a site.
                rescue::run(&startup, &mut devices);
                system::DEVICES.call_once(|| devices);
                sup.run(&startup);
            }
            match input::start(&startup, core::mem::take(&mut devices.inputs)) {
                Ok((i, p)) => {
                    // Restart po padu: adapter preda nove instanci ovladace,
                    // fokus a `secure` znovu (input.rs).
                    sup.register(
                        supervisor::Spec {
                            name: "inputd",
                            deps: &[],
                            service: Some(i.service()),
                        },
                        Some(&p),
                    );
                    devices.input = Some(i);
                }
                Err(e) => println!("init: sluzbu vstupu nelze spustit: {e}"),
            }
            // Pasmo a rozlozeni klavesnice z instalace (system.toml).
            install::apply_settings(&devices);
            // Zvuk: audiod prevezme ovladace zvukovych karet (restart po
            // padu ridi supervisor, kanaly k ovladacum drzi init).
            if let Err(e) = audio::start(&startup, core::mem::take(&mut devices.audios), &mut sup) {
                println!("init: zvukovou sluzbu nelze spustit: {e}");
            }
            // Media: mediad spousti procesy dekoderu (obraz z initfs).
            if let Err(e) = media::start(&startup, &mut sup) {
                println!("init: sluzbu medii nelze spustit: {e}");
            }
            // Sit az po FS: firewall uklada konfiguraci na FS. Zvlastni beh
            // testu napajeni sit nepotrebuje (kratsi start).
            match if power_test.is_some() || crash_test { Err(Error::NotSupported) } else { system::start_net(&startup, &mut devices, &mut sup) } {
                Ok(mut n) => {
                    let dnsd_end = n.dnsd_end.take();
                    // Restart zatim neni (jako u fsd): netd drzi kanaly
                    // vsech socketu, fwd stav dotazu.
                    sup.watch("netd", &n.process, None);
                    if let Some((p, _)) = &n.fwd {
                        sup.watch("fwd", p, None);
                    }
                    let n = system::NET.call_once(|| n);
                    // Testy: zalozni neovereny resolver jen na pomocny
                    // server hostitele, nikdy skutecne DNS (nestabilni).
                    if startup.flags & libos::abi::bootstrap::flags::TEST_RUN != 0 {
                        testrun::local_dns(&startup, &n.root);
                    }
                    // dnsd hned po netd: systemovy preklad (i pro ntpd a revocd).
                    if let Some(end) = dnsd_end {
                        match dns::start(&startup, n, end, &devices) {
                            Ok(d) => {
                                sup.watch("dnsd", &d.process, None);
                                system::DNSD.call_once(|| d);
                            }
                            Err(e) => println!("init: sifrovane DNS nelze spustit (preklad podle profilu site): {e}"),
                        }
                    }
                    // revocd pred ntpd: ntpd dostane kanal pro TLS NTS-KE.
                    match revocation::start(&startup, n, &devices) {
                        Ok(r) => {
                            sup.watch("revocd", &r.process, None);
                            system::REVOCD.call_once(|| r);
                        }
                        Err(e) => println!("init: kontrolu odvolani certifikatu nelze spustit: {e}"),
                    }
                    match ntp::start(&startup, n, &devices) {
                        Ok(t) => {
                            sup.watch("ntpd", &t.process, None);
                            system::NTP.call_once(|| t);
                        }
                        Err(e) => println!("init: synchronizaci casu nelze spustit: {e}"),
                    }
                    // Vzdaleny pristup SSH, je-li zapnuty (vychozi ne).
                    sshd::start_if_enabled();
                }
                Err(e) => println!("init: sluzbu site nelze spustit: {e}"),
            }
            splash::step(4);
            // Prstenec do plna uz ted (soubezne se startem agenta), displej
            // pak na obraz necheka.
            splash::finish_begin();
            // Agent AI po siti a FS: sit jen v beznem behu (testy maji
            // falesny model bez site).
            let test_run = startup.flags & libos::abi::bootstrap::flags::TEST_RUN != 0;
            if devices.fs.is_some() && !crash_test {
                match agent::start(&startup, &devices, !test_run) {
                    Ok(()) => {
                        if let Some(a) = agent::AGENTD.lock().as_ref() {
                            sup.watch("agentd", &a.process, None);
                        }
                    }
                    Err(e) => println!("init: agenta AI nelze spustit: {e}"),
                }
            }
            *gui::DISPLAY.lock() = devices.displays.pop();
            // Sluzba render: poskytovatele render uzlu si init vyzada od
            // displeje driv, nez displej dostane kompozitor.
            if let Some(d) = gui::DISPLAY.lock().as_ref() {
                match render::setup(&startup, d) {
                    Ok(Some(p)) => sup.watch(render::NAME, &p, Some(render::RESTART)),
                    Ok(None) => println!("init: displej nema render uzly, sluzba render (gpud) nebezi"),
                    Err(e) => println!("init: sluzbu render (gpud) nelze spustit: {e}"),
                }
            }
            system::DEVICES.call_once(|| devices);
        }
        Err(e) => println!("init: spravce zarizeni nelze spustit: {e}"),
    }
    if startup.flags & libos::abi::bootstrap::flags::TEST_RUN == 0 {
        // GUI: kompozitor prevezme vstup a obrazovku (testy si ho spusti samy).
        // Kompozitor obnovuje supervisor (okna se pripoji pres listky).
        let input = system::devices().and_then(|d| d.input.as_ref());
        gui::start_desktop(&startup, input, &mut sup);
        if gui::GUI.lock().is_none() {
            // Bez GUI: terminal v zalozni konzoli nad framebufferem
            // (startovni obraz ji preda obrazovku).
            splash::finish();
            if let Err(e) = terminal::TERMINALS.lock().start_console(&startup) {
                println!("init: zalozni konzoli nelze spustit: {e}");
                splash::fail(&alloc::format!("Grafické prostředí ani záložní konzole nenaběhly (kód {}).", e.name()));
            }
        }
        if let Some(p) = gui::FBDISPLAY.lock().as_ref() {
            sup.watch("fbdisplay", p, None);
        }
        // Nativni ovladac displeje: po padu obnova obrazu firmwaru.
        display_native::supervise(&mut sup);
        // Test instalace ze zive flashky (jen se souborem odpovedi v initfs).
        install::test_hook();
        // Aktualizace (zapnute v nastaveni, nebo potvrzeni zkusebniho startu).
        if let Some(d) = system::devices() {
            update::start(d, &mut sup);
        }
        // Bezny beh: init je supervisor a nekonci.
        sup.run(&startup);
    }
    // Testovaci beh (jadro s qemu-test): testy userspace, pak konec
    // s vysledkem (jadro ukonci QEMU). Testy supervisor ridi samy.
    // Zkusebni start po aktualizaci: potvrzeni podle zdravi sluzeb jako
    // v beznem behu (sada `aktualizace` pak overi vysledek).
    update::test_health(&startup, &mut sup);
    drop(sup);
    testrun::run(&startup, power_test, crash_test)
}
