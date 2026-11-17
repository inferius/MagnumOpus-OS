//! Proud "ze site" nad vstupem fuzzeru a pozadavek s limity knihovny.

use httpc::{Limits, Method, Request, Url};

pub struct Stream<'a> {
    data: &'a [u8],
}

impl<'a> Stream<'a> {
    pub fn new(data: &'a [u8]) -> Self {
        Self { data }
    }
}

impl netproto::io::Read for Stream<'_> {
    fn read(&mut self, buf: &mut [u8]) -> Result<usize, abi::Error> {
        // Po kouskach (nejvys 512 B): parser musi zvladnout deleni kdekoli.
        let n = buf.len().min(self.data.len()).min(1 + (self.data.first().copied().unwrap_or(0) as usize) * 2);
        buf[..n].copy_from_slice(&self.data[..n]);
        self.data = &self.data[n..];
        Ok(n)
    }
}

impl netproto::io::Write for Stream<'_> {
    fn write(&mut self, buf: &[u8]) -> Result<usize, abi::Error> {
        Ok(buf.len())
    }
    fn flush(&mut self) -> Result<(), abi::Error> {
        Ok(())
    }
}

pub fn request() -> (Request, Limits) {
    let url = Url::parse("http://example.com/a").expect("url");
    let limits = Limits { max_body: 1 << 20, ..Limits::default() };
    (Request::new(Method::Get, url), limits)
}
