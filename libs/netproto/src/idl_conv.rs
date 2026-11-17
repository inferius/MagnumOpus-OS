//! Prevody mezi vygenerovanymi typy (`idl`, popis `netproto.idl`)
//! a verejnymi typy knihovny (`core::net`, `Info`, `Policy`, ...). Drat je
//! stejny (test `tests_idl.rs`); verejne API se generovanim nemeni.

use alloc::string::String;
use alloc::vec::Vec;
use core::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};

use crate::fw::{AppStats, AuditRecord};
use crate::policy::{BindScope, Policy, Rule, Target};
use crate::{Buffers, Info, Quota, Restriction, idl};

impl From<IpAddr> for idl::Ip {
    fn from(a: IpAddr) -> Self {
        match a {
            IpAddr::V4(v) => idl::Ip::V4 { octets: v.octets() },
            IpAddr::V6(v) => idl::Ip::V6 { octets: v.octets() },
        }
    }
}

impl From<idl::Ip> for IpAddr {
    fn from(a: idl::Ip) -> Self {
        match a {
            idl::Ip::V4 { octets } => IpAddr::V4(Ipv4Addr::from(octets)),
            idl::Ip::V6 { octets } => IpAddr::V6(Ipv6Addr::from(octets)),
        }
    }
}

impl From<SocketAddr> for idl::SocketAddr {
    fn from(a: SocketAddr) -> Self {
        idl::SocketAddr { ip: a.ip().into(), port: a.port() }
    }
}

impl From<idl::SocketAddr> for SocketAddr {
    fn from(a: idl::SocketAddr) -> Self {
        SocketAddr::new(a.ip.into(), a.port)
    }
}

impl From<Buffers> for idl::Buffers {
    fn from(b: Buffers) -> Self {
        idl::Buffers { rx: b.rx, tx: b.tx }
    }
}

impl From<&Info> for idl::Info {
    fn from(i: &Info) -> Self {
        idl::Info {
            mac: i.mac,
            mtu: i.mtu,
            flags: u8::from(i.link_up) | u8::from(i.configured) << 1,
            addr: i.addr.map(|(a, p)| idl::IfAddr { ip: a.into(), prefix: p }),
            gateway: i.gateway.map(Into::into),
            dns: i.dns.iter().map(|a| (*a).into()).collect(),
            rights: i.rights,
            unauthenticated_fallback: i.unauthenticated_fallback,
            version: i.version,
        }
    }
}

impl From<idl::Info> for Info {
    fn from(i: idl::Info) -> Self {
        Info {
            mac: i.mac,
            mtu: i.mtu,
            link_up: i.flags & 1 != 0,
            configured: i.flags & 2 != 0,
            addr: i.addr.map(|a| (a.ip.into(), a.prefix)),
            gateway: i.gateway.map(Into::into),
            dns: i.dns.into_iter().map(Into::into).collect(),
            rights: i.rights,
            unauthenticated_fallback: i.unauthenticated_fallback,
            version: i.version,
        }
    }
}

impl From<&Rule> for idl::Rule {
    fn from(r: &Rule) -> Self {
        let target = match &r.target {
            Target::Any => idl::Target::Any {},
            Target::Net { addr, prefix } => idl::Target::Net { addr: (*addr).into(), prefix: *prefix },
            Target::Host(h) => idl::Target::Host { name: h.clone() },
        };
        idl::Rule { protos: r.protos, target, ports: idl::PortRange { lo: r.ports.0, hi: r.ports.1 } }
    }
}

impl From<&Policy> for idl::Policy {
    fn from(p: &Policy) -> Self {
        idl::Policy {
            connect: p.connect.as_ref().map(|v| v.iter().map(Into::into).collect()),
            bind: p.bind.as_ref().map(|v| v.iter().map(|(lo, hi)| idl::PortRange { lo: *lo, hi: *hi }).collect()),
            bind_scope: match p.bind_scope {
                BindScope::Any => idl::BindScope::Any,
                BindScope::Loopback => idl::BindScope::Loopback,
            },
        }
    }
}

impl From<&Quota> for idl::Quota {
    fn from(q: &Quota) -> Self {
        idl::Quota { sockets: q.sockets, bytes: q.bytes, ops: q.ops }
    }
}

impl From<&Restriction> for idl::Restriction {
    fn from(r: &Restriction) -> Self {
        idl::Restriction {
            rights: r.rights,
            policy: (&r.policy).into(),
            flags: r.flags,
            app: r.app.clone(),
            quota: (&r.quota).into(),
            scope: r.scope,
        }
    }
}

impl From<&AuditRecord> for idl::AuditRecord {
    fn from(r: &AuditRecord) -> Self {
        idl::AuditRecord {
            seq: r.seq,
            time: r.time,
            kind: r.kind,
            app: r.app.clone(),
            proto: r.proto,
            remote: r.remote.map(Into::into),
            local_port: r.local_port,
            detail: r.detail.clone(),
        }
    }
}

impl From<idl::AuditRecord> for AuditRecord {
    fn from(r: idl::AuditRecord) -> Self {
        AuditRecord {
            seq: r.seq,
            time: r.time,
            kind: r.kind,
            app: r.app,
            proto: r.proto,
            remote: r.remote.map(Into::into),
            local_port: r.local_port,
            detail: r.detail,
        }
    }
}

impl From<&AppStats> for idl::AppStats {
    fn from(s: &AppStats) -> Self {
        idl::AppStats { app: s.app.clone(), sent: s.sent, received: s.received, sockets: s.sockets }
    }
}

impl From<idl::AppStats> for AppStats {
    fn from(s: idl::AppStats) -> Self {
        AppStats { app: s.app, sent: s.sent, received: s.received, sockets: s.sockets }
    }
}

/// Text zaznamu auditu zkraceny na limit protokolu (`MAX_DETAIL`) na
/// hranici znaku.
pub fn clip(s: &str, max: usize) -> String {
    let mut n = s.len().min(max);
    while !s.is_char_boundary(n) {
        n -= 1;
    }
    String::from(&s[..n])
}

/// Adresy pro odpoved `RESOLVE` (nejvys `MAX_ADDRS`).
pub fn clip_addrs(a: &[IpAddr]) -> Vec<IpAddr> {
    a.iter().take(idl::MAX_ADDRS).copied().collect()
}
