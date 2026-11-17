// Vygenerovano z `netproto.idl` (`cargo xtask idl`); rucne neupravovat.
// Zlate vektory: bajty pocita xtask nezavisle na generovanem kodu.
#![allow(unused_imports)]

use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;

use super::idl::*;

fn any(_: &u32, _: u32, _: u32) -> bool {
    true
}

const D: u64 = 0x11223344556677;

#[test]
fn request_info() {
    let m: FromClient = FromClient::Info {  };
    let (data, hs) = m.clone().encode::<u32>(7, D, VERSION).unwrap();
    assert_eq!(data.as_slice(), include_bytes!("../vectors/req_info.bin").as_slice(), "drat se zmenil");
    assert_eq!(hs.len(), 0);
    let (h, back) = FromClient::decode(&data, hs, VERSION, &any).unwrap();
    assert_eq!(h, Header { op: op::INFO, id: 7, deadline: D });
    assert_eq!(back, m);
    for cut in 0..data.len() {
        let _ = FromClient::decode::<u32>(&data[..cut], Vec::new(), VERSION, &any);
    }
}

#[test]
fn reply_info() {
    let m: InfoReply = InfoReply { info: Info { mac: [6, 7, 8, 9, 10, 11], mtu: 3, flags: 4, addr: Some(IfAddr { ip: Ip::V4 { octets: [24, 25, 26, 27] }, prefix: 9 }), gateway: Some(Ip::V4 { octets: [36, 37, 38, 39] }), dns: vec![Ip::V4 { octets: [45, 46, 47, 48] }, Ip::V4 { octets: [51, 52, 53, 54] }], rights: 18007, unauthenticated_fallback: true, version: 20007 } };
    let (data, hs) = m.clone().encode::<u32>(7, VERSION).unwrap();
    assert_eq!(data.as_slice(), include_bytes!("../vectors/reply_info.bin").as_slice(), "drat se zmenil");
    assert_eq!(hs.len(), 0);
    assert_eq!(InfoReply::decode(&data, hs, VERSION, &any).unwrap(), m);
    assert!(InfoReply::decode::<u32>(&encode_error(7, -5), Vec::new(), VERSION, &any).is_err());
    for cut in 0..data.len() {
        let _ = InfoReply::decode::<u32>(&data[..cut], Vec::new(), VERSION, &any);
    }
}

#[test]
fn request_wait_configured() {
    let m: FromClient = FromClient::WaitConfigured {  };
    let (data, hs) = m.clone().encode::<u32>(7, D, VERSION).unwrap();
    assert_eq!(data.as_slice(), include_bytes!("../vectors/req_wait_configured.bin").as_slice(), "drat se zmenil");
    assert_eq!(hs.len(), 0);
    let (h, back) = FromClient::decode(&data, hs, VERSION, &any).unwrap();
    assert_eq!(h, Header { op: op::WAIT_CONFIGURED, id: 7, deadline: D });
    assert_eq!(back, m);
    for cut in 0..data.len() {
        let _ = FromClient::decode::<u32>(&data[..cut], Vec::new(), VERSION, &any);
    }
}

#[test]
fn reply_wait_configured() {
    let m: WaitConfiguredReply = WaitConfiguredReply { info: Info { mac: [66, 67, 68, 69, 70, 71], mtu: 23, flags: 24, addr: Some(IfAddr { ip: Ip::V4 { octets: [84, 85, 86, 87] }, prefix: 29 }), gateway: Some(Ip::V4 { octets: [96, 97, 98, 99] }), dns: vec![Ip::V4 { octets: [105, 106, 107, 108] }, Ip::V4 { octets: [111, 112, 113, 114] }], rights: 38007, unauthenticated_fallback: true, version: 40007 } };
    let (data, hs) = m.clone().encode::<u32>(7, VERSION).unwrap();
    assert_eq!(data.as_slice(), include_bytes!("../vectors/reply_wait_configured.bin").as_slice(), "drat se zmenil");
    assert_eq!(hs.len(), 0);
    assert_eq!(WaitConfiguredReply::decode(&data, hs, VERSION, &any).unwrap(), m);
    assert!(WaitConfiguredReply::decode::<u32>(&encode_error(7, -5), Vec::new(), VERSION, &any).is_err());
    for cut in 0..data.len() {
        let _ = WaitConfiguredReply::decode::<u32>(&data[..cut], Vec::new(), VERSION, &any);
    }
}

#[test]
fn request_tcp_connect() {
    let m: FromClient = FromClient::TcpConnect { target: SocketAddr { ip: Ip::V4 { octets: [129, 130, 131, 132] }, port: 44 }, buffers: Buffers { rx: 46007, tx: 47007 } };
    let (data, hs) = m.clone().encode::<u32>(7, D, VERSION).unwrap();
    assert_eq!(data.as_slice(), include_bytes!("../vectors/req_tcp_connect.bin").as_slice(), "drat se zmenil");
    assert_eq!(hs.len(), 0);
    let (h, back) = FromClient::decode(&data, hs, VERSION, &any).unwrap();
    assert_eq!(h, Header { op: op::TCP_CONNECT, id: 7, deadline: D });
    assert_eq!(back, m);
    for cut in 0..data.len() {
        let _ = FromClient::decode::<u32>(&data[..cut], Vec::new(), VERSION, &any);
    }
}

#[test]
fn reply_tcp_connect() {
    let m: TcpConnectReply<u32> = TcpConnectReply { local: SocketAddr { ip: Ip::V4 { octets: [150, 151, 152, 153] }, port: 51 }, stream: 152u32 };
    let (data, hs) = m.clone().encode(7, VERSION).unwrap();
    assert_eq!(data.as_slice(), include_bytes!("../vectors/reply_tcp_connect.bin").as_slice(), "drat se zmenil");
    assert_eq!(hs.len(), 1);
    assert_eq!(TcpConnectReply::decode(&data, hs, VERSION, &any).unwrap(), m);
    assert!(TcpConnectReply::decode(&encode_error(7, -5), Vec::new(), VERSION, &any).is_err());
    for cut in 0..data.len() {
        let _ = TcpConnectReply::decode(&data[..cut], Vec::new(), VERSION, &any);
    }
}

