//! fsd: sluzba souboroveho systemu.
//!
//! Startovni zprava (kind USER, v tomto poradi):
//! 1. kanal k ovladaci disku (protokol `blockproto`),
//! 2. kanal pro klienta (protokol `fsproto`).
//!
//! Prvni zprava na bootstrap kanalu: konfigurace, slova oddelena mezerou
//! (`debug` = povolit testovaci operace). Sluzba pak:
//! - obsluhuje pozadavky klienta,
//! - kazdych `COMMIT_INTERVAL` ulozi zmeny commitem (fsync klienta je
//!   trvaly okamzite pres intent log),
//! - kdyz je necinna, defragmentuje a deduplikuje po malych krocich,
//! - scrub (overeni vsech dat, oprava z kopii) jednou tydne a na povel,
//!   po malych krocich mezi pozadavky,
//! - posila disku TRIM pro uvolnene bloky.
//!
//! Kdyz klient kanal zavre, ulozi zmeny a skonci.

#![no_std]
#![no_main]

extern crate alloc;

mod blkdev;
mod serve;
mod serve_data;
mod serve_hist;
mod serve_perm;
mod filevmo;
mod links;
mod serve_map;
mod serve_media;
mod serve_sock;
mod serve_v2;
mod stream;
mod tasks;

use alloc::vec::Vec;
use core::time::Duration;

use blockproto::BlockClient;
use fs::Fs;
use libos::{Channel, Error, Signals, Startup, println, time};

use crate::blkdev::BlkDev;
use crate::serve::Service;
use crate::serve_v2::{Session, SessionOp};

/// Jak casto ukladat zmeny commitem.
const COMMIT_INTERVAL: Duration = Duration::from_secs(5);
/// Jak casto delat kroky historie (automaticke snapshoty, expirace, kos).
const HISTORY_INTERVAL: Duration = Duration::from_secs(60);
/// Kolik bloku prepsat jednim krokem defragmentace v necinnosti.
const DEFRAG_BUDGET: u64 = 256;
/// Kolik kusu (128 KiB) prohlednout jednim krokem deduplikace na pozadi.
const DEDUP_BUDGET: u64 = 64;
/// Kolik bloku overit jednim krokem scrubu (1 MiB; maly krok = pozadavky
/// klientu cekaji nejvys na jeden).
const SCRUB_BUDGET: u64 = 256;
/// Jak dlouho bez pozadavku, nez scrub udela krok.
const SCRUB_QUIET: Duration = Duration::from_millis(50);
/// Scrub ustupuje pozadavkum, ale nehladovi: i pod trvalou zatezi udela
/// krok ([`SCRUB_BUDGET`]) aspon jednou za tuto dobu (~1 MiB/s, pozadavky
/// cekaji nejvys na jeden krok za sekundu).
const SCRUB_FLOOR: Duration = Duration::from_secs(1);
/// Dotazy na stav, ktere scrub neodsouvaji (`SCRUB_QUIET` se pocita jen od
/// pozadavku, ktere neco chteji od svazku): jinak by uz sledovani stavu
/// scrub zastavilo.
const STATUS_OPS: &[u32] = &[fsproto::data::op::SCRUB_STATUS, fsproto::op::INFO];

/// Je zprava jen dotaz na stav ([`STATUS_OPS`])?
fn status_only(msg: &[u8]) -> bool {
    msg.get(..4).is_some_and(|b| STATUS_OPS.contains(&u32::from_le_bytes([b[0], b[1], b[2], b[3]])))
}
/// Po restartu sluzby: jak dlouho neuklizet sirotky (klienti je stihnou
/// znovu otevrit).
const ORPHAN_GRACE: Duration = Duration::from_secs(30);
/// Jak casto spoustet scrub sam (tyden).
const SCRUB_PERIOD_SECS: i64 = 7 * 86_400;

libos::entry!(main);

