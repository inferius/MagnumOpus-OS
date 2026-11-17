//! Spolecne pro cile volfs: obraz -> medium v pameti, pruchod stromem
//! (cteni) a male zmeny (zapis), jak by je delal fsd.

use volfs::Volume;
use volfs::dev::MemDisk;
use volproto::kind;

/// Obraz zarovnany na sektory (zbytek nulami).
pub fn disk(data: &[u8]) -> MemDisk {
    let mut d = data.to_vec();
    let rem = d.len() % 512;
    if rem != 0 {
        d.resize(d.len() + 512 - rem, 0);
    }
    MemDisk { data: d, ss: 512, writes: 0 }
}

/// Projde strom (nejvys `budget` polozek, hloubka 6) a cte soubory.
pub fn walk(v: &mut dyn Volume, path: &str, depth: u32, budget: &mut u32) {
    let Ok(list) = v.list(path) else { return };
    for (name, st) in list {
        if *budget == 0 {
            return;
        }
        *budget -= 1;
        let p = if path == "/" { format!("/{name}") } else { format!("{path}/{name}") };
        let _ = v.stat(&p);
        if st.kind == kind::DIR {
            if depth < 6 {
                walk(v, &p, depth + 1, budget);
            }
        } else {
            let _ = v.read(&p, 0, 4096);
            if st.size > 4096 {
                let _ = v.read(&p, st.size - 100, 4096);
            }
        }
    }
}

/// Zmeny na poskozenem svazku (flashka se pripojuje pro zapis).
pub fn mutate(v: &mut dyn Volume) {
    let _ = v.create("/fz.txt", kind::FILE, false);
    let _ = v.write("/fz.txt", 0, &[7u8; 5000]);
    let _ = v.set_len("/fz.txt", 100);
    let _ = v.create("/fzd", kind::DIR, false);
    let _ = v.rename("/fz.txt", "/fzd/b.txt", true);
    let _ = v.list("/fzd");
    let _ = v.remove("/fzd/b.txt");
    let _ = v.remove("/fzd");
    // Prvni existujici soubor: zapis doprostred a zkraceni.
    if let Ok(list) = v.list("/") {
        if let Some((name, st)) = list.into_iter().find(|(_, s)| s.kind == kind::FILE) {
            let p = format!("/{name}");
            let _ = v.write(&p, st.size / 2, b"fuzz");
            let _ = v.set_len(&p, st.size / 3);
        }
    }
    let _ = v.sync();
    let _ = v.unmount();
}

pub fn exercise(v: &mut dyn Volume, write: bool) {
    let _ = v.info();
    let mut budget = 400;
    walk(v, "/", 0, &mut budget);
    if write {
        mutate(v);
    }
}
