//! Host testy: stav slotu, rozhodnuti zavadece, manifest a podpis.

use alloc::string::String;
use alloc::vec;

use crate::Reject;
use crate::keys::{Key, Keys};
use crate::manifest::{Context, FileEntry, Hasher, Manifest, public_key, sign, verify};
use crate::state::{Slot, SlotState, StateError, crc32, current, decide, write_index, SIZE, TRIES};

// --- stav slotu ---

#[test]
fn crc32_vektor() {
    assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
}

#[test]
fn stav_tam_a_zpet_v_pevne_velikosti() {
    let st = SlotState { generation: 17, active: Slot::A, trial: Some(Slot::B), tries: 2, min_version: 1_763_200_000, last: "pokus b".into() };
    let b = st.encode().unwrap();
    assert_eq!(b.len(), SIZE);
    assert_eq!(b.last(), Some(&b'\n'));
    assert!(b.starts_with(b"gen = 17\nactive = \"a\"\ntrial = \"b\"\n"));
    assert_eq!(SlotState::decode(&b).unwrap(), st);
    let st0 = SlotState::installed(5);
    assert_eq!(SlotState::decode(&st0.encode().unwrap()).unwrap(), st0);
}

#[test]
fn poskozena_kopie_neni_platna() {
    let b = SlotState::installed(5).encode().unwrap();
    // Kazdy zmeneny bajt pred koncem CRC = neplatna kopie (nebo stejna).
    for i in 0..SIZE {
        let mut x = b;
        x[i] ^= 0x01;
        if let Ok(st) = SlotState::decode(&x) {
            // Zmena ve vyplni za CRC stav nemeni.
            assert_eq!(st, SlotState::installed(5), "bajt {i}");
        }
    }
    assert_eq!(SlotState::decode(&b[..100]), Err(StateError::Size));
    assert_eq!(SlotState::decode(&[0u8; SIZE]), Err(StateError::Corrupt));
    assert_eq!(SlotState::decode(&[b' '; SIZE]), Err(StateError::Corrupt));
}

#[test]
fn platna_kopie_s_vyssim_gen_a_zapis_do_druhe() {
    let a = SlotState::installed(1);
    let b = a.next().unwrap();
    let (ea, eb) = (a.encode().unwrap(), b.encode().unwrap());
    assert_eq!(current(Some(&ea), Some(&eb)), Some((1, b.clone())));
    assert_eq!(current(Some(&eb), Some(&ea)), Some((0, b.clone())));
    // Poskozena novejsi kopie: plati starsi (vypadek pri zapisu).
    let mut torn = eb;
    torn[3] = b'X';
    assert_eq!(current(Some(&ea), Some(&torn)), Some((0, a)));
    assert_eq!(current(None, None), None);
    assert_eq!(write_index(0), 1);
    assert_eq!(write_index(1), 0);
}

#[test]
fn gen_pretece_bez_zapisu() {
    let mut st = SlotState::installed(1);
    st.generation = u64::MAX;
    assert_eq!(st.next(), Err(StateError::Exhausted));
    st.trial = Some(Slot::B);
    st.tries = 3;
    // Bez moznosti zapsat se nic nezkousi.
    assert_eq!(decide(&st, |_| true).slot, Slot::A);
    assert_eq!(decide(&st, |_| true).write, None);
}

#[test]
fn text_last_jen_ascii_a_kratky() {
    let mut st = SlotState::installed(1);
    st.last = "návrat".into();
    assert_eq!(st.encode(), Err(StateError::Text));
    st.last = String::from_utf8(vec![b'x'; 49]).unwrap();
    assert_eq!(st.encode(), Err(StateError::Text));
    st.last = "a\"b".into();
    assert_eq!(st.encode(), Err(StateError::Text));
}

#[test]
fn zavadec_spotrebuje_pokus_pred_startem_a_po_trech_se_vrati() {
    let mut st = SlotState::installed(1);
    st.trial = Some(Slot::B);
    st.tries = TRIES;
    let mut boots = 0;
    loop {
        let d = decide(&st, |_| true);
        let w = d.write.clone().expect("kazdy start zkouseni zapise stav");
        assert_eq!(w.generation, st.generation + 1);
        boots += 1;
        if d.trial {
            assert_eq!(d.slot, Slot::B);
            assert_eq!(w.tries, st.tries - 1, "pokus odecteny v zapisu pred startem");
            st = w;
            continue;
        }
        // Pokusy dosly: navrat na A a zapsana udalost.
        assert_eq!(d.slot, Slot::A);
        assert_eq!(w.trial, None);
        assert_eq!(w.last, "navrat a");
        st = w;
        break;
    }
    assert_eq!(boots, 4, "3 pokusy, pak navrat");
    // Dalsi start: jen A, nic se nezapisuje.
    assert_eq!(decide(&st, |_| true), crate::state::Boot { slot: Slot::A, trial: false, write: None });
}

