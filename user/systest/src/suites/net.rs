//! Sit pro sady systestu: pomucky z `libs/testkit` (porty pomocnych
//! serveru, hostitel slirp) a relace site, kterou systest dostal
//! (`testctl::tag::NET`, jen klient ke hostiteli).

pub(super) use testkit::nettest::{HOST, configured, host, ports};

use alloc::string::String;
use netproto::Net;

use super::devices;

pub(super) fn net() -> Result<&'static Net, String> {
    devices().and_then(|d| d.net.as_ref()).ok_or_else(|| String::from("relace site chybi (testctl::tag::NET)"))
}
