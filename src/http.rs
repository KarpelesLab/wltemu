//! Just enough HTTPS for the firmware fetcher and the JSON-RPC client
//! ([`crate::drive::btc::rpc`]): `GET` and `POST`, HTTP/1.1, redirects (GET),
//! `Content-Length` or chunked bodies, `Connection: close`.
//!
//! TLS is purecrypto's sans-I/O engine (TLS 1.2/1.3, certificates checked
//! against its embedded root store, the host name checked by SNI); this file
//! moves its records over a `TcpStream` and speaks HTTP/1.1 (RFC 9112) on
//! top. An `https_proxy` / `HTTPS_PROXY` (`http://host:port`, no
//! credentials) is used through `CONNECT` (RFC 9110 §9.3.6), except for the
//! hosts `no_proxy` names; TLS still runs end to end. No compression, no
//! keep-alive: each request is one connection.
//!
//! Host glue, under the `cli` feature: the library's core never does I/O.

use std::io::{Read, Write};
use std::net::TcpStream;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use purecrypto::rng::OsRng;
use purecrypto::tls::{Config, Connection, RootCertStore, Step};

const USER_AGENT: &str = concat!("wltemu/", env!("CARGO_PKG_VERSION"));
const MAX_BODY: usize = 256 << 20;

fn roots() -> RootCertStore {
    static ROOTS: OnceLock<RootCertStore> = OnceLock::new();
    ROOTS
        .get_or_init(RootCertStore::with_embedded_roots)
        .clone()
}

struct Url<'a> {
    host: &'a str,
    port: u16,
    path: &'a str,
}

fn parse_url(url: &str) -> Result<Url<'_>, String> {
    let rest = url
        .strip_prefix("https://")
        .ok_or_else(|| format!("{url}: only https:// is fetched"))?;
    let (authority, path) = match rest.find('/') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, "/"),
    };
    let (host, port) = match authority.rsplit_once(':') {
        Some((h, p)) => (h, p.parse().map_err(|_| format!("{url}: bad port"))?),
        None => (authority, 443),
    };
    Ok(Url { host, port, path })
}

/// The proxy to reach `host` through, from the environment: `host:port`.
fn proxy_for(host: &str) -> Option<String> {
    let var = |k: &str| std::env::var(k).ok().filter(|v| !v.is_empty());
    let proxy = var("https_proxy").or_else(|| var("HTTPS_PROXY"))?;
    let skip = var("no_proxy")
        .or_else(|| var("NO_PROXY"))
        .unwrap_or_default();
    let host = host.to_ascii_lowercase();
    for n in skip.split(',').map(|n| n.trim().to_ascii_lowercase()) {
        let n = n.trim_start_matches('.');
        if n == "*" || (!n.is_empty() && (host == n || host.ends_with(&format!(".{n}")))) {
            return None;
        }
    }
    let p = proxy.strip_prefix("http://").unwrap_or(&proxy);
    let p = p.split('/').next().unwrap_or(p);
    Some(if p.contains(':') {
        p.to_string()
    } else {
        format!("{p}:80")
    })
}

/// A TCP connection to `host:port`, directly or through the proxy's tunnel.
fn tcp(host: &str, port: u16) -> Result<TcpStream, String> {
    let Some(proxy) = proxy_for(host) else {
        return TcpStream::connect((host, port)).map_err(|e| format!("{host}: {e}"));
    };
    let mut sock = TcpStream::connect(proxy.as_str()).map_err(|e| format!("proxy {proxy}: {e}"))?;
    sock.set_read_timeout(Some(Duration::from_secs(60))).ok();
    let req = format!("CONNECT {host}:{port} HTTP/1.1\r\nHost: {host}:{port}\r\n\r\n");
    sock.write_all(req.as_bytes())
        .map_err(|e| format!("proxy {proxy}: {e}"))?;
    // The reply's head, a byte at a time so nothing of the tunnel is eaten.
    let mut head = Vec::new();
    let mut b = [0u8; 1];
    while !head.ends_with(b"\r\n\r\n") {
        if head.len() > 16 * 1024 || sock.read(&mut b).map_err(|e| e.to_string())? == 0 {
            return Err(format!("proxy {proxy}: bad CONNECT reply"));
        }
        head.push(b[0]);
    }
    let status = String::from_utf8_lossy(&head);
    let code = status.split_whitespace().nth(1).unwrap_or("");
    if code != "200" {
        let line = status.lines().next().unwrap_or("");
        return Err(format!("proxy {proxy}: CONNECT {host}:{port}: {line}"));
    }
    Ok(sock)
}