fn main(startup: Startup) -> i64 {
    let mut handles = startup.handles.into_iter();
    let (Some(block), Some(client)) = (handles.next(), handles.next()) else {
        println!("fsd: chybi handly ve startovni zprave");
        return 1;
    };
    let config = startup
        .bootstrap
        .read(None)
        .map(|m| m.data)
        .unwrap_or_default();
    let words: Vec<&str> = core::str::from_utf8(&config).unwrap_or("").split_whitespace().collect();
    let debug = words.contains(&"debug");
    // `restart <generace>`: nova instance po padu (ne start systemu).
    let restart: Option<u64> = words
        .windows(2)
        .find(|w| w[0] == "restart")
        .and_then(|w| w[1].parse().ok());
    let client = Channel::from_handle(client);
    // Po restartu je kanal k ovladaci stejny jako u stare instance (konec
    // drzel supervisor): nejdriv zahodit jeji pozdni odpovedi.
    let block = Channel::from_handle(block);
    let disk = match restart {
        Some(_) => BlockClient::new_synced(block, time::now()),
        None => BlockClient::new(block),
    };
    let disk = match disk {
        Ok(c) => BlkDev::new(c),
        Err(e) => {
            println!("fsd: disk neodpovida: {e}");
            return 2;
        }
    };
    // Po restartu sirotky (smazane, ale otevrene soubory) neuklizet hned:
    // klienti je mohou znovu otevrit (REOPEN), uklid az po ORPHAN_GRACE.
    let opts = fs::MountOptions {
        keep_orphans: restart.is_some(),
        ..fs::MountOptions::default()
    };
    let mut fs = match Fs::mount_with(disk, opts) {
        Ok(f) => f,
        Err(e) => {
            println!("fsd: souborovy system nejde pripojit: {e}");
            return 3;
        }
    };
    fs.set_discard(true);
    if let Some(g) = restart {
        // Cisla handlu nove instance se nepotkaji s cisly stare.
        fs.set_handle_base(g << 40);
    }
    let i = fs.info();
    println!(
        "fsd: pripojeno '{}': {} MiB, volno {} MiB, generace {}, soucty {:?}",
        i.label,
        i.block_count * i.block_size as u64 / (1024 * 1024),
        i.free_blocks * i.block_size as u64 / (1024 * 1024),
        i.generation,
        i.algo
    );
    if i.fallback > 0 {
        println!(
            "fsd: VAROVANI: nejnovejsi stav byl poskozeny, pouzit stav o {} generaci starsi",
            i.fallback
        );
    }
    if i.replayed > 0 {
        println!("fsd: z intent logu prehrano {} operaci", i.replayed);
    }
    if i.unreadable_superblocks > 0 && !i.newest_uncertain {
        println!(
            "fsd: VAROVANI: {} slotu superbloku nejde precist (vadny sektor?) - nejnovejsi stav je jisty, pokracuji",
            i.unreadable_superblocks
        );
    }
    // Kazdy duvod zvlast (muze jich platit vic najednou).
    if i.newest_uncertain {
        println!(
            "fsd: VAROVANI: nejde precist slot, kde by lezel novejsi stav - nejnovejsi stav nejde bezpecne urcit, svazek je jen pro cteni"
        );
    }
    if i.log_unreadable {
        println!("fsd: VAROVANI: intent log nejde precist cely - log zachovan pro dalsi pokus, svazek je jen pro cteni");
    }
    if i.read_only && !i.newest_uncertain && !i.log_unreadable {
        println!(
            "fsd: VAROVANI: svazek je jen pro cteni (disk nezarucuje trvanlivost zapisu nebo neznama vlastnost formatu)"
        );
    }
    let mut svc = Service {
        fs: Some(fs),
        debug,
        temp_counter: 0,
        commit_requested: false,
        session_counter: 0,
        dedup_phase: false,
        // Scrub mohl bezet pred restartem: prvni krok to zjisti.
        scrubbing: true,
        tasks: tasks::FsTasks::default(),
        orphan_cleanup: restart.map(|_| time::deadline_after(ORPHAN_GRACE)),
        posix: fs::posix_lock::PosixLocks::new(),
        streams: Vec::new(),
        lock_pids: Default::default(),
        listeners: Default::default(),
        vmos: Default::default(),
        media: Default::default(),
        in_handles: Vec::new(),
    };
    if let Some(g) = restart {
        println!("fsd: nova instance po padu (generace {g}), sirotky uklidi za {} s", ORPHAN_GRACE.as_secs());
    }
    // Start potvrdit (init/supervisor ceka na `ok`).
    let _ = startup.bootstrap.write(b"ok", Vec::new());
    serve(&mut svc, client, startup.bootstrap);
    // Namapovane soubory zpet pred zaverecnym commitem; okna na 0.
    if let Some(fs) = svc.fs.as_mut()
        && let Err(e) = svc.vmos.close_all(fs)
    {
        println!("fsd: zapis namapovanych souboru selhal: {e}");
    }
    if let Some(fs) = svc.fs.as_mut()
        && let Err(e) = fs.commit()
    {
        println!("fsd: zaverecny commit selhal: {e}");
        return 4;
    }
    0
}

