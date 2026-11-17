//! Start ostatnich CPU.
//!
//! Mechanismus startu (x86: INIT-SIPI s trampolinou, aarch64: PSCI) je
//! v `arch` (`api::Smp`); tady je poradi, zasobniky, cekani na ohlaseni
//! a srovnani citace cyklu.
//!
//! V ranem startu se nikdy neceka bez terminu (dohoda BSP a AP je
//! v `libs/apstart`): CPU, ktere se neohlasi, se preskoci a system bezi
//! s mene CPU; CPU, ktere neodpovi na mereni citace, bezi bez kontroly.

mod clock_sync;

use core::sync::atomic::{AtomicU64, Ordering};

use apstart::Claim;
use boot_info::BootInfo;

use crate::acpi::Platform;
use crate::arch::{self, CpuStartResult, CpuStarterOps};
use crate::mm::KernelStack;
use crate::{log, sched};

/// Kdo se prave startuje (index CPU) a jestli uz se ohlasil.
static CLAIM: Claim = Claim::new();
/// Index posledniho CPU, ktere je uz v planovaci (`sched::init_cpu`).
static READY: AtomicU64 = AtomicU64::new(0);

/// Nastartuje vsechna CPU z ACPI krome aktualniho. Vraci pocet bezicich CPU.
pub fn start_secondary_cpus(platform: &Platform, boot_info: &BootInfo) -> usize {
    let bsp = arch::cpu_hw_id();
    // SAFETY: jednou, na bootovacim CPU, pamet je inicializovana.
    let Some(mut starter) = (unsafe { arch::prepare_cpu_start(boot_info) }) else {
        return 1;
    };

    let mut index = 1;
    let mut skipped = 0usize;
    for cpu in platform.cpus.iter().filter(|c| c.hw_id != bsp) {
        if index >= sched::MAX_CPUS {
            log::warn!(
                "vic CPU nez {} - dalsi nespoustim",
                sched::MAX_CPUS
            );
            break;
        }
        let Some(stack) = KernelStack::new() else {
            log::error!("nedostatek pameti pro zasobnik CPU {}", cpu.hw_id);
            break;
        };
        let id = index as u64;
        CLAIM.expect(id);
        let mut result = starter.start(cpu.hw_id, stack.top(), ap_entry, id, || {
            CLAIM.started(id) && READY.load(Ordering::Acquire) == id
        });
        if result == CpuStartResult::TimedOut && !CLAIM.give_up(id) {
            // Ohlasilo se (start je jeho), jen jeste nedokoncilo
            // `init_cpu`: bezi normalne.
            result = CpuStartResult::Started;
        }
        if result == CpuStartResult::Failed {
            // CPU zasobnik ani data startu nepouzije (duvod zalogovala
            // architektura): uvolnit a zkusit dalsi CPU.
            drop(stack);
            skipped += 1;
            continue;
        }
        // Zasobnik patri novemu CPU navzdy - i kdyz se neohlasilo vcas, muze
        // jeste nabehnout a zasobnik pouzit, takze ho nesmime uvolnit.
        core::mem::forget(stack);
        if result == CpuStartResult::TimedOut {
            // Start je zruseny (`give_up`): pozdni CPU se v `ap_entry`
            // zastavi. Architektura ho zkusi zastavit hned a dalsimu CPU da
            // cista data startu (stara si pozdni CPU muze jeste cist).
            skipped += 1;
            log::error!(
                "CPU s {} {} se neohlasilo do terminu: preskakuji ho, system pobezi s mene CPU",
                arch::HW_ID_NAME,
                cpu.hw_id
            );
            if !starter.abandon(cpu.hw_id) {
                log::error!("dalsi CPU nestartuji (nejsou cista data startu)");
                return index;
            }
            continue;
        }
        if !arch::CYCLE_COUNTER_SYNCED {
            clock_sync::measure_and_fix(id, cpu.hw_id);
        }
        index += 1;
    }
    if skipped == 0 {
        starter.finish();
    }
    index
}

extern "C" fn ap_entry(index: u64) -> ! {
    // Prvni krok: start uz mohl BSP zrusit (CPU nabehlo pozde). Pak na nic
    // sdileneho nesahat - index ani data startu uz nejsou nase.
    if !CLAIM.arrive(index) {
        arch::halt_forever();
    }
    arch::clear_cpu_local();
    // SAFETY: prvni kod na novem CPU, preruseni jsou zakazana.
    unsafe { arch::init_ap_cpu() };
    sched::init_cpu(index as usize, arch::cpu_hw_id());
    READY.store(index, Ordering::Release);
    if !arch::CYCLE_COUNTER_SYNCED {
        clock_sync::answer(index);
    }
    log::debug!(
        "CPU {index} ({} {}) bezi",
        arch::HW_ID_NAME,
        arch::cpu_hw_id()
    );
    sched::idle_loop()
}
