//! Minimal HTTP/1.1 client over `std::net`, with TLS (`rustls`, pure-Rust RustCrypto provider) for `https://`: one `POST` with a JSON body,
//! `Connection: close`.
//!
//! TLS policy: certificate chain and host name are always verified (system roots), TLS 1.2 and 1.3 only (the `rustls` defaults). There is no switch to turn verification off.

use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::Arc;
use std::time::{Duration, Instant};

use rustls::pki_types::{CertificateDer, ServerName};
use rustls::{ClientConfig, ClientConnection, RootCertStore, StreamOwned};

use crate::Error;

/// Largest accepted reply.
const MAX_REPLY: usize = 1 << 20;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Endpoint {
    pub host: String,
    pub port: u16,
    /// Path prefix without trailing slash (`""` or `/v1`).
    pub base: String,
    /// `https://`: the connection is wrapped in verified TLS.
    pub tls: bool,
}

impl Endpoint {
    pub fn is_loopback(&self) -> bool {
        self.host == "localhost" || self.host.trim_matches(['[', ']']).parse::<std::net::IpAddr>().is_ok_and(|ip| ip.is_loopback())
    }

    /// A key may be sent over TLS (verified) or to a loopback host.
    pub fn may_carry_key(&self) -> bool {
        self.tls || self.is_loopback()
    }
}

/// Parses `http(s)://host[:port][/base]`.
pub fn parse_endpoint(url: &str) -> Result<Endpoint, Error> {
    let (tls, rest) = match (url.strip_prefix("https://"), url.strip_prefix("http://")) {
        (Some(r), _) => (true, r),
        (_, Some(r)) => (false, r),
        _ => return Err(Error::Config("assistant.endpoint must start with http:// or https://".into())),
    };
    let (hostport, path) = match rest.find('/') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, ""),
    };
    if hostport.is_empty() || hostport.contains(['@', ' ', '\r', '\n']) || path.contains([' ', '\r', '\n', '?', '#']) {
        return Err(Error::Config("assistant.endpoint is not a valid URL".into()));
    }
    let (host, port) = if let Some(h) = hostport.strip_prefix('[') {
        let (h, p) = h.split_once(']').ok_or_else(|| Error::Config("invalid IPv6 address".into()))?;
        (format!("[{h}]"), p.strip_prefix(':'))
    } else {
        match hostport.rsplit_once(':') {
            Some((h, p)) => (h.to_string(), Some(p)),
            None => (hostport.to_string(), None),
        }
    };
    let port = match port {
        Some(p) => p.parse::<u16>().map_err(|_| Error::Config("invalid port in assistant.endpoint".into()))?,
        None if tls => 443,
        None => 80,
    };
    Ok(Endpoint { host, port, base: path.trim_end_matches('/').to_string(), tls })
}

/// Trust anchors: the system store; `extra` (tests, private CA) is added on top. No bundled roots (their data
/// licence, CDLA-Permissive-2.0, is not in `deny.toml`).
fn root_store(extra: &[CertificateDer<'static>]) -> RootCertStore {
    let mut roots = RootCertStore::empty();
    for c in rustls_native_certs::load_native_certs().certs {
        let _ = roots.add(c);
    }
    for c in extra {
        let _ = roots.add(c.clone());
    }
    roots
}

fn provider() -> rustls::crypto::CryptoProvider {
    crate::p521::provider()
}

fn tls_config(extra: &[CertificateDer<'static>]) -> Result<Arc<ClientConfig>, Error> {
    let provider = Arc::new(provider());
    let cfg = ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(|e| Error::Config(format!("TLS: {e}")))?
        .with_root_certificates(root_store(extra))
        .with_no_client_auth();
    Ok(Arc::new(cfg))
}

enum Conn {
    Plain(TcpStream),
    Tls(Box<StreamOwned<ClientConnection, TcpStream>>),
}

impl Conn {
    fn sock(&self) -> &TcpStream {
        match self {
            Conn::Plain(s) => s,
            Conn::Tls(s) => &s.sock,
        }
    }
}

impl Read for Conn {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        match self {
            Conn::Plain(s) => s.read(buf),
            Conn::Tls(s) => s.read(buf),
        }
    }
}

impl Write for Conn {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        match self {
            Conn::Plain(s) => s.write(buf),
            Conn::Tls(s) => s.write(buf),
        }
    }
    fn flush(&mut self) -> std::io::Result<()> {
        match self {
            Conn::Plain(s) => s.flush(),
            Conn::Tls(s) => s.flush(),
        }
    }
}

