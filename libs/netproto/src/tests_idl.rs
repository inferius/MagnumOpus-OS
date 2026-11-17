//! Generovany kod (`netproto.idl`, framing v1) skada stejne bajty jako
//! rucni kodovani, ktere dnes pouziva netd (prevod bez zmeny dratu).

use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use core::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};

use crate::codec::{WriteAddr, Writer};
use crate::fw::{AppStats, AuditRecord};
use crate::msg::{self, Header};
use crate::policy::{BindScope, Policy, Rule, Target};
use crate::{Buffers, Info, Quota, Restriction, idl, op};

fn any(_: &u32, _: u32, _: u32) -> bool {
    true
}

/// Telo pozadavku z generovaneho kodu (bez 16 B hlavicky) a hlavicka.
fn gen_request(m: idl::FromClient, id: u32, deadline: u64) -> Vec<u8> {
    m.encode::<u32>(id, deadline, idl::VERSION).unwrap().0
}

fn hand_request(code: u32, id: u32, deadline: u64, w: Writer) -> Vec<u8> {
    msg::request(Header { op: code, id, deadline }, &w.finish())
}

fn v4(a: u8) -> IpAddr {
    IpAddr::V4(Ipv4Addr::new(10, 0, 2, a))
}

fn v6() -> IpAddr {
    IpAddr::V6(Ipv6Addr::new(0xfe80, 0, 0, 0, 1, 2, 3, 4))
}

#[test]
fn header_and_connect_match() {
    let target = SocketAddr::new(v4(2), 7777);
    let b = Buffers { rx: 8192, tx: 0 };
    let mut w = Writer::new();
    w.socket_addr(target);
    b.put(&mut w);
    let hand = hand_request(op::TCP_CONNECT, 5, 99, w);
    let generated = gen_request(idl::FromClient::TcpConnect { target: target.into(), buffers: b.into() }, 5, 99);
    assert_eq!(generated, hand);
    // Cisla operaci jsou stejna jako rucni `op`.
    assert_eq!(idl::op::TCP_CONNECT_START, op::TCP_CONNECT_START);
    assert_eq!(idl::op::SOCK_ERROR, op::SOCK_ERROR);
    assert_eq!(idl::op::CANCEL, op::CANCEL);
    assert_eq!(idl::REQUEST_HEADER, msg::REQUEST_HEADER);
    // CANCEL: hlavicka s id ruseneho dotazu, prazdne telo.
    let c = gen_request(idl::FromClient::Cancel {}, 41, msg::NO_DEADLINE);
    assert_eq!(c, hand_request(op::CANCEL, 41, msg::NO_DEADLINE, Writer::new()));
}

#[test]
fn info_reply_matches() {
    let info = Info {
        mac: [2, 0, 0, 0, 0, 9],
        mtu: 1500,
        link_up: true,
        configured: true,
        addr: Some((v4(15), 24)),
        gateway: Some(v4(2)),
        dns: vec![v4(3), v6()],
        rights: 0x1ff,
        unauthenticated_fallback: true,
        version: crate::VERSION,
    };
    let mut w = Writer::new();
    info.put(&mut w);
    let hand = msg::reply(9, Ok(w));
    let (generated, _) = idl::InfoReply { info: (&info).into() }.encode::<u32>(9, idl::VERSION).unwrap();
    assert_eq!(generated, hand);
    let back = idl::InfoReply::decode::<u32>(&hand, Vec::new(), idl::VERSION, &any).unwrap();
    assert_eq!(Info::from(back.info), info);
    // Starsi netd bez pole verze: vychozi 1.
    let old = &hand[..hand.len() - 4];
    let back = idl::InfoReply::decode::<u32>(old, Vec::new(), idl::VERSION, &any).unwrap();
    assert_eq!(back.info.version, 1);
}

#[test]
fn restrict_matches() {
    let policy = Policy {
        connect: Some(vec![
            Rule { protos: 3, target: Target::Any, ports: (0, u16::MAX) },
            Rule { protos: 1, target: Target::Net { addr: v6(), prefix: 64 }, ports: (443, 443) },
            Rule { protos: 2, target: Target::Host(String::from("*.example.com")), ports: (53, 53) },
        ]),
        bind: Some(vec![(8000, 8100)]),
        bind_scope: BindScope::Loopback,
    };
    let r = Restriction {
        rights: 0x2f,
        policy,
        app: String::from("org.example.app"),
        flags: 1,
        quota: Quota { sockets: 16, bytes: 1 << 30, ops: 32 },
        scope: 7,
    };
    let mut w = Writer::new();
    r.put(&mut w);
    let hand = hand_request(op::RESTRICT, 3, msg::NO_DEADLINE, w);
    let generated = gen_request(idl::FromClient::Restrict { restriction: (&r).into() }, 3, msg::NO_DEADLINE);
    assert_eq!(generated, hand);
    // Bez omezeni (None) a vychozi bind_scope.
    let open = Restriction { policy: Policy::default(), ..r };
    let mut w = Writer::new();
    open.put(&mut w);
    let generated = gen_request(idl::FromClient::Restrict { restriction: (&open).into() }, 3, 0);
    assert_eq!(generated, hand_request(op::RESTRICT, 3, 0, w));
}

