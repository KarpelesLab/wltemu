//! `wltemu serve`: the web UI, served by the native binary, with the emulator
//! running natively and talking to the page over a WebSocket (docs/PLAN.md
//! §4.2).
//!
//! The standard library only: a minimal HTTP/1.1 server for the built page
//! (`web/dist`) and an RFC 6455 endpoint at `/ws`. One thread per connection;
//! each WebSocket is its own session with its own wallet ([`session`]).
//!
//! # Security
//!
//! - Binds `127.0.0.1` unless told otherwise.
//! - `Host` must be `localhost` or an IP literal, which defeats DNS
//!   rebinding: a hostile page whose name resolves to 127.0.0.1 still sends
//!   its own name.
//! - A WebSocket `Origin`, when present (browsers always send one), must be
//!   the origin the page was served from (`http://<Host>`) or one given with
//!   `--allow-origin`.
//! - Static files come only from inside the web directory: no `..`, no
//!   dot-files, no absolute or percent-encoded paths.
//! - Scenario runs ([`run`]) run only `.wlt` files the [`Scenarios`] given
//!   at start-up offers (`--scenarios DIR`), by a relative path; an image
//!   the page names must be a published one (`fw:`), or bytes it uploads.
//!   Their output files are served under `/runs/<id>/`, from the run's own
//!   directory under `--runs-dir`, with the same path rules; only PNGs as
//!   what they are, anything else as a download.
//! - Firmware the page asks for ([`firmware`]) is only what the model's
//!   catalog sources list, named by its listed file name, downloaded and
//!   checked by the same fetcher as `wltemu fw`: never a URL or a path.

pub mod firmware;
pub mod run;
mod session;
pub mod value;
pub mod ws;