pub(crate) fn post_json(ep: &Endpoint, path: &str, body: &str, key: Option<&str>, timeout: Duration, extra_roots: &[CertificateDer<'static>]) -> Result<String, Error> {
    let net = |e: std::io::Error| Error::Network(e.to_string());
    if key.is_some() && !ep.may_carry_key() {
        return Err(Error::Config("an API key is only sent over https:// or to a loopback address".into()));
    }
    let host = ep.host.trim_start_matches('[').trim_end_matches(']');
    let deadline = Instant::now() + timeout;
    let addrs: Vec<_> = (host, ep.port).to_socket_addrs().map_err(net)?.collect();
    if addrs.is_empty() {
        return Err(Error::Network("host not found".into()));
    }
    if key.is_some() && !ep.tls && !addrs.iter().all(|a| a.ip().is_loopback()) {
        return Err(Error::Config("an API key is only sent over https:// or to a loopback address".into()));
    }
    let mut last = None;
    let mut sock = None;
    for a in &addrs {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            break;
        }
        match TcpStream::connect_timeout(a, left) {
            Ok(s) => {
                sock = Some(s);
                break;
            }
            Err(e) => last = Some(e),
        }
    }
    let sock = match sock {
        Some(s) => s,
        None => return Err(last.map(net).unwrap_or_else(|| Error::Network("timeout connecting".into()))),
    };
    sock.set_write_timeout(Some(timeout)).map_err(net)?;
    sock.set_read_timeout(Some(timeout)).map_err(net)?;
    let mut s = if ep.tls {
        let name = ServerName::try_from(host.to_string()).map_err(|_| Error::Config("assistant.endpoint host is not a valid TLS server name".into()))?;
        let conn = ClientConnection::new(tls_config(extra_roots)?, name).map_err(|e| Error::Network(format!("TLS: {e}")))?;
        Conn::Tls(Box::new(StreamOwned::new(conn, sock)))
    } else {
        Conn::Plain(sock)
    };
    let auth = key.map(|k| format!("Authorization: Bearer {k}\r\n")).unwrap_or_default();
    let default_port = if ep.tls { 443 } else { 80 };
    let hostport = if ep.port == default_port { ep.host.clone() } else { format!("{}:{}", ep.host, ep.port) };
    let req = format!(
        "POST {path} HTTP/1.1\r\nHost: {hostport}\r\nUser-Agent: termira-assistant\r\nContent-Type: application/json\r\nAccept: application/json\r\n{auth}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    // The handshake happens during this first write (and flush).
    s.write_all(req.as_bytes()).and_then(|_| s.flush()).map_err(|e| Error::Network(tls_hint(&e, ep)))?;
    let mut raw = Vec::new();
    let mut buf = [0u8; 8192];
    let mut clean = true;
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(Error::Network("timeout waiting for the answer".into()));
        }
        s.sock().set_read_timeout(Some(left)).map_err(net)?;
        match s.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                raw.extend_from_slice(&buf[..n]);
                if raw.len() > MAX_REPLY {
                    return Err(Error::Protocol("reply too large".into()));
                }
            }
            Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => return Err(Error::Network("timeout waiting for the answer".into())),
            Err(e) if ep.tls && e.kind() == std::io::ErrorKind::UnexpectedEof => {
                clean = false;
                break;
            }
            Err(e) => return Err(Error::Network(tls_hint(&e, ep))),
        }
    }
    parse_response(&raw, clean)
}

/// Certificate errors surface as `InvalidData` wrapping a `rustls::Error`: keep the message, never any secret.
fn tls_hint(e: &std::io::Error, ep: &Endpoint) -> String {
    if ep.tls && e.kind() == std::io::ErrorKind::InvalidData {
        format!("TLS verification failed for {}: {e}", ep.host)
    } else {
        e.to_string()
    }
}