#[test]
fn request_tcp_listen() {
    let m: FromClient = FromClient::TcpListen { local: SocketAddr { ip: Ip::V4 { octets: [165, 166, 167, 168] }, port: 56 }, backlog: 57, buffers: Buffers { rx: 59007, tx: 60007 } };
    let (data, hs) = m.clone().encode::<u32>(7, D, VERSION).unwrap();
    assert_eq!(data.as_slice(), include_bytes!("../vectors/req_tcp_listen.bin").as_slice(), "drat se zmenil");
    assert_eq!(hs.len(), 0);
    let (h, back) = FromClient::decode(&data, hs, VERSION, &any).unwrap();
    assert_eq!(h, Header { op: op::TCP_LISTEN, id: 7, deadline: D });
    assert_eq!(back, m);
    for cut in 0..data.len() {
        let _ = FromClient::decode::<u32>(&data[..cut], Vec::new(), VERSION, &any);
    }
}

#[test]
fn reply_tcp_listen() {
    let m: TcpListenReply<u32> = TcpListenReply { local: SocketAddr { ip: Ip::V4 { octets: [189, 190, 191, 192] }, port: 64 }, listener: 165u32 };
    let (data, hs) = m.clone().encode(7, VERSION).unwrap();
    assert_eq!(data.as_slice(), include_bytes!("../vectors/reply_tcp_listen.bin").as_slice(), "drat se zmenil");
    assert_eq!(hs.len(), 1);
    assert_eq!(TcpListenReply::decode(&data, hs, VERSION, &any).unwrap(), m);
    assert!(TcpListenReply::decode(&encode_error(7, -5), Vec::new(), VERSION, &any).is_err());
    for cut in 0..data.len() {
        let _ = TcpListenReply::decode(&data[..cut], Vec::new(), VERSION, &any);
    }
}

#[test]
fn request_udp_bind() {
    let m: FromClient = FromClient::UdpBind { local: SocketAddr { ip: Ip::V4 { octets: [204, 205, 206, 207] }, port: 69 }, buffers: Buffers { rx: 71007, tx: 72007 } };
    let (data, hs) = m.clone().encode::<u32>(7, D, VERSION).unwrap();
    assert_eq!(data.as_slice(), include_bytes!("../vectors/req_udp_bind.bin").as_slice(), "drat se zmenil");
    assert_eq!(hs.len(), 0);
    let (h, back) = FromClient::decode(&data, hs, VERSION, &any).unwrap();
    assert_eq!(h, Header { op: op::UDP_BIND, id: 7, deadline: D });
    assert_eq!(back, m);
    for cut in 0..data.len() {
        let _ = FromClient::decode::<u32>(&data[..cut], Vec::new(), VERSION, &any);
    }
}

#[test]
fn reply_udp_bind() {
    let m: UdpBindReply<u32> = UdpBindReply { local: SocketAddr { ip: Ip::V4 { octets: [225, 226, 227, 228] }, port: 76 }, socket: 177u32 };
    let (data, hs) = m.clone().encode(7, VERSION).unwrap();
    assert_eq!(data.as_slice(), include_bytes!("../vectors/reply_udp_bind.bin").as_slice(), "drat se zmenil");
    assert_eq!(hs.len(), 1);
    assert_eq!(UdpBindReply::decode(&data, hs, VERSION, &any).unwrap(), m);
    assert!(UdpBindReply::decode(&encode_error(7, -5), Vec::new(), VERSION, &any).is_err());
    for cut in 0..data.len() {
        let _ = UdpBindReply::decode(&data[..cut], Vec::new(), VERSION, &any);
    }
}

#[test]
fn request_resolve() {
    let m: FromClient = FromClient::Resolve { name: String::from("abc"), family: 79, server: Some(SocketAddr { ip: Ip::V4 { octets: [249, 250, 251, 252] }, port: 84 }) };
    let (data, hs) = m.clone().encode::<u32>(7, D, VERSION).unwrap();
    assert_eq!(data.as_slice(), include_bytes!("../vectors/req_resolve.bin").as_slice(), "drat se zmenil");
    assert_eq!(hs.len(), 0);
    let (h, back) = FromClient::decode(&data, hs, VERSION, &any).unwrap();
    assert_eq!(h, Header { op: op::RESOLVE, id: 7, deadline: D });
    assert_eq!(back, m);
    for cut in 0..data.len() {
        let _ = FromClient::decode::<u32>(&data[..cut], Vec::new(), VERSION, &any);
    }
}

#[test]
fn reply_resolve() {
    let m: ResolveReply = ResolveReply { addrs: vec![Ip::V4 { octets: [5, 6, 7, 8] }, Ip::V4 { octets: [11, 12, 13, 14] }], ttl: 90007 };
    let (data, hs) = m.clone().encode::<u32>(7, VERSION).unwrap();
    assert_eq!(data.as_slice(), include_bytes!("../vectors/reply_resolve.bin").as_slice(), "drat se zmenil");
    assert_eq!(hs.len(), 0);
    assert_eq!(ResolveReply::decode(&data, hs, VERSION, &any).unwrap(), m);
    assert!(ResolveReply::decode::<u32>(&encode_error(7, -5), Vec::new(), VERSION, &any).is_err());
    for cut in 0..data.len() {
        let _ = ResolveReply::decode::<u32>(&data[..cut], Vec::new(), VERSION, &any);
    }
}

#[test]
fn request_ping() {
    let m: FromClient = FromClient::Ping { addr: Ip::V4 { octets: [20, 21, 22, 23] }, seq: 93, size: 94 };
    let (data, hs) = m.clone().encode::<u32>(7, D, VERSION).unwrap();
    assert_eq!(data.as_slice(), include_bytes!("../vectors/req_ping.bin").as_slice(), "drat se zmenil");
    assert_eq!(hs.len(), 0);
    let (h, back) = FromClient::decode(&data, hs, VERSION, &any).unwrap();
    assert_eq!(h, Header { op: op::PING, id: 7, deadline: D });
    assert_eq!(back, m);
    for cut in 0..data.len() {
        let _ = FromClient::decode::<u32>(&data[..cut], Vec::new(), VERSION, &any);
    }
}

