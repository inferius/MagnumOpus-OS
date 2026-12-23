//! Shell a sluzba relaci (milnik 6b) v systemu: termd z initfs, FS pres
//! fsd, nativni protokol terminalu.
//!
//! Test hraje roli okna terminalu a registru relaci: pripoji se, posila
//! radky, odpoji se a znovu pripoji. Overuje zapis do FS (koncept radku
//! v klonu bokem), undo pres pohled fsd, preruseni (Ctrl-C), prevod zapisu,
//! prehrani bloku po odpojeni a to, ze relace (proces `shsess`) i jeji
//! uloha na pozadi preziji pad termd a novy termd je prevezme z registru.
//! Ulohy `async` bezi ve vlaknech shsess (soubezne, vlastni undo, termin,
//! zruseni).

use alloc::string::String;
use alloc::vec::Vec;
use core::time::Duration;

use libos::abi::bootstrap::kind;
use libos::initfs::Initfs;
use libos::spawn::StartHandle;
use libos::{Channel, Handle, Process, Startup, time};
use term::ctl::{RegMsg, Registry};
use shlang::value::Value;
use term::proto::{ClientMsg, Item, ServerMsg};

use super::{Test, TestResult, devices, fail};

pub const TESTS: &[Test] = &[
    ("termd: relace, soubory, undo, odpojeni", session),
    ("termd: 70 soucasnych relaci (smycka pres port)", many_sessions),
    ("console: displej, fokus, psani a vystup", super::console::console),
    ("shell: settings a keyboard pres sluzbu nastaveni", super::settings_shell::settings_commands),
    ("shell: cd a doplnovani se jmeny ulozenymi ve FS", super::shell_paths::stored_names),
];

pub(super) struct Window {
    chan: Channel,
}

impl Window {
    pub(super) fn send(&self, m: ClientMsg) -> TestResult {
        self.chan.write(&m.encode(), Vec::new()).map_err(|e| fail("zapis do termd", e))
    }

    pub(super) fn recv(&self) -> Result<ServerMsg, String> {
        let msg = self
            .chan
            // V plnem behu je fsd po predchozich testech pomaly (radek se
            // zapisem i nekolik sekund, uklid klonu po nem dalsi): rezerva.
            .read(Some(time::deadline_after(Duration::from_secs(60))))
            .map_err(|e| fail("cteni z termd", e))?;
        ServerMsg::decode(&msg.data).map_err(|_| String::from("neplatna zprava od termd"))
    }

    /// Jako `recv`, ale s kratkym terminem (`None` = nic neprislo):
    /// volajici mezi tim obsluhuje dalsi veci (terminaly vzdalenych relaci).
    pub(super) fn recv_for(&self, ms: u64) -> Result<Option<ServerMsg>, String> {
        match self.chan.read(Some(time::deadline_after(Duration::from_millis(ms)))) {
            Ok(msg) => ServerMsg::decode(&msg.data).map(Some).map_err(|_| String::from("neplatna zprava od termd")),
            Err(libos::Error::TimedOut) => Ok(None),
            Err(e) => Err(fail("cteni z termd", e)),
        }
    }

    /// Pocka na odpoved, kterou vybere `pick`; ostatni zpravy (udalosti
    /// jinych bloku) preskoci. Vlastni limit 60 s.
    pub(super) fn reply<T>(&self, pick: impl Fn(&ServerMsg) -> Option<T>) -> Result<T, String> {
        let end = time::deadline_after(Duration::from_secs(60));
        loop {
            let m = self.recv()?;
            if let Some(v) = pick(&m) {
                return Ok(v);
            }
            if time::now() > end {
                return Err(alloc::format!("odpoved neprisla, posledni zprava: {m:?}"));
            }
        }
    }