/// Obsluha relaci: prvni (ze startovni zpravy) je hlavni - jeji zavreni
/// sluzbu ukonci; dalsi vznikaji pres `CONNECT`.
/// Ridici kanal od initu po konfiguraci: `tasks` + kanal producenta
/// prehledu uloh.
fn control_msgs(svc: &mut Service, control: &Channel) {
    while let Ok(m) = control.try_read() {
        if &m.data[..] == b"tasks"
            && let Some(h) = m.handles.into_iter().next()
        {
            svc.tasks.chan = Some(Channel::from_handle(h));
            let _ = control.write(b"ok", Vec::new());
        } else {
            let _ = control.write(b"err INVALID_ARGS", Vec::new());
        }
    }
}

/// Prehled uloh: odpovedi taskd, stav scrubu a prace v necinnosti.
fn report_tasks(svc: &mut Service, idle: bool) {
    svc.tasks.pump();
    if core::mem::take(&mut svc.tasks.cancel_scrub)
        && let Some(fs) = svc.fs.as_mut()
    {
        if let Err(e) = fs.scrub_stop() {
            println!("fsd: zastaveni scrubu: {e}");
        }
        svc.scrubbing = false;
    }
    svc.tasks.optimize(idle);
    if let Some(fs) = svc.fs.as_mut() {
        let i = fs.info();
        let used = i.block_count.saturating_sub(i.free_blocks);
        if let Ok(st) = fs.scrub_status() {
            svc.tasks.scrub(&st.state, used);
        }
    }
}