#[test]
fn reply_ping() {
    let m: PingReply = PingReply { rtt_ns: 816043786245 };
    let (data, hs) = m.clone().encode::<u32>(7, VERSION).unwrap();
    assert_eq!(data.as_slice(), include_bytes!("../vectors/reply_ping.bin").as_slice(), "drat se zmenil");
    assert_eq!(hs.len(), 0);
    assert_eq!(PingReply::decode(&data, hs, VERSION, &any).unwrap(), m);
    assert!(PingReply::decode::<u32>(&encode_error(7, -5), Vec::new(), VERSION, &any).is_err());
    for cut in 0..data.len() {
        let _ = PingReply::decode::<u32>(&data[..cut], Vec::new(), VERSION, &any);
    }
}

#[test]
fn request_restrict() {
    let m: FromClient = FromClient::Restrict { restriction: Restriction { rights: 97007, policy: Policy { connect: Some(vec![Rule { protos: 102, target: Target::Any {  }, ports: PortRange { lo: 105, hi: 106 } }, Rule { protos: 108, target: Target::Any {  }, ports: PortRange { lo: 111, hi: 112 } }]), bind: Some(vec![PortRange { lo: 116, hi: 117 }, PortRange { lo: 119, hi: 120 }]), bind_scope: BindScope::Any }, flags: 122, app: String::from("abc"), quota: Quota { sockets: 125007, bytes: 1082331758597, ops: 127007 }, scope: 1099511627781 } };
    let (data, hs) = m.clone().encode::<u32>(7, D, VERSION).unwrap();
    assert_eq!(data.as_slice(), include_bytes!("../vectors/req_restrict.bin").as_slice(), "drat se zmenil");
    assert_eq!(hs.len(), 0);
    let (h, back) = FromClient::decode(&data, hs, VERSION, &any).unwrap();
    assert_eq!(h, Header { op: op::RESTRICT, id: 7, deadline: D });
    assert_eq!(back, m);
    for cut in 0..data.len() {
        let _ = FromClient::decode::<u32>(&data[..cut], Vec::new(), VERSION, &any);
    }
}

#[test]
fn reply_restrict() {
    let m: RestrictReply<u32> = RestrictReply { session: 229u32 };
    let (data, hs) = m.clone().encode(7, VERSION).unwrap();
    assert_eq!(data.as_slice(), include_bytes!("../vectors/reply_restrict.bin").as_slice(), "drat se zmenil");
    assert_eq!(hs.len(), 1);
    assert_eq!(RestrictReply::decode(&data, hs, VERSION, &any).unwrap(), m);
    assert!(RestrictReply::decode(&encode_error(7, -5), Vec::new(), VERSION, &any).is_err());
    for cut in 0..data.len() {
        let _ = RestrictReply::decode(&data[..cut], Vec::new(), VERSION, &any);
    }
}

#[test]
fn request_set_dns() {
    let m: FromClient = FromClient::SetDns { servers: vec![SocketAddr { ip: Ip::V4 { octets: [143, 144, 145, 146] }, port: 134 }, SocketAddr { ip: Ip::V4 { octets: [155, 156, 157, 158] }, port: 138 }] };
    let (data, hs) = m.clone().encode::<u32>(7, D, VERSION).unwrap();
    assert_eq!(data.as_slice(), include_bytes!("../vectors/req_set_dns.bin").as_slice(), "drat se zmenil");
    assert_eq!(hs.len(), 0);
    let (h, back) = FromClient::decode(&data, hs, VERSION, &any).unwrap();
    assert_eq!(h, Header { op: op::SET_DNS, id: 7, deadline: D });
    assert_eq!(back, m);
    for cut in 0..data.len() {
        let _ = FromClient::decode::<u32>(&data[..cut], Vec::new(), VERSION, &any);
    }
}

#[test]
fn reply_set_dns() {
    let m: SetDnsReply = SetDnsReply {  };
    let (data, hs) = m.clone().encode::<u32>(7, VERSION).unwrap();
    assert_eq!(data.as_slice(), include_bytes!("../vectors/reply_set_dns.bin").as_slice(), "drat se zmenil");
    assert_eq!(hs.len(), 0);
    assert_eq!(SetDnsReply::decode(&data, hs, VERSION, &any).unwrap(), m);
    assert!(SetDnsReply::decode::<u32>(&encode_error(7, -5), Vec::new(), VERSION, &any).is_err());
    for cut in 0..data.len() {
        let _ = SetDnsReply::decode::<u32>(&data[..cut], Vec::new(), VERSION, &any);
    }
}

#[test]
fn request_audit() {
    let m: FromClient = FromClient::Audit { from: 1194000908293, max: 140 };
    let (data, hs) = m.clone().encode::<u32>(7, D, VERSION).unwrap();
    assert_eq!(data.as_slice(), include_bytes!("../vectors/req_audit.bin").as_slice(), "drat se zmenil");
    assert_eq!(hs.len(), 0);
    let (h, back) = FromClient::decode(&data, hs, VERSION, &any).unwrap();
    assert_eq!(h, Header { op: op::AUDIT, id: 7, deadline: D });
    assert_eq!(back, m);
    for cut in 0..data.len() {
        let _ = FromClient::decode::<u32>(&data[..cut], Vec::new(), VERSION, &any);
    }
}

#[test]
fn reply_audit() {
    let m: AuditReply = AuditReply { next: 1211180777477, records: vec![AuditRecord { seq: 1236950581253, time: 1245540515845, kind: 146, app: String::from("abc"), proto: 148, remote: Some(SocketAddr { ip: Ip::V4 { octets: [200, 201, 202, 203] }, port: 153 }), local_port: 154, detail: String::from("abc") }, AuditRecord { seq: 1348619730949, time: 1357209665541, kind: 159, app: String::from("abc"), proto: 161, remote: Some(SocketAddr { ip: Ip::V4 { octets: [239, 240, 241, 242] }, port: 166 }), local_port: 167, detail: String::from("abc") }] };
    let (data, hs) = m.clone().encode::<u32>(7, VERSION).unwrap();
    assert_eq!(data.as_slice(), include_bytes!("../vectors/reply_audit.bin").as_slice(), "drat se zmenil");
    assert_eq!(hs.len(), 0);
    assert_eq!(AuditReply::decode(&data, hs, VERSION, &any).unwrap(), m);
    assert!(AuditReply::decode::<u32>(&encode_error(7, -5), Vec::new(), VERSION, &any).is_err());
    for cut in 0..data.len() {
        let _ = AuditReply::decode::<u32>(&data[..cut], Vec::new(), VERSION, &any);
    }
}

