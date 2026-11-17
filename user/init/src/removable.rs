//! Vymenna media (docs/cs/media.md): pro kazdy oddil media (`block-media
//! <fs> <index> <model>` od ovladace pres devmgr) init spusti proces
//! `volfs` jen s kanalem oddilu a kanalem k fsd a medium ohlasi fsd
//! (`MEDIA_ADD`). fsd ho pak ukaze v `/media/<jmeno>` relacim uzivatelu.
//!
//! Media nahlasena pri startu (pred fsd) cekaji, az fsd pobezi
//! ([`attach_pending`]). Pad procesu media = medium zmizi (fsd to pozna na
//! kanalu), system bezi dal. Odpojeni media (Odpojit v Souborech) dela fsd
//! (`MEDIA_REMOVE`), proces media pak skonci sam.
//!
//! Pravdu o pripojenych mediich drzi init ([`ATTACHED`]): proces media
//! a duplikat konce jeho kanalu k fsd (fsd dostava dalsi duplikat). Pad
//! fsd tak proces media neukonci (mezipamet a neulozena data zustanou)
//! a nova instance fsd dostane media znovu ([`replay`], stejny vzor jako
//! `guiproto` replay oken po padu kompozitoru). `volproto` je bez stavu
//! a podle cisel pozadavku, opozdene odpovedi stare instance nova zahodi.

use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;

use libos::initfs::Initfs;
use libos::params::Params;
use libos::spawn::StartHandle;
use libos::{Channel, Handle, Result, Vmo, println};

use crate::supervisor::Kept;
use crate::system::Devices;

/// Oddil media cekajici na fsd.
struct Offer {
    ch: Channel,
    fs: String,
    model: String,
}

static PENDING: spin::Mutex<Vec<Offer>> = spin::Mutex::new(Vec::new());
/// Limit pameti procesu media (kod ~1 MiB, mezipamet sektoru do 2 MiB,
/// slozky a bitmapa exFAT).
const VOLFS_MEMORY: u64 = 16 * 1024 * 1024;
const VOLFS_KERNEL_MEMORY: u64 = 2 * 1024 * 1024;
/// Medium predane fsd.
struct Attached {
    /// Jmeno pro fsd (model; fsd ho prepise jmenovkou media).
    name: String,
    read_only: bool,
    /// Proces media (init ho neukoncuje; skonci sam po odpojeni nebo
    /// vytazeni a pak se ze seznamu vyradi).
    process: libos::Process,
    /// Konec kanalu k procesu media, duplikat dostava kazda instance fsd.
    end: Kept,
}

/// Pripojena media (pravda pro obnovu fsd).
static ATTACHED: spin::Mutex<Vec<Attached>> = spin::Mutex::new(Vec::new());

fn prune(list: &mut Vec<Attached>) {
    list.retain(|a| a.process.wait_exit(Some(0)).is_err());
}

/// Nova instance fsd po padu: znovu vyhlasit vsechna bezici media
/// (`session` = ridici relace nove instance). Proces media bezi dal.
pub fn replay(session: &fsproto::FsClient) {
    let mut list = ATTACHED.lock();
    prune(&mut list);
    for a in list.iter() {
        let r = a.end.give().and_then(|ch| session.media_add(&a.name, a.read_only, ch));
        match r {
            Ok(()) => println!("init: medium {} znovu predano fsd po obnove", a.name),
            Err(e) => println!("init: medium {} po obnove fsd nejde predat: {e}", a.name),
        }
    }
}

/// Zprava `block-media ...` od devmgr. Bez fsd ceka.
pub fn offer(d: Option<&Devices>, data: &[u8], handles: Vec<Handle>) {
    let text = core::str::from_utf8(data).unwrap_or("");
    let mut parts = text.splitn(4, ' ');
    let (_, fs, _index, model) = (parts.next(), parts.next().unwrap_or(""), parts.next(), parts.next().unwrap_or("").trim());
    for h in handles {
        let offer = Offer { ch: Channel::from_handle(h), fs: String::from(fs), model: String::from(model) };
        match d.filter(|d| d.fs.is_some()) {
            Some(d) => attach(d, offer),
            None => PENDING.lock().push(offer),
        }
    }
}

/// Media nahlasena pred startem fsd.
pub fn attach_pending(d: &Devices) {
    let list = core::mem::take(&mut *PENDING.lock());
    for o in list {
        attach(d, o);
    }
}

fn attach(d: &Devices, o: Offer) {
    if let Err(e) = try_attach(d, o) {
        println!("init: medium nejde pripojit: {e}");
    }
}

fn try_attach(d: &Devices, o: Offer) -> Result<()> {
    let fs = d.fs.as_ref().ok_or(libos::Error::NotFound)?;
    let vmo = d.initfs.as_ref().ok_or(libos::Error::NotFound)?;
    let initfs = Initfs::from_vmo(vmo)?;
    let image = initfs.find("volfs").ok_or(libos::Error::NotFound)?;
    let (ours, theirs) = Channel::create()?;
    let params = Params {
        cwd: b"/".to_vec(),
        args: vec![b"volfs".to_vec(), o.fs.as_bytes().to_vec(), b"rw".to_vec()],
        env: Vec::new(),
        flags: 0,
        fds: Vec::new(),
    };
    let handles = vec![params.start_handle()?, StartHandle::user(o.ch.into_handle()), StartHandle::user(theirs.into_handle())];
    // Vlastni job s limitem: cizi FS z media nesmi vycerpat pamet systemu
    // (poskozeny obraz, chyba parseru); po vytazeni pamet vrati.
    let job = libos::job::Job::create(&libos::job::current()?)?;
    job.set_limit(libos::abi::job::pool::USER, VOLFS_MEMORY)?;
    job.set_limit(libos::abi::job::pool::KERNEL, VOLFS_KERNEL_MEMORY)?;
    let (process, _bootstrap) = libos::spawn::spawn_with(&job, "volfs", image, handles, libos::spawn::Options::default())?;
    let name = if o.model.is_empty() { "USB disk" } else { o.model.as_str() };
    // Init si drzi konec kanalu (duplikat), fsd dostane dalsi: pad fsd
    // kanal nezavre a proces media bezi dal.
    let end = Kept::new(ours);
    fs.media_add(name, false, end.give()?)?;
    {
        let mut list = ATTACHED.lock();
        prune(&mut list);
        list.push(Attached { name: String::from(name), read_only: false, process, end });
    }
    println!("init: medium {} ({}) predano fsd", name, o.fs);
    // Nastaveni (Zarizeni, Uloziste): seznam medii znovu.
    crate::settings::media_added();
    let kind = match o.fs.as_str() {
        "ntfs" => "NTFS, jen pro čtení",
        "exfat" => "exFAT",
        _ => "FAT",
    };
    crate::notify::system(&alloc::format!("Připojeno médium ({kind})"), "Najdete ho v Souborech v Místech. Před vytažením ho odpojte.");
    Ok(())
}

/// Kopie VMO initfs pro spousteni procesu media mimo start (`Devices`).
pub fn initfs_vmo(startup: &libos::Startup) -> Option<Vmo> {
    startup.initfs.as_ref().and_then(|v| v.handle().duplicate(None).ok()).map(Vmo::from_handle)
}