    /// Spusti radek; vrati polozky jeho bloku a vysledek (bloky uloh
    /// `async`, ktere radek spusti, se preskoci).
    pub(super) fn run(&self, session: u64, line: &str) -> Result<(Vec<Item>, bool), String> {
        self.send(ClientMsg::Run { session, line: line.into() })?;
        let mut items = Vec::new();
        let mut ours = None;
        loop {
            match self.recv()? {
                ServerMsg::BlockStart { block, .. } if ours.is_none() => ours = Some(block),
                ServerMsg::Item { item, block, .. } if Some(block) == ours => items.push(item),
                ServerMsg::BlockEnd { ok, block, .. } if Some(block) == ours => return Ok((items, ok)),
                ServerMsg::BlockStart { .. }
                | ServerMsg::Item { .. }
                | ServerMsg::BlockEnd { .. }
                | ServerMsg::ItemUpdate { .. }
                // Vyzva pro vstup beziciho programu (bez odpovedi: program
                // dobehne sam).
                | ServerMsg::Ask { .. }
                // Zrusena vyzva (program skoncil drive nez odpoved).
                | ServerMsg::PromptClosed { .. }
                // Adresar relace po kazdem bloku (vyzva okna).
                | ServerMsg::Cwd { .. } => {}
                other => return Err(alloc::format!("necekana zprava: {other:?}")),
            }
        }
    }

    pub(super) fn ok(&self, session: u64, line: &str) -> Result<Vec<Item>, String> {
        let (items, ok) = self.run(session, line)?;
        if !ok {
            return Err(alloc::format!("'{line}' selhal: {items:?}"));
        }
        Ok(items)
    }

    /// Hodnota jedineho vystupu radku.
    pub(super) fn value(&self, session: u64, line: &str) -> Result<Value, String> {
        let items = self.ok(session, line)?;
        items
            .into_iter()
            .find_map(|i| match i {
                Item::Value(v) => Some(v),
                _ => None,
            })
            .ok_or_else(|| alloc::format!("'{line}' nic nevypsal"))
    }
}

/// Registr relaci (roli supervisoru tu hraje test): drzi nahradni konce
/// kanalu relaci, aby prezily konec termd.
pub(super) struct Reg {
    pub(super) store: Registry<Handle>,
    pub(super) chan: Option<Channel>,
}

impl Reg {
    /// Zpracuje zpravy termd; `until_claim` = pockat na `Claim` (start).
    fn pump(&mut self, until_claim: bool) -> TestResult {
        let Some(chan) = &self.chan else { return Ok(()) };
        loop {
            let m = if until_claim {
                chan.read(Some(time::deadline_after(Duration::from_secs(10))))
            } else {
                chan.try_read()
            };
            let m = match m {
                Ok(m) => m,
                Err(libos::Error::ShouldWait) => return Ok(()),
                // termd skoncil: konec kanalu, uschovane konce zustavaji.
                Err(libos::Error::PeerClosed) if !until_claim => {
                    self.chan = None;
                    return Ok(());
                }
                Err(e) => return Err(fail("cteni registru", e)),
            };
            let msg = RegMsg::decode(&m.data).map_err(|_| String::from("neplatna zprava registru"))?;
            let claim = msg == RegMsg::Claim;
            if let Some((reply, hs)) = self.store.handle(msg, m.handles) {
                chan.write(&reply.encode(), hs).map_err(|e| fail("odpoved registru", e))?;
            }
            if claim && until_claim {
                return Ok(());
            }
        }
    }
}

/// Vic relaci nez limit `OBJECT_WAIT_MANY` (64): termd ceka pres port.
/// Kazda relace je proces `shsess` s vlastni relaci fsd (fsd tak ma taky
/// pres 64 relaci).
fn many_sessions(s: &Startup) -> TestResult {
    const N: usize = 70;
    // Pamet systemu (job initu) pred relacemi a ve spicce: hlidat cenu
    // procesu shsess (docs/cs/sprava-pameti.md, halda libos).
    let used = || libos::job::current().and_then(|j| j.info()).map_or(0, |i| i.user.used);
    let before = used();
    let mut reg = Reg { store: Registry::default(), chan: None };
    let (proc, w) = start_termd(s, &mut reg)?;
    let mut ids = Vec::new();
    for i in 0..N {
        w.send(ClientMsg::Attach { session: 0 })?;
        let id = w.reply(|m| match m {
            ServerMsg::Attached { session, .. } => Some(*session),
            _ => None,
        });
        ids.push(id.map_err(|e| alloc::format!("relace {i}: {e}"))?);
        // Registr (uschova nahradnich koncu) obsluhovat prubezne.
        reg.pump(false)?;
    }
    let peak = used();
    libos::println!(
        "init: test termd: pamet uzivatel {} MiB pred relacemi, {} MiB s {N} relacemi ({} KiB na relaci)",
        before >> 20,
        peak >> 20,
        peak.saturating_sub(before) / N as u64 >> 10
    );
    // Odpovidaji vsechny, posledni (nad starym limitem) prvni.
    for (i, id) in ids.iter().enumerate().rev() {
        let v = w.value(*id, "1 + 1").map_err(|e| alloc::format!("relace {i}: {e}"))?;
        crate::check_eq!(v, Value::Int(2), "vysledek v relaci");
        reg.pump(false)?;
    }
    drop(w);
    let _ = proc.wait_exit(Some(time::deadline_after(Duration::from_secs(10))));
    // Konec registru = konec nahradnich koncu: relace skonci.
    drop(reg);
    Ok(())
}

