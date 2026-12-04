//! `wltemu serve` end to end: an ephemeral-port server, a hand-rolled
//! WebSocket client, and the calls the web UI makes (src/serve/session.rs has
//! the protocol).

#![cfg(all(feature = "cli", feature = "coldcard"))]

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::path::PathBuf;
use std::time::Duration;

use wltemu::serve::{Config, Server};

/// Start a server on a free port with `web_dir`; returns its `host:port`.
fn start(web_dir: PathBuf) -> String {
    let s = Server::bind(
        "127.0.0.1:0",
        Config {
            web_dir,
            allow_origins: vec![],
        },
    )
    .unwrap();
    let addr = s.local_addr().unwrap().to_string();
    std::thread::spawn(move || s.run());
    addr
}

/// Send an HTTP request, return the status line and the rest.
fn http(addr: &str, req: &str) -> (String, String) {
    let mut c = TcpStream::connect(addr).unwrap();
    c.write_all(req.as_bytes()).unwrap();
    let mut s = String::new();
    c.read_to_string(&mut s).unwrap();
    let (status, rest) = s.split_once("\r\n").unwrap();
    (status.to_string(), rest.to_string())
}

struct Ws {
    r: BufReader<TcpStream>,
    w: TcpStream,
}

impl Ws {
    fn connect(addr: &str, origin: &str) -> Result<Ws, String> {
        let mut w = TcpStream::connect(addr).unwrap();
        w.set_read_timeout(Some(Duration::from_secs(60))).unwrap();
        write!(
            w,
            "GET /ws HTTP/1.1\r\nHost: {addr}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 13\r\nOrigin: {origin}\r\n\r\n"
        )
        .unwrap();
        let mut r = BufReader::new(w.try_clone().unwrap());
        let mut head = Vec::new();
        loop {
            let mut l = String::new();
            r.read_line(&mut l).unwrap();
            if l == "\r\n" || l.is_empty() {
                break;
            }
            head.push(l);
        }
        if !head[0].starts_with("HTTP/1.1 101") {
            return Err(head[0].clone());
        }
        // RFC 6455 §1.3's worked example.
        assert!(
            head.iter()
                .any(|h| h.trim() == "Sec-WebSocket-Accept: s3pPLMBiTxaQ9kYGzzhZRbK+xOo="),
            "{head:?}"
        );
        Ok(Ws { r, w })
    }

    /// A masked client frame (RFC 6455 §5.3).
    fn send(&mut self, op: u8, p: &[u8]) {
        let mask = [0x37, 0xfa, 0x21, 0x3d];
        let mut f = vec![0x80 | op];
        match p.len() {
            n @ 0..126 => f.push(0x80 | n as u8),
            n @ 126..65536 => {
                f.push(0x80 | 126);
                f.extend_from_slice(&(n as u16).to_be_bytes());
            }
            n => {
                f.push(0x80 | 127);
                f.extend_from_slice(&(n as u64).to_be_bytes());
            }
        }
        f.extend_from_slice(&mask);
        f.extend(p.iter().enumerate().map(|(i, b)| b ^ mask[i & 3]));
        self.w.write_all(&f).unwrap();
    }

    fn call(&mut self, id: u32, call: &str, args: &str) {
        self.send(
            1,
            format!("{{\"id\":{id},\"call\":\"{call}\",\"args\":{args}}}").as_bytes(),
        );
    }

    /// The next message: (opcode, payload). Server frames are unmasked.
    fn recv(&mut self) -> (u8, Vec<u8>) {
        let mut h = [0u8; 2];
        self.r.read_exact(&mut h).unwrap();
        assert_eq!(h[1] & 0x80, 0, "server frames are never masked");
        let len = match h[1] & 0x7f {
            126 => {
                let mut b = [0; 2];
                self.r.read_exact(&mut b).unwrap();
                u16::from_be_bytes(b) as usize
            }
            127 => {
                let mut b = [0; 8];
                self.r.read_exact(&mut b).unwrap();
                u64::from_be_bytes(b) as usize
            }
            n => n as usize,
        };
        let mut p = vec![0; len];
        self.r.read_exact(&mut p).unwrap();
        (h[0] & 0x0f, p)
    }

    /// Skip pushes until the reply to `id`.
    fn reply(&mut self, id: u32) -> String {
        let tag = format!("{{\"id\":{id},");
        loop {
            let (op, p) = self.recv();
            if op == 1 {
                let s = String::from_utf8(p).unwrap();
                if s.starts_with(&tag) {
                    return s;
                }
            }
        }
    }
}

/// A DfuSe file with these elements in one target (ST UM0391), as
/// tests/coldcard_mk3.rs builds it.
fn dfuse(elements: &[(u32, &[u8])]) -> Vec<u8> {
    let mut el = Vec::new();
    for (address, data) in elements {
        el.extend_from_slice(&address.to_le_bytes());
        el.extend_from_slice(&(data.len() as u32).to_le_bytes());
        el.extend_from_slice(data);
    }
    let mut t = b"Target".to_vec();
    t.push(0);
    t.extend_from_slice(&0u32.to_le_bytes());
    t.extend_from_slice(&[0u8; 255]);
    t.extend_from_slice(&(el.len() as u32).to_le_bytes());
    t.extend_from_slice(&(elements.len() as u32).to_le_bytes());
    t.extend_from_slice(&el);
    let mut f = b"DfuSe\x01".to_vec();
    f.extend_from_slice(&((11 + t.len()) as u32).to_le_bytes());
    f.push(1);
    f.extend_from_slice(&t);
    f.extend_from_slice(&[0, 0, 0x11, 0xdf, 0x83, 0x04, 0x1a, 0x01]);
    f.extend_from_slice(b"UFD\x10");
    let mut crc = 0xFFFF_FFFFu32;
    for &b in &f {
        crc ^= u32::from(b);
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0xEDB8_8320 & (crc & 1).wrapping_neg());
        }
    }
    f.extend_from_slice(&crc.to_le_bytes());
    f
}