#[test]
fn request_stats() {
    let m: FromClient = FromClient::Stats {  };
    let (data, hs) = m.clone().encode::<u32>(7, D, VERSION).unwrap();
    assert_eq!(data.as_slice(), include_bytes!("../vectors/req_stats.bin").as_slice(), "drat se zmenil");
    assert_eq!(hs.len(), 0);
    let (h, back) = FromClient::decode(&data, hs, VERSION, &any).unwrap();
    assert_eq!(h, Header { op: op::STATS, id: 7, deadline: D });
    assert_eq!(back, m);
    for cut in 0..data.len() {
        let _ = FromClient::decode::<u32>(&data[..cut], Vec::new(), VERSION, &any);
    }
}

#[test]
fn reply_stats() {
    let m: StatsReply = StatsReply { profile: String::from("abc"), apps: vec![AppStats { app: String::from("abc"), sent: 1486058684421, received: 1494648619013, sockets: 1503238553605 }, AppStats { app: String::from("abc"), sent: 1529008357381, received: 1537598291973, sockets: 1546188226565 }] };
    let (data, hs) = m.clone().encode::<u32>(7, VERSION).unwrap();
    assert_eq!(data.as_slice(), include_bytes!("../vectors/reply_stats.bin").as_slice(), "drat se zmenil");
    assert_eq!(hs.len(), 0);
    assert_eq!(StatsReply::decode(&data, hs, VERSION, &any).unwrap(), m);
    assert!(StatsReply::decode::<u32>(&encode_error(7, -5), Vec::new(), VERSION, &any).is_err());
    for cut in 0..data.len() {
        let _ = StatsReply::decode::<u32>(&data[..cut], Vec::new(), VERSION, &any);
    }
}

#[test]
fn request_tcp_bind() {
    let m: FromClient = FromClient::TcpBind { local: SocketAddr { ip: Ip::V4 { octets: [37, 38, 39, 40] }, port: 184 } };
    let (data, hs) = m.clone().encode::<u32>(7, D, VERSION).unwrap();
    assert_eq!(data.as_slice(), include_bytes!("../vectors/req_tcp_bind.bin").as_slice(), "drat se zmenil");
    assert_eq!(hs.len(), 0);
    let (h, back) = FromClient::decode(&data, hs, VERSION, &any).unwrap();
    assert_eq!(h, Header { op: op::TCP_BIND, id: 7, deadline: D });
    assert_eq!(back, m);
    for cut in 0..data.len() {
        let _ = FromClient::decode::<u32>(&data[..cut], Vec::new(), VERSION, &any);
    }
}

#[test]
fn reply_tcp_bind() {
    let m: TcpBindReply<u32> = TcpBindReply { local: SocketAddr { ip: Ip::V4 { octets: [49, 50, 51, 52] }, port: 188 }, bound: 289u32 };
    let (data, hs) = m.clone().encode(7, VERSION).unwrap();
    assert_eq!(data.as_slice(), include_bytes!("../vectors/reply_tcp_bind.bin").as_slice(), "drat se zmenil");
    assert_eq!(hs.len(), 1);
    assert_eq!(TcpBindReply::decode(&data, hs, VERSION, &any).unwrap(), m);
    assert!(TcpBindReply::decode(&encode_error(7, -5), Vec::new(), VERSION, &any).is_err());
    for cut in 0..data.len() {
        let _ = TcpBindReply::decode(&data[..cut], Vec::new(), VERSION, &any);
    }
}

#[test]
fn request_tcp_connect_start() {
    let m: FromClient = FromClient::TcpConnectStart { target: SocketAddr { ip: Ip::V4 { octets: [64, 65, 66, 67] }, port: 193 }, buffers: Buffers { rx: 195007, tx: 196007 } };
    let (data, hs) = m.clone().encode::<u32>(7, D, VERSION).unwrap();
    assert_eq!(data.as_slice(), include_bytes!("../vectors/req_tcp_connect_start.bin").as_slice(), "drat se zmenil");
    assert_eq!(hs.len(), 0);
    let (h, back) = FromClient::decode(&data, hs, VERSION, &any).unwrap();
    assert_eq!(h, Header { op: op::TCP_CONNECT_START, id: 7, deadline: D });
    assert_eq!(back, m);
    for cut in 0..data.len() {
        let _ = FromClient::decode::<u32>(&data[..cut], Vec::new(), VERSION, &any);
    }
}

#[test]
fn reply_tcp_connect_start() {
    let m: TcpConnectStartReply<u32> = TcpConnectStartReply { local: SocketAddr { ip: Ip::V4 { octets: [85, 86, 87, 88] }, port: 200 }, bound: 301u32 };
    let (data, hs) = m.clone().encode(7, VERSION).unwrap();
    assert_eq!(data.as_slice(), include_bytes!("../vectors/reply_tcp_connect_start.bin").as_slice(), "drat se zmenil");
    assert_eq!(hs.len(), 1);
    assert_eq!(TcpConnectStartReply::decode(&data, hs, VERSION, &any).unwrap(), m);
    assert!(TcpConnectStartReply::decode(&encode_error(7, -5), Vec::new(), VERSION, &any).is_err());
    for cut in 0..data.len() {
        let _ = TcpConnectStartReply::decode(&data[..cut], Vec::new(), VERSION, &any);
    }
}

#[test]
fn request_send() {
    let m: FromClient = FromClient::Send { data: vec![202, 203] };
    let (data, hs) = m.clone().encode::<u32>(7, D, VERSION).unwrap();
    assert_eq!(data.as_slice(), include_bytes!("../vectors/req_send.bin").as_slice(), "drat se zmenil");
    assert_eq!(hs.len(), 0);
    let (h, back) = FromClient::decode(&data, hs, VERSION, &any).unwrap();
    assert_eq!(h, Header { op: op::SEND, id: 7, deadline: D });
    assert_eq!(back, m);
    for cut in 0..data.len() {
        let _ = FromClient::decode::<u32>(&data[..cut], Vec::new(), VERSION, &any);
    }
}