/// A TLS connection over TCP, as a blocking byte stream.
struct Tls {
    sock: TcpStream,
    conn: Connection,
    plain: Vec<u8>,
    eof: bool,
}

impl Tls {
    fn connect(host: &str, port: u16) -> Result<Tls, String> {
        let sock = tcp(host, port)?;
        sock.set_read_timeout(Some(Duration::from_secs(60))).ok();
        sock.set_write_timeout(Some(Duration::from_secs(60))).ok();
        let cfg = Config::builder()
            .tls_only()
            .rng(Arc::new(OsRng))
            .roots(roots())
            .server_name(host)
            .alpn(vec![b"http/1.1".to_vec()])
            .build();
        let conn = Connection::client(&cfg).map_err(|e| format!("{host}: TLS: {e:?}"))?;
        let mut t = Tls {
            sock,
            conn,
            plain: Vec::new(),
            eof: false,
        };
        let mut buf = vec![0u8; 16 * 1024];
        loop {
            match t
                .conn
                .drive()
                .map_err(|e| format!("{host}: TLS handshake: {e:?}"))?
            {
                Step::WantWrite => t.flush()?,
                Step::WantRead => {
                    let n = t.sock.read(&mut buf).map_err(|e| format!("{host}: {e}"))?;
                    if n == 0 {
                        return Err(format!(
                            "{host}: connection closed during the TLS handshake"
                        ));
                    }
                    t.conn
                        .feed(&buf[..n])
                        .map_err(|e| format!("{host}: TLS: {e:?}"))?;
                }
                Step::Complete => break,
                _ => {}
            }
        }
        t.flush()?;
        Ok(t)
    }

    fn flush(&mut self) -> Result<(), String> {
        loop {
            let out = self.conn.pop().map_err(|e| format!("TLS: {e:?}"))?;
            if out.is_empty() {
                return Ok(());
            }
            self.sock.write_all(&out).map_err(|e| e.to_string())?;
        }
    }

    fn send(&mut self, data: &[u8]) -> Result<(), String> {
        self.conn.send(data).map_err(|e| format!("TLS: {e:?}"))?;
        self.flush()
    }

    /// More plaintext into `self.plain`; false at the end of the stream.
    fn fill(&mut self) -> Result<bool, String> {
        if self.eof {
            return Ok(false);
        }
        let mut buf = vec![0u8; 32 * 1024];
        loop {
            let got = self.conn.recv().map_err(|e| format!("TLS: {e:?}"))?;
            if !got.is_empty() {
                self.plain.extend_from_slice(&got);
                return Ok(true);
            }
            if self.conn.received_close_notify() {
                self.eof = true;
                return Ok(false);
            }
            let n = match self.sock.read(&mut buf) {
                Ok(n) => n,
                Err(e) => return Err(e.to_string()),
            };
            if n == 0 {
                // A close without close_notify: acceptable only where the
                // body length is known, which the caller checks.
                self.eof = true;
                return Ok(false);
            }
            self.conn
                .feed(&buf[..n])
                .map_err(|e| format!("TLS: {e:?}"))?;
            self.flush()?;
        }
    }

    /// Bytes up to and including the next CRLF.
    fn line(&mut self) -> Result<Vec<u8>, String> {
        loop {
            if let Some(i) = self.plain.windows(2).position(|w| w == b"\r\n") {
                return Ok(self.plain.drain(..i + 2).collect());
            }
            if !self.fill()? {
                return Err("connection closed in the headers".into());
            }
        }
    }

    fn exact(&mut self, n: usize) -> Result<Vec<u8>, String> {
        while self.plain.len() < n {
            if !self.fill()? {
                return Err(format!(
                    "connection closed after {} of {n} body bytes",
                    self.plain.len()
                ));
            }
        }
        Ok(self.plain.drain(..n).collect())
    }
}

/// One response.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Response {
    /// The status code.
    pub status: u16,
    /// The header fields, in order, as sent.
    pub headers: Vec<(String, String)>,
    /// The body, de-chunked.
    pub body: Vec<u8>,
}

impl Response {
    /// The first header field with this name (case-insensitive).
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }
}

/// A request body and its media type.
type Body<'a> = Option<(&'a str, &'a [u8])>;

