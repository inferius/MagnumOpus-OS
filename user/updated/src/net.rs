//! Stahovani ze serveru aktualizaci: jen HTTP bez TLS (mistni sit,
//! integritu a puvod dava podpis manifestu), jedno spojeni na soubor.

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use core::time::Duration;

use httpc::{Client, Connector, Limits, Method, Scheme, Url, Version};
use netproto::{Net, TcpStream};
use updateproto::manifest::Hasher;

use crate::esp::Volume;

const TIMEOUT: Duration = Duration::from_secs(30);

struct Plain<'a>(&'a Net);

impl Connector for Plain<'_> {
    type Stream = TcpStream;

    fn connect(&mut self, url: &Url) -> httpc::Result<(TcpStream, Version)> {
        if url.scheme != Scheme::Http {
            return Err(httpc::Error::Request("server aktualizaci jen pres http"));
        }
        let addr = url.host.parse::<core::net::IpAddr>();
        let s = match addr {
            Ok(ip) => self.0.tcp_connect(core::net::SocketAddr::new(ip, url.port), Some(TIMEOUT)),
            Err(_) => self.0.tcp_connect_host(&url.host, url.port, Some(TIMEOUT)),
        }
        .map_err(|e| httpc::Error::Transport(e, format!("{}:{}", url.host, url.port)))?;
        s.set_read_timeout(Some(TIMEOUT));
        Ok((s, Version::Http11))
    }
}

fn client(net: &Net, max_body: usize) -> Client<Plain<'_>> {
    Client::new(Plain(net), Limits { max_body, max_redirects: 0, ..Limits::default() })
}

/// Maly soubor do pameti (nejvys `max` B).
pub fn get(net: &Net, url: &str, max: usize) -> Result<Vec<u8>, String> {
    let r = client(net, max).get(url).map_err(|e| format!("{url}: {e}"))?;
    if r.status != 200 {
        return Err(format!("{url}: server odpovedel {}", r.status));
    }
    Ok(r.body)
}

/// Prijem tela primo do souboru na ESP s otiskem.
struct EspSink<'a> {
    vol: &'a mut Volume,
    st: Option<fatw::Stream>,
    hash: Hasher,
    size: u64,
}

impl httpc::Sink for EspSink<'_> {
    fn head(&mut self, status: u16, _headers: &[httpc::Header], len: Option<u64>) -> httpc::Result<()> {
        if status != 200 {
            return Err(httpc::Error::Protocol(format!("server odpovedel {status}")));
        }
        if len != Some(self.size) {
            return Err(httpc::Error::Protocol(String::from("velikost souboru neodpovida manifestu")));
        }
        Ok(())
    }

    fn data(&mut self, chunk: &[u8]) -> httpc::Result<()> {
        let st = self.st.as_mut().ok_or(httpc::Error::Request("zapis uz skoncil"))?;
        self.hash.update(chunk);
        self.vol.stream_write(st, chunk).map_err(|e| httpc::Error::Protocol(format!("oddil EFI: {e:?}")))
    }
}

/// Stahne soubor `size` B do `dir/name` na ESP; vraci SHA-256 prijatych dat.
pub fn download(net: &Net, url: &str, vol: &mut Volume, dir: &str, name: &str, size: u64, t: fatw::Stamp) -> Result<[u8; 32], String> {
    let st = vol.begin_stream(dir, name, size, t).map_err(crate::esp::fat)?;
    let mut sink = EspSink { vol, st: Some(st), hash: Hasher::new(), size };
    let url_p = Url::parse(url).map_err(|e| format!("{url}: {e}"))?;
    client(net, 0)
        .request_to(httpc::Request::new(Method::Get, url_p), &mut sink)
        .map_err(|e| format!("{url}: {e}"))?;
    let st = sink.st.take().ok_or("zapis")?;
    let hash = core::mem::take(&mut sink.hash).finish();
    sink.vol.finish_stream(st).map_err(crate::esp::fat)?;
    Ok(hash)
}