#[test]
fn chybejici_slot_se_nezkousi() {
    let mut st = SlotState::installed(1);
    st.trial = Some(Slot::B);
    st.tries = 3;
    let d = decide(&st, |s| s == Slot::A);
    assert_eq!(d.slot, Slot::A);
    assert!(!d.trial);
    assert_eq!(d.write.unwrap().trial, None);
    // Chybi aktivni slot: druhy slot bez zapisu.
    let d = decide(&SlotState::installed(1), |s| s == Slot::B);
    assert_eq!(d.slot, Slot::B);
}

// --- manifest a podpis ---

const SECRET: [u8; 32] = [7; 32];

fn keys() -> Keys {
    Keys(vec![Key { id: "vyvoj".into(), public: public_key(&SECRET) }])
}

fn manifest() -> Manifest {
    Manifest {
        format: 1,
        system: "MagnumOpus".into(),
        arch: "x86_64".into(),
        version: 1_763_290_000,
        label: "0.1.0 cf963f2".into(),
        key: "vyvoj".into(),
        min_loader: crate::LOADER_WITH_SLOTS,
        built: "2026-11-16T10:00:00Z".into(),
        files: vec![
            FileEntry { name: "kernel.elf".into(), size: 4 << 20, sha256: Hasher::of(b"jadro") },
            FileEntry { name: "initfs.img".into(), size: 100 << 20, sha256: Hasher::of(b"initfs") },
        ],
    }
}

fn cx() -> Context<'static> {
    Context { arch: "x86_64", min_version: 1_763_200_000, loader_version: 2, slot_free: 250 << 20, cluster: 4096 }
}

#[test]
fn manifest_tam_a_zpet_a_podpis() {
    let m = manifest();
    let text = m.to_text();
    assert_eq!(Manifest::parse(text.as_bytes()).unwrap(), m);
    let sig = sign(text.as_bytes(), &SECRET);
    assert_eq!(verify(text.as_bytes(), &sig, &keys()).unwrap(), m);
    assert_eq!(m.check(&cx()), Ok(()));
}

#[test]
fn spatny_podpis_cizi_klic_zmeneny_bajt() {
    let text = manifest().to_text();
    let sig = sign(text.as_bytes(), &SECRET);
    // Zmeneny bajt manifestu (verze).
    let changed = text.replacen("1763290000", "1763290001", 1);
    assert_eq!(verify(changed.as_bytes(), &sig, &keys()), Err(Reject::BadSignature));
    // Podpis jinym klicem se stejnym id.
    let other = sign(text.as_bytes(), &[9; 32]);
    assert_eq!(verify(text.as_bytes(), &other, &keys()), Err(Reject::BadSignature));
    // Neznamy klic, zadne klice.
    assert_eq!(verify(text.as_bytes(), &sig, &Keys::default()), Err(Reject::UnknownKey));
    // Podpis bez domenoveho prefixu (stejny klic, jine pouziti).
    let raw = ed25519_dalek::Signer::sign(&ed25519_dalek::SigningKey::from_bytes(&SECRET), text.as_bytes()).to_bytes();
    assert_eq!(verify(text.as_bytes(), &raw, &keys()), Err(Reject::BadSignature));
    // Kratky a dlouhy podpis.
    assert_eq!(verify(text.as_bytes(), &sig[..63], &keys()), Err(Reject::BadSignature));
    assert_eq!(verify(text.as_bytes(), &[0u8; 65], &keys()), Err(Reject::TooBig));
}

#[test]
fn kontroly_pred_stazenim() {
    let m = manifest();
    let c = cx();
    assert_eq!(Manifest { arch: "aarch64".into(), ..m.clone() }.check(&c), Err(Reject::WrongArch));
    assert_eq!(Manifest { version: c.min_version, ..m.clone() }.check(&c), Err(Reject::OldVersion));
    assert_eq!(Manifest { version: 1, ..m.clone() }.check(&c), Err(Reject::OldVersion));
    assert_eq!(Manifest { min_loader: 3, ..m.clone() }.check(&c), Err(Reject::LoaderTooOld));
    assert_eq!(Manifest { format: 2, ..m.clone() }.check(&c), Err(Reject::Format));
    assert_eq!(Manifest { system: "Jiny".into(), ..m.clone() }.check(&c), Err(Reject::Format));
    let mut swapped = m.clone();
    swapped.files.reverse();
    assert_eq!(swapped.check(&c), Err(Reject::Files));
    let mut extra = m.clone();
    extra.files.push(FileEntry { name: "navic".into(), size: 1, sha256: [0; 32] });
    assert_eq!(extra.check(&c), Err(Reject::Files));
    // Misto: 4 MiB + 100 MiB se do 104 MiB - 1 nevejde.
    assert_eq!(m.check(&Context { slot_free: (104 << 20) - 1, ..c }), Err(Reject::NoSpace));
    assert_eq!(m.check(&Context { slot_free: 104 << 20, ..c }), Ok(()));
    // Zaokrouhleni na clustery.
    let tiny = Manifest { files: vec![FileEntry { name: "kernel.elf".into(), size: 1, sha256: [0; 32] }, FileEntry { name: "initfs.img".into(), size: 4097, sha256: [0; 32] }], ..m };
    assert_eq!(tiny.needed(4096), 3 * 4096);
}