fn serve(svc: &mut Service, client: Channel, control: Channel) {
    let waiter = match libos::Waiter::new() {
        Ok(w) => w,
        Err(e) => {
            println!("fsd: port nejde vytvorit: {e}");
            return;
        }
    };
    let (mut control_key, mut control_armed) = (0u64, false);
    let (mut tasks_key, mut tasks_armed, mut tasks_raw) = (0u64, false, u32::MAX);
    let mut sessions: Vec<Session> = alloc::vec![Session::control(client)];
    let mut next_commit = time::deadline_after(COMMIT_INTERVAL);
    let mut next_history = time::deadline_after(HISTORY_INTERVAL);
    // Zapis zpet namapovanych souboru (`filevmo::WRITEBACK`).
    let mut next_writeback = time::deadline_after(filevmo::WRITEBACK);
    // Defragmentovat jen po zmenach (jinak by se system prochazel stale dokola).
    let mut idle = false;
    let mut changed = false;
    let mut running = true;
    let mut last_request = time::now();
    let mut last_scrub = time::now();
    while running {
        // V necinnosti (po commitu bez novych pozadavku) defragmentovat.
        // Scrub s nizkou prioritou: kdyz `SCRUB_QUIET` neprisel zadny
        // pozadavek (dotazy na stav se nepocitaji), kroky po 1 MiB bez pauzy
        // (pozadavek ceka nejvys na jeden krok); pod trvalou zatezi aspon
        // jeden krok za `SCRUB_FLOOR`.
        let scrub_at = last_request
            .saturating_add(SCRUB_QUIET.as_nanos() as u64)
            .min(last_scrub.saturating_add(SCRUB_FLOOR.as_nanos() as u64));
        let mut deadline = if idle {
            time::now()
        } else if svc.scrubbing {
            scrub_at.min(next_commit).min(next_history)
        } else {
            next_commit.min(next_history)
        };
        if let Some(t) = svc.orphan_cleanup {
            deadline = deadline.min(t);
        }
        if svc.vmos.any_shared() {
            deadline = deadline.min(next_writeback);
        }
        if let Some(t) = svc.media.next_deadline() {
            deadline = deadline.min(t);
        }
        for s in &sessions {
            if let Some(w) = &s.watch {
                deadline = deadline.min(w.deadline);
            }
        }
        // Cteci proud s plnou frontou: zkusit znovu za chvili.
        if svc.streams.iter().any(stream::Stream::blocked) {
            deadline = deadline.min(time::now().saturating_add(stream::RETRY));
        }
        // Registrace na portu: kazdy objekt, ktery ji nema (novy nebo po
        // paketu), ji dostane znovu; uz splnene signaly doruci paket hned.
        let mask = Signals::READABLE | Signals::PEER_CLOSED;
        for s in sessions.iter_mut() {
            // Relace cekajici na medium se neobsluhuje (poradi odpovedi).
            if !s.media_wait {
                arm(&waiter, s.channel.handle(), &mut s.key, &mut s.armed, mask);
            }
        }
        for m in svc.media.list.iter_mut() {
            arm(&waiter, m.ch.handle(), &mut m.key, &mut m.armed, Signals::READABLE | Signals::PEER_CLOSED);
        }
        for s in svc.streams.iter_mut() {
            let m = s.signals();
            arm(&waiter, s.chan.handle(), &mut s.key, &mut s.armed, m);
        }
        // Zavreny ridici kanal (init skoncil) uz paket nedoruci znovu.
        arm(&waiter, control.handle(), &mut control_key, &mut control_armed, Signals::READABLE);
        if let Some(t) = &svc.tasks.chan {
            // Novy kanal uloh (`tasks`) = novy klic.
            let raw = t.handle().raw();
            if raw != tasks_raw {
                tasks_raw = raw;
                tasks_key = 0;
                tasks_armed = false;
            }
            arm(&waiter, t.handle(), &mut tasks_key, &mut tasks_armed, Signals::READABLE);
        }
        match waiter.wait(Some(deadline)) {
            Ok(fired) if fired.is_empty() => {}
            Ok(fired) => {
                // Klic bez objektu (zavrena relace, skonceny proud) se ignoruje.
                for (key, _) in fired {
                    if key == control_key {
                        control_armed = false;
                    } else if key == tasks_key {
                        tasks_armed = false;
                    } else if let Some(s) = sessions.iter_mut().find(|s| s.key == key) {
                        s.armed = false;
                    } else if let Some(s) = svc.streams.iter_mut().find(|s| s.key == key) {
                        s.armed = false;
                    } else if let Some(m) = svc.media.list.iter_mut().find(|m| m.key == key) {
                        m.armed = false;
                    }
                }
                // Obslouzit relace s paketem (a nove, ty maji `armed` false).
                let mut i = 0;
                while i < sessions.len() {
                    if sessions[i].armed {
                        i += 1;
                        continue;
                    }
                    match serve_session(svc, &mut sessions, i) {
                        Some(true) => {
                            idle = false;
                            changed = true;
                            last_request = time::now();
                            i += 1;
                        }
                        Some(false) => i += 1,
                        None => {
                            // Relace skoncila: zavrit jeji handly.
                            let mut s = sessions.remove(i);
                            svc.close_session(&mut s);
                            if i == 0 {
                                running = false;
                                break;
                            }
                        }
                    }
                }
            }
            Err(e) => {
                println!("fsd: chyba cekani: {e}");
                break;
            }
        }
        if running && pump_streams(svc) {
            idle = false;
            changed = true;
        }
        if running {
            background(svc, &mut next_commit, &mut idle, &mut changed);
            writeback(svc, &mut next_writeback);
            history(svc, &mut next_history);
            orphans(svc);
            // Scrub kdyz klienti chvili nic nechteji (nizka priorita), pod
            // trvalou zatezi aspon jeden krok za `SCRUB_FLOOR`.
            let now = time::now();
            if svc.scrubbing
                && (now >= last_request.saturating_add(SCRUB_QUIET.as_nanos() as u64)
                    || now >= last_scrub.saturating_add(SCRUB_FLOOR.as_nanos() as u64))
            {
                as_background(|| scrub(svc));
                last_scrub = time::now();
            }
            poll_watches(svc, &mut sessions);
            media_pump(svc, &mut sessions);
            control_msgs(svc, &control);
            if svc.tasks.chan.is_some() && svc.tasks.due() {
                report_tasks(svc, idle);
            }
        }
    }
    for mut s in sessions {
        svc.close_session(&mut s);
    }
}