fn synthetic_mk3() -> Vec<u8> {
    let mut boot = vec![0xFFu8; 0x104];
    boot[0..4].copy_from_slice(&0x2001_8000u32.to_le_bytes());
    boot[4..8].copy_from_slice(&0x0800_0101u32.to_le_bytes());
    boot[0x100..0x102].copy_from_slice(&[0xfe, 0xe7]);
    dfuse(&[(0x0800_8000, &[0u8; 16]), (0x0800_0000, &boot)])
}

#[test]
fn the_page_drives_a_wallet_over_the_websocket() {
    let addr = start(PathBuf::from("/nonexistent"));
    let mut ws = Ws::connect(&addr, &format!("http://{addr}")).unwrap();

    ws.call(1, "version", "{}");
    assert_eq!(
        ws.reply(1),
        format!("{{\"id\":1,\"ok\":\"{}\"}}", env!("CARGO_PKG_VERSION"))
    );

    ws.call(2, "catalog", "{}");
    assert!(
        ws.reply(2)
            .starts_with("{\"id\":2,\"ok\":[{\"id\":\"coldcard-mk3\"")
    );

    let img = synthetic_mk3();
    ws.send(2, &img);
    ws.call(3, "inspect", "{}");
    assert!(ws.reply(3).contains("\"format\":\"dfuse\""));

    ws.send(2, &img);
    ws.call(4, "open", "{\"model\":\"coldcard-mk3\"}");
    assert_eq!(ws.reply(4), "{\"id\":4,\"ok\":{\"ok\":true}}");

    // The server runs it and pushes the screen: a whole 128x64 frame first.
    let frame = loop {
        let (op, p) = ws.recv();
        if op == 2 {
            break p;
        }
    };
    assert_eq!(frame[0], 1);
    let u16_at = |i: usize| u16::from_le_bytes([frame[i], frame[i + 1]]);
    assert_eq!((u16_at(8), u16_at(10)), (128, 64), "screen size");
    assert_eq!(
        (u16_at(12), u16_at(14), u16_at(16), u16_at(18)),
        (0, 0, 128, 64)
    );
    assert_eq!(frame.len(), 20 + 128 * 64 * 4);

    // Inputs are fire-and-forget; the status push carries the entropy meters.
    ws.send(
        1,
        b"{\"call\":\"input\",\"args\":{\"kind\":\"button\",\"index\":0,\"down\":true}}",
    );
    let status = loop {
        let (op, p) = ws.recv();
        let s = String::from_utf8_lossy(&p).into_owned();
        if op == 1 && s.contains("\"push\":\"status\"") && s.contains("\"running\":true") {
            break s;
        }
    };
    assert!(status.contains("\"entropy\":["), "{status}");

    ws.call(5, "pause", "{\"paused\":true}");
    ws.reply(5);
    // Explicit stepping while paused, as a script would.
    ws.call(8, "run", "{\"us\":5000}");
    assert_eq!(ws.reply(8), "{\"id\":8,\"ok\":null}");
    ws.call(6, "diag", "{}");
    let d = ws.reply(6);
    assert!(d.contains("pc=0x08000100"), "{d}");

    ws.call(7, "nonsense", "{}");
    assert!(ws.reply(7).contains("\"error\":\"unknown call"));
}

#[test]
fn cross_origin_websockets_are_refused() {
    let addr = start(PathBuf::from("/nonexistent"));
    let e = Ws::connect(&addr, "http://evil.example").err().unwrap();
    assert!(e.starts_with("HTTP/1.1 403"), "{e}");
    // DNS rebinding: a foreign name pointed at us is refused before the
    // origin is looked at.
    let (status, _) = http(&addr, "GET / HTTP/1.1\r\nHost: evil.example:8080\r\n\r\n");
    assert!(status.starts_with("HTTP/1.1 403"), "{status}");
}

#[test]
fn index_html_learns_where_the_server_is() {
    let dir = std::env::temp_dir().join(format!("wltemu-serve-test-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("assets")).unwrap();
    std::fs::write(
        dir.join("index.html"),
        "<!doctype html><html><head><title>t</title></head><body></body></html>",
    )
    .unwrap();
    std::fs::write(dir.join("assets/a.js"), "export {}").unwrap();
    let addr = start(dir.clone());
    let (status, body) = http(&addr, &format!("GET / HTTP/1.1\r\nHost: {addr}\r\n\r\n"));
    assert!(status.ends_with("200 OK"), "{status}");
    assert!(
        body.contains("<head><script>window.WLTEMU_SERVER="),
        "{body}"
    );
    let (status, body) = http(
        &addr,
        &format!("GET /assets/a.js?v=1 HTTP/1.1\r\nHost: {addr}\r\n\r\n"),
    );
    assert!(status.ends_with("200 OK"), "{status}");
    assert!(body.contains("text/javascript"));
    let (status, _) = http(
        &addr,
        &format!("GET /../Cargo.toml HTTP/1.1\r\nHost: {addr}\r\n\r\n"),
    );
    assert!(status.contains("404"), "{status}");
    let _ = std::fs::remove_dir_all(dir);
}
