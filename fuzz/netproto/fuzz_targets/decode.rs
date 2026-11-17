// Vygenerovano (`cargo xtask idl`); rucne neupravovat.
#![no_main]

use libfuzzer_sys::fuzz_target;

use netproto::idl::*;

fuzz_target!(|data: &[u8]| {
    let n = data.first().map_or(0, |b| usize::from(*b % 4));
    let rest = data.get(1..).unwrap_or(&[]);
    let any = |_: &u32, _: u32, _: u32| true;
    let _ = FromClient::decode::<u32>(rest, vec![0u32; n], VERSION, &any);
    let _ = InfoReply::decode::<u32>(rest, vec![0u32; n], VERSION, &any);
    let _ = WaitConfiguredReply::decode::<u32>(rest, vec![0u32; n], VERSION, &any);
    let _ = TcpConnectReply::<u32>::decode(rest, vec![0u32; n], VERSION, &any);
    let _ = TcpListenReply::<u32>::decode(rest, vec![0u32; n], VERSION, &any);
    let _ = UdpBindReply::<u32>::decode(rest, vec![0u32; n], VERSION, &any);
    let _ = ResolveReply::decode::<u32>(rest, vec![0u32; n], VERSION, &any);
    let _ = PingReply::decode::<u32>(rest, vec![0u32; n], VERSION, &any);
    let _ = RestrictReply::<u32>::decode(rest, vec![0u32; n], VERSION, &any);
    let _ = SetDnsReply::decode::<u32>(rest, vec![0u32; n], VERSION, &any);
    let _ = AuditReply::decode::<u32>(rest, vec![0u32; n], VERSION, &any);
    let _ = StatsReply::decode::<u32>(rest, vec![0u32; n], VERSION, &any);
    let _ = TcpBindReply::<u32>::decode(rest, vec![0u32; n], VERSION, &any);
    let _ = TcpConnectStartReply::<u32>::decode(rest, vec![0u32; n], VERSION, &any);
    let _ = SendReply::decode::<u32>(rest, vec![0u32; n], VERSION, &any);
    let _ = RecvReply::decode::<u32>(rest, vec![0u32; n], VERSION, &any);
    let _ = ShutdownReply::decode::<u32>(rest, vec![0u32; n], VERSION, &any);
    let _ = AddrsReply::decode::<u32>(rest, vec![0u32; n], VERSION, &any);
    let _ = AcceptReply::<u32>::decode(rest, vec![0u32; n], VERSION, &any);
    let _ = LocalAddrReply::decode::<u32>(rest, vec![0u32; n], VERSION, &any);
    let _ = ListenReply::decode::<u32>(rest, vec![0u32; n], VERSION, &any);
    let _ = ConnectReply::decode::<u32>(rest, vec![0u32; n], VERSION, &any);
    let _ = ConnectStartReply::decode::<u32>(rest, vec![0u32; n], VERSION, &any);
    let _ = SendToReply::decode::<u32>(rest, vec![0u32; n], VERSION, &any);
    let _ = RecvFromReply::decode::<u32>(rest, vec![0u32; n], VERSION, &any);
    let _ = ReadinessReply::<u32>::decode(rest, vec![0u32; n], VERSION, &any);
    let _ = DupReply::<u32>::decode(rest, vec![0u32; n], VERSION, &any);
    let _ = KindReply::decode::<u32>(rest, vec![0u32; n], VERSION, &any);
    let _ = SockErrorReply::decode::<u32>(rest, vec![0u32; n], VERSION, &any);
    let _ = VersionReply::decode(rest);
});