use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{IpAddr, SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

pub use firmware::Firmware;
pub use run::Scenarios;

/// Where to look for the built page when `--web-dir` is not given: `web/dist`
/// under the current directory, then under the source tree this binary was
/// built from (so `cargo run -- serve` works from anywhere in the checkout).
fn default_web_dir() -> PathBuf {
    let here = PathBuf::from("web/dist");
    if here.join("index.html").is_file() {
        return here;
    }
    PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/web/dist"))
}

/// The script injected into `index.html`: the page's `connect()` picks the
/// server backend when it sees this (web/src/backend.js). The URL is worked
/// out in the page, so it is right whatever name or port reached us.
const INJECT: &str = "<script>window.WLTEMU_SERVER=(location.protocol===\"https:\"?\"wss://\":\"ws://\")+location.host+\"/ws\"</script>";

/// What the server needs to know.
#[derive(Debug, Clone)]
pub struct Config {
    /// The built web UI (`index.html` and its assets).
    pub web_dir: PathBuf,
    /// Extra origins allowed to open the WebSocket, e.g. a Vite dev server
    /// (`http://localhost:5173`).
    pub allow_origins: Vec<String>,
    /// The scenarios a page may run, if any.
    pub scenarios: Option<Arc<dyn Scenarios>>,
    /// Where the page's published firmware comes from, if the server
    /// fetches it ([`firmware`]).
    pub firmware: Option<Arc<dyn Firmware>>,
    /// Where runs keep their files: `<runs_dir>/<run id>/`.
    pub runs_dir: PathBuf,
    /// The engine the interactive wallets' Cortex-M cores run on unless the
    /// page's `open` names one ([`crate::wallet::Engine`]; the interpreter
    /// by default; session.rs, "Engines").
    pub engine: crate::wallet::Engine,
}

impl Config {
    /// Serve `web_dir`, no extra origins, no scenarios, no firmware, runs
    /// under [`default_runs_dir`].
    pub fn new(web_dir: PathBuf) -> Config {
        Config {
            web_dir,
            allow_origins: Vec::new(),
            scenarios: None,
            firmware: None,
            runs_dir: default_runs_dir(),
            engine: crate::wallet::Engine::Interp,
        }
    }
}

/// `wltemu-runs-<pid>` in the system's temporary directory.
pub fn default_runs_dir() -> PathBuf {
    std::env::temp_dir().join(format!("wltemu-runs-{}", std::process::id()))
}

/// A bound, not yet running server.
#[derive(Debug)]
pub struct Server {
    listener: TcpListener,
    cfg: Config,
}

impl Server {
    /// Bind `addr` (`127.0.0.1:0` picks a free port).
    pub fn bind(addr: &str, cfg: Config) -> io::Result<Self> {
        Ok(Self {
            listener: TcpListener::bind(addr)?,
            cfg,
        })
    }

    /// The address actually bound.
    pub fn local_addr(&self) -> io::Result<SocketAddr> {
        self.listener.local_addr()
    }

    /// Accept connections until the listener fails.
    pub fn run(self) -> io::Result<()> {
        let cfg = Arc::new(self.cfg);
        for conn in self.listener.incoming() {
            let Ok(conn) = conn else { continue };
            let cfg = cfg.clone();
            std::thread::spawn(move || {
                let _ = handle(conn, &cfg);
            });
        }
        Ok(())
    }
}

/// `wltemu serve [--listen ADDR] [--web-dir DIR] [--allow-origin ORIGIN]...
/// [--runs-dir DIR]`, offering `scenarios` (the CLI builds them from
/// `--scenarios DIR`) and published `firmware` (the CLI's firmware cache),
/// its wallets on `engine`.
pub fn main(
    args: &[&str],
    scenarios: Option<Arc<dyn Scenarios>>,
    firmware: Option<Arc<dyn Firmware>>,
    engine: crate::wallet::Engine,
) -> ExitCode {
    let mut listen = String::from("127.0.0.1:8080");
    let mut web_dir = None;
    let mut runs_dir = None;
    let mut allow_origins = Vec::new();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match (*a, it.clone().next()) {
            ("--listen", Some(v)) => listen = String::from(*v),
            ("--web-dir", Some(v)) => web_dir = Some(PathBuf::from(v)),
            ("--runs-dir", Some(v)) => runs_dir = Some(PathBuf::from(v)),
            ("--allow-origin", Some(v)) => {
                allow_origins.push(v.trim_end_matches('/').to_ascii_lowercase())
            }
            _ => {
                eprintln!(
                    "usage: wltemu serve [--listen 127.0.0.1:8080] [--web-dir web/dist] [--allow-origin ORIGIN]... [--scenarios DIR] [--runs-dir DIR] [--cache DIR]"
                );
                return ExitCode::from(2);
            }
        }
        it.next();
    }
    let web_dir = web_dir.unwrap_or_else(default_web_dir);
    if !web_dir.join("index.html").is_file() {
        eprintln!(
            "warning: no {}/index.html; build the page first (cd web && npm ci && npm run build)",
            web_dir.display()
        );
    }
    let server = match Server::bind(
        &listen,
        Config {
            web_dir,
            allow_origins,
            scenarios,
            firmware,
            runs_dir: runs_dir.unwrap_or_else(default_runs_dir),
            engine,
        },
    ) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("{listen}: {e}");
            return ExitCode::FAILURE;
        }
    };
    match server.local_addr() {
        Ok(a) if a.ip().is_unspecified() => {
            eprintln!("wltemu serving on port {} of every interface", a.port())
        }
        Ok(a) => eprintln!("wltemu serving http://{a}/"),
        Err(_) => {}
    }
    match server.run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}

/// One parsed request head.
struct Request {
    method: String,
    path: String,
    headers: Vec<(String, String)>,
}

impl Request {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }
}

fn read_head(r: &mut impl BufRead) -> io::Result<Request> {
    let mut lines = Vec::new();
    let mut total = 0;
    loop {
        let mut l = String::new();
        let n = r.by_ref().take(8192).read_line(&mut l)?;
        total += n;
        if n == 0 || total > 16384 {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "bad head"));
        }
        let l = l.trim_end_matches(['\r', '\n']).to_string();
        if l.is_empty() {
            break;
        }
        lines.push(l);
    }
    let mut first = lines[0].split(' ');
    let (Some(method), Some(target)) = (first.next(), first.next()) else {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "bad request line",
        ));
    };
    let path = target.split(['?', '#']).next().unwrap_or("/").to_string();
    let headers = lines[1..]
        .iter()
        .filter_map(|l| l.split_once(':'))
        .map(|(k, v)| (k.trim().to_string(), v.trim().to_string()))
        .collect();
    Ok(Request {
        method: method.to_string(),
        path,
        headers,
    })
}

