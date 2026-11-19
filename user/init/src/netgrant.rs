//! Sit pro potomka stejne aplikace (`launchproto::netgrant`,
//! `docs/cs/rust-std.md`, kapitola Sit potomka podle manifestu).
//!
//! launchd sit nema: kdyz proces aplikace spousti svuj pomocny proces
//! s `[network]` (UI prohlizece bez site -> proces site), zepta se initu
//! kanalem, ktery mu init dal pri startu. Init nespoleha na launchd:
//!
//! - manifest potomka si precte sam (initfs, disk s vlastnikem system)
//!   a overi, ze `[network]` opravdu ma,
//! - overi rodice (id z jeho manifestu v initfs, aplikace z disku
//!   v registru) a pravidla `same_app` + `same_install`,
//! - relaci vytvori ze sve korenove relace zuzenou `[network]` potomka
//!   (identita aplikace = id potomka, pravidla firewallu a `ask` pro nej),
//!   relace uzivatele (odvolani) podle jobu rodice.
//!
//! Odmitnuti = `ACCESS_DENIED` s duvodem (launchd ho vrati volajicimu) a do
//! logu. Obsluha bezi ve vlastnim vlakne (`sit-potomka`), takze funguje
//! i behem testu (smycka supervisoru tam nebezi).

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

use launchproto::Source;
use launchproto::netgrant::{self, Grant};
use libos::initfs::Initfs;
use libos::{Channel, Error, Result, Startup, Vmo, println};
use manifest::Manifest;

/// Nejvetsi manifest programu z disku.
const MAX_MANIFEST: usize = 64 << 10;

type Denied = (Error, String);

fn deny(why: String) -> Denied {
    (Error::AccessDenied, why)
}

/// Kanal pro launchd a vlakno obsluhy (po `launch::start`).
pub fn start(startup: &Startup) -> Result<()> {
    let vmo = Vmo::from_handle(startup.initfs.as_ref().ok_or(Error::NotFound)?.handle().duplicate(None)?);
    let (ours, theirs) = Channel::create()?;
    crate::launch::give(netgrant::CONTROL, alloc::vec![theirs.into_handle()])?;
    libos::thread::spawn("sit-potomka", move || serve(ours, vmo))?;
    Ok(())
}

fn serve(ch: Channel, initfs: Vmo) {
    let Ok(fs) = Initfs::from_vmo(&initfs) else {
        println!("init: sit potomka: initfs nejde namapovat");
        return;
    };
    loop {
        let m = match ch.read(None) {
            Ok(m) => m,
            Err(_) => return, // launchd skoncil
        };
        let (reply, hs) = match Grant::decode(&m.data).map_err(|e| (e, String::from("neplatna zadost"))).and_then(|g| grant(&fs, &g)) {
            Ok(net) => (netgrant::encode_reply(Ok(())), alloc::vec![net.into_handle()]),
            Err((e, why)) => {
                println!("init: sit potomka odmitnuta: {why}");
                (netgrant::encode_reply(Err((e, &why))), Vec::new())
            }
        };
        let _ = ch.write(&reply, hs);
    }
}

fn parse(text: &[u8], what: &str) -> core::result::Result<Manifest, Denied> {
    let t = core::str::from_utf8(text).map_err(|_| (Error::Corrupted, format!("{what}: neni UTF-8")))?;
    Manifest::parse(t).map_err(|e| (Error::Corrupted, format!("{what}: {}", e.0)))
}

/// Manifest programu ze zdroje (cte init sam, ne z launchd).
fn manifest_of(fs: &Initfs, src: &Source) -> core::result::Result<Manifest, Denied> {
    match src {
        Source::Initfs(p) => {
            let name = format!("{p}.manifest.toml");
            parse(fs.find(&name).ok_or_else(|| deny(format!("{p}: v systemu nema manifest")))?, &name)
        }
        Source::Path(path) | Source::App { path, .. } => {
            let root = crate::system::devices().and_then(|d| d.fs.as_ref()).ok_or((Error::ServiceUnavailable, String::from("fsd nebezi")))?;
            let name = format!("{path}.manifest.toml");
            let st = root.lstat(&name).map_err(|e| deny(format!("{name}: {}", e.name())))?;
            if st.owner != 0 || st.kind != fsproto::kind::FILE {
                return Err(deny(format!("{name}: manifest musi byt soubor systemu (vlastnik 0)")));
            }
            parse(&root.read(&name, 0, MAX_MANIFEST).map_err(|e| deny(format!("{name}: {}", e.name())))?, &name)
        }
        Source::Volume { path, .. } => Err(deny(format!("{path}: svazky zatim nejsou"))),
    }
}

/// Je rodic opravdu aplikace `g.parent_app` (podle zdroje)?
fn check_parent(fs: &Initfs, g: &Grant) -> core::result::Result<(), Denied> {
    let id = match &g.parent {
        Source::Initfs(_) => manifest_of(fs, &g.parent)?.id,
        Source::App { id, .. } => crate::appdisk::find(id).map(|a| a.id).ok_or_else(|| deny(format!("aplikace {id} neni v registru")))?,
        _ => return Err(deny(String::from("rodic neni aplikace z obrazu ani z /apps"))),
    };
    if id != g.parent_app {
        return Err(deny(format!("rodic je {id}, ne {}", g.parent_app)));
    }
    Ok(())
}

/// Relace uzivatele, pod jejimz jobem bezi job `job` (0 = zadna: init,
/// testy).
fn session_of_job(job: u64) -> u64 {
    let sessions = crate::session::SESSIONS.lock();
    for s in sessions.iter() {
        let own = s.job.info().is_ok_and(|i| i.id == job);
        if own || s.job.processes().is_ok_and(|ps| ps.iter().any(|p| p.job == job)) {
            return s.id;
        }
    }
    0
}

fn grant(fs: &Initfs, g: &Grant) -> core::result::Result<Channel, Denied> {
    check_parent(fs, g)?;
    let m = manifest_of(fs, &g.child)?;
    netgrant::check(g, &m.id).map_err(deny)?;
    if m.network.is_none() {
        return Err(deny(format!("{}: manifest nema [network]", m.id)));
    }
    let net = crate::system::NET.get().ok_or((Error::ServiceUnavailable, String::from("sit nebezi")))?;
    let scope = session_of_job(g.parent_job);
    let s = crate::apps::net_session(&net.root, &m, scope)
        .map_err(|e| (e, format!("{}: relace site", m.id)))?
        .ok_or_else(|| deny(format!("{}: manifest nema [network]", m.id)))?;
    let ch = s.into_channel().map_err(|e| (e, format!("{}: predani relace", m.id)))?;
    println!("init: sit pro {} (soucast {}, relace uzivatele {scope}) podle manifestu", m.id, g.parent_app);
    Ok(ch)
}
