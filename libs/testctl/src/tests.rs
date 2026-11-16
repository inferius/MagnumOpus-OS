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