/// `localhost` or an IP literal, with or without a port.
fn host_allowed(host: &str) -> bool {
    let name = if let Some(rest) = host.strip_prefix('[') {
        // [v6]:port
        match rest.split_once(']') {
            Some((v6, _)) => return v6.parse::<std::net::Ipv6Addr>().is_ok(),
            None => return false,
        }
    } else {
        host.rsplit_once(':').map_or(host, |(h, _)| h)
    };
    name.eq_ignore_ascii_case("localhost") || name.parse::<IpAddr>().is_ok()
}

fn respond(
    out: &mut TcpStream,
    status: &str,
    ctype: &str,
    body: &[u8],
    head_only: bool,
) -> io::Result<()> {
    write!(
        out,
        "HTTP/1.1 {status}\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\nCache-Control: no-cache\r\nX-Content-Type-Options: nosniff\r\nConnection: close\r\n\r\n",
        body.len()
    )?;
    if !head_only {
        out.write_all(body)?;
    }
    out.flush()
}

fn handle(mut conn: TcpStream, cfg: &Arc<Config>) -> io::Result<()> {
    conn.set_read_timeout(Some(Duration::from_secs(10)))?;
    let mut rd = BufReader::new(conn.try_clone()?);
    let req = read_head(&mut rd)?;
    let host = req.header("host").unwrap_or("");
    if !host_allowed(host) {
        return respond(
            &mut conn,
            "403 Forbidden",
            "text/plain",
            b"host not allowed\n",
            false,
        );
    }
    if req.path == "/ws" {
        return upgrade(conn, rd, &req, host, cfg);
    }
    let head_only = req.method == "HEAD";
    if req.method != "GET" && !head_only {
        return respond(
            &mut conn,
            "405 Method Not Allowed",
            "text/plain",
            b"GET only\n",
            false,
        );
    }
    if let Some(rest) = req.path.strip_prefix("/runs/") {
        return match run_file(&cfg.runs_dir, rest) {
            Some((body, ctype)) => respond(&mut conn, "200 OK", ctype, &body, head_only),
            None => respond(
                &mut conn,
                "404 Not Found",
                "text/plain",
                b"not found\n",
                head_only,
            ),
        };
    }
    let rel = if req.path == "/" {
        "/index.html"
    } else {
        req.path.as_str()
    };
    match static_file(&cfg.web_dir, rel) {
        Some((body, ctype)) => respond(&mut conn, "200 OK", ctype, &body, head_only),
        None if rel == "/index.html" => respond(
            &mut conn,
            "200 OK",
            "text/html; charset=utf-8",
            NOT_BUILT.as_bytes(),
            head_only,
        ),
        None => respond(
            &mut conn,
            "404 Not Found",
            "text/plain",
            b"not found\n",
            head_only,
        ),
    }
}

const NOT_BUILT: &str = "<!doctype html><meta charset=utf-8><title>wltemu</title>\
<h1>wltemu serve</h1><p>The web UI is not built. From the repository root:</p>\
<pre>cd web &amp;&amp; npm ci &amp;&amp; npm run build</pre>\
<p>then restart <code>wltemu serve</code> (or point <code>--web-dir</code> at a built <code>dist/</code>).</p>";

/// A file under `root`, or `None`. `index.html` gets [`INJECT`].
fn static_file(root: &Path, rel: &str) -> Option<(Vec<u8>, &'static str)> {
    let rel = rel.strip_prefix('/')?;
    if rel
        .split('/')
        .any(|seg| seg.is_empty() || seg.starts_with('.') || seg.contains(['\\', '\0', '%']))
    {
        return None;
    }
    let path = root.join(rel);
    let mut body = std::fs::read(&path).ok()?;
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
    let ctype = match ext {
        "html" => "text/html; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "json" | "map" => "application/json",
        "wasm" => "application/wasm",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "ico" => "image/x-icon",
        "woff2" => "font/woff2",
        "txt" => "text/plain; charset=utf-8",
        _ => "application/octet-stream",
    };
    if rel == "index.html" {
        let s = String::from_utf8_lossy(&body);
        // First thing in <head>, before the module script that reads it.
        let s = match s.find("<head>") {
            Some(i) => format!("{}{INJECT}{}", &s[..i + 6], &s[i + 6..]),
            None => format!("{INJECT}{s}"),
        };
        body = s.into_bytes();
    }
    Some((body, ctype))
}