#[test]
fn reply_send() {
    let m: SendReply = SendReply { accepted: 203007 };
    let (data, hs) = m.clone().encode::<u32>(7, VERSION).unwrap();
    assert_eq!(data.as_slice(), include_bytes!("../vectors/reply_send.bin").as_slice(), "drat se zmenil");
    assert_eq!(hs.len(), 0);
    assert_eq!(SendReply::decode(&data, hs, VERSION, &any).unwrap(), m);
    assert!(SendReply::decode::<u32>(&encode_error(7, -5), Vec::new(), VERSION, &any).is_err());
    for cut in 0..data.len() {
        let _ = SendReply::decode::<u32>(&data[..cut], Vec::new(), VERSION, &any);
    }
}

#[test]
fn request_recv() {
    let m: FromClient = FromClient::Recv { max: 204007, flags: 205 };
    let (data, hs) = m.clone().encode::<u32>(7, D, VERSION).unwrap();
    assert_eq!(data.as_slice(), include_bytes!("../vectors/req_recv.bin").as_slice(), "drat se zmenil");
    assert_eq!(hs.len(), 0);
    let (h, back) = FromClient::decode(&data, hs, VERSION, &any).unwrap();
    assert_eq!(h, Header { op: op::RECV, id: 7, deadline: D });
    assert_eq!(back, m);
    for cut in 0..data.len() {
        let _ = FromClient::decode::<u32>(&data[..cut], Vec::new(), VERSION, &any);
    }
}

#[test]
fn reply_recv() {
    let m: RecvReply = RecvReply { data: vec![206, 207] };
    let (data, hs) = m.clone().encode::<u32>(7, VERSION).unwrap();
    assert_eq!(data.as_slice(), include_bytes!("../vectors/reply_recv.bin").as_slice(), "drat se zmenil");
    assert_eq!(hs.len(), 0);
    assert_eq!(RecvReply::decode(&data, hs, VERSION, &any).unwrap(), m);
    assert!(RecvReply::decode::<u32>(&encode_error(7, -5), Vec::new(), VERSION, &any).is_err());
    for cut in 0..data.len() {
        let _ = RecvReply::decode::<u32>(&data[..cut], Vec::new(), VERSION, &any);
    }
}

#[test]
fn request_shutdown() {
    let m: FromClient = FromClient::Shutdown {  };
    let (data, hs) = m.clone().encode::<u32>(7, D, VERSION).unwrap();
    assert_eq!(data.as_slice(), include_bytes!("../vectors/req_shutdown.bin").as_slice(), "drat se zmenil");
    assert_eq!(hs.len(), 0);
    let (h, back) = FromClient::decode(&data, hs, VERSION, &any).unwrap();
    assert_eq!(h, Header { op: op::SHUTDOWN, id: 7, deadline: D });
    assert_eq!(back, m);
    for cut in 0..data.len() {
        let _ = FromClient::decode::<u32>(&data[..cut], Vec::new(), VERSION, &any);
    }
}

#[test]
fn reply_shutdown() {
    let m: ShutdownReply = ShutdownReply {  };
    let (data, hs) = m.clone().encode::<u32>(7, VERSION).unwrap();
    assert_eq!(data.as_slice(), include_bytes!("../vectors/reply_shutdown.bin").as_slice(), "drat se zmenil");
    assert_eq!(hs.len(), 0);
    assert_eq!(ShutdownReply::decode(&data, hs, VERSION, &any).unwrap(), m);
    assert!(ShutdownReply::decode::<u32>(&encode_error(7, -5), Vec::new(), VERSION, &any).is_err());
    for cut in 0..data.len() {
        let _ = ShutdownReply::decode::<u32>(&data[..cut], Vec::new(), VERSION, &any);
    }
}

#[test]
fn request_addrs() {
    let m: FromClient = FromClient::Addrs {  };
    let (data, hs) = m.clone().encode::<u32>(7, D, VERSION).unwrap();
    assert_eq!(data.as_slice(), include_bytes!("../vectors/req_addrs.bin").as_slice(), "drat se zmenil");
    assert_eq!(hs.len(), 0);
    let (h, back) = FromClient::decode(&data, hs, VERSION, &any).unwrap();
    assert_eq!(h, Header { op: op::ADDRS, id: 7, deadline: D });
    assert_eq!(back, m);
    for cut in 0..data.len() {
        let _ = FromClient::decode::<u32>(&data[..cut], Vec::new(), VERSION, &any);
    }
}

#[test]
fn reply_addrs() {
    let m: AddrsReply = AddrsReply { local: SocketAddr { ip: Ip::V4 { octets: [115, 116, 117, 118] }, port: 210 }, remote: SocketAddr { ip: Ip::V4 { octets: [127, 128, 129, 130] }, port: 214 } };
    let (data, hs) = m.clone().encode::<u32>(7, VERSION).unwrap();
    assert_eq!(data.as_slice(), include_bytes!("../vectors/reply_addrs.bin").as_slice(), "drat se zmenil");
    assert_eq!(hs.len(), 0);
    assert_eq!(AddrsReply::decode(&data, hs, VERSION, &any).unwrap(), m);
    assert!(AddrsReply::decode::<u32>(&encode_error(7, -5), Vec::new(), VERSION, &any).is_err());
    for cut in 0..data.len() {
        let _ = AddrsReply::decode::<u32>(&data[..cut], Vec::new(), VERSION, &any);
    }
}

#[test]
fn request_accept() {
    let m: FromClient = FromClient::Accept {  };
    let (data, hs) = m.clone().encode::<u32>(7, D, VERSION).unwrap();
    assert_eq!(data.as_slice(), include_bytes!("../vectors/req_accept.bin").as_slice(), "drat se zmenil");
    assert_eq!(hs.len(), 0);
    let (h, back) = FromClient::decode(&data, hs, VERSION, &any).unwrap();
    assert_eq!(h, Header { op: op::ACCEPT, id: 7, deadline: D });
    assert_eq!(back, m);
    for cut in 0..data.len() {
        let _ = FromClient::decode::<u32>(&data[..cut], Vec::new(), VERSION, &any);
    }
}