fn once(
    method: &str,
    url: &str,
    extra: &[(&str, &str)],
    body: Body<'_>,
) -> Result<Response, String> {
    let u = parse_url(url)?;
    let mut t = Tls::connect(u.host, u.port)?;
    let host = if u.port == 443 {
        u.host.to_string()
    } else {
        format!("{}:{}", u.host, u.port)
    };
    let mut req = format!(
        "{method} {} HTTP/1.1\r\nHost: {host}\r\nUser-Agent: {USER_AGENT}\r\nAccept-Encoding: identity\r\nConnection: close\r\n",
        u.path
    );
    if let Some((kind, b)) = body {
        req += &format!("Content-Type: {kind}\r\nContent-Length: {}\r\n", b.len());
    }
    for (k, v) in extra {
        req += &format!("{k}: {v}\r\n");
    }
    req += "\r\n";
    let mut req = req.into_bytes();
    if let Some((_, b)) = body {
        req.extend_from_slice(b);
    }
    t.send(&req)?;

    let status_line = String::from_utf8_lossy(&t.line()?).trim().to_string();
    let status: u16 = status_line
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .ok_or_else(|| format!("{url}: bad status line {status_line:?}"))?;
    let mut headers = Vec::new();
    loop {
        let l = t.line()?;
        let l = String::from_utf8_lossy(&l).trim_end().to_string();
        if l.is_empty() {
            break;
        }
        if let Some((k, v)) = l.split_once(':') {
            headers.push((k.trim().to_string(), v.trim().to_string()));
        }
    }
    let mut r = Response {
        status,
        headers,
        body: Vec::new(),
    };
    let chunked = r
        .header("transfer-encoding")
        .is_some_and(|v| v.to_ascii_lowercase().contains("chunked"));
    if chunked {
        loop {
            let size_line = String::from_utf8_lossy(&t.line()?).trim().to_string();
            let size = usize::from_str_radix(size_line.split(';').next().unwrap_or("").trim(), 16)
                .map_err(|_| format!("{url}: bad chunk size {size_line:?}"))?;
            if size == 0 {
                // Trailers, then the final CRLF.
                while t.line()? != b"\r\n" {}
                break;
            }
            if r.body.len() + size > MAX_BODY {
                return Err(format!("{url}: body too large"));
            }
            r.body.extend(t.exact(size)?);
            t.exact(2)?;
        }
    } else if let Some(len) = r.header("content-length") {
        let len: usize = len
            .parse()
            .map_err(|_| format!("{url}: bad Content-Length"))?;
        if len > MAX_BODY {
            return Err(format!("{url}: body too large"));
        }
        r.body = t.exact(len)?;
    } else if !(status == 204 || status == 304 || (100..200).contains(&status)) {
        // Read to the end; only a TLS close_notify proves we have it all.
        while t.fill()? {
            if t.plain.len() > MAX_BODY {
                return Err(format!("{url}: body too large"));
            }
        }
        if !t.conn.received_close_notify() {
            return Err(format!(
                "{url}: body truncated (no length, no close_notify)"
            ));
        }
        r.body = std::mem::take(&mut t.plain);
    }
    Ok(r)
}

/// `POST url` with `body` of media type `content_type`. No redirects; the
/// response comes back whatever its status (a JSON-RPC server answers an
/// error with HTTP 500 and the error in the body).
pub fn post(
    url: &str,
    content_type: &str,
    body: &[u8],
    extra: &[(&str, &str)],
) -> Result<Response, String> {
    once("POST", url, extra, Some((content_type, body)))
}

/// `GET url`, following up to five redirects. Anything but a final 200 is an
/// error carrying the status.
pub fn get(url: &str, extra: &[(&str, &str)]) -> Result<Vec<u8>, String> {
    let mut url = url.to_string();
    for _ in 0..6 {
        let r = once("GET", &url, extra, None)?;
        match r.status {
            200 => return Ok(r.body),
            301 | 302 | 303 | 307 | 308 => {
                let loc = r
                    .header("location")
                    .ok_or_else(|| format!("{url}: redirect without Location"))?;
                url = if loc.starts_with("https://") {
                    loc.to_string()
                } else if loc.starts_with('/') {
                    let u = parse_url(&url)?;
                    format!("https://{}{loc}", u.host)
                } else {
                    return Err(format!("{url}: unsupported redirect to {loc}"));
                };
            }
            403 | 429 if url.contains("api.github.com") => {
                return Err(format!(
                    "{url}: HTTP {} (GitHub rate limit; try later)",
                    r.status
                ));
            }
            s => return Err(format!("{url}: HTTP {s}")),
        }
    }
    Err(format!("{url}: too many redirects"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn urls() {
        let u = parse_url("https://data.trezor.io/firmware/t1b1/releases.json").unwrap();
        assert_eq!(
            (u.host, u.port, u.path),
            ("data.trezor.io", 443, "/firmware/t1b1/releases.json")
        );
        let u = parse_url("https://h:8443").unwrap();
        assert_eq!((u.host, u.port, u.path), ("h", 8443, "/"));
        assert!(parse_url("http://h/").is_err());
    }
}