fn parse_response(raw: &[u8], clean: bool) -> Result<String, Error> {
    let end = raw.windows(4).position(|w| w == b"\r\n\r\n").ok_or_else(|| Error::Protocol("truncated HTTP reply".into()))?;
    let head = String::from_utf8_lossy(&raw[..end]).into_owned();
    let mut lines = head.lines();
    let status: u16 = lines.next().and_then(|l| l.split_whitespace().nth(1)).and_then(|c| c.parse().ok()).ok_or_else(|| Error::Protocol("bad status line".into()))?;
    let chunked = lines.any(|l| l.to_ascii_lowercase().replace(' ', "").starts_with("transfer-encoding:chunked"));
    let body = &raw[end + 4..];
    if !clean && !chunked {
        // No close_notify: only accept a body whose declared length is complete.
        let len = head.lines().find_map(|l| l.to_ascii_lowercase().replace(' ', "").strip_prefix("content-length:").and_then(|v| v.parse::<usize>().ok()));
        if len.is_none_or(|n| body.len() < n) {
            return Err(Error::Protocol("TLS connection closed without close_notify: reply may be truncated".into()));
        }
    }
    let body = if chunked { dechunk(body)? } else { body.to_vec() };
    let text = String::from_utf8_lossy(&body).into_owned();
    if status == 200 {
        Ok(text)
    } else {
        let msg: String = crate::sanitize(&text).chars().take(300).collect();
        Err(Error::Status(status, msg))
    }
}

fn dechunk(mut b: &[u8]) -> Result<Vec<u8>, Error> {
    let bad = || Error::Protocol("bad chunked encoding".into());
    let mut out = Vec::new();
    loop {
        let eol = b.windows(2).position(|w| w == b"\r\n").ok_or_else(bad)?;
        let size_s = std::str::from_utf8(&b[..eol]).map_err(|_| bad())?;
        let size = usize::from_str_radix(size_s.split(';').next().unwrap_or("").trim(), 16).map_err(|_| bad())?;
        b = &b[eol + 2..];
        if size == 0 {
            return Ok(out);
        }
        if size.checked_add(2).is_none_or(|n| b.len() < n) {
            return Err(bad());
        }
        out.extend_from_slice(&b[..size]);
        b = &b[size + 2..];
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn endpoints() {
        let e = parse_endpoint("http://127.0.0.1:11434").unwrap();
        assert_eq!((e.host.as_str(), e.port, e.base.as_str()), ("127.0.0.1", 11434, ""));
        assert!(e.is_loopback());
        let e = parse_endpoint("http://example.org/v1/").unwrap();
        assert_eq!((e.port, e.base.as_str()), (80, "/v1"));
        assert!(!e.is_loopback());
        assert!(parse_endpoint("http://[::1]:8080").unwrap().is_loopback());
        assert!(parse_endpoint("http://localhost:1").unwrap().is_loopback());
        for evil in ["127.evil.com", "127.0.0.1.evil.com", "localhost.evil.com", "10.0.0.1", "0.0.0.0"] {
            assert!(!parse_endpoint(&format!("http://{evil}")).unwrap().is_loopback(), "{evil}");
        }
        assert!(parse_endpoint("http://127.5.5.5").unwrap().is_loopback());
        let e = parse_endpoint("https://api.example.com/v1").unwrap();
        assert_eq!((e.port, e.tls, e.base.as_str()), (443, true, "/v1"));
        assert!(e.may_carry_key() && !e.is_loopback());
        assert!(!parse_endpoint("http://example.org").unwrap().may_carry_key());
        assert!(parse_endpoint("ftp://x").is_err());
        assert!(parse_endpoint("http://u@h").is_err());
        assert!(parse_endpoint("http://h:99999").is_err());
    }

    #[test]
    fn chunked() {
        assert_eq!(dechunk(b"3\r\nabc\r\n2\r\nde\r\n0\r\n\r\n").unwrap(), b"abcde");
        assert!(dechunk(b"zz\r\n").is_err());
        assert!(dechunk(b"5\r\nab").is_err());
        assert!(dechunk(b"ffffffffffffffff\r\nab\r\n").is_err(), "size overflow must not panic");
    }
}