#[test]
fn rozbor_odmita_nesmysly() {
    let bad: &[&str] = &[
        "",
        "format = 1\n",
        "format = -1\n",
        "format = 1x\n",
        "[[jine]]\n",
        "[file]\n",
        "format = \"a\\\"b\"\n",
        "Format = 1\n",
        "format = 1\nformat = 1\n",
        "a = {x = 1}\n",
        "a = [1, 2]\n",
        "a = \"bez konce\n",
        "a = \"x\" navic\n",
        "a = 99999999999999999999999\n",
    ];
    for b in bad {
        assert!(Manifest::parse(b.as_bytes()).is_err(), "{b:?}");
    }
    // Neznamy klic se neignoruje.
    let t = manifest().to_text() + "navic = 1\n";
    assert_eq!(Manifest::parse(t.as_bytes()), Err(Reject::Syntax));
    // Limity.
    let big = "# ".to_string() + &"x".repeat(crate::limits::MANIFEST_MAX);
    assert_eq!(Manifest::parse(big.as_bytes()), Err(Reject::TooBig));
    let line = "label = \"".to_string() + &"x".repeat(600) + "\"\n";
    assert_eq!(Manifest::parse(line.as_bytes()), Err(Reject::TooBig));
    let many = manifest().to_text() + &"\n[[file]]\nname = \"x\"\nsize = 1\nsha256 = \"00\"\n".repeat(9);
    assert!(Manifest::parse(many.as_bytes()).is_err());
    // Verze vetsi nez slot na ESP 1 GiB (504 MiB): jadro 4 MiB + initfs.
    let mut m = manifest();
    m.files[1].size = crate::limits::SLOT_BYTES - (4 << 20);
    assert_eq!(Manifest::parse(m.to_text().as_bytes()).unwrap(), m);
    m.files[1].size += 1;
    assert_eq!(Manifest::parse(m.to_text().as_bytes()), Err(Reject::Files));
    // Komentare a CRLF projdou.
    let crlf = manifest().to_text().replace('\n', "\r\n").replacen("format = 1", "format = 1  # verze formatu", 1);
    assert_eq!(Manifest::parse(crlf.as_bytes()).unwrap(), manifest());
}

#[test]
fn seznam_klicu() {
    let k = keys();
    assert_eq!(Keys::parse(k.to_text().as_bytes()).unwrap(), k);
    assert_eq!(Keys::parse(b"").unwrap(), Keys::default());
    let dup = k.to_text() + &k.to_text().replace("# Verejne klice aktualizaci systemu (docs/cs/aktualizace.md)\n", "");
    assert_eq!(Keys::parse(dup.as_bytes()), Err(Reject::Syntax));
    assert_eq!(Keys::parse(b"[[key]]\nid = \"a\"\npublic = \"00\"\n"), Err(Reject::Syntax));
    assert_eq!(Keys::parse(b"id = \"a\"\n"), Err(Reject::Syntax));
}

// --- kanal init <-> updated ---

#[test]
fn zpravy_kanalu_updated() {
    use crate::control::{Request, Summary, parse_reply, reply};
    for r in [Request::Status, Request::Check, Request::Install { token: [7; 16] }, Request::RollbackInfo, Request::Rollback { token: [1; 16] }, Request::Confirm, Request::Server { url: "http://10.0.2.2:8740/a".into() }] {
        assert_eq!(Request::decode(&r.encode()), Some(r));
    }
    for bad in [&b"install 12"[..], b"status x", b"neco", b"install zz00000000000000000000000000000000"] {
        assert_eq!(Request::decode(bad), None);
    }
    let s = Summary { version: 5, size: 7, manifest_sha256: [3; 32], label: "0.1.0 abc def".into() };
    assert_eq!(Summary::decode(&s.encode()), Some(s));
    assert_eq!(parse_reply(&reply(&Ok("x y".into()))), Ok("x y".into()));
    assert_eq!(parse_reply(&reply(&Ok(String::new()))), Ok(String::new()));
    assert_eq!(parse_reply(&reply(&Err("spatne".into()))), Err("spatne".into()));
}