#[test]
fn resolve_and_recv_match() {
    for server in [None, Some(SocketAddr::new(v4(3), 53))] {
        let mut w = Writer::new();
        w.str("example.com").u8(4);
        match server {
            Some(s) => {
                w.u8(1).socket_addr(s);
            }
            None => {
                w.u8(0);
            }
        }
        let hand = hand_request(op::RESOLVE, 8, 1000, w);
        let generated = gen_request(
            idl::FromClient::Resolve { name: String::from("example.com"), family: 4, server: server.map(Into::into) },
            8,
            1000,
        );
        assert_eq!(generated, hand);
    }
    // RECV s priznakem (verze 2 posila vzdy, netd bere i bez nej).
    let mut w = Writer::new();
    w.u32(4096).u8(op::RECV_PEEK);
    let generated = gen_request(idl::FromClient::Recv { max: 4096, flags: op::RECV_PEEK }, 2, 0);
    assert_eq!(generated, hand_request(op::RECV, 2, 0, w));
    // Odpoved RESOLVE.
    let mut w = Writer::new();
    w.u16(2).ip(v4(1)).ip(v6()).u32(300);
    let hand = msg::reply(8, Ok(w));
    let back = idl::ResolveReply::decode::<u32>(&hand, Vec::new(), idl::VERSION, &any).unwrap();
    assert_eq!(back.addrs.iter().map(|a| IpAddr::from(a.clone())).collect::<Vec<_>>(), vec![v4(1), v6()]);
    assert_eq!(back.ttl, 300);
}

#[test]
fn audit_and_stats_match() {
    let rec = AuditRecord {
        seq: 7,
        time: 123,
        kind: 2,
        app: String::from("app"),
        proto: 1,
        remote: Some(SocketAddr::new(v4(9), 443)),
        local_port: 5000,
        detail: String::from("example.com"),
    };
    let mut w = Writer::new();
    w.u64(8).u16(1);
    rec.put(&mut w);
    let hand = msg::reply(4, Ok(w));
    let (generated, _) = idl::AuditReply { next: 8, records: vec![(&rec).into()] }.encode::<u32>(4, idl::VERSION).unwrap();
    assert_eq!(generated, hand);
    let st = AppStats { app: String::from("a"), sent: 1, received: 2, sockets: 3 };
    let mut w = Writer::new();
    w.str("verejna").u16(1);
    st.put(&mut w);
    let hand = msg::reply(4, Ok(w));
    let (generated, _) = idl::StatsReply { profile: String::from("verejna"), apps: vec![(&st).into()] }.encode::<u32>(4, idl::VERSION).unwrap();
    assert_eq!(generated, hand);
}

#[test]
fn error_reply_matches() {
    let hand = msg::reply(6, Err(abi::Error::AccessDenied));
    assert_eq!(idl::encode_abi_error(6, abi::Error::AccessDenied), hand);
    assert_eq!(idl::TcpConnectReply::<u32>::decode(&hand, Vec::new(), idl::VERSION, &any).err(), Some(abi::Error::AccessDenied));
}

#[test]
fn limits_match_library() {
    assert_eq!(idl::MAX_RULES, crate::policy::MAX_RULES);
    assert_eq!(idl::MAX_APP_ID, crate::auth::MAX_APP_ID);
    assert_eq!(idl::MAX_IO, crate::MAX_IO);
    assert_eq!(idl::MAX_DATAGRAM, crate::MAX_DATAGRAM);
    assert_eq!(idl::VERSION, crate::VERSION);
}

#[test]
fn stats_over_limit_sum_rest_under_star() {
    let apps: Vec<AppStats> = (0..300u64).map(|i| AppStats { app: alloc::format!("a{i}"), sent: i, received: 1, sockets: 1 }).collect();
    let refs: Vec<&AppStats> = apps.iter().collect();
    let out = crate::fw::stats_reply(&refs);
    assert_eq!(out.len(), idl::MAX_STATS);
    // Nejvetsi provoz jmenovite, zbytek souctem pod `*`.
    assert_eq!(out[0].app, "a299");
    let rest = out.last().unwrap();
    assert_eq!(rest.app, "*");
    assert_eq!(rest.sockets, 300 - (idl::MAX_STATS as u64 - 1));
    let total = |v: &[AppStats]| v.iter().map(|s| s.sent + s.received).sum::<u64>();
    assert_eq!(total(&out), total(&apps));
    // Pod limitem beze zmeny.
    assert_eq!(crate::fw::stats_reply(&refs[..3]).len(), 3);
}

#[test]
fn clip_keeps_char_boundary() {
    assert_eq!(crate::idl_conv::clip("abcd", 2), "ab");
    assert_eq!(crate::idl_conv::clip("a\u{10d}", 2), "a");
}
