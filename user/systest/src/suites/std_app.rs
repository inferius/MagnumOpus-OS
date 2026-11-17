//! Aplikace se `std` (cil magnumopus, docs/cs/rust-std.md): spusteni
//! `hello-std` s blokem parametru, stdout a stderr jako kanaly proudu
//! bajtu a vlastni relaci FS. Overuje std nad libos: argumenty
//! a prostredi, cas, `HashMap`, vlakna s `Mutex`/`Condvar`/TLS, soubory.
//! A primo syscally, na kterych std stoji: futex a registr vlakna (TLS).

use alloc::string::String;
use alloc::{format, vec};
use core::sync::atomic::{AtomicU32, Ordering};
use core::time::Duration;

use libos::abi::params::tag;
use libos::spawn::StartHandle;
use libos::{Error, Startup, sys, time};

use super::{Test, TestResult, devices, fail};
pub(super) use testkit::stdapp::{run_std_app, start_std_app};
use crate::{check, check_eq};

pub const TESTS: &[Test] = &[
    ("futex: wait, wake, vyprseni, neznama operace", futex),
    ("registr vlakna: vlastni hodnota kazdeho vlakna", thread_pointer),
    ("hello-std: argumenty, vlakna, TLS, soubory", hello_std),
    ("uklid: pracovni soubory sady", uklid),
];

/// Hodnota se nezmenila -> spani do terminu; jina hodnota -> hned zpet;
/// `FUTEX` `WAKE` probudi cekajici vlakno.
fn futex(_: &Startup) -> TestResult {
    static WORD: AtomicU32 = AtomicU32::new(0);
    let start = time::now();
    let r = sys::futex_wait(&WORD, 0, time::deadline_after(Duration::from_millis(30)));
    check_eq!(r, Err(Error::TimedOut), "cekani bez probuzeni");
    check!(time::now() - start >= 30_000_000, "vyprseni pred terminem");
    check_eq!(sys::futex_wait(&WORD, 1, u64::MAX), Ok(()), "jina hodnota = hned zpet");
    check_eq!(sys::futex_wake(&WORD, 1), 0, "nikdo neceka");
    let waiter = libos::thread::spawn("futex-test", || {
        while WORD.load(Ordering::Acquire) == 0 {
            let _ = sys::futex_wait(&WORD, 0, time::deadline_after(Duration::from_secs(10)));
        }
    })
    .map_err(|e| fail("vlakno", e))?;
    // Vlakno nejspis uz spi; i kdyby ne, smycka podminku overi.
    time::sleep(Duration::from_millis(20));
    WORD.store(1, Ordering::Release);
    let _ = sys::futex_wake(&WORD, u32::MAX);
    waiter.join(Some(time::deadline_after(Duration::from_secs(5)))).map_err(|e| fail("probuzeni vlakna", e))?;
    check_eq!(sys::futex_wait(&WORD, 0, 0).err(), None, "hodnota 1");
    // Nezarovnana adresa: syrovy syscall (reference na nezarovnany
    // AtomicU32 by byla v Rustu nedefinovana).
    let addr = WORD.as_ptr() as u64 + 1;
    // SAFETY: jadro adresu jen zkontroluje a odmitne, nic necte ani nepise.
    let r = unsafe { sys::raw(libos::abi::syscall::FUTEX, libos::abi::syscall::futex_op::WAIT, addr, 0, 0, 0, 0) };
    check_eq!(libos::abi::error::decode(r).err(), Some(Error::InvalidArgs), "nezarovnana adresa");
    // SAFETY: neznama operace; jadro ji odmitne bez pristupu do pameti.
    let r = unsafe { sys::raw(libos::abi::syscall::FUTEX, 7, WORD.as_ptr() as u64, 0, 0, 0, 0) };
    check_eq!(libos::abi::error::decode(r).err(), Some(Error::InvalidArgs), "neznama operace");
    Ok(())
}

