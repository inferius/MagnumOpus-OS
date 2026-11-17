//! Prevzeti startu jednoho CPU.

use core::sync::atomic::{AtomicU64, Ordering};

/// Nikdo se nestartuje (nebo BSP start zrusil).
const IDLE: u64 = 0;

fn waiting(index: u64) -> u64 {
    debug_assert!(index >= 1 && index < 1 << 62);
    index << 1
}

fn running(index: u64) -> u64 {
    index << 1 | 1
}

/// Stav startu prave jednoho CPU (BSP startuje CPU po jednom).
///
/// Poradi: BSP [`expect`](Self::expect) -> pokyn ke startu -> AP
/// [`arrive`](Self::arrive) -> BSP vidi [`started`](Self::started). Po
/// terminu BSP zavola [`give_up`](Self::give_up): bud start zrusi (AP, ktery
/// dorazi pozde, dostane z `arrive` false a zastavi se), nebo zjisti, ze AP
/// mezitim dorazil (pak CPU bezi normalne).
pub struct Claim(AtomicU64);

impl Claim {
    pub const fn new() -> Self {
        Self(AtomicU64::new(IDLE))
    }

    /// BSP: ceka se na CPU s indexem `index` (`>= 1`).
    pub fn expect(&self, index: u64) {
        self.0.store(waiting(index), Ordering::Release);
    }

    /// AP: ohlaseni. `false` = BSP start uz zrusil (nebo ceka na jine CPU):
    /// AP se musi zastavit a na nic sdileneho nesahat.
    pub fn arrive(&self, index: u64) -> bool {
        self.0
            .compare_exchange(waiting(index), running(index), Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
    }

    /// BSP: ohlasil se uz CPU `index`?
    pub fn started(&self, index: u64) -> bool {
        self.0.load(Ordering::Acquire) == running(index)
    }

    /// BSP po terminu: `true` = start zrusen (CPU nepobezi), `false` = CPU
    /// se mezitim ohlasilo a bezi.
    pub fn give_up(&self, index: u64) -> bool {
        match self.0.compare_exchange(waiting(index), IDLE, Ordering::AcqRel, Ordering::Acquire) {
            Ok(_) => true,
            Err(now) => now != running(index),
        }
    }
}

impl Default for Claim {
    fn default() -> Self {
        Self::new()
    }
}
