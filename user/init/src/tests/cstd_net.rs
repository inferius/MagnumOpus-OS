//! Sada `cstd sit`: sockety knihovny C (`ctest net`). Zustava v initu
//! (krok 3 presunu do systestu): potrebuje profil firewallu home
//! (`firewall::ensure_home`, stav initu) a koren site.

use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use core::time::Duration;

use libos::Startup;
use libos::abi::params::tag;
use libos::spawn::StartHandle;
use testkit::stdapp::run_std_app;

use super::{Test, TestResult, devices, fail};

pub const TESTS: &[Test] = &[("ctest net: sockety, getaddrinfo, poll, select, epoll, accept", ctest_net)];

/// Sockety knihovny C proti pomocnym serverum hostitele (jako `std sit`):
/// relace jen s porty testu, naslouchani pro zpetne spojeni.
fn ctest_net(s: &Startup) -> TestResult {
    use alloc::format;
    use netproto::{Policy, Rule, Target, proto, rights};

    use super::net::{HOST, configured, host, net, ports};

    let Some(p) = ports(s, "ctest net")? else {
        return Ok(());
    };
    let root = net()?;
    configured(root)?;
    // Prichozi spojeni pusti jen profil home.
    super::firewall::ensure_home()?;
    let target = Target::Net { addr: HOST, prefix: 32 };
    let mut policy = Policy::only(vec![
        Rule::port(proto::TCP, target.clone(), p.echo),
        Rule::port(proto::TCP, target.clone(), p.closed),
        Rule::port(proto::TCP, target.clone(), p.callback),
        Rule::port(proto::UDP, target, p.udp_echo),
    ]);
    // Loopback (predani socketu, krok share; navazani, krok bind):
    // spojeni na libovolny port loopbacku, navazani na 47100-47103.
    policy.connect.get_or_insert_with(Vec::new).push(Rule::any_port(
        proto::TCP,
        Target::Net { addr: core::net::IpAddr::V4(core::net::Ipv4Addr::LOCALHOST), prefix: 8 },
    ));
    // Naslouchat smi jen na portu presmerovanem z hostitele (a 47100-47103).
    policy.bind = Some(vec![(p.forwarded, p.forwarded), (47100, 47103)]);
    let session = root
        .restrict(rights::CLIENT | rights::TCP_LISTEN, &policy)
        .map_err(|e| fail("restrict", e))?;
    let env = [
        format!("ECHO={}", host(p.echo)),
        format!("UDP_ECHO={}", host(p.udp_echo)),
        format!("CLOSED={}", host(p.closed)),
        format!("REFUSES={}", u8::from(p.refuses)),
        format!("CALLBACK={}", host(p.callback)),
        format!("FORWARDED={}", p.forwarded),
        String::from("NAME=echo.magnumopus"),
    ];
    let env: Vec<&str> = env.iter().map(|e| e.as_str()).collect();
    let ch = session.into_channel().map_err(|e| format!("predani site: {e:?}"))?;
    // Kanal ke launchd a relace FS: krok share spousti potomky (predani
    // socketu; posix_spawn hleda program a pracovni adresar ve FS).
    let launch = crate::launch::client().map_err(|e| fail("kanal ke launchd", e))?;
    let fs = devices().and_then(|d| d.fs.as_ref()).ok_or("sluzba fsd nebezi")?;
    let own = fs.connect().map_err(|e| fail("relace fsd", e))?;
    let run = run_std_app(
        s,
        "ctest",
        &["net"],
        &env,
        vec![
            StartHandle::tagged(tag::NET, ch.into_handle()),
            StartHandle::tagged(tag::LAUNCH, launch.into_handle()),
            StartHandle::tagged(tag::FS, own.into_channel().into_handle()),
        ],
        Duration::from_secs(120),
    )?;
    run.expect("ctest", &["tcp", "udp", "dns", "refused", "accept", "share", "netrole", "bind"])
}