/// A run's output file, `<id>/<name>` under `root` (percent-escapes decoded,
/// then the [`static_file`] rules). PNGs are served as images, the rest as
/// downloads.
fn run_file(root: &Path, rest: &str) -> Option<(Vec<u8>, &'static str)> {
    let rest = percent_decode(rest)?;
    let (id, name) = rest.split_once('/')?;
    if id.is_empty() || !id.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    if name
        .split('/')
        .any(|seg| seg.is_empty() || seg.starts_with('.') || seg.contains(['\\', '\0', '%']))
    {
        return None;
    }
    let body = std::fs::read(root.join(id).join(name)).ok()?;
    let ctype = if name.ends_with(".png") {
        "image/png"
    } else if name.ends_with(".json") {
        "application/json"
    } else {
        "application/octet-stream"
    };
    Some((body, ctype))
}

/// `%XX` escapes decoded; `None` for a bad escape or non-UTF-8.
fn percent_decode(s: &str) -> Option<String> {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' {
            let h = std::str::from_utf8(b.get(i + 1..i + 3)?).ok()?;
            out.push(u8::from_str_radix(h, 16).ok()?);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

fn upgrade(
    mut conn: TcpStream,
    rd: BufReader<TcpStream>,
    req: &Request,
    host: &str,
    cfg: &Arc<Config>,
) -> io::Result<()> {
    let is_ws = req
        .header("upgrade")
        .is_some_and(|u| u.eq_ignore_ascii_case("websocket"));
    let (true, Some(key), Some("13")) = (
        is_ws,
        req.header("sec-websocket-key"),
        req.header("sec-websocket-version"),
    ) else {
        return respond(
            &mut conn,
            "400 Bad Request",
            "text/plain",
            b"WebSocket upgrade expected\n",
            false,
        );
    };
    if let Some(origin) = req.header("origin") {
        let origin = origin.trim_end_matches('/').to_ascii_lowercase();
        let own = [
            format!("http://{}", host.to_ascii_lowercase()),
            format!("https://{}", host.to_ascii_lowercase()),
        ];
        if !own.contains(&origin) && !cfg.allow_origins.contains(&origin) {
            return respond(
                &mut conn,
                "403 Forbidden",
                "text/plain",
                b"cross-origin WebSocket refused\n",
                false,
            );
        }
    }
    write!(
        conn,
        "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {}\r\n\r\n",
        ws::accept_key(key)
    )?;
    conn.flush()?;
    conn.set_read_timeout(None)?;
    conn.set_nodelay(true)?;
    session::run(conn, rd, cfg.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hosts() {
        for h in [
            "localhost:8080",
            "127.0.0.1:1",
            "[::1]:80",
            "LOCALHOST",
            "10.0.0.2",
        ] {
            assert!(host_allowed(h), "{h}");
        }
        for h in [
            "",
            "evil.example:8080",
            "localhost.evil.example",
            "[::1",
            "127.0.0.1.nip.io",
        ] {
            assert!(!host_allowed(h), "{h}");
        }
    }

    #[test]
    fn no_escape_from_the_web_dir() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        assert!(static_file(root, "/Cargo.toml").is_some());
        for p in [
            "/../Cargo.toml",
            "/src/../Cargo.toml",
            "//etc/passwd",
            "/.git/config",
            "/%2e%2e/x",
        ] {
            assert!(static_file(root, p).is_none(), "{p}");
        }
    }

    #[test]
    fn run_files_stay_in_their_run() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        // `src` is not a run id; digits only.
        assert!(run_file(root, "src/lib.rs").is_none());
        let tmp = std::env::temp_dir().join(format!("wltemu-runfile-{}", std::process::id()));
        std::fs::create_dir_all(tmp.join("7")).unwrap();
        std::fs::write(tmp.join("7/a b.png"), b"png").unwrap();
        std::fs::write(tmp.join("secret"), b"no").unwrap();
        assert_eq!(
            run_file(&tmp, "7/a%20b.png"),
            Some((b"png".to_vec(), "image/png"))
        );
        for p in [
            "7/../secret",
            "7/%2e%2e/secret",
            "7%2f..%2fsecret",
            "../secret",
            "7/.x",
            "7//a b.png",
            "7/%zz",
            "/7/a b.png",
        ] {
            assert!(run_file(&tmp, p).is_none(), "{p}");
        }
        let _ = std::fs::remove_dir_all(&tmp);
    }
}