#[test]
fn reply_accept() {
    let m: AcceptReply<u32> = AcceptReply { remote: SocketAddr { ip: Ip::V4 { octets: [139, 140, 141, 142] }, port: 218 }, local: SocketAddr { ip: Ip::V4 { octets: [151, 152, 153, 154] }, port: 222 }, stream: 323u32 };
    let (data, hs) = m.clone().encode(7, VERSION).unwrap();
    assert_eq!(data.as_slice(), include_bytes!("../vectors/reply_accept.bin").as_slice(), "drat se zmenil");
    assert_eq!(hs.len(), 1);
    assert_eq!(AcceptReply::decode(&data, hs, VERSION, &any).unwrap(), m);
    assert!(AcceptReply::decode(&encode_error(7, -5), Vec::new(), VERSION, &any).is_err());
    for cut in 0..data.len() {
        let _ = AcceptReply::decode(&data[..cut], Vec::new(), VERSION, &any);
    }
}

#[test]
fn request_local_addr() {
    let m: FromClient = FromClient::LocalAddr {  };
    let (data, hs) = m.clone().encode::<u32>(7, D, VERSION).unwrap();
    assert_eq!(data.as_slice(), include_bytes!("../vectors/req_local_addr.bin").as_slice(), "drat se zmenil");
    assert_eq!(hs.len(), 0);
    let (h, back) = FromClient::decode(&data, hs, VERSION, &any).unwrap();
    assert_eq!(h, Header { op: op::LOCAL_ADDR, id: 7, deadline: D });
    assert_eq!(back, m);
    for cut in 0..data.len() {
        let _ = FromClient::decode::<u32>(&data[..cut], Vec::new(), VERSION, &any);
    }
}

#[test]
fn reply_local_addr() {
    let m: LocalAddrReply = LocalAddrReply { local: SocketAddr { ip: Ip::V4 { octets: [166, 167, 168, 169] }, port: 227 } };
    let (data, hs) = m.clone().encode::<u32>(7, VERSION).unwrap();
    assert_eq!(data.as_slice(), include_bytes!("../vectors/reply_local_addr.bin").as_slice(), "drat se zmenil");
    assert_eq!(hs.len(), 0);
    assert_eq!(LocalAddrReply::decode(&data, hs, VERSION, &any).unwrap(), m);
    assert!(LocalAddrReply::decode::<u32>(&encode_error(7, -5), Vec::new(), VERSION, &any).is_err());
    for cut in 0..data.len() {
        let _ = LocalAddrReply::decode::<u32>(&data[..cut], Vec::new(), VERSION, &any);
    }
}

#[test]
fn request_listen() {
    let m: FromClient = FromClient::Listen { backlog: 228, buffers: Buffers { rx: 230007, tx: 231007 } };
    let (data, hs) = m.clone().encode::<u32>(7, D, VERSION).unwrap();
    assert_eq!(data.as_slice(), include_bytes!("../vectors/req_listen.bin").as_slice(), "drat se zmenil");
    assert_eq!(hs.len(), 0);
    let (h, back) = FromClient::decode(&data, hs, VERSION, &any).unwrap();
    assert_eq!(h, Header { op: op::LISTEN, id: 7, deadline: D });
    assert_eq!(back, m);
    for cut in 0..data.len() {
        let _ = FromClient::decode::<u32>(&data[..cut], Vec::new(), VERSION, &any);
    }
}

#[test]
fn reply_listen() {
    let m: ListenReply = ListenReply { local: SocketAddr { ip: Ip::V4 { octets: [190, 191, 192, 193] }, port: 235 } };
    let (data, hs) = m.clone().encode::<u32>(7, VERSION).unwrap();
    assert_eq!(data.as_slice(), include_bytes!("../vectors/reply_listen.bin").as_slice(), "drat se zmenil");
    assert_eq!(hs.len(), 0);
    assert_eq!(ListenReply::decode(&data, hs, VERSION, &any).unwrap(), m);
    assert!(ListenReply::decode::<u32>(&encode_error(7, -5), Vec::new(), VERSION, &any).is_err());
    for cut in 0..data.len() {
        let _ = ListenReply::decode::<u32>(&data[..cut], Vec::new(), VERSION, &any);
    }
}

#[test]
fn request_connect() {
    let m: FromClient = FromClient::Connect { target: SocketAddr { ip: Ip::V4 { octets: [202, 203, 204, 205] }, port: 239 }, buffers: Buffers { rx: 241007, tx: 242007 } };
    let (data, hs) = m.clone().encode::<u32>(7, D, VERSION).unwrap();
    assert_eq!(data.as_slice(), include_bytes!("../vectors/req_connect.bin").as_slice(), "drat se zmenil");
    assert_eq!(hs.len(), 0);
    let (h, back) = FromClient::decode(&data, hs, VERSION, &any).unwrap();
    assert_eq!(h, Header { op: op::CONNECT, id: 7, deadline: D });
    assert_eq!(back, m);
    for cut in 0..data.len() {
        let _ = FromClient::decode::<u32>(&data[..cut], Vec::new(), VERSION, &any);
    }
}

#[test]
fn reply_connect() {
    let m: ConnectReply = ConnectReply { local: SocketAddr { ip: Ip::V4 { octets: [223, 224, 225, 226] }, port: 246 } };
    let (data, hs) = m.clone().encode::<u32>(7, VERSION).unwrap();
    assert_eq!(data.as_slice(), include_bytes!("../vectors/reply_connect.bin").as_slice(), "drat se zmenil");
    assert_eq!(hs.len(), 0);
    assert_eq!(ConnectReply::decode(&data, hs, VERSION, &any).unwrap(), m);
    assert!(ConnectReply::decode::<u32>(&encode_error(7, -5), Vec::new(), VERSION, &any).is_err());
    for cut in 0..data.len() {
        let _ = ConnectReply::decode::<u32>(&data[..cut], Vec::new(), VERSION, &any);
    }
}

#[test]
fn request_connect_start() {
    let m: FromClient = FromClient::ConnectStart { target: SocketAddr { ip: Ip::V4 { octets: [235, 236, 237, 238] }, port: 250 }, buffers: Buffers { rx: 252007, tx: 253007 } };
    let (data, hs) = m.clone().encode::<u32>(7, D, VERSION).unwrap();
    assert_eq!(data.as_slice(), include_bytes!("../vectors/req_connect_start.bin").as_slice(), "drat se zmenil");
    assert_eq!(hs.len(), 0);
    let (h, back) = FromClient::decode(&data, hs, VERSION, &any).unwrap();
    assert_eq!(h, Header { op: op::CONNECT_START, id: 7, deadline: D });
    assert_eq!(back, m);
    for cut in 0..data.len() {
        let _ = FromClient::decode::<u32>(&data[..cut], Vec::new(), VERSION, &any);
    }
}

