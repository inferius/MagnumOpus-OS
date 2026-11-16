use super::*;

#[test]
fn requests_round_trip() {
    for r in [Request::Run(String::from("vymenna media")), Request::Quit] {
        assert_eq!(Request::decode(&r.encode()), Some(r));
    }
    assert_eq!(Request::decode(b"run "), None);
    assert_eq!(Request::decode(b"nic"), None);
}

#[test]
fn replies_round_trip() {
    for r in [Reply::Done { passed: 12, failed: 0 }, Reply::Unknown(String::from("souborovy system"))] {
        assert_eq!(Reply::decode(&r.encode()), Some(r));
    }
    assert_eq!(Reply::decode(b"done 1"), None);
    assert_eq!(Reply::decode(b"done x 1"), None);
}

#[test]
fn hooks_round_trip() {
    for h in [Hook::Generation(String::from("libd")), Hook::Kill(String::from("libd")), Hook::Hold, Hook::Release, Hook::Launch] {
        let r = Reply::Hook(h);
        assert_eq!(Reply::decode(&r.encode()), Some(r));
    }
    for r in [Request::HookOk(String::from("3 running")), Request::HookOk(String::new()), Request::HookErr(String::from("NOT_FOUND"))] {
        assert_eq!(Request::decode(&r.encode()), Some(r));
    }
    assert_eq!(Reply::decode(b"hook kill "), None);
    assert_eq!(Reply::decode(b"hook nic"), None);
}