/// Obnovi jednorazovou registraci objektu na portu smycky (klic dostane
/// pri prvni). Chyba (pamet, rozpocet portu) = zkusi se v pristim kole;
/// smycka se do te doby probudi nejpozdeji v terminu.
fn arm(w: &libos::Waiter, h: &libos::Handle, key: &mut u64, armed: &mut bool, mask: Signals) {
    if *armed {
        return;
    }
    if *key == 0 {
        *key = w.key();
    }
    match w.arm(h, *key, mask) {
        Ok(()) => *armed = true,
        Err(e) => println!("fsd: registrace na portu: {e}"),
    }
}

/// Kolo vsech proudu; skoncene zavre. `true` = neco se zapsalo do souboru.
fn pump_streams(svc: &mut Service) -> bool {
    let Some(fs) = svc.fs.as_mut() else { return false };
    let mut wrote = false;
    let mut i = 0;
    while i < svc.streams.len() {
        match stream::pump(fs, &mut svc.streams[i]) {
            Ok(w) => {
                wrote |= w;
                i += 1;
            }
            Err(()) => {
                let s = svc.streams.remove(i);
                let _ = fs.close(s.h);
            }
        }
    }
    wrote
}

/// Zpracuje vsechny cekajici pozadavky relace `i`. `Some(true)` = neco
/// zpracovala, `None` = relace skoncila (kanal zavreny).
fn serve_session(svc: &mut Service, sessions: &mut Vec<Session>, i: usize) -> Option<bool> {
    let mut did = false;
    loop {
        if sessions[i].media_wait {
            return Some(did);
        }
        let msg = match sessions[i].channel.try_read() {
            Ok(m) => m,
            Err(Error::ShouldWait) => return Some(did),
            Err(_) => return None,
        };
        // Dotaz na stav neni prace pro svazek (scrub kvuli nemu necouva).
        if !status_only(&msg.data) {
            did = true;
        }
        // Klient poslal dalsi pozadavek, zatimco cekal na `JOURNAL_WATCH`:
        // nejdriv odpoved na cekani (ted, i kdyz prazdna) - poradi odpovedi
        // musi sedet s poradim pozadavku.
        if let Some(w) = sessions[i].watch.take()
            && let Some(res) = svc.poll_watch(&sessions[i], &w, true)
            && let Err(Error::PeerClosed) = sessions[i].channel.write(&fsproto::reply(res), Vec::new())
        {
            return None;
        }
        svc.in_handles = msg.handles;
        let (reply, handles, new_session, ops, watch) = match svc.handle(&mut sessions[i], &msg.data) {
            Ok(r) => (fsproto::reply(Ok(r.body)), r.handles, r.new_session, r.session_ops, r.watch),
            Err(e) => (fsproto::reply(Err(e)), Vec::new(), None, Vec::new(), None),
        };
        // Pozadavek odesel procesu media: odpoved pozdeji (`media_pump`),
        // dalsi pozadavky relace az po ni.
        if core::mem::take(&mut svc.media.deferred) {
            sessions[i].media_wait = true;
            return Some(did);
        }
        if let Some(w) = watch {
            // Odpoved az po dalsim potvrzeni zmen nebo po limitu.
            sessions[i].watch = Some(w);
            return Some(did);
        }
        // Zmeny jinych relaci (ridici relace: GRANT/REVOKE).
        let mut reply = reply;
        for op in ops {
            let (id, ok) = match &op {
                SessionOp::Grant(id, _) | SessionOp::Revoke(id, _) => (*id, sessions.iter().any(|s| s.id == *id && !s.control)),
            };
            if !ok {
                reply = fsproto::reply(Err(Error::NotFound));
                continue;
            }
            let s = sessions.iter_mut().find(|s| s.id == id).unwrap();
            match op {
                SessionOp::Grant(_, m) => {
                    s.mounts.retain(|x| x.name != m.name);
                    s.mounts.push(m);
                }
                SessionOp::Revoke(_, name) => s.mounts.retain(|x| x.name != name),
            }
        }
        // Pocet relaci omezuje jen pamet (rozpocet jobu fsd): smycka ceka
        // pres port, ne pres `OBJECT_WAIT_MANY` (limit 64 objektu).
        if let Some(s) = new_session {
            sessions.push(s);
        }
        // Chyba odeslani odpovedi nesmi ukoncit sluzbu (a s ni svazek bez
        // zaverecneho commitu): kdyz se odpoved nevejde, posle se misto ni
        // chyba. Konci se jen pri zavrenem kanalu.
        match sessions[i].channel.write(&reply, handles) {
            Ok(()) => {}
            Err(Error::PeerClosed) => return None,
            Err(e) => {
                println!("fsd: odpoved nejde odeslat ({e}), posilam chybu");
                let fallback = fsproto::reply(Err(Error::BufferTooSmall));
                if let Err(Error::PeerClosed) = sessions[i].channel.write(&fallback, Vec::new()) {
                    return None;
                }
            }
        }
    }
}

