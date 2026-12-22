use super::*;
use crate::testgroups;

fn v(x: &[&str]) -> Vec<String> {
    x.iter().map(|s| s.to_string()).collect()
}

#[test]
fn full_run_is_all_groups() {
    let p = plan(&[]).unwrap();
    assert_eq!(p.len(), GROUPS.len());
    assert_eq!(p[0].2, Rerun::Group("zaklad"));
}

#[test]
fn only_splits_by_group_in_group_order() {
    let p = plan(&v(&["gui", "sit", "firewall"])).unwrap();
    let names: Vec<&str> = p.iter().map(|(n, _, _)| n.as_str()).collect();
    assert_eq!(names, vec!["skupina sit", "skupina gui"]);
    assert_eq!(p[0].1, v(&["firewall", "sit"]));
    assert_eq!(p[1].2, Rerun::Suites(v(&["gui"])));
}

#[test]
fn whole_group_reruns_as_group_and_on_request_last() {
    let mut sel: Vec<String> = testgroups::suites_of("konec").unwrap();
    sel.push(String::from("wine"));
    let p = plan(&sel).unwrap();
    assert_eq!(p[0].2, Rerun::Group("konec"));
    assert_eq!(p[1].0, "na vyzadani");
    assert_eq!(p[1].1, v(&["wine"]));
}

#[test]
fn unknown_suite_is_error() {
    assert!(plan(&v(&["neni"])).unwrap_err().contains("neznama sada 'neni'"));
}

#[test]
fn rerun_lists_only_failed() {
    let row = |name: &str, rerun: Rerun| Row { name: name.to_string(), ok: false, secs: 1, error: None, rerun };
    let a = row("skupina sit", Rerun::Group("sit"));
    let b = row("skupina gui", Rerun::Suites(v(&["gui"])));
    let c = row("napajeni", Rerun::Only("napajeni"));
    let s = rerun_commands("aarch64", &[&a, &b, &c]);
    assert_eq!(
        s,
        "cargo xtask test --arch aarch64 --group sit; cargo xtask test --arch aarch64 --only \"gui\"; cargo xtask test --arch aarch64 --only napajeni"
    );
}
