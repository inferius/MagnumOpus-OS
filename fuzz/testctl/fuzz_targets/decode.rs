// Vygenerovano (`cargo xtask idl`); rucne neupravovat.
#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let n = data.first().map_or(0, |b| usize::from(*b % 4));
    let rest = data.get(1..).unwrap_or(&[]);
    let _ = testctl::idl::FromInit::<u32>::decode(rest, vec![0u32; n], testctl::idl::VERSION, &|_, _, _| true);
    let _ = testctl::idl::FromSystest::decode::<u32>(rest, vec![0u32; n], testctl::idl::VERSION, &|_, _, _| true);
});
