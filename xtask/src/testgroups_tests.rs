use super::*;

/// Jmena sad z `SUITES` initu v poradi (zdrojovy text, bez duplicit).
fn init_suites() -> Vec<String> {
    let path = crate::workspace_root().join("user/init/src/tests/mod.rs");
    let src = std::fs::read_to_string(&path).unwrap();
    let start = src.find("const SUITES").expect("SUITES v initu");
    let end = start + src[start..].find("];").unwrap();
    let mut out: Vec<String> = Vec::new();
    for line in src[start..end].lines() {
        let line = line.trim();
        if let Some(rest) = line.strip_prefix("(\"")
            && let Some((name, _)) = rest.split_once('"')
            && !out.iter().any(|s| s == name)
        {
            out.push(name.to_string());
        }
    }
    out
}

#[test]
fn every_suite_in_exactly_one_group() {
    let suites = init_suites();
    assert!(suites.len() > 40, "{suites:?}");
    for s in &suites {
        let n = GROUPS.iter().filter(|g| g.suites.contains(&s.as_str())).count();
        let on_request = ON_REQUEST.contains(&s.as_str());
        assert_eq!(n + usize::from(on_request), 1, "sada '{s}': ve {n} skupinach (na vyzadani: {on_request})");
    }
    for g in GROUPS {
        for s in g.suites {
            assert!(suites.iter().any(|x| x == s), "skupina {}: sada '{s}' v SUITES initu neni", g.name);
        }
    }
}

#[test]
fn on_request_matches_init() {
    let src = std::fs::read_to_string(crate::workspace_root().join("user/init/src/tests/mod.rs")).unwrap();
    let line = src.lines().find(|l| l.starts_with("const ON_REQUEST")).expect("ON_REQUEST v initu");
    let names: Vec<&str> = line.split('"').skip(1).step_by(2).collect();
    assert_eq!(names, ON_REQUEST);
}

#[test]
fn group_order_follows_init() {
    let suites = init_suites();
    let pos = |s: &str| suites.iter().position(|x| x == s).unwrap();
    for g in GROUPS {
        for w in g.suites.windows(2) {
            assert!(pos(w[0]) < pos(w[1]), "skupina {}: '{}' je v SUITES za '{}'", g.name, w[0], w[1]);
        }
    }
}

#[test]
fn dependent_suites_share_a_start() {
    let group = |s: &str| GROUPS.iter().find(|g| g.suites.contains(&s)).map(|g| g.name).unwrap();
    // Vulkan a displej pred GUI, SDL sdili okno kompozitoru.
    for s in ["vulkan", "displej", "sdl"] {
        assert_eq!(group(s), group("gui"), "{s}");
    }
    // Vykon FS meri svazek po testech FS.
    for s in ["souborovy system", "historie FS", "data FS"] {
        assert_eq!(group(s), group("vykon FS"), "{s}");
    }
    // Obnova fsd zabije hlavni fsd: posledni ve sve skupine.
    let g = GROUPS.iter().find(|g| g.suites.contains(&"obnova fsd")).unwrap();
    assert_eq!(g.suites.last(), Some(&"obnova fsd"));
}

#[test]
fn limits_name_real_suites() {
    let suites = init_suites();
    for (n, _, _) in LIMITS {
        assert!(suites.iter().any(|s| s == n), "limit pro neznamou sadu '{n}'");
    }
    assert_eq!(suite_limit("gui"), Duration::from_secs(1200));
    assert_eq!(suite_limit("zaklad"), SUITE_LIMIT);
}

#[test]
fn suites_of_groups() {
    assert_eq!(suites_of("gui").unwrap(), vec!["vulkan", "displej", "agent AI", "gui", "sdl", "prohlizec"]);
    assert!(suites_of("neni").unwrap_err().contains("zaklad, sit, gui, konec"));
}