/// Precte registr ukazatele vlakna.
fn read_tp() -> u64 {
    let v: u64;
    #[cfg(target_arch = "x86_64")]
    // SAFETY: RDFSBASE neni povolene; TP ukazuje na slovo testu, ve
    // kterem je adresa sama (`fs:0` = TP), cteni platne pameti.
    unsafe {
        core::arch::asm!("mov {}, fs:0", out(reg) v, options(nostack, readonly, preserves_flags));
    }
    #[cfg(target_arch = "aarch64")]
    // SAFETY: cteni registru TPIDR_EL0 z EL0 je povolene.
    unsafe {
        core::arch::asm!("mrs {}, tpidr_el0", out(reg) v, options(nomem, nostack, preserves_flags));
    }
    v
}

/// Dve vlakna nastavi ruzne TP a po prepinani (yield, spani) kazde cte
/// svoje. Na x86_64 TP ukazuje na slovo s vlastni adresou (`fs:0`).
fn thread_pointer(_: &Startup) -> TestResult {
    fn run(slot: &'static mut [u64; 2]) -> Result<(), String> {
        let tp = slot.as_ptr() as u64;
        slot[0] = tp;
        sys::thread_set_pointer(tp).map_err(|e| fail("THREAD_SET_POINTER", e))?;
        for _ in 0..50 {
            sys::thread_yield();
            time::sleep(Duration::from_micros(200));
            let got = read_tp();
            if got != tp {
                return Err(format!("TP {got:#x} misto {tp:#x}"));
            }
        }
        // Init (no_std) TP jinak nepouziva: vratit 0.
        let _ = sys::thread_set_pointer(0);
        Ok(())
    }
    static mut SLOTS: [[u64; 2]; 2] = [[0; 2]; 2];
    // SAFETY: kazde vlakno dostane jiny prvek; po join uz je nikdo nepouziva.
    let (a, b) = unsafe { (&mut *(&raw mut SLOTS[0]), &mut *(&raw mut SLOTS[1])) };
    let other = libos::thread::spawn("tp-test", move || {
        if let Err(e) = run(b) {
            libos::println!("init: registr vlakna (druhe vlakno): {e}");
            libos::exit(98);
        }
    })
    .map_err(|e| fail("vlakno", e))?;
    let mine = run(a);
    other.join(Some(time::deadline_after(Duration::from_secs(10)))).map_err(|e| fail("join", e))?;
    mine?;
    check_eq!(sys::thread_set_pointer(u64::MAX).err(), Some(Error::InvalidArgs), "adresa mimo userspace");
    Ok(())
}

/// Vsechny zpravy z kanalu proudu az do jeho zavreni.

fn hello_std(s: &Startup) -> TestResult {
    let fs = devices().and_then(|d| d.fs.as_ref()).ok_or("sluzba fsd nebezi")?;
    match fs.create("/std-test", fsproto::kind::DIR) {
        Ok(()) | Err(Error::AlreadyExists) => {}
        Err(e) => return Err(fail("adresar /std-test", e)),
    }
    let own = fs.connect().map_err(|e| fail("relace fsd", e))?;
    let run = run_std_app(
        s,
        "hello-std",
        &["alfa", "beta"],
        &["HELLO=svet", "HELLO_DIR=/std-test"],
        vec![StartHandle::tagged(tag::FS, own.into_channel().into_handle())],
        Duration::from_secs(120),
    )?;
    run.expect("hello-std", &["args_env", "time", "hashmap", "threads", "files"])?;
    check!(run.stdout.contains("argumenty: alfa beta"), "argumenty ve vystupu");
    Ok(())
}

/// Posledni test sady: smaze pracovni slozka programu std (`state.rs` jinak sadu
/// oznaci za selhanou; bezi i po chybe drivejsich testu).
fn uklid(_: &Startup) -> TestResult {
    super::restore::remove_paths(&["/std-test"])
}
