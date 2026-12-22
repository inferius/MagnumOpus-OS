//! Skupiny sad testu userspace a limity sad.
//!
//! Plny beh `cargo xtask test` pusti sady po skupinach, kazdou ve vlastnim
//! startu QEMU (novy obraz, novy datovy disk): kratsi behy, zaseknuti
//! zasahne jen jednu skupinu a po cervenem behu jde pustit jen selhanou
//! (`--group <jmeno>`). Uvnitr skupiny bezi sady v poradi `SUITES` initu
//! (`user/init/src/tests/mod.rs`); sady, ktere zavisi na stavu z drivejsi
//! sady stejneho startu, musi byt ve stejne skupine (host test
//! `testgroups_tests.rs` hlida pokryti a poradi).
//!
//! Limit sady hlida `testwatch.rs`: sada, ktera bezi dele, je zaseknuta
//! (hlaska rekne ktera a posledni hotovy test).

use std::time::Duration;

pub struct Group {
    pub name: &'static str,
    /// Sady v poradi `SUITES` initu.
    pub suites: &'static [&'static str],
}

/// Skupiny plneho behu. Casy z aarch64 pod TCG (17. 11.): zaklad ~130 s,
/// sit a sluzby ~70 s, gui ~300 s, konec ~40 s.
pub const GROUPS: &[Group] = &[
    Group {
        name: "zaklad",
        // Jadro procesu, ovladace, FS, ucty, zarizeni a media; "vykon FS"
        // meri radek shellu na svazku po testech FS, proto tady (bezi az za
        // nimi, poradi dava SUITES).
        suites: &[
            "zaklad",
            "pamet",
            "ipc",
            "udalosti a nahoda",
            "ploty",
            "dma",
            "procesy",
            "joby",
            "ovladace",
            "ovladace z manifestu",
            "disky",
            "vymenna media",
            "oznameni",
            "stahovani",
            "sitove karty",
            "acpi",
            "diagnostika",
            "souborovy system",
            "std",
            "ucty",
            "vstup",
            "usb",
            "zvuk",
            "media",
            "media ffmpeg",
            "historie FS",
            "opakovany-start",
            "data FS",
            "cas",
            "synchronizace casu",
            "vykon FS",
        ],
    },
    Group {
        name: "sit",
        // Sit, std/cstd/cpp, supervisor, obnova sluzeb, shell a ulohy.
        suites: &[
            "firewall",
            "sit",
            "std sit",
            "std procesy",
            "std porty",
            "cstd",
            "cstd sit",
            "cstd porty",
            "cstd dyn",
            "cpp",
            "sit soubeh",
            "sit pripravenost",
            "sit loopback",
            "TLS a HTTP",
            "sifrovane DNS",
            "supervisor",
            "obnova sluzeb",
            "shell",
            "ulohy",
        ],
    },
    Group {
        name: "gui",
        // Vulkan a displej pred GUI (render uzel, nastaveni obrazu), SDL
        // sdili okno kompozitoru se sadou gui. Prohlizec (okno, jen s
        // `--extra`, jinak se preskoci) za nimi.
        suites: &["vulkan", "displej", "agent AI", "gui", "sdl", "prohlizec"],
    },
    Group {
        name: "konec",
        // Sit potomka stejne aplikace, SSH, obnova zvuku a posledni
        // "obnova fsd" (zabije hlavni fsd).
        suites: &["sit potomka", "ssh", "obnova zvuku", "obnova fsd"],
    },
];

/// Sady jen na vyzadani (`ON_REQUEST` initu, host test hlida shodu):
/// v zadne skupine (`aktualizace` pousti vlastni krok `updatetest.rs`).
pub const ON_REQUEST: &[&str] = &["wine", "aktualizace"];

/// Vychozi limit sady: nejdelsi bezna sada pod TCG na aarch64 ~40 s.
pub const SUITE_LIMIT: Duration = Duration::from_secs(300);

/// Delsi limity s duvodem.
const LIMITS: &[(&str, u64, &str)] = &[
    // aarch64 TCG ~250 s (kresleni a snimky v softwaru), pod zatezi vic.
    ("gui", 1200, "kresleni GUI v emulaci"),
    ("sdl", 600, "okno SDL a prehravani"),
    ("vymenna media", 600, "pripojovani flashek pres QMP"),
    // Prefix Wine (wineboot, registrace DLL) trva v TCG minuty.
    ("wine", 1800, "zalozeni prefixu Wine"),
];

/// Limit sady `name`.
pub fn suite_limit(name: &str) -> Duration {
    LIMITS.iter().find(|(n, _, _)| *n == name).map_or(SUITE_LIMIT, |(_, s, _)| Duration::from_secs(*s))
}

/// Skupina podle jmena.
pub fn by_name(name: &str) -> Option<&'static Group> {
    GROUPS.iter().find(|g| g.name == name)
}

/// Sady skupin `names` (oddelene carkou), nebo chyba se seznamem skupin.
pub fn suites_of(names: &str) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    for n in names.split(',').map(str::trim).filter(|n| !n.is_empty()) {
        let g = by_name(n).ok_or_else(|| {
            format!("neznama skupina '{n}' (skupiny: {})", GROUPS.iter().map(|g| g.name).collect::<Vec<_>>().join(", "))
        })?;
        out.extend(g.suites.iter().map(|s| s.to_string()));
    }
    Ok(out)
}

#[cfg(test)]
#[path = "testgroups_tests.rs"]
mod tests;