#[test]
fn reply_connect_start() {
    let m: ConnectStartReply = ConnectStartReply { local: SocketAddr { ip: Ip::V4 { octets: [0, 1, 2, 3] }, port: 257 } };
    let (data, hs) = m.clone().encode::<u32>(7, VERSION).unwrap();
    assert_eq!(data.as_slice(), include_bytes!("../vectors/reply_connect_start.bin").as_slice(), "drat se zmenil");
    assert_eq!(hs.len(), 0);
    assert_eq!(ConnectStartReply::decode(&data, hs, VERSION, &any).unwrap(), m);
    assert!(ConnectStartReply::decode::<u32>(&encode_error(7, -5), Vec::new(), VERSION, &any).is_err());
    for cut in 0..data.len() {
        let _ = ConnectStartReply::decode::<u32>(&data[..cut], Vec::new(), VERSION, &any);
    }
}

#[test]
fn request_send_to() {
    let m: FromClient = FromClient::SendTo { target: SocketAddr { ip: Ip::V4 { octets: [12, 13, 14, 15] }, port: 261 }, data: vec![6, 7] };
    let (data, hs) = m.clone().encode::<u32>(7, D, VERSION).unwrap();
    assert_eq!(data.as_slice(), include_bytes!("../vectors/req_send_to.bin").as_slice(), "drat se zmenil");
    assert_eq!(hs.len(), 0);
    let (h, back) = FromClient::decode(&data, hs, VERSION, &any).unwrap();
    assert_eq!(h, Header { op: op::SEND_TO, id: 7, deadline: D });
    assert_eq!(back, m);
    for cut in 0..data.len() {
        let _ = FromClient::decode::<u32>(&data[..cut], Vec::new(), VERSION, &any);
    }
}

#[test]
fn reply_send_to() {
    let m: SendToReply = SendToReply {  };
    let (data, hs) = m.clone().encode::<u32>(7, VERSION).unwrap();
    assert_eq!(data.as_slice(), include_bytes!("../vectors/reply_send_to.bin").as_slice(), "drat se zmenil");
    assert_eq!(hs.len(), 0);
    assert_eq!(SendToReply::decode(&data, hs, VERSION, &any).unwrap(), m);
    assert!(SendToReply::decode::<u32>(&encode_error(7, -5), Vec::new(), VERSION, &any).is_err());
    for cut in 0..data.len() {
        let _ = SendToReply::decode::<u32>(&data[..cut], Vec::new(), VERSION, &any);
    }
}

#[test]
fn request_recv_from() {
    let m: FromClient = FromClient::RecvFrom { max: 263007 };
    let (data, hs) = m.clone().encode::<u32>(7, D, VERSION).unwrap();
    assert_eq!(data.as_slice(), include_bytes!("../vectors/req_recv_from.bin").as_slice(), "drat se zmenil");
    assert_eq!(hs.len(), 0);
    let (h, back) = FromClient::decode(&data, hs, VERSION, &any).unwrap();
    assert_eq!(h, Header { op: op::RECV_FROM, id: 7, deadline: D });
    assert_eq!(back, m);
    for cut in 0..data.len() {
        let _ = FromClient::decode::<u32>(&data[..cut], Vec::new(), VERSION, &any);
    }
}

#[test]
fn reply_recv_from() {
    let m: RecvFromReply = RecvFromReply { from: SocketAddr { ip: Ip::V4 { octets: [30, 31, 32, 33] }, port: 267 }, data: vec![12, 13] };
    let (data, hs) = m.clone().encode::<u32>(7, VERSION).unwrap();
    assert_eq!(data.as_slice(), include_bytes!("../vectors/reply_recv_from.bin").as_slice(), "drat se zmenil");
    assert_eq!(hs.len(), 0);
    assert_eq!(RecvFromReply::decode(&data, hs, VERSION, &any).unwrap(), m);
    assert!(RecvFromReply::decode::<u32>(&encode_error(7, -5), Vec::new(), VERSION, &any).is_err());
    for cut in 0..data.len() {
        let _ = RecvFromReply::decode::<u32>(&data[..cut], Vec::new(), VERSION, &any);
    }
}

#[test]
fn request_readiness() {
    let m: FromClient = FromClient::Readiness {  };
    let (data, hs) = m.clone().encode::<u32>(7, D, VERSION).unwrap();
    assert_eq!(data.as_slice(), include_bytes!("../vectors/req_readiness.bin").as_slice(), "drat se zmenil");
    assert_eq!(hs.len(), 0);
    let (h, back) = FromClient::decode(&data, hs, VERSION, &any).unwrap();
    assert_eq!(h, Header { op: op::READINESS, id: 7, deadline: D });
    assert_eq!(back, m);
    for cut in 0..data.len() {
        let _ = FromClient::decode::<u32>(&data[..cut], Vec::new(), VERSION, &any);
    }
}

#[test]
fn reply_readiness() {
    let m: ReadinessReply<u32> = ReadinessReply { event: 369u32 };
    let (data, hs) = m.clone().encode(7, VERSION).unwrap();
    assert_eq!(data.as_slice(), include_bytes!("../vectors/reply_readiness.bin").as_slice(), "drat se zmenil");
    assert_eq!(hs.len(), 1);
    assert_eq!(ReadinessReply::decode(&data, hs, VERSION, &any).unwrap(), m);
    assert!(ReadinessReply::decode(&encode_error(7, -5), Vec::new(), VERSION, &any).is_err());
    for cut in 0..data.len() {
        let _ = ReadinessReply::decode(&data[..cut], Vec::new(), VERSION, &any);
    }
}

#[test]
fn request_dup() {
    let m: FromClient = FromClient::Dup {  };
    let (data, hs) = m.clone().encode::<u32>(7, D, VERSION).unwrap();
    assert_eq!(data.as_slice(), include_bytes!("../vectors/req_dup.bin").as_slice(), "drat se zmenil");
    assert_eq!(hs.len(), 0);
    let (h, back) = FromClient::decode(&data, hs, VERSION, &any).unwrap();
    assert_eq!(h, Header { op: op::DUP, id: 7, deadline: D });
    assert_eq!(back, m);
    for cut in 0..data.len() {
        let _ = FromClient::decode::<u32>(&data[..cut], Vec::new(), VERSION, &any);
    }
}