/// Spusti termd s FS, initfs a novym kanalem registru; vrati okno.
fn start_termd(s: &Startup, reg: &mut Reg) -> Result<(Process, Window), String> {
    start_termd_with(s, reg, None)
}

/// Jako `start_termd`, navic s kanalem ke zvukove sluzbe (treti handle).
pub(super) fn start_termd_with(s: &Startup, reg: &mut Reg, audio: Option<Channel>) -> Result<(Process, Window), String> {
    let fs = devices().and_then(|d| d.fs.as_ref()).ok_or("sluzba fsd nebezi")?;
    let own = fs.connect().map_err(|e| fail("nova relace fsd", e))?;
    start_termd_fs(s, reg, own, audio, None)
}

/// Jako `start_termd_with`, s danou relaci FS (napr. relace prihlaseneho
/// uzivatele; domov relaci shellu nastavi `reg.store.home`).
pub(super) fn start_termd_fs(s: &Startup, reg: &mut Reg, own: fsproto::FsClient, audio: Option<Channel>, exec: Option<Channel>) -> Result<(Process, Window), String> {
    start_termd_power(s, reg, own, audio, exec, None)
}

/// Jako [`start_termd_fs`], navic kanal napajeni (`powerproto`, jako od
/// initu): termd na nem pro kazdou relaci posle `session` s kanalem relace.
pub(super) fn start_termd_power(
    s: &Startup,
    reg: &mut Reg,
    own: fsproto::FsClient,
    audio: Option<Channel>,
    exec: Option<Channel>,
    power: Option<Channel>,
) -> Result<(Process, Window), String> {
    let initfs = Initfs::open(s).map_err(|e| fail("initfs", e))?;
    let image = initfs.find("termd").ok_or("termd neni v initfs")?;
    let vmo = s.initfs.as_ref().ok_or("initfs chybi")?;
    let (here, there) = Channel::create().map_err(|e| fail("kanal registru", e))?;
    let mut handles = alloc::vec![
        StartHandle::user(own.into_channel().into_handle()),
        StartHandle::user(there.into_handle()),
    ];
    if let Some(p) = power {
        handles.push(StartHandle::user(p.into_handle()));
    }
    handles.push(StartHandle::new(kind::INITFS, 0, vmo.handle().duplicate(None).map_err(|e| fail("initfs", e))?));
    if let Some(a) = audio {
        // Zvuk je volitelny handle se stitkem (poradi nehraje roli).
        handles.push(StartHandle::tagged(term::ctl::tag::AUDIO, a.into_handle()));
    }
    if let Some(x) = exec {
        handles.push(StartHandle::tagged(term::ctl::tag::EXEC, x.into_handle()));
    }
    let (proc, chan) = libos::spawn("termd", image, handles).map_err(|e| fail("spusteni termd", e))?;
    reg.chan = Some(here);
    reg.pump(true)?;
    let w = Window { chan };
    w.send(ClientMsg::Hello { version: term::proto::VERSION, cols: 80, rows: 25, flags: 0 })?;
    if !matches!(w.recv()?, ServerMsg::Welcome { .. }) {
        return Err("termd neposlal Welcome".into());
    }
    Ok((proc, w))
}

