//! Just enough HTTPS for the firmware fetcher and the JSON-RPC client
//! ([`crate::drive::btc::rpc`]): `GET` and `POST`, through
//! [rsurl](https://crates.io/crates/rsurl) (KarpelesLab, MIT, pure Rust; its
//! TLS is purecrypto's, certificates checked against its embedded root
//! store).
//!
//! What this file adds on top: `https://` only, also on every redirect hop
//! (a redirect never downgrades to plain HTTP), at most five of them, the
//! proxy chosen from the environment per hop (`https_proxy` /
//! `HTTPS_PROXY` / `all_proxy`, `no_proxy`, curl's rules), and a plain
//! `Result<_, String>` for callers that only report.
//!
//! Host glue, under the `cli` feature: the library's core never does I/O.

use std::sync::Arc;

const USER_AGENT: &str = concat!("wltemu/", env!("CARGO_PKG_VERSION"));
/// Redirects [`get`] follows.
const MAX_REDIRECTS: usize = 5;

/// One response.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Response {
    /// The status code.
    pub status: u16,
    /// The header fields, in order, as sent.
    pub headers: Vec<(String, String)>,
    /// The body, de-chunked (and decoded, if the server compressed it).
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

/// `https://...` or an error naming the URL.
fn https_only(url: &str) -> Result<(), String> {
    match url.get(..8) {
        Some(s) if s.eq_ignore_ascii_case("https://") => Ok(()),
        _ => Err(format!("{url}: only https:// is fetched")),
    }
}

/// One request, no redirects followed.
fn once(
    method: &str,
    url: &str,
    extra: &[(&str, &str)],
    body: Option<(&str, &[u8])>,
) -> Result<Response, String> {
    https_only(url)?;
    let mut req = rsurl::Request::new(method, url)
        .map_err(|e| format!("{url}: {e}"))?
        .follow_redirects(false)
        .proxy_resolver(Arc::new(rsurl::net::from_env()))
        .header("User-Agent", USER_AGENT);
    if let Some((kind, b)) = body {
        req = req.header("Content-Type", kind).body(b.to_vec());
    }
    for (k, v) in extra {
        req = req.header(k, v);
    }
    let r = req.send().map_err(|e| format!("{url}: {e}"))?;
    Ok(Response {
        status: r.status,
        headers: r.headers,
        body: r.body,
    })
}

/// Where a redirect from `base` to `loc` goes, if it stays on `https://`.
/// (RFC 3986 §5.2 for the forms servers send: absolute, network-path,
/// absolute-path, and a path relative to the base's directory.)
fn redirect_target(base: &str, loc: &str) -> Result<String, String> {
    let bad = || format!("{base}: unsupported redirect to {loc}");
    let rest = base.get(8..).ok_or_else(bad)?;
    let (authority, path) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
    let next = if loc.contains("://") {
        loc.to_string()
    } else if let Some(net) = loc.strip_prefix("//") {
        format!("https://{net}")
    } else if loc.starts_with('/') {
        format!("https://{authority}{loc}")
    } else {
        let path = path.split(['?', '#']).next().unwrap_or("");
        let dir = &path[..path.rfind('/').map_or(0, |i| i + 1)];
        let dir = if dir.is_empty() { "/" } else { dir };
        format!("https://{authority}{dir}{loc}")
    };
    https_only(&next).map_err(|_| bad())?;
    Ok(next)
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
    for _ in 0..=MAX_REDIRECTS {
        let r = once("GET", &url, extra, None)?;
        match r.status {
            200 => return Ok(r.body),
            301 | 302 | 303 | 307 | 308 => {
                let loc = r
                    .header("location")
                    .ok_or_else(|| format!("{url}: redirect without Location"))?;
                url = redirect_target(&url, loc)?;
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

/// The first of `urls` that answers ([`get`]), and which one it was: a
/// mirror is tried when the one before it fails. The error is the last
/// one's, with the others' as context.
pub fn get_any(urls: &[String], extra: &[(&str, &str)]) -> Result<(Vec<u8>, usize), String> {
    let mut errors = Vec::new();
    for (i, url) in urls.iter().enumerate() {
        match get(url, extra) {
            Ok(b) => return Ok((b, i)),
            Err(e) => errors.push(e),
        }
    }
    Err(if errors.is_empty() {
        String::from("no URL to fetch")
    } else {
        errors.join("; ")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn https_only_everywhere() {
        assert!(https_only("https://data.trezor.io/x").is_ok());
        assert!(https_only("HTTPS://h/").is_ok());
        assert!(https_only("http://h/").is_err());
        assert!(get("http://127.0.0.1:1/", &[]).is_err());
        assert_eq!(
            redirect_target("https://a.example/x/y", "/z").unwrap(),
            "https://a.example/z"
        );
        assert_eq!(
            redirect_target("https://a.example/x/y", "https://b.example/q?r=1").unwrap(),
            "https://b.example/q?r=1"
        );
        assert_eq!(
            redirect_target("https://a.example/x/y?q", "z").unwrap(),
            "https://a.example/x/z"
        );
        assert_eq!(
            redirect_target("https://a.example", "//b.example/z").unwrap(),
            "https://b.example/z"
        );
        assert!(redirect_target("https://a.example/", "http://b.example/").is_err());
    }
}