#[test]
fn reply_dup() {
    let m: DupReply<u32> = DupReply { channel: 370u32 };
    let (data, hs) = m.clone().encode(7, VERSION).unwrap();
    assert_eq!(data.as_slice(), include_bytes!("../vectors/reply_dup.bin").as_slice(), "drat se zmenil");
    assert_eq!(hs.len(), 1);
    assert_eq!(DupReply::decode(&data, hs, VERSION, &any).unwrap(), m);
    assert!(DupReply::decode(&encode_error(7, -5), Vec::new(), VERSION, &any).is_err());
    for cut in 0..data.len() {
        let _ = DupReply::decode(&data[..cut], Vec::new(), VERSION, &any);
    }
}

#[test]
fn request_kind() {
    let m: FromClient = FromClient::Kind {  };
    let (data, hs) = m.clone().encode::<u32>(7, D, VERSION).unwrap();
    assert_eq!(data.as_slice(), include_bytes!("../vectors/req_kind.bin").as_slice(), "drat se zmenil");
    assert_eq!(hs.len(), 0);
    let (h, back) = FromClient::decode(&data, hs, VERSION, &any).unwrap();
    assert_eq!(h, Header { op: op::KIND, id: 7, deadline: D });
    assert_eq!(back, m);
    for cut in 0..data.len() {
        let _ = FromClient::decode::<u32>(&data[..cut], Vec::new(), VERSION, &any);
    }
}

#[test]
fn reply_kind() {
    let m: KindReply = KindReply { kind: SockKind::Session };
    let (data, hs) = m.clone().encode::<u32>(7, VERSION).unwrap();
    assert_eq!(data.as_slice(), include_bytes!("../vectors/reply_kind.bin").as_slice(), "drat se zmenil");
    assert_eq!(hs.len(), 0);
    assert_eq!(KindReply::decode(&data, hs, VERSION, &any).unwrap(), m);
    assert!(KindReply::decode::<u32>(&encode_error(7, -5), Vec::new(), VERSION, &any).is_err());
    for cut in 0..data.len() {
        let _ = KindReply::decode::<u32>(&data[..cut], Vec::new(), VERSION, &any);
    }
}

#[test]
fn request_sock_error() {
    let m: FromClient = FromClient::SockError {  };
    let (data, hs) = m.clone().encode::<u32>(7, D, VERSION).unwrap();
    assert_eq!(data.as_slice(), include_bytes!("../vectors/req_sock_error.bin").as_slice(), "drat se zmenil");
    assert_eq!(hs.len(), 0);
    let (h, back) = FromClient::decode(&data, hs, VERSION, &any).unwrap();
    assert_eq!(h, Header { op: op::SOCK_ERROR, id: 7, deadline: D });
    assert_eq!(back, m);
    for cut in 0..data.len() {
        let _ = FromClient::decode::<u32>(&data[..cut], Vec::new(), VERSION, &any);
    }
}

#[test]
fn reply_sock_error() {
    let m: SockErrorReply = SockErrorReply { code: -272 };
    let (data, hs) = m.clone().encode::<u32>(7, VERSION).unwrap();
    assert_eq!(data.as_slice(), include_bytes!("../vectors/reply_sock_error.bin").as_slice(), "drat se zmenil");
    assert_eq!(hs.len(), 0);
    assert_eq!(SockErrorReply::decode(&data, hs, VERSION, &any).unwrap(), m);
    assert!(SockErrorReply::decode::<u32>(&encode_error(7, -5), Vec::new(), VERSION, &any).is_err());
    for cut in 0..data.len() {
        let _ = SockErrorReply::decode::<u32>(&data[..cut], Vec::new(), VERSION, &any);
    }
}

#[test]
fn version() {
    let (data, _) = FromClient::Version {}.encode::<u32>(7, D, VERSION).unwrap();
    assert_eq!(data.as_slice(), include_bytes!("../vectors/req_version.bin").as_slice());
    let r = VersionReply::CURRENT.encode(7);
    assert_eq!(r.as_slice(), include_bytes!("../vectors/reply_version.bin").as_slice());
    assert_eq!(VersionReply::decode(&r), Ok(VersionReply::CURRENT));
    // Starsi server operaci nezna: verze 1.
    let old = encode_abi_error(7, abi::Error::NotSupported);
    assert_eq!(VersionReply::decode(&old), Ok(VersionReply { version: 1, min_version: 1 }));
}

#[test]
fn id_zero_and_unknown_op() {
    assert_eq!(FromClient::Cancel {}.encode::<u32>(0, D, VERSION).err(), Some(abi::Error::InvalidArgs));
    let (c, _) = FromClient::Cancel {}.encode::<u32>(9, D, VERSION).unwrap();
    let mut zero = c.clone();
    zero[4..8].copy_from_slice(&0u32.to_le_bytes());
    assert_eq!(FromClient::decode::<u32>(&zero, Vec::new(), VERSION, &any).err(), Some(abi::Error::InvalidArgs));
    let mut unknown = c.clone();
    unknown[0..4].copy_from_slice(&0xffff_fff0u32.to_le_bytes());
    assert_eq!(FromClient::decode::<u32>(&unknown, Vec::new(), VERSION, &any).err(), Some(abi::Error::NotSupported));
    assert_eq!(request_header(&unknown).map(|h| h.id), Ok(9));
    let mut x: u64 = 0x9e37_79b9_7f4a_7c15;
    for len in 0..64usize {
        let mut d = Vec::new();
        for _ in 0..len {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            d.push(x as u8);
        }
        let _ = FromClient::decode::<u32>(&d, Vec::new(), VERSION, &any);
    }
}

#[test]
fn ids_never_zero_nor_busy() {
    let mut ids = Ids::new();
    assert_eq!(ids.take(|_| false), Ok(1));
    assert_eq!(ids.take(|i| i == 2 || i == 3), Ok(4));
    // Po preteceni: 0 se preskoci, obsazena se preskoci.
    let mut wrap = Ids::starting(u32::MAX);
    assert_eq!(wrap.take(|_| false), Ok(u32::MAX));
    assert_eq!(wrap.take(|i| i == 1), Ok(2));
}