fn session(s: &Startup) -> TestResult {
    let mut reg = Reg { store: Registry::default(), chan: None };
    let (proc, w) = start_termd(s, &mut reg)?;
    w.send(ClientMsg::Attach { session: 0 })?;
    let id = match w.recv()? {
        ServerMsg::Attached { session, .. } => session,
        other => return Err(alloc::format!("cekal jsem Attached: {other:?}")),
    };

    // Zapis do FS a cteni zpet (B i C).
    w.ok(id, "mkdir -p /shell-test && echo ahoj > /shell-test/a.txt")?;
    crate::check_eq!(w.value(id, "open /shell-test/a.txt | from text")?, Value::str("ahoj"), "obsah souboru");
    // Velky soubor (> 64 KiB zpravy kanalu): `open` vrati oknu souhrn,
    // relace zustane pripojena a odpovida dal (driv se odpojila a blok
    // "bezel" navzdy).
    w.ok(id, "range 0 30000 | to json | save /shell-test/velky.json")?;
    let (items, ok) = w.run(id, "open /shell-test/velky.json")?;
    crate::check!(ok, "open velkeho souboru");
    // Velky soubor je hodnota "soubor" (obsah se necte): souhrn s druhem.
    let summary = items.iter().any(|i| matches!(i, Item::Value(v) if v.field("size").is_some() && v.field("data").is_some()));
    crate::check!(summary, alloc::format!("souhrn binarnich dat: {items:?}"));
    crate::check_eq!(w.value(id, "1 + 1")?, Value::Int(2), "relace odpovida i po velkem vystupu");
    // Radek ve vlakne na pozadi (`&`): blok ohlasi start na pozadi i konec,
    // relace mezitim prijme dalsi radek.
    let (items, ok) = w.run(id, "sleep 300ms; echo pozadi > /shell-test/pozadi.dat &")?;
    let notes: Vec<String> = items
        .iter()
        .filter_map(|i| match i {
            Item::Note(n) => Some(n.clone()),
            _ => None,
        })
        .collect();
    crate::check!(ok, alloc::format!("uloha na pozadi: {items:?}"));
    crate::check!(
        notes.iter().any(|n| n.contains("na pozadí")) && notes.iter().any(|n| n.contains("hotovo")),
        alloc::format!("ohlaseni ulohy na pozadi: {notes:?}")
    );
    crate::check_eq!(w.value(id, "open /shell-test/pozadi.dat | from text")?, Value::str("pozadi"), "vysledek ulohy na pozadi");
    // Doplnovani cesty za rourou (absolutni cesta, pak obsah slozky).
    for (line, want) in [
        ("ls | select name | to json | save /shell-te", "/shell-test/"),
        ("ls | to json | save /shell-test/", "/shell-test/a.txt"),
    ] {
        w.send(ClientMsg::Complete { session: id, line: line.into(), cursor: line.len() as u32, seq: 77 })?;
        let items = w.reply(|m| match m {
            ServerMsg::Completions { seq: 77, items, .. } => Some(items.clone()),
            _ => None,
        })?;
        crate::check!(items.iter().any(|(t, _, _)| t == want), alloc::format!("doplneni '{line}': {items:?}"));
    }
    crate::check_eq!(
        w.value(id, "ls(\"/shell-test\").where(it => it.ext == \"txt\").count()")?,
        Value::Int(1),
        "zapis C"
    );
    // Undo vrati posledni zmenu (snapshot fsd).
    w.ok(id, "echo zmena > /shell-test/a.txt")?;
    w.ok(id, "undo")?;
    crate::check_eq!(w.value(id, "open /shell-test/a.txt | from text")?, Value::str("ahoj"), "obsah po undo");

    // Prepsani souboru nesmi sahnout na cizi soubor se jmenem, ktere by
    // mohlo byt docasne (drive pevne `a.~termd`; ted vyhradne jmeno fsd).
    // (Kazdy radek se zapisem stoji v ladicim fsd ~5 s: dva soubory staci.)
    w.ok(id, "echo cizi > /shell-test/a.txt.~termd; echo cizi1 > /shell-test/.~a.txt.1.tmp")?;
    w.ok(id, "echo prepsano > /shell-test/a.txt")?;
    crate::check_eq!(w.value(id, "open /shell-test/a.txt | from text")?, Value::str("prepsano"), "prepsani");
    crate::check_eq!(w.value(id, "open /shell-test/a.txt.~termd | from text")?, Value::str("cizi"), "cizi soubor zustal");
    crate::check_eq!(
        w.value(id, "open /shell-test/.~a.txt.1.tmp | from text")?,
        Value::str("cizi1"),
        "soubor se jmenem docasneho zustal"
    );
    w.ok(id, "undo")?;
    crate::check_eq!(w.value(id, "open /shell-test/a.txt | from text")?, Value::str("ahoj"), "undo prepsani");
    crate::check_eq!(w.value(id, "open /shell-test/a.txt.~termd | from text")?, Value::str("cizi"), "cizi soubor po undo");

    // Opravneni souboru (`acl`) pres fsd: grant s dedenim, vypis
    // zdedeneho na souboru ve slozce, odebrani.
    w.ok(id, "acl add users edit /shell-test --inherit")?;
    let own = acl_json(&w, id, "/shell-test")?;
    crate::check!(
        own.contains("\"who\":\"users\"") && own.contains("\"label\":\"Upravovat\"") && own.contains("\"scope\":\"this+children\""),
        alloc::format!("acl slozky: {own}")
    );
    let file = acl_json(&w, id, "/shell-test/a.txt")?;
    crate::check!(
        file.contains("\"scope\":\"inherited\"") && file.contains("\"from\":\"/shell-test\""),
        alloc::format!("acl souboru (zdedene): {file}")
    );
    w.ok(id, "acl remove users /shell-test")?;
    let gone = acl_json(&w, id, "/shell-test")?;
    crate::check!(gone.contains("\"grants\":[]"), alloc::format!("acl po odebrani: {gone}"));
    crate::check_eq!(
        w.value(id, "try { acl add nikdo view /shell-test } else e => e.code")?,
        Value::str("SH_ARGS"),
        "acl neznamy prijemce"
    );

    // async: ulohy ve vlaknech shsess bezi soubezne, vysledky v poradi.
    // Soubeh se overuje prekryvem intervalu [start, konec] obou uloh, ne
    // celkovou dobou: pod zatizenym hostitelem (TCG) muze beh trvat dele
    // nez 2 s, i kdyz ulohy bezi soubezne (videno 2233 ms). Postupne by se
    // intervaly neprekryly nikdy.
    crate::check_eq!(
        w.value(id, "let a = async { sleep 1s; 1 }
let b = async { sleep 1s; 2 }
await all [a, b]")?,
        Value::List(alloc::vec![Value::Int(1), Value::Int(2)]),
        "await all"
    );
    let spans = w.value(id, "let a = async { let s = (now); sleep 1s; [s, (now)] }
let b = async { let s = (now); sleep 1s; [s, (now)] }
await all [a, b]")?;
    let span = |v: Option<&Value>| match v {
        Some(Value::List(l)) => match (l.first(), l.get(1)) {
            (Some(Value::Time(s)), Some(Value::Time(e))) => Some((*s, *e)),
            _ => None,
        },
        _ => None,
    };
    let Value::List(ref l) = spans else { return Err(alloc::format!("intervaly uloh: {spans:?}")) };
    let (Some((s1, e1)), Some((s2, e2))) = (span(l.first()), span(l.get(1))) else {
        return Err(alloc::format!("intervaly uloh: {spans:?}"));
    };
    if !(s1 < e2 && s2 < e1) {
        return Err(alloc::format!("ulohy nebezely soubezne: [{s1}, {e1}] a [{s2}, {e2}]"));
    }
    // Uloha zapisuje vlastni relaci fsd; zmenu vrati undo relace.
    w.ok(id, "let c = async { echo uloha > /shell-test/t.txt }
await c")?;
    crate::check_eq!(w.value(id, "open /shell-test/t.txt | from text")?, Value::str("uloha"), "zapis ulohy");
    w.ok(id, "undo")?;
    crate::check_eq!(
        w.value(id, "try { open /shell-test/t.txt } else e => e.code")?,
        Value::str("NOT_FOUND"),
        "undo ulohy"
    );
    // Termin: uloha bezi dal, cancel ji zrusi a jeji koncept zahodi.
    crate::check_eq!(
        w.value(id, "let s = async { echo x > /shell-test/s.txt; sleep 5s }
let v = try await s timeout 300ms
cancel $s
v.error.code")?,
        Value::str("TIMED_OUT"),
        "await timeout"
    );
    w.ok(id, "sleep 500ms")?;
    crate::check_eq!(
        w.value(id, "try { open /shell-test/s.txt } else e => e.code")?,
        Value::str("NOT_FOUND"),
        "zrusena uloha nic nezapsala"
    );

    // Chyba se siri a ma kod; try ji zachyti.
    let (items, ok) = w.run(id, "rm /shell-test/neni.txt")?;
    if ok || !items.iter().any(|i| matches!(i, Item::Error { code, .. } if code == "NOT_FOUND")) {
        return Err(alloc::format!("rm neexistujiciho souboru: {items:?}"));
    }
    crate::check_eq!(w.value(id, "try { rm /shell-test/neni.txt } else e => e.code")?, Value::str("NOT_FOUND"), "try");

    // Ctrl-C ukonci nekonecny cyklus. Preruseni az po zacatku jeho bloku
    // (jinak by pod zatezi mohlo prijit drive a cyklus by bezel dal) a konec
    // jen toho bloku - udalosti jinych bloku (async, bg) se preskoci.
    w.send(ClientMsg::Run { session: id, line: "while true { let x = 1 }".into() })?;
    let looping = loop {
        if let ServerMsg::BlockStart { block, line, .. } = w.recv()?
            && line.starts_with("while true")
        {
            break block;
        }
    };
    w.send(ClientMsg::Interrupt { session: id })?;
    loop {
        if let ServerMsg::BlockEnd { block, ok, .. } = w.recv()?
            && block == looping
        {
            if ok {
                return Err("preruseny cyklus skoncil uspechem".into());
            }
            break;
        }
    }

    // Prevod zapisu.
    // Odpoved se paruje podle `seq`; udalosti bloku (pozdni konec zrusene
    // ulohy, bg) mezitim preskocit.
    w.send(ClientMsg::Format { session: id, line: "ls / -r | where size > 1KB".into(), style: 1, seq: 77 })?;
    let text = w.reply(|m| match m {
        ServerMsg::Formatted { seq: 77, text } => Some(text.clone()),
        _ => None,
    })?;
    crate::check_eq!(text, String::from("ls(\"/\", recursive: true).where(it => it.size > 1KB)"), "fmt --style c");

    // Okno se zavre; prikaz dobehne bez nej a po pripojeni se prehraje.
    w.send(ClientMsg::Detach { session: id })?;
    w.send(ClientMsg::Run { session: id, line: "echo bez okna".into() })?;
    w.send(ClientMsg::Attach { session: id })?;
    let mut replayed = false;
    loop {
        match w.recv()? {
            ServerMsg::Item { item: Item::Value(Value::Str(t)), .. } if t == "bez okna" => replayed = true,
            ServerMsg::Attached { .. } => break,
            _ => {}
        }
    }
    // Radek bezi ve vlakne: kdyz pri pripojeni jeste nedobehl, prehraje
    // se jeho zacatek a vystup prijde zive po `Attached`.
    if !replayed {
        replayed = w
            .reply(|m| match m {
                ServerMsg::Item { item: Item::Value(Value::Str(t)), .. } if t == "bez okna" => Some(()),
                _ => None,
            })
            .is_ok();
    }
    if !replayed {
        return Err("blok spusteny bez okna se neprehral".into());
    }

    // Pad termd: relace (vlastni proces) i uloha na pozadi bezi dal.
    w.ok(id, "bg { sleep 2s; echo prezil > /shell-test/bg.txt }")?;
    reg.pump(false)?;
    if reg.store.is_empty() {
        return Err("termd neuschoval nahradni konec relace".into());
    }
    proc.kill().map_err(|e| fail("ukonceni termd", e))?;
    let _ = proc.wait_exit(Some(time::deadline_after(Duration::from_secs(5))));
    drop(w);
    reg.pump(false)?;
    let (proc2, w) = start_termd(s, &mut reg)?;
    w.send(ClientMsg::Attach { session: id })?;
    loop {
        match w.recv()? {
            ServerMsg::Attached { session, .. } if session == id => break,
            ServerMsg::Fail { message } => return Err(alloc::format!("relace se neprevzala: {message}")),
            _ => {}
        }
    }
    w.ok(id, "sleep 3s")?;
    crate::check_eq!(
        w.value(id, "open /shell-test/bg.txt | from text")?,
        Value::str("prezil"),
        "uloha dobehla bez termd"
    );
    // Klony bokem se po radcich uklizi.
    crate::check_eq!(w.value(id, "ls -a /tmp/.aside | count")?, Value::Int(0), "zadne zbyle klony");
    w.ok(id, "rm -r /shell-test")?;
    drop(w);
    let _ = proc2.wait_exit(Some(time::deadline_after(Duration::from_secs(5))));
    Ok(())
}

/// Vypis `acl` cesty jako JSON (text pro kontrolu poli).
fn acl_json(w: &Window, id: u64, path: &str) -> Result<String, String> {
    match w.value(id, &alloc::format!("acl {path} | to json"))? {
        Value::Str(s) => Ok(s.chars().filter(|c| !c.is_whitespace()).collect()),
        other => Err(alloc::format!("acl {path} | to json: {other:?}")),
    }
}
