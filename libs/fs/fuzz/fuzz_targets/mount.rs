//! Nas FS z ciziho disku: pripojeni, strom, cteni, kontrola a male zmeny
//! s commitem (fsd pripojuje cizi disk pro zapis).
#![no_main]

use fs::{BLOCK_SIZE, Fs, Kind, MemDevice};
use libfuzzer_sys::fuzz_target;

fn walk(f: &mut Fs<MemDevice>, path: &str, depth: u32, budget: &mut u32) {
    let Ok(list) = f.list(path) else { return };
    for e in list {
        if *budget == 0 {
            return;
        }
        *budget -= 1;
        let p = if path == "/" { format!("/{}", e.name) } else { format!("{path}/{}", e.name) };
        let _ = f.stat(&p);
        match e.kind {
            Kind::Dir if depth < 6 => walk(f, &p, depth + 1, budget),
            Kind::File => {
                let _ = f.read(&p, 0, 4096);
            }
            _ => {}
        }
    }
}

fuzz_target!(|data: &[u8]| {
    let mut d = data.to_vec();
    let rem = d.len() % BLOCK_SIZE;
    if rem != 0 {
        d.resize(d.len() + BLOCK_SIZE - rem, 0);
    }
    let mut dev = MemDevice::new(0);
    dev.data = d;
    let Ok(mut f) = Fs::mount(dev) else { return };
    let _ = f.stat("/");
    let mut budget = 300;
    walk(&mut f, "/", 0, &mut budget);
    let _ = f.check(false);
    let _ = f.create("/fz", Kind::File);
    let _ = f.write("/fz", 0, &[7u8; 9000]);
    let _ = f.create("/fzd", Kind::Dir);
    let _ = f.commit();
});
