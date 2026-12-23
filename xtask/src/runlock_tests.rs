use super::*;

fn dir(name: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("runlock-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    d
}

#[test]
fn second_run_refused_with_holder() {
    let d = dir("druhy");
    let held = acquire(&d, "test --only sit").unwrap();
    let e = acquire(&d, "check").err().unwrap();
    assert!(e.contains("uz bezi jiny cargo xtask") && e.contains("test --only sit") && e.contains(&std::process::id().to_string()), "{e}");
    drop(held);
    // Po uvolneni projde.
    let again = acquire(&d, "check").unwrap();
    drop(again);
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn free_commands() {
    assert!(needed(Some("test")) && needed(Some("build")) && needed(Some("run")));
    assert!(!needed(Some("ci")) && !needed(Some("idl")) && !needed(None));
}