/// Odpovedi procesu medii (a uplynule terminy) do cekajicich relaci; ty
/// se pak obslouzi znovu (dalsi pozadavky ve fronte).
fn media_pump(svc: &mut Service, sessions: &mut [Session]) {
    let mut out = svc.media_timeouts();
    let mut i = 0;
    while i < svc.media.list.len() {
        if svc.media.list[i].armed {
            i += 1;
            continue;
        }
        let before = svc.media.list.len();
        out.extend(svc.media_replies(i));
        // Medium zmizelo: stejny index je dalsi medium.
        if svc.media.list.len() == before {
            i += 1;
        }
    }
    for d in out {
        if let Some(s) = sessions.iter_mut().find(|s| s.key == d.session) {
            let _ = s.channel.write(&d.reply, Vec::new());
            s.media_wait = false;
            s.armed = false;
        }
    }
}

/// Odpovi na odlozena `JOURNAL_WATCH`, kde uz jsou zaznamy nebo uplynul limit.
fn poll_watches(svc: &mut Service, sessions: &mut [Session]) {
    let now = time::now();
    for s in sessions.iter_mut() {
        let Some(w) = s.watch.take() else { continue };
        match svc.poll_watch(s, &w, now >= w.deadline) {
            None => s.watch = Some(w),
            Some(res) => {
                // Zavreny kanal: relaci ukonci pristi pruchod smycky.
                let _ = s.channel.write(&fsproto::reply(res), Vec::new());
            }
        }
    }
}

/// Kroky historie podle nastaveni datasetu: automaticke snapshoty,
/// expirace souboru, uklid kose (jako system).
fn history(svc: &mut Service, next: &mut u64) {
    if time::now() < *next {
        return;
    }
    *next = time::deadline_after(HISTORY_INTERVAL);
    let Some(fs) = svc.fs.as_mut() else { return };
    if fs.info().read_only {
        return;
    }
    let now = crate::serve::fs_now();
    if let Err(e) = fs.auto_snapshot_tick(now) {
        println!("fsd: automaticke snapshoty: {e}");
    }
    if let Err(e) = fs.expire_tick(now) {
        println!("fsd: expirace souboru: {e}");
    }
    if let Err(e) = fs.trash_tick(now) {
        println!("fsd: uklid kose: {e}");
    }
    if let Err(e) = fs.journal_tick(now) {
        println!("fsd: retence zurnalu: {e}");
    }
    // Scrub jednou tydne (od konce posledniho dokonceneho behu).
    match fs.scrub_status() {
        Ok(st) if st.state.state == fs::datarec::SCRUB_IDLE && now.secs - st.state.finished.secs >= SCRUB_PERIOD_SECS => {
            if let Err(e) = fs.scrub_start(now) {
                println!("fsd: scrub: {e}");
            }
        }
        Ok(_) => {}
        Err(e) => println!("fsd: stav scrubu: {e}"),
    }
}

