//! Dohoda mezi bootovacim CPU (BSP) a startujicim CPU (AP), oddelena od
//! jadra kvuli testum na hostiteli (vlakna misto CPU).
//!
//! Pravidlo: v ranem startu nikdo neceka bez terminu. Kazde cekani ma
//! termin a kazde "vzdavam to" rozhoduje jedina atomicka operace (CAS), takze
//! obe strany se vzdy shodnou, jak to dopadlo:
//!
//! - [`Claim`]: prevzeti startu. BSP ceka na ohlaseni s terminem; po terminu
//!   start zrusi. AP, ktery nabehne pozde, to pozna a zastavi se (nesmi
//!   sahnout na planovac ani na data, ktera BSP mezitim dal dalsimu CPU).
//! - [`ClockSync`]: mereni posunu citace cyklu (x86: TSC) noveho CPU proti
//!   BSP a predani korekce. Kterakoli strana muze po terminu prestat;
//!   druha to pozna a pokracuje bez korekce.
//!
//! Zpravy nesou index CPU (`index >= 1`, BSP ma 0), takze opozdeny AP
//! nikdy neodpovi na mereni jineho CPU. Cas (ns) a citac predava volajici.

#![cfg_attr(not(test), no_std)]

mod claim;
mod clock_sync;

pub use claim::Claim;
pub use clock_sync::{Answer, ClockSync, Measure};

#[cfg(test)]
mod tests;
