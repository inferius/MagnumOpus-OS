//! Kontrola a korekce posunu citace cyklu (x86: TSC) noveho CPU proti BSP.
//! Na architekturach se zarucene synchronnim citacem
//! (`arch::CYCLE_COUNTER_SYNCED`, napr. aarch64) se nepouziva.
//!
//! Hodiny jadra predpokladaji stejny citac na vsech CPU. Firmware ho
//! obvykle synchronizuje, ale neni to zaruceno. Dohodu BSP a AP (kola
//! mereni, predani korekce) dela `apstart::ClockSync`: obe strany cekaji
//! jen do terminu a kdyz to jedna vzda, druha to pozna. Na pretizenem
//! hostiteli (QEMU) se tak start nezasekne, jen se citac nezkontroluje.

use apstart::{Answer, ClockSync, Measure};

use crate::{arch, log};

const ROUNDS: u64 = 8;
/// Jak dlouho BSP ceka na odpovedi AP (mereni i prevzeti korekce zvlast).
const BSP_TIMEOUT_NS: u64 = 500_000_000;
/// Jak dlouho AP ceka na mereni: dele nez BSP, ten si startu AP vsimne
/// az po chvili (kontroluje ho po 200 us, na hostiteli i pozdeji).
const AP_TIMEOUT_NS: u64 = 1_000_000_000;

static SYNC: ClockSync = ClockSync::new();

fn deadline(timeout: u64) -> u64 {
    arch::now_ns().saturating_add(timeout)
}

/// Strana BSP: zmeri posun prave nastartovaneho AP `index` a preda mu
/// korekci. Vse s terminem.
pub fn measure_and_fix(index: u64, hw_id: u32) {
    let m = SYNC.measure(index, ROUNDS, deadline(BSP_TIMEOUT_NS), arch::now_ns, arch::cycle_counter);
    let (offset, window) = match m {
        Measure::Offset { offset, window } => (offset, window),
        Measure::ApGaveUp => {
            log::warn!(
                "citac cyklu CPU ({} {hw_id}) nezmeren: CPU mereni vzdalo (BSP se k nemu dostal pozde), pokracuji bez kontroly",
                arch::HW_ID_NAME
            );
            return;
        }
        Measure::TimedOut => {
            log::warn!(
                "citac cyklu CPU ({} {hw_id}) nezmeren: CPU neodpovedelo do {} ms, pokracuji bez kontroly",
                arch::HW_ID_NAME,
                BSP_TIMEOUT_NS / 1_000_000
            );
            return;
        }
    };
    let fix = if offset.unsigned_abs() > window {
        log::warn!(
            "citac cyklu CPU ({} {hw_id}) je posunuty o {offset} tiku proti BSP (nejistota {window}), opravuji",
            arch::HW_ID_NAME
        );
        -offset
    } else {
        log::debug!(
            "citac cyklu CPU ({} {hw_id}): posun {offset} tiku, v ramci nejistoty {window}",
            arch::HW_ID_NAME
        );
        0
    };
    if !SYNC.publish(index, fix, deadline(BSP_TIMEOUT_NS), arch::now_ns) && fix != 0 {
        log::warn!(
            "CPU ({} {hw_id}) korekci citace cyklu neprevzalo do terminu: cas na nem bude posunuty",
            arch::HW_ID_NAME
        );
    }
}

/// Strana AP `index`: odpovida na mereni a aplikuje korekci.
pub fn answer(index: u64) {
    match SYNC.answer(index, ROUNDS, deadline(AP_TIMEOUT_NS), arch::now_ns, arch::cycle_counter) {
        Answer::Fix(fix) => {
            if fix != 0 && !arch::adjust_cycle_counter(fix) {
                log::error!(
                    "CPU neumi opravit citac cyklu (posun {} tiku): cas na tomto CPU bude posunuty",
                    -fix
                );
            }
        }
        Answer::TimedOut => {
            log::warn!(
                "mereni posunu citace cyklu neprobehlo do {} ms, pokracuji bez nej",
                AP_TIMEOUT_NS / 1_000_000
            )
        }
        Answer::Abandoned => log::warn!("mereni posunu citace cyklu zrusil BSP, pokracuji bez nej"),
    }
}
