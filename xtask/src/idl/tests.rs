use super::*;

fn errs(src: &str) -> Vec<String> {
    compile(Path::new("t.idl"), src).err().unwrap_or_default()
}

const HEAD: &str = "protocol t {\n  version 2;\n  min_version 1;\n  framing legacy tagged;\n  side a;\n  side b;\n  error_message @99 (code: i32);\n";

fn with(body: &str) -> String {
    format!("{HEAD}{body}\n}}\n")
}

fn has(e: &[String], what: &str) -> bool {
    e.iter().any(|x| x.contains(what))
}

#[test]
fn valid_protocol_compiles() {
    let e = errs(&with("  struct S strict { x: u32; y: str(max 8) = \"\" since 2; }\n  call c @1 from a (s: S, h: handle<channel, read|write>) -> c_ok @101 (n: list<u64>(max 4)) error abi;\n  oneway o @2 from b ();"));
    assert!(e.is_empty(), "{e:?}");
}

#[test]
fn missing_limit_is_error_with_position() {
    let e = errs(&with("  oneway o @1 from a (s: str);"));
    assert!(has(&e, "t.idl:8:") && has(&e, "str bez limitu"), "{e:?}");
}

#[test]
fn duplicate_op_and_unknown_side() {
    let e = errs(&with("  oneway o @1 from a ();\n  oneway p @1 from c ();"));
    assert!(has(&e, "@1 dvakrat"), "{e:?}");
    assert!(has(&e, "neznama strana 'c'"), "{e:?}");
}

#[test]
fn since_needs_default() {
    let e = errs(&with("  oneway o @1 from a (x: u32 since 2);"));
    assert!(has(&e, "musi mit vychozi hodnotu"), "{e:?}");
}

#[test]
fn nested_flexible_in_legacy_is_error() {
    let e = errs(&with("  struct S flexible { x: u32; }\n  oneway o @1 from a (s: S);"));
    assert!(has(&e, "v legacy smi byt flexible jen zprava a enum"), "{e:?}");
}

#[test]
fn message_over_channel_limit() {
    let e = errs(&with("  oneway o @1 from a (x: list<str(max 1000)>(max 100));"));
    assert!(has(&e, "limit kanalu"), "{e:?}");
}

#[test]
fn protocol_error_codes_range() {
    let e = errs(&with("  enum E : i32 strict { bad = -5; }\n  call c @1 from a () -> c_ok @101 () error E;"));
    assert!(has(&e, "-1000..-1999"), "{e:?}");
}

#[test]
fn tagged_response_needs_own_op() {
    let e = errs(&with("  call c @1 from a () -> () error abi;"));
    assert!(has(&e, "vlastni cislo"), "{e:?}");
}

#[test]
fn lexer_reports_column() {
    let e = errs("protocol t {\n  version $;\n}");
    assert_eq!(e, vec![String::from("t.idl:2:11: neocekavany znak '$'")]);
}

const V1: &str = "protocol t {
  version 1;
  min_version 1;
  framing v1;
  side c;
  side s;
";

fn v1(body: &str) -> Vec<String> {
    errs(&format!("{V1}{body}
}}
"))
}

#[test]
fn v1_valid_with_events_arrays_and_short_counts() {
    let e = v1("  struct A strict { mac: array<u8, 6>; ips: list<u32>(max 255, count u8); }
  call get @1 from c (a: A) -> (h: handle<event, wait>);
  oneway hint @2 from c ();
  event changed @3 from s (n: u32);");
    assert!(e.is_empty(), "{e:?}");
}

#[test]
fn v1_one_requesting_side_and_reserved_ops() {
    let e = v1("  call a @1 from c () -> ();
  call b @2 from s () -> ();
  event e @3 from c ();
  call version @4 from c () -> ();
  oneway x @4294967295 from c ();");
    assert!(has(&e, "pozadavky jen jedna strana"), "{e:?}");
    assert!(has(&e, "udalost posila server"), "{e:?}");
    assert!(has(&e, "jmeno vyhrazene operace"), "{e:?}");
    assert!(has(&e, "vyhrazena (CANCEL, VERSION)"), "{e:?}");
}

#[test]
fn v1_rejects_error_message_named_reply_and_nested_flexible() {
    let e = v1("  error_message @9 (code: i32);
  struct F flexible { x: u32; }
  call a @1 from c (f: F) -> a_ok @101 ();");
    assert!(has(&e, "error_message nema"), "{e:?}");
    assert!(has(&e, "cislo odpovedi jen v legacy tagged"), "{e:?}");
    assert!(has(&e, "v1: vnorena flexible"), "{e:?}");
}

#[test]
fn short_count_over_limit_and_bad_array() {
    let e = v1("  call a @1 from c (x: list<u8>(max 300, count u8)) -> ();");
    assert!(has(&e, "nevejde do sirky poctu"), "{e:?}");
    let e = v1("  call a @1 from c (x: array<u16, 4>) -> ();");
    assert!(has(&e, "array jen s prvkem u8"), "{e:?}");
}

#[test]
fn netproto_idl_is_valid() {
    let root = crate::workspace_root();
    let p = root.join("libs/netproto/netproto.idl");
    let src = std::fs::read_to_string(&p).unwrap();
    assert!(compile(&p, &src).is_ok(), "{:?}", compile(&p, &src).err());
}

#[test]
fn testctl_idl_is_valid() {
    let root = crate::workspace_root();
    let p = root.join("libs/testctl/testctl.idl");
    let src = std::fs::read_to_string(&p).unwrap();
    assert!(compile(&p, &src).is_ok(), "{:?}", compile(&p, &src).err());
}
