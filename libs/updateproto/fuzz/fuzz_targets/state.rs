//! Stav slotu z ESP (muze byt poskozeny nebo podvrzeny): rozbor
//! a rozhodnuti zavadece nesmi spadnout.
#![no_main]

use libfuzzer_sys::fuzz_target;
use updateproto::state::{SIZE, SlotState, current, decide};

fuzz_target!(|data: &[u8]| {
    let (a, b) = data.split_at(data.len().min(SIZE));
    if let Some((_, st)) = current(Some(a), Some(b)) {
        let d = decide(&st, |_| true);
        if let Some(w) = d.write {
            // Zapsany stav jde znovu precist.
            let e = w.encode().expect("stav ze zavadece jde zapsat");
            assert_eq!(SlotState::decode(&e).ok(), Some(w));
        }
    }
});