/// Po lhute od restartu uklidi sirotky, ktere nikdo znovu neotevrel.
fn orphans(svc: &mut Service) {
    let Some(at) = svc.orphan_cleanup else { return };
    if time::now() < at {
        return;
    }
    svc.orphan_cleanup = None;
    let Some(fs) = svc.fs.as_mut() else { return };
    if fs.info().read_only {
        return;
    }
    if let Err(e) = fs.cleanup_unopened_orphans() {
        println!("fsd: uklid sirotku: {e}");
    }
}

/// Krok scrubu, kdyz bezi (mezi pozadavky, s nizkou prioritou).
fn scrub(svc: &mut Service) {
    let Some(fs) = svc.fs.as_mut() else { return };
    if fs.info().read_only {
        svc.scrubbing = false;
        return;
    }
    let now = crate::serve::fs_now();
    match fs.scrub_step(SCRUB_BUDGET, now) {
        Ok(done) => svc.scrubbing = !done,
        Err(e) => {
            println!("fsd: scrub: {e}");
            svc.scrubbing = false;
        }
    }
}

/// Udrzba (scrub, defragmentace, deduplikace) bezi ve tride Background:
/// pozadavky klientu a ostatni prace ji predbehnou, ale diky zarucenemu
/// podilu Background nikdy nestoji. Zprava klienta vlakno zase zvedne
/// (dedeni QoS pres IPC), takze obsluha pozadavku Background neni.
fn as_background<R>(f: impl FnOnce() -> R) -> R {
    use libos::sched::{Qos, set_current};
    let _ = set_current(Qos::Background);
    let r = f();
    let _ = set_current(Qos::Normal);
    r
}

/// Zapis zpet namapovanych souboru nejpozdeji po `filevmo::WRITEBACK`
/// (stranky spinave dele se nezapisou az pri commitu - ten je nezahrnuje).
fn writeback(svc: &mut Service, next: &mut u64) {
    if time::now() < *next {
        return;
    }
    *next = time::deadline_after(filevmo::WRITEBACK);
    let Some(fs) = svc.fs.as_mut() else { return };
    match svc.vmos.flush_all(fs) {
        Ok(0) => {}
        Ok(n) => {
            let (files, windows, bytes) = svc.vmos.stats();
            println!("fsd: zapis zpet {n} stranek; namapovano {files} souboru, {windows} oken, {} KiB", bytes / 1024);
        }
        Err(e) => println!("fsd: zapis namapovanych souboru selhal: {e}"),
    }
    svc.vmos.evict(fs);
}

/// Automaticky commit a defragmentace v necinnosti.
fn background(svc: &mut Service, next_commit: &mut u64, idle: &mut bool, changed: &mut bool) {
    // Klient prave ulozil vse sam: dalsi automaticky commit az za interval.
    if core::mem::take(&mut svc.commit_requested) {
        *next_commit = time::deadline_after(COMMIT_INTERVAL);
    }
    let Some(fs) = svc.fs.as_mut() else { return };
    if time::now() >= *next_commit {
        if let Err(e) = fs.commit() {
            println!("fsd: commit selhal: {e}");
        }
        *next_commit = time::deadline_after(COMMIT_INTERVAL);
        *idle = *changed;
    } else if *idle {
        // Nejdriv defragmentace, pak deduplikace novych dat.
        let step = as_background(|| {
            if svc.dedup_phase {
                fs.dedup_step(DEDUP_BUDGET).map(|r| r.done)
            } else {
                fs.defrag_step(DEFRAG_BUDGET).map(|r| r.done)
            }
        });
        match step {
            Ok(true) if !svc.dedup_phase => svc.dedup_phase = true,
            Ok(true) => {
                svc.dedup_phase = false;
                *idle = false;
                *changed = false;
            }
            Ok(false) => {}
            Err(e) => {
                println!("fsd: {}: {e}", if svc.dedup_phase { "deduplikace" } else { "defragmentace" });
                svc.dedup_phase = false;
                *idle = false;
            }
        }
    }
}
