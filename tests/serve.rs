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
    start_with(Config::new(web_dir))
}

fn start_with(cfg: Config) -> String {
    let s = Server::bind("127.0.0.1:0", cfg).unwrap();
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
    assert_eq!(
        ws.reply(4),
        "{\"id\":4,\"ok\":{\"ok\":true,\"boot\":\"image\",\"engine\":\"interp\",\"engineAsked\":\"interp\"}}"
    );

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

/// Save states over the WebSocket: `saveState` sends the file as a binary
/// message of type 2 before its answer, `stateInfo` reads one, and
/// `loadState` takes the wallet back to it (its cycle count included).
#[test]
fn save_states_over_the_websocket() {
    let addr = start(PathBuf::from("/nonexistent"));
    let mut ws = Ws::connect(&addr, &format!("http://{addr}")).unwrap();
    // No wallet yet.
    ws.call(1, "saveState", "{}");
    assert!(ws.reply(1).contains("\"error\":\"no session"));

    let img = synthetic_mk3();
    ws.send(2, &img);
    ws.call(2, "open", "{\"model\":\"coldcard-mk3\"}");
    assert_eq!(
        ws.reply(2),
        "{\"id\":2,\"ok\":{\"ok\":true,\"boot\":\"image\",\"engine\":\"interp\",\"engineAsked\":\"interp\"}}"
    );
    ws.call(3, "pause", "{\"paused\":true}");
    ws.reply(3);
    ws.call(4, "run", "{\"us\":5000}");
    ws.reply(4);
    ws.call(5, "diag", "{}");
    let at_save = ws.reply(5).replace("\"id\":5", "");

    ws.call(6, "saveState", "{}");
    let state = loop {
        let (op, p) = ws.recv();
        if op == 2 && p[0] == 2 {
            break p[4..].to_vec();
        }
    };
    assert_eq!(
        ws.reply(6),
        format!("{{\"id\":6,\"ok\":{{\"bytes\":{}}}}}", state.len())
    );
    assert!(state.starts_with(b"WLTSTATE"));

    ws.send(2, &state);
    ws.call(7, "stateInfo", "{}");
    let info = ws.reply(7);
    assert!(info.contains("\"model\":\"coldcard-mk3\""), "{info}");
    assert!(info.contains("\"fits\":true"), "{info}");

    // On, then back.
    ws.call(8, "run", "{\"us\":7000}");
    ws.reply(8);
    ws.call(9, "diag", "{}");
    assert_ne!(ws.reply(9).replace("\"id\":9", ""), at_save);
    ws.send(2, &state);
    ws.call(10, "loadState", "{}");
    assert_eq!(
        ws.reply(10),
        "{\"id\":10,\"ok\":{\"loaded\":true,\"engine\":\"interp\",\"engineAsked\":\"interp\"}}"
    );
    ws.call(11, "diag", "{}");
    assert_eq!(ws.reply(11).replace("\"id\":11", ""), at_save);

    // A broken state is refused and the wallet stays.
    ws.send(2, &state[..100]);
    ws.call(12, "loadState", "{}");
    assert!(ws.reply(12).contains("\"error\":\"save state: "));
    ws.send(2, b"nothing");
    ws.call(13, "stateInfo", "{}");
    assert!(ws.reply(13).contains("not a wltemu save state"));
}

/// The engine per wallet: `engines` says what the server can run, `open`
/// and `loadState` take `engine` and answer the one in effect (the
/// interpreter, with the reason, where the build or host cannot JIT), and
/// a state saved on one engine loads on the other to the same bytes.
#[test]
fn the_engine_is_chosen_per_wallet() {
    use wltemu::wallet::Engine;
    let mut cfg = Config::new(PathBuf::from("/nonexistent"));
    cfg.engine = Engine::Jit; // the server's default; a wallet may differ
    let addr = start_with(cfg);
    let mut ws = Ws::connect(&addr, &format!("http://{addr}")).unwrap();

    let jit = cfg!(feature = "jit");
    let native = Engine::Jit.native();
    ws.call(1, "engines", "{}");
    assert_eq!(
        ws.reply(1),
        format!(
            "{{\"id\":1,\"ok\":{{\"default\":\"jit\",\"available\":[\"interp\"{}],\"native\":{native}}}}}",
            if jit { ",\"jit\"" } else { "" }
        )
    );

    let img = synthetic_mk3();
    ws.send(2, &img);
    ws.call(
        2,
        "open",
        "{\"model\":\"coldcard-mk3\",\"engine\":\"warp\"}",
    );
    assert!(ws.reply(2).contains("\"error\":\"engine: "));

    // The JIT asked for (by the server's default): in effect where it can be.
    let on_jit = jit && native;
    ws.send(2, &img);
    ws.call(3, "open", "{\"model\":\"coldcard-mk3\"}");
    let r = ws.reply(3);
    assert!(r.contains("\"engineAsked\":\"jit\""), "{r}");
    if on_jit {
        assert!(
            r.ends_with("\"engine\":\"jit\",\"engineAsked\":\"jit\"}}"),
            "{r}"
        );
    } else {
        assert!(r.contains("\"engine\":\"interp\""), "{r}");
        assert!(r.contains("\"engineNote\":\"the JIT "), "{r}");
    }
    let running = if on_jit { "jit" } else { "interp" };
    push_with(&mut ws, "status", &format!("\"engine\":\"{running}\""));

    ws.call(4, "pause", "{\"paused\":true}");
    ws.reply(4);
    ws.call(5, "run", "{\"us\":5000}");
    ws.reply(5);
    ws.call(6, "saveState", "{}");
    let state = loop {
        let (op, p) = ws.recv();
        if op == 2 && p[0] == 2 {
            break p[4..].to_vec();
        }
    };
    ws.reply(6);
    ws.call(7, "run", "{\"us\":7000}");
    ws.reply(7);

    // Onto the interpreter, from the state: the wallet is re-opened there.
    ws.send(2, &state);
    ws.call(8, "loadState", "{\"engine\":\"interp\"}");
    assert_eq!(
        ws.reply(8),
        "{\"id\":8,\"ok\":{\"loaded\":true,\"engine\":\"interp\",\"engineAsked\":\"interp\"}}"
    );
    ws.call(9, "saveState", "{}");
    let again = loop {
        let (op, p) = ws.recv();
        if op == 2 && p[0] == 2 {
            break p[4..].to_vec();
        }
    };
    ws.reply(9);
    assert!(
        again == state,
        "the state reads back the same on the other engine"
    );

    // A refused state leaves the wallet on its engine.
    ws.send(2, &state[..100]);
    ws.call(10, "loadState", "{\"engine\":\"jit\"}");
    assert!(ws.reply(10).contains("\"error\":\"save state: "));
    ws.call(11, "pause", "{\"paused\":false}");
    ws.reply(11);
    push_with(&mut ws, "status", "\"engine\":\"interp\"");

    // And back to the JIT, the same way.
    ws.send(2, &state);
    ws.call(12, "loadState", "{\"engine\":\"jit\"}");
    let r = ws.reply(12);
    assert!(
        r.contains(&format!("\"engine\":\"{running}\",\"engineAsked\":\"jit\"")),
        "{r}"
    );

    ws.call(13, "close", "{}");
    ws.reply(13);
    ws.send(2, &state);
    ws.call(14, "loadState", "{\"engine\":\"interp\"}");
    assert!(ws.reply(14).contains("\"error\":\"no session"));
}

/// The next text push of kind `push` whose text contains `needle`.
fn push_with(ws: &mut Ws, push: &str, needle: &str) -> String {
    let tag = format!("{{\"push\":\"{push}\"");
    loop {
        let (op, p) = ws.recv();
        let s = String::from_utf8_lossy(&p).into_owned();
        if op == 1 && s.starts_with(&tag) && s.contains(needle) {
            return s;
        }
    }
}

/// `deriveBootloader`: the page fetched the release itself (its server
/// fetches no firmware) and the server makes the unpublished bootloader
/// from it, as the browser build's `wltemu_derive_bootloader` does; the
/// bytes come back as a binary message of type 3 before the answer. Here
/// the Safe 3 rev. B's 2.1.8, the one its 2.8.3 carries, in a synthetic
/// image: one stored DEFLATE block (RFC 1951 §3.2.4) whose address the
/// image holds.
#[cfg(feature = "trezor")]
#[test]
fn the_server_makes_a_bootloader_from_files_the_page_fetched() {
    let mut bl = vec![0u8; 0x500];
    bl[..4].copy_from_slice(b"TRZB");
    bl[4..8].copy_from_slice(&0x400u32.to_le_bytes());
    bl[12..16].copy_from_slice(&0x100u32.to_le_bytes());
    bl[16..19].copy_from_slice(&[2, 1, 8]);
    bl[24..28].copy_from_slice(b"T3B1");
    let mut img = vec![0u8; 0x100];
    let at = img.len() + 4;
    img.extend_from_slice(&(0x0c05_0000 + at as u32).to_le_bytes());
    let n = bl.len() as u16;
    img.push(0x01);
    img.extend_from_slice(&n.to_le_bytes());
    img.extend_from_slice(&(!n).to_le_bytes());
    img.extend_from_slice(&bl);

    let addr = start(PathBuf::from("/nonexistent"));
    let mut ws = Ws::connect(&addr, &format!("http://{addr}")).unwrap();
    ws.send(2, &img);
    let args = format!(
        "{{\"model\":\"trezor-t3b1\",\"version\":\"2.1.8\",\"installer\":{}}}",
        img.len()
    );
    ws.call(1, "deriveBootloader", &args);
    let got = loop {
        let (op, p) = ws.recv();
        if op == 2 && p[0] == 3 {
            break p[4..].to_vec();
        }
    };
    assert_eq!(got, bl);
    assert_eq!(
        ws.reply(1),
        format!("{{\"id\":1,\"ok\":{{\"bytes\":{}}}}}", bl.len())
    );
    // One wltemu does not make.
    ws.send(2, &img);
    ws.call(
        2,
        "deriveBootloader",
        "{\"model\":\"trezor-t3b1\",\"version\":\"2.1.7\",\"installer\":0}",
    );
    assert!(ws.reply(2).contains("makes no bootloader 2.1.7"));
}

/// The Trezor host panel's calls (src/drive/trezor/live.rs): the schema, a
/// session on the open wallet, a message sent with JSON fields, and the
/// history pushed as it grows.
#[test]
fn the_trezor_panel_over_the_websocket() {
    let addr = start(PathBuf::from("/nonexistent"));
    let mut ws = Ws::connect(&addr, &format!("http://{addr}")).unwrap();

    ws.call(1, "trezorSchema", "{}");
    let schema = ws.reply(1);
    assert!(schema.starts_with("{\"id\":1,\"ok\":{\"messages\":[{\"name\":"));
    assert!(schema.contains(
        "{\"name\":\"GetAddress\",\"wireId\":29,\"fields\":[{\"name\":\"address_n\",\"tag\":1,\"type\":\"uint\",\"repeated\":true}"
    ));
    ws.call(2, "trezorHistory", "{}");
    assert_eq!(ws.reply(2), "{\"id\":2,\"ok\":{\"session\":false}}");
    ws.call(3, "trezorStart", "{}");
    assert!(ws.reply(3).contains("\"error\":\"no wallet is running\""));

    ws.send(2, &synthetic_mk3());
    ws.call(4, "open", "{\"model\":\"coldcard-mk3\"}");
    ws.reply(4);
    ws.call(5, "trezorStart", "{\"autoAck\":false}");
    assert_eq!(
        ws.reply(5),
        "{\"id\":5,\"ok\":{\"session\":true,\"autoAck\":false,\"passphrase\":null,\"next\":0,\"entries\":[]}}"
    );
    ws.call(
        6,
        "trezorSend",
        "{\"name\":\"GetAddress\",\"fields\":{\"address_n\":\"m/84h/0h/0h/0/0\",\"script_type\":\"SPENDWITNESS\",\"show_display\":true}}",
    );
    assert_eq!(ws.reply(6), "{\"id\":6,\"ok\":{\"index\":0}}");
    let push = push_with(&mut ws, "trezor", "");
    assert!(
        push.starts_with(
            "{\"push\":\"trezor\",\"next\":1,\"entries\":[{\"index\":0,\"dir\":\"out\","
        ) && push.contains("\"name\":\"GetAddress\",\"wireId\":29,\"auto\":false")
            && push.contains("{\"name\":\"address_n\",\"type\":\"int\",\"value\":2147483732}")
            && push.contains(
                "{\"name\":\"script_type\",\"type\":\"enum\",\"value\":\"SPENDWITNESS\",\"number\":3}"
            ),
        "{push}"
    );
    ws.call(
        7,
        "trezorSend",
        "{\"name\":\"GetAddress\",\"fields\":{\"nope\":1}}",
    );
    assert!(
        ws.reply(7)
            .contains("\"error\":\"GetAddress has no field nope\"")
    );
    // The session holds the USB: no bridge beside it.
    ws.call(8, "bridge", "{\"spec\":\"udp:127.0.0.1:0\"}");
    assert!(
        ws.reply(8)
            .contains("\"error\":\"the Trezor host session holds")
    );
    ws.call(9, "trezorHistory", "{\"from\":0}");
    assert!(
        ws.reply(9)
            .contains("\"next\":1,\"entries\":[{\"index\":0,")
    );
    ws.call(10, "trezorStop", "{}");
    assert_eq!(ws.reply(10), "{\"id\":10,\"ok\":{\"session\":false}}");
}

/// The same on a published Model One, when `WLTEMU_T1_FW` names one: the
/// device answers `Initialize` while the server runs it flat out.
#[cfg(feature = "trezor")]
#[test]
fn the_trezor_panel_talks_to_a_stock_model_one() {
    let Some(path) = std::env::var_os("WLTEMU_T1_FW") else {
        return;
    };
    let addr = start(PathBuf::from("/nonexistent"));
    let mut ws = Ws::connect(&addr, &format!("http://{addr}")).unwrap();
    ws.call(1, "speed", "{\"factor\":0}");
    ws.reply(1);
    ws.send(2, &std::fs::read(path).unwrap());
    ws.call(2, "open", "{\"model\":\"trezor-t1b1\"}");
    assert_eq!(
        ws.reply(2),
        "{\"id\":2,\"ok\":{\"ok\":true,\"boot\":\"image\",\"engine\":\"interp\",\"engineAsked\":\"interp\"}}"
    );
    ws.call(3, "trezorStart", "{}");
    ws.reply(3);
    ws.call(4, "trezorSend", "{\"name\":\"Initialize\"}");
    ws.reply(4);
    let s = push_with(&mut ws, "trezor", "\"name\":\"Features\"");
    assert!(s.contains("\"value\":\"trezor.io\""), "{s}");
}

/// The web UI's camera call: a QR code of text at either distance
/// (`Wallet::camera_qr`, the one way a scenario's `camera qr` /
/// `camera qr-close` goes too), taken away, refused at a distance that is
/// neither, too long for a code, and on a board without a camera.
#[cfg(feature = "passport")]
#[test]
fn the_camera_call_holds_a_code_at_either_distance() {
    let addr = start(PathBuf::from("/nonexistent"));
    let mut ws = Ws::connect(&addr, &format!("http://{addr}")).unwrap();
    ws.call(1, "camera", "{\"qr\":\"HELLO\"}");
    assert!(ws.reply(1).contains("\"error\":\"no session"));

    // tests/passport.rs's image: a vector table and a `b .`.
    let mut code = vec![0u8; 0x44];
    code[0..4].copy_from_slice(&0x2408_0000u32.to_le_bytes());
    code[4..8].copy_from_slice(&0x0802_0841u32.to_le_bytes());
    code[0x40..0x42].copy_from_slice(&[0xfe, 0xe7]);
    let mut img = vec![0u8; 0x800];
    img[..4].copy_from_slice(b"SSAP");
    img[8..20].copy_from_slice(b"Dec 06, 2026");
    img[0x16..0x1b].copy_from_slice(b"0.0.1");
    img[0x1e..0x22].copy_from_slice(&(code.len() as u32).to_le_bytes());
    img.extend_from_slice(&code);
    ws.send(2, &img);
    ws.call(2, "open", "{\"model\":\"passport-founders\"}");
    let r = ws.reply(2);
    assert!(r.contains("\"ok\":true"), "{r}");

    let dense = format!("UR:CRYPTO-PSBT/{}", "LPAMCHCF".repeat(80));
    let ok = |id| format!("{{\"id\":{id},\"ok\":null}}");
    for (id, args) in [
        (3, format!("{{\"qr\":\"{dense}\"}}")),
        (4, format!("{{\"qr\":\"{dense}\",\"distance\":\"normal\"}}")),
        (5, format!("{{\"qr\":\"{dense}\",\"distance\":\"close\"}}")),
        (6, String::from("{}")),
    ] {
        ws.call(id, "camera", &args);
        assert_eq!(ws.reply(id), ok(id), "{args}");
    }
    ws.call(7, "camera", "{\"qr\":\"HELLO\",\"distance\":\"far\"}");
    let r = ws.reply(7);
    assert!(r.contains("\"error\":\"camera: the distance is"), "{r}");
    let long = "A".repeat(5000);
    ws.call(
        8,
        "camera",
        &format!("{{\"qr\":\"{long}\",\"distance\":\"close\"}}"),
    );
    let r = ws.reply(8);
    assert!(r.contains("too long for a QR code"), "{r}");

    // A board without a camera says so, at either distance.
    ws.send(2, &synthetic_mk3());
    ws.call(9, "open", "{\"model\":\"coldcard-mk3\"}");
    ws.reply(9);
    ws.call(10, "camera", "{\"qr\":\"HELLO\",\"distance\":\"close\"}");
    let r = ws.reply(10);
    assert!(r.contains("a camera on this board"), "{r}");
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

// -- scenario runs ------------------------------------------------------------

mod runs {
    use super::*;
    use std::sync::Arc;
    use wltemu::catalog::{self, Model};
    use wltemu::drive::Driver;
    use wltemu::drive::proto;
    use wltemu::drive::script::{self, Host};
    use wltemu::drive::trezor::{self, Reassembly, schema::SCHEMA};
    use wltemu::serve::run::{ImageChoice, Listing, Prepared, RunRequest, Scenarios};
    use wltemu::wallet::{EntropyCount, Frame, InputEvent, Wallet};

    /// A 32x16 screen that lights one more pixel every 100 ms of virtual
    /// time, and inverts its first pixel on each key press.
    #[derive(Debug)]
    struct Blinker {
        model: &'static Model,
        t: u64,
        rgba: Vec<u8>,
        generation: u64,
        /// Its USB speaks the Trezor wire protocol, a little: `GetFeatures`
        /// is answered with `Features`.
        rx: Reassembly,
        tx: Vec<u8>,
    }

    impl Wallet for Blinker {
        fn model(&self) -> &'static Model {
            self.model
        }
        fn run_for(&mut self, ns: u64) -> wltemu::Result<()> {
            let before = self.t / 100_000_000;
            self.t += ns;
            let after = self.t / 100_000_000;
            for k in before..after {
                let i = (1 + k as usize % 500) * 4;
                if i + 3 < self.rgba.len() {
                    self.rgba[i..i + 3].copy_from_slice(&[255, 255, 255]);
                }
                self.generation += 1;
            }
            Ok(())
        }
        fn frame(&self) -> Frame<'_> {
            Frame {
                width: 32,
                height: 16,
                rgba: &self.rgba,
                generation: self.generation,
            }
        }
        fn input(&mut self, ev: InputEvent) {
            if let InputEvent::Button { down: true, .. } = ev {
                self.rgba[0] ^= 0xff;
                self.generation += 1;
            }
        }
        fn entropy(&self) -> Vec<EntropyCount> {
            self.model
                .entropy_sources()
                .map(|_| EntropyCount::default())
                .collect()
        }
        fn usb_take(&mut self) -> Box<[u8]> {
            std::mem::take(&mut self.tx).into_boxed_slice()
        }
        fn usb_send(&mut self, data: &[u8]) {
            for (id, _) in self.rx.feed(data) {
                if SCHEMA.by_wire_id(id).map(|m| m.name) == Some("GetFeatures") {
                    let m = SCHEMA.message("Features").unwrap();
                    let f = proto::fields([("vendor", proto::Value::Str("blinker".into()))]);
                    let p = proto::encode(&SCHEMA, m, &f).unwrap();
                    self.tx.extend(trezor::frame(m.wire_id.unwrap(), &p));
                }
            }
        }
    }

    /// Saves into the run's directory; `host` commands are a pretend `tool`
    /// that has written one line and exited 0.
    struct FileHost {
        dir: PathBuf,
        started: Vec<String>,
    }

    impl Host for FileHost {
        fn save(&mut self, name: &str, bytes: &[u8]) -> Result<(), String> {
            std::fs::create_dir_all(&self.dir).map_err(|e| e.to_string())?;
            std::fs::write(self.dir.join(name), bytes).map_err(|e| e.to_string())
        }
        fn start(&mut self, name: &str, _: &str, _: &[(String, String)]) -> Result<(), String> {
            self.started.push(name.into());
            Ok(())
        }
        fn exited(&mut self, _: &str) -> Result<Option<i32>, String> {
            Ok(Some(0))
        }
        fn output(&mut self, name: &str) -> Result<String, String> {
            if self.started.iter().any(|n| n == name) {
                Ok("hello world\n".into())
            } else {
                Err(format!("no {name}"))
            }
        }
    }

    const TINY: &str = "# A fake that lights a pixel every 100 ms\n\
        model coldcard-mk3\n\
        image test.bin\n\
        wait screen changed within 1s\n\
        press ok\n\
        host run @tool say hello\n\
        capture GREETING host @tool output\n\
        png shot.png\n\
        show\n\
        run 300ms\n\
        expect screen == 0000000000000000\n";

    const LONG: &str = "model coldcard-mk3\nrun 1s\nrun 60s\n";

    /// Fails on a screen of lit pixels its (empty) font cannot read.
    const GLYPHS: &str = "model coldcard-mk3\nrun 300ms\nexpect screen == 0000000000000000\n";

    const WIRE: &str = "model coldcard-mk3\n\
        trezor start\n\
        trezor send GetFeatures\n\
        trezor expect Features vendor=blinker within 1s\n\
        btc mnemonic \"abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about\"\n";

    #[derive(Debug, Default)]
    struct Fakes {
        uploads: std::sync::Mutex<Vec<usize>>,
    }

    impl Scenarios for Fakes {
        fn list(&self) -> Result<Vec<Listing>, String> {
            Ok([
                ("tiny.wlt", TINY),
                ("slow/long.wlt", LONG),
                ("wire.wlt", WIRE),
                ("glyphs.wlt", GLYPHS),
            ]
            .iter()
            .map(|(p, t)| {
                let s = script::parse(t).map_err(|e| format!("{e:?}"));
                Listing::of(p, t, s.as_ref().map_err(Clone::clone))
            })
            .collect())
        }
        fn source(&self, path: &str) -> Result<String, String> {
            match path {
                "tiny.wlt" => Ok(TINY.into()),
                "slow/long.wlt" => Ok(LONG.into()),
                "wire.wlt" => Ok(WIRE.into()),
                "glyphs.wlt" => Ok(GLYPHS.into()),
                _ => Err(format!("{path}: no such scenario")),
            }
        }
        fn prepare(&self, req: RunRequest) -> Result<Prepared, String> {
            let scenario = script::parse(&self.source(&req.path)?).unwrap();
            if let Some(ImageChoice::Bytes(b)) = &req.image {
                self.uploads.lock().unwrap().push(b.len());
            }
            let model = catalog::model("coldcard-mk3").unwrap();
            let w = Blinker {
                model,
                t: 0,
                rgba: [0, 0, 0, 255].repeat(32 * 16),
                generation: 0,
                rx: Reassembly::default(),
                tx: Vec::new(),
            };
            let mut driver = Driver::new(Box::new(w));
            let glyphs = req.path == "glyphs.wlt";
            if glyphs {
                driver.set_font(Some(wltemu::drive::glyph::Font {
                    name: "blink".into(),
                    ..Default::default()
                }));
            }
            let final_png = req.out_dir.join("final.png").display().to_string();
            Ok(Prepared {
                scenario,
                model: model.id.into(),
                image: "test.bin".into(),
                driver,
                // A fake wallet: no cores; the engine asked is the one it
                // "runs" on.
                engine: wltemu::wallet::EngineUsed {
                    asked: req.engine.unwrap_or_default(),
                    running: req.engine.unwrap_or_default(),
                    why: None,
                },
                host: Box::new(FileHost {
                    dir: req.out_dir,
                    started: Vec::new(),
                }),
                font_file: glyphs.then(|| "/fonts/blink.glyphs".into()),
                final_png: Some(final_png),
            })
        }
    }

    fn server(tag: &str) -> (String, Arc<Fakes>, PathBuf) {
        let runs =
            std::env::temp_dir().join(format!("wltemu-serve-test-{}-{tag}", std::process::id()));
        let fakes = Arc::new(Fakes::default());
        let mut cfg = Config::new(PathBuf::from("/nonexistent"));
        cfg.scenarios = Some(fakes.clone());
        cfg.runs_dir = runs.clone();
        (start_with(cfg), fakes, runs)
    }

    /// Run messages (text) until the run's `done`; frames counted.
    fn until_done(ws: &mut Ws) -> (Vec<String>, usize) {
        let (mut msgs, mut frames) = (Vec::new(), 0);
        loop {
            let (op, p) = ws.recv();
            if op == 2 {
                frames += 1;
                continue;
            }
            let s = String::from_utf8(p).unwrap();
            if s.contains("\"push\":\"run\"") {
                let done = s.contains("\"event\":\"done\"");
                msgs.push(s);
                if done {
                    return (msgs, frames);
                }
            }
        }
    }

    fn run_id(reply: &str) -> u64 {
        reply
            .split("\"run\":")
            .nth(1)
            .and_then(|s| s.trim_end_matches('}').parse().ok())
            .unwrap_or_else(|| panic!("{reply}"))
    }

    #[test]
    fn the_page_lists_runs_and_watches_a_scenario() {
        let (addr, _, runs) = server("watch");
        let mut ws = Ws::connect(&addr, &format!("http://{addr}")).unwrap();

        ws.call(1, "scenarios", "{}");
        let l = ws.reply(1);
        assert!(
            l.contains("{\"path\":\"tiny.wlt\",\"title\":\"A fake that lights a pixel every 100 ms\",\"model\":\"coldcard-mk3\",\"image\":\"test.bin\",\"font\":null,\"bootloader\":null,\"state\":null,\"steps\":8,\"hostSteps\":true,\"error\":null}"),
            "{l}"
        );
        assert!(l.contains("\"path\":\"slow/long.wlt\""), "{l}");
        ws.call(2, "scenario", "{\"path\":\"tiny.wlt\"}");
        assert!(ws.reply(2).contains("press ok\\n"));
        for (id, args) in [
            (3, "{\"path\":\"../etc/x.wlt\"}"),
            (4, "{\"path\":\"tiny.wlt\",\"image\":\"/etc/passwd\"}"),
            (5, "{\"path\":\"tiny.wlt\",\"upload\":true}"),
            (6, "{\"path\":\"tiny.wlt\",\"seed\":\"x\"}"),
        ] {
            ws.call(id, "runScenario", args);
            assert!(ws.reply(id).contains("\"error\""), "{args}");
        }

        ws.call(
            7,
            "runScenario",
            "{\"path\":\"tiny.wlt\",\"seed\":\"18446744073709551615\"}",
        );
        let id = run_id(&ws.reply(7));
        let (msgs, frames) = until_done(&mut ws);
        let has = |needle: &str| msgs.iter().any(|m| m.contains(needle));
        let tag = format!("\"run\":{id},");
        assert!(msgs.iter().all(|m| m.contains(&tag)), "{msgs:#?}");
        assert!(msgs[0].contains("\"event\":\"preparing\""), "{}", msgs[0]);
        assert!(
            msgs[1].contains("\"event\":\"started\"")
                && msgs[1].contains("\"seed\":\"18446744073709551615\"")
                && msgs[1].contains(&format!("\"files\":\"/runs/{id}/\""))
                && msgs[1].contains("{\"index\":1,\"line\":5,\"source\":\"press ok\"}"),
            "{}",
            msgs[1]
        );
        assert!(frames >= 2, "the first screen, then changes: {frames}");
        assert!(has(
            "\"index\":0,\"line\":4,\"state\":\"running\",\"atMs\":0"
        ));
        assert!(has(
            "\"index\":0,\"line\":4,\"state\":\"passed\",\"atMs\":100"
        ));
        assert!(has(
            "\"event\":\"proc\",\"proc\":\"tool\",\"cmd\":\"say hello\""
        ));
        assert!(has(
            "\"event\":\"output\",\"proc\":\"tool\",\"text\":\"hello world\\n\""
        ));
        assert!(has("\"event\":\"log\",\"line\":\"[tool] exit 0\""));
        // Not twice: the runner's echo of the output it already streamed.
        assert!(!has("\"event\":\"log\",\"line\":\"[tool] hello world\""));
        assert!(has(
            "\"event\":\"variable\",\"name\":\"GREETING\",\"value\":\"hello world\""
        ));
        assert!(has(&format!(
            "\"event\":\"file\",\"name\":\"shot.png\",\"url\":\"/runs/{id}/shot.png\""
        )));
        assert!(has("(no font)"), "show is logged");
        assert!(has("\"index\":7,\"line\":11,\"state\":\"failed\""));
        let done = msgs.last().unwrap();
        assert!(
            done.contains("\"passed\":false,\"cancelled\":false")
                && done.contains(
                    "\"failure\":{\"line\":11,\"source\":\"expect screen == 0000000000000000\""
                )
                && done.contains(
                    "\"report\":{\"model\":\"coldcard-mk3\",\"scenario\":\"tiny.wlt\",\"passed\":0,\"failed\":1"
                ),
            "{done}"
        );

        // Its files, over HTTP from its own directory.
        let mut c = TcpStream::connect(&addr).unwrap();
        write!(
            c,
            "GET /runs/{id}/shot.png HTTP/1.1\r\nHost: {addr}\r\n\r\n"
        )
        .unwrap();
        let mut resp = Vec::new();
        c.read_to_end(&mut resp).unwrap();
        let split = resp.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
        let head = String::from_utf8_lossy(&resp[..split]);
        assert!(head.starts_with("HTTP/1.1 200"), "{head}");
        assert!(head.contains("Content-Type: image/png"), "{head}");
        let body = &resp[split + 4..];
        assert_eq!(
            body,
            std::fs::read(runs.join(id.to_string()).join("shot.png")).unwrap()
        );
        assert!(body.starts_with(b"\x89PNG"));
        for p in ["final.png", "report.json"] {
            assert!(runs.join(id.to_string()).join(p).is_file(), "{p}");
        }
        let (status, _) = http(
            &addr,
            &format!("GET /runs/{id}/%2e%2e/{id}/shot.png HTTP/1.1\r\nHost: {addr}\r\n\r\n"),
        );
        assert!(status.contains("404"), "{status}");
        let _ = std::fs::remove_dir_all(&runs);
    }

    /// A run failing on glyphs its font lacks says so, as `wltemu script`
    /// and `wltemu matrix` do: in its log, in `done` (the page logs it) and
    /// in its report.
    #[test]
    fn a_failure_on_unknown_glyphs_names_the_font_to_teach() {
        let (addr, _, runs) = server("glyphs");
        let mut ws = Ws::connect(&addr, &format!("http://{addr}")).unwrap();
        ws.call(1, "runScenario", "{\"path\":\"glyphs.wlt\"}");
        let id = run_id(&ws.reply(1));
        let (msgs, _) = until_done(&mut ws);
        let frame = runs.join(id.to_string()).join("final.png");
        let note = format!(
            "glyph(s) on the final screen are unknown to font \\\"blink\\\" (/fonts/blink.glyphs), read as `\u{FFFD}`; \
             see them with `wltemu glyphs show {} --font /fonts/blink.glyphs`",
            frame.display()
        );
        assert!(
            msgs.iter()
                .any(|m| m.contains("\"event\":\"log\"") && m.contains(&note)),
            "{note} in {msgs:#?}"
        );
        let done = msgs.last().unwrap();
        assert!(
            done.contains("\"passed\":false")
                && done.contains("\"unknownGlyphs\":{\"count\":")
                && done.contains("\"font\":\"blink\",\"note\":")
                && done.contains(&note)
                && done.contains("\"unknown_glyphs\":{\"count\":"),
            "{done}"
        );
        // A run that passes says nothing of the kind.
        ws.call(2, "runScenario", "{\"path\":\"slow/long.wlt\",\"speed\":0}");
        run_id(&ws.reply(2));
        let (msgs, _) = until_done(&mut ws);
        assert!(!msgs.last().unwrap().contains("unknownGlyphs"));
        let _ = std::fs::remove_dir_all(&runs);
    }

    #[test]
    fn a_run_stops_when_asked_and_takes_uploads() {
        let (addr, fakes, runs) = server("stop");
        let mut ws = Ws::connect(&addr, &format!("http://{addr}")).unwrap();
        ws.send(2, &[0u8; 1234]);
        // Paced at the device's own speed: a minute of virtual time would
        // take a minute.
        ws.call(
            1,
            "runScenario",
            "{\"path\":\"slow/long.wlt\",\"upload\":true,\"speed\":1}",
        );
        assert!(ws.reply(1).contains("\"ok\":{\"run\":"));
        ws.call(2, "runScenario", "{\"path\":\"tiny.wlt\"}");
        assert!(ws.reply(2).contains("a scenario is running"));
        // Wait until the minute-long step is under way, then stop.
        loop {
            let (op, p) = ws.recv();
            if op == 1
                && String::from_utf8_lossy(&p)
                    .contains("\"index\":1,\"line\":3,\"state\":\"running\"")
            {
                break;
            }
        }
        let t = std::time::Instant::now();
        ws.call(3, "stopScenario", "{}");
        let (msgs, _) = until_done(&mut ws);
        assert!(t.elapsed() < Duration::from_secs(10));
        let done = msgs.last().unwrap();
        assert!(
            done.contains("\"cancelled\":true")
                && done.contains("\"error\":\"stopped: by the front end\""),
            "{done}"
        );
        assert_eq!(*fakes.uploads.lock().unwrap(), [1234]);
        // The session is free for the next.
        ws.call(4, "runScenario", "{\"path\":\"tiny.wlt\"}");
        assert!(ws.reply(4).contains("\"ok\":{\"run\":"));
        until_done(&mut ws);
        let _ = std::fs::remove_dir_all(&runs);
    }

    #[test]
    fn no_scenarios_no_runs() {
        let addr = start(PathBuf::from("/nonexistent"));
        let mut ws = Ws::connect(&addr, &format!("http://{addr}")).unwrap();
        ws.call(1, "scenarios", "{}");
        assert!(ws.reply(1).contains("offers no scenarios"));
    }

    /// A run's Trezor traffic streams as `wire` events, each before the
    /// step that caused it is reported done.
    #[test]
    fn a_runs_wire_traffic_streams() {
        let (addr, _, runs) = server("wire");
        let mut ws = Ws::connect(&addr, &format!("http://{addr}")).unwrap();
        ws.call(1, "runScenario", "{\"path\":\"wire.wlt\"}");
        let id = run_id(&ws.reply(1));
        let (msgs, _) = until_done(&mut ws);
        let at = |needle: &str| {
            msgs.iter()
                .position(|m| m.contains(needle))
                .unwrap_or_else(|| panic!("no {needle}: {msgs:#?}"))
        };
        let out = at(&format!(
            "{{\"push\":\"run\",\"run\":{id},\"event\":\"wire\",\"entry\":{{\"index\":0,\"dir\":\"out\",\"atNs\":0,\"name\":\"GetFeatures\",\"wireId\":55,\"auto\":false,\"text\":\"{{}}\",\"fields\":[]}}}}"
        ));
        let sent = at("\"index\":1,\"line\":3,\"state\":\"passed\"");
        let back = at(
            "\"event\":\"wire\",\"entry\":{\"index\":1,\"dir\":\"in\",\"atNs\":2000000,\"name\":\"Features\"",
        );
        let expected = at("\"index\":2,\"line\":4,\"state\":\"passed\"");
        assert!(out < sent && sent < back && back < expected, "{msgs:#?}");
        assert!(
            msgs[back].contains("{\"name\":\"vendor\",\"type\":\"string\",\"value\":\"blinker\"}")
        );
        // The btc check's result, as a log line the page shows as a check.
        at("\"event\":\"log\",\"line\":\"btc: a valid 12-word BIP-39 mnemonic\"");
        assert!(msgs.last().unwrap().contains("\"passed\":true"));
        let _ = std::fs::remove_dir_all(&runs);
    }
}

/// Prefix states in server runs (docs/automation.md, "Prefix states"): a
/// run that resumes from a `checkpoint` another run kept reports what the
/// run that went straight through reports, says it resumed, and leaves the
/// same wallet.
mod prefix_runs {
    use super::*;
    use std::sync::{Arc, Mutex};
    use wltemu::drive::runner;
    use wltemu::drive::script::{self, Host};
    use wltemu::serve::run::{Listing, Prepared, RunRequest, Scenarios};

    /// Prefix states by key.
    type States = Arc<Mutex<Vec<(String, Vec<u8>)>>>;

    /// Files nowhere; prefix states in memory, shared by every run.
    struct Cache {
        states: States,
        enabled: bool,
    }

    impl Host for Cache {
        fn save(&mut self, _: &str, _: &[u8]) -> Result<(), String> {
            Ok(())
        }
        fn prefix_enabled(&self) -> bool {
            self.enabled
        }
        fn prefix_load(&mut self, key: &str) -> Option<Vec<u8>> {
            let s = self.states.lock().unwrap();
            s.iter().find(|(k, _)| k == key).map(|(_, b)| b.clone())
        }
        fn prefix_save(&mut self, key: &str, bytes: &[u8]) -> Result<(), String> {
            self.states
                .lock()
                .unwrap()
                .push((key.into(), bytes.to_vec()));
            Ok(())
        }
    }

    const SCENARIO: &str = "model coldcard-mk3\n\
        run 20ms\n\
        press ok\n\
        env A one\n\
        run 5ms\n\
        checkpoint booted\n\
        press 1\n\
        run 30ms\n\
        diag\n";

    /// `straight.wlt` keeps no prefix states; `cached.wlt` (the same text)
    /// keeps and resumes them.
    #[derive(Debug, Default)]
    struct Checkpointed {
        states: States,
    }

    impl Scenarios for Checkpointed {
        fn list(&self) -> Result<Vec<Listing>, String> {
            Ok(Vec::new())
        }
        fn source(&self, _: &str) -> Result<String, String> {
            Ok(SCENARIO.into())
        }
        fn prepare(&self, req: RunRequest) -> Result<Prepared, String> {
            let scenario = script::parse(SCENARIO).unwrap();
            let mut host = Cache {
                states: self.states.clone(),
                enabled: req.path == "cached.wlt",
            };
            // As every front end opens a scenario's wallet: on the engine
            // the page chose, else the scenario's, else the interpreter.
            let (driver, engine) = runner::open_driver(
                &scenario,
                "coldcard-mk3",
                &synthetic_mk3(),
                None,
                None,
                None,
                runner::engine_for(req.engine, &scenario),
                &mut host,
            )?;
            Ok(Prepared {
                scenario,
                model: "coldcard-mk3".into(),
                image: "synthetic".into(),
                driver,
                engine,
                host: Box::new(host),
                font_file: None,
                final_png: None,
            })
        }
    }

    /// A run's messages, to its `done`.
    fn run(ws: &mut Ws, id: u32, path: &str) -> Vec<String> {
        run_on(ws, id, path, "")
    }

    /// [`run`], with more `runScenario` arguments (`,"engine":"jit"`).
    fn run_on(ws: &mut Ws, id: u32, path: &str, more: &str) -> Vec<String> {
        ws.call(id, "runScenario", &format!("{{\"path\":\"{path}\"{more}}}"));
        assert!(ws.reply(id).contains("\"ok\":{\"run\":"));
        let mut msgs = Vec::new();
        loop {
            let (op, p) = ws.recv();
            if op != 1 {
                continue;
            }
            let s = String::from_utf8(p).unwrap();
            if s.contains("\"push\":\"run\"") {
                let done = s.contains("\"event\":\"done\"");
                msgs.push(s);
                if done {
                    return msgs;
                }
            }
        }
    }

    /// `m` without the JIT's own statistics a `diag` line ends with
    /// (` jit=lifted:...`, up to the closing quote).
    fn no_jit_stats(m: &str) -> String {
        match m.find(" jit=") {
            Some(i) => {
                let end = m[i..].find('"').map_or(m.len(), |e| i + e);
                format!("{}{}", &m[..i], &m[end..])
            }
            None => m.into(),
        }
    }

    /// The messages that must not depend on how the run got there: the
    /// steps and the log, in order; the variables (a resumed run reports
    /// those the prefix set at the checkpoint, not where they were set);
    /// and from `done`, the verdict, the virtual time and the final screen.
    /// Without the run id.
    fn essence(msgs: &[String]) -> Vec<String> {
        let of = |events: &[&str]| -> Vec<String> {
            msgs.iter()
                .filter(|m| {
                    events
                        .iter()
                        .any(|e| m.contains(&format!("\"event\":\"{e}\"")))
                })
                .filter(|m| !m.contains("checkpoint booted:"))
                // Which engine ran: the one thing that may differ.
                .filter(|m| !m.contains("\"line\":\"engine: "))
                .map(|m| no_jit_stats(m.split_once(",\"event\"").unwrap().1))
                .collect()
        };
        let mut out = of(&["step", "log"]);
        let mut vars = of(&["variable"]);
        vars.sort();
        out.extend(vars);
        let done = msgs.last().unwrap();
        for f in ["\"passed\":", "\"virtualMs\":", "\"finalHash\":"] {
            let at = done.find(f).unwrap_or_else(|| panic!("{f} in {done}"));
            out.push(done[at..].split(',').next().unwrap().to_string());
        }
        out
    }

    #[test]
    fn a_server_run_resumed_from_a_checkpoint_is_the_straight_run() {
        let lib = Arc::new(Checkpointed::default());
        let mut cfg = Config::new(PathBuf::from("/nonexistent"));
        cfg.scenarios = Some(lib.clone());
        let runs = std::env::temp_dir().join(format!("wltemu-serve-prefix-{}", std::process::id()));
        cfg.runs_dir = runs.clone();
        let addr = start_with(cfg);
        let mut ws = Ws::connect(&addr, &format!("http://{addr}")).unwrap();

        let straight = run(&mut ws, 1, "straight.wlt");
        assert!(
            straight.last().unwrap().contains("\"passed\":true"),
            "{straight:#?}"
        );
        assert!(straight.last().unwrap().contains("\"resumed\":null"));
        assert!(lib.states.lock().unwrap().is_empty());

        // The first cached run keeps the prefix state ...
        let first = run(&mut ws, 2, "cached.wlt");
        assert_eq!(lib.states.lock().unwrap().len(), 1, "{first:#?}");
        assert!(
            first
                .iter()
                .any(|m| m.contains("checkpoint booted: prefix state kept"))
        );
        assert!(!first.iter().any(|m| m.contains("\"event\":\"resumed\"")));
        assert_eq!(essence(&straight), essence(&first));

        // ... and the next resumes from it, saying so, to the same end.
        let again = run(&mut ws, 3, "cached.wlt");
        let resumed = again
            .iter()
            .find(|m| m.contains("\"event\":\"resumed\""))
            .unwrap_or_else(|| panic!("no resumed event: {again:#?}"));
        assert!(
            resumed.ends_with(
                "\"event\":\"resumed\",\"index\":4,\"line\":6,\"checkpoint\":\"booted\",\"atMs\":1125}"
            ),
            "{resumed}"
        );
        assert!(again.last().unwrap().contains(
            "\"resumed\":{\"index\":4,\"line\":6,\"checkpoint\":\"booted\",\"atMs\":1125}"
        ));
        assert!(
            again
                .iter()
                .any(|m| m.contains("checkpoint booted: resumed from the prefix state at 1125 ms"))
        );
        assert_eq!(essence(&straight), essence(&again));
        let _ = std::fs::remove_dir_all(&runs);
    }

    /// `runScenario`'s `engine`: `started` and `done` say which engine ran
    /// (the interpreter, with the reason, where the build or host cannot
    /// JIT), the run's log too; the run is the same on both, and a prefix
    /// state kept on one engine resumes on the other to the same end.
    #[test]
    fn a_run_takes_an_engine_and_its_prefix_states_cross_engines() {
        use wltemu::wallet::Engine;
        let running = if cfg!(feature = "jit") && Engine::Jit.native() {
            "jit"
        } else {
            "interp"
        };
        let lib = Arc::new(Checkpointed::default());
        let mut cfg = Config::new(PathBuf::from("/nonexistent"));
        cfg.scenarios = Some(lib.clone());
        let runs = std::env::temp_dir().join(format!("wltemu-serve-engine-{}", std::process::id()));
        cfg.runs_dir = runs.clone();
        let addr = start_with(cfg);
        let mut ws = Ws::connect(&addr, &format!("http://{addr}")).unwrap();

        ws.call(
            1,
            "runScenario",
            "{\"path\":\"straight.wlt\",\"engine\":\"warp\"}",
        );
        assert!(ws.reply(1).contains("\"error\":\"engine: "));

        let engine_of = |msgs: &[String], event: &str| -> String {
            let m = msgs
                .iter()
                .find(|m| m.contains(&format!("\"event\":\"{event}\"")))
                .unwrap_or_else(|| panic!("no {event}: {msgs:#?}"));
            let at = m.find(",\"engine\":").expect("an engine");
            let end = [",\"steps\"", ",\"failure\""]
                .iter()
                .filter_map(|f| m[at..].find(f))
                .min()
                .unwrap();
            m[at..at + end].into()
        };
        let interp = ",\"engine\":\"interp\",\"engineAsked\":\"interp\"";
        let straight = run_on(&mut ws, 2, "straight.wlt", ",\"engine\":\"interp\"");
        assert!(straight.last().unwrap().contains("\"passed\":true"));
        assert_eq!(engine_of(&straight, "started"), interp);
        assert_eq!(engine_of(&straight, "done"), interp);
        assert!(
            straight
                .iter()
                .any(|m| m.contains("\"line\":\"engine: interp\""))
        );

        // On the JIT: the same run; kept there, the prefix resumes on the
        // interpreter ...
        let on_jit = run_on(&mut ws, 3, "cached.wlt", ",\"engine\":\"jit\"");
        let jit = engine_of(&on_jit, "started");
        assert!(
            jit.starts_with(&format!(
                ",\"engine\":\"{running}\",\"engineAsked\":\"jit\""
            )),
            "{jit}"
        );
        assert_eq!(
            jit.contains("\"engineNote\":\"the JIT "),
            running == "interp"
        );
        assert_eq!(engine_of(&on_jit, "done"), jit);
        assert!(
            on_jit
                .iter()
                .any(|m| m.contains(&format!("\"line\":\"engine: {running}")))
        );
        assert_eq!(lib.states.lock().unwrap().len(), 1);
        assert_eq!(essence(&straight), essence(&on_jit));
        let resumed = |msgs: &[String]| msgs.iter().any(|m| m.contains("\"event\":\"resumed\""));
        assert!(!resumed(&on_jit));
        let back = run_on(&mut ws, 4, "cached.wlt", ",\"engine\":\"interp\"");
        assert!(resumed(&back), "{back:#?}");
        assert_eq!(engine_of(&back, "done"), interp);
        assert_eq!(essence(&straight), essence(&back));

        // ... and the other way round.
        lib.states.lock().unwrap().clear();
        let kept = run_on(&mut ws, 5, "cached.wlt", ",\"engine\":\"interp\"");
        assert!(!resumed(&kept));
        assert_eq!(lib.states.lock().unwrap().len(), 1);
        let forth = run_on(&mut ws, 6, "cached.wlt", ",\"engine\":\"jit\"");
        assert!(resumed(&forth), "{forth:#?}");
        assert_eq!(engine_of(&forth, "done"), jit);
        assert_eq!(essence(&straight), essence(&forth));

        // No `engine`: the library's own choice (here: the scenario names
        // none, so the interpreter).
        let plain = run_on(&mut ws, 7, "straight.wlt", "");
        assert_eq!(engine_of(&plain, "done"), interp);
        let _ = std::fs::remove_dir_all(&runs);
    }
}

/// The binary's scenario runs keep prefix states in `--prefix-state DIR`
/// (the matrix's cache by default), named for this build, and resume from
/// them.
#[cfg(unix)]
#[test]
fn the_binary_keeps_prefix_states_for_scenario_runs() {
    use std::process::{Command, Stdio};
    let dir = std::env::temp_dir().join(format!("wltemu-serve-prefix-bin-{}", std::process::id()));
    let sc = dir.join("scenarios");
    std::fs::create_dir_all(&sc).unwrap();
    std::fs::write(sc.join("synthetic.dfu"), synthetic_mk3()).unwrap();
    std::fs::write(
        sc.join("cp.wlt"),
        "model coldcard-mk3\nimage synthetic.dfu\nrun 20ms\ncheckpoint booted\nrun 10ms\n",
    )
    .unwrap();
    let prefix = dir.join("prefix");
    let mut child = Command::new(env!("CARGO_BIN_EXE_wltemu"))
        .args([
            "serve",
            "--listen",
            "127.0.0.1:0",
            "--web-dir",
            "/nonexistent",
        ])
        .arg("--scenarios")
        .arg(&sc)
        .arg("--runs-dir")
        .arg(dir.join("runs"))
        .arg("--prefix-state")
        .arg(&prefix)
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut err = BufReader::new(child.stderr.take().unwrap());
    let addr = loop {
        let mut l = String::new();
        assert!(err.read_line(&mut l).unwrap() > 0, "the server exited");
        if let Some(a) = l.trim().strip_prefix("wltemu serving http://") {
            break a.trim_end_matches('/').to_string();
        }
    };
    let mut ws = Ws::connect(&addr, &format!("http://{addr}")).unwrap();
    let mut done = Vec::new();
    for id in [1, 2] {
        ws.call(id, "runScenario", "{\"path\":\"cp.wlt\"}");
        assert!(ws.reply(id).contains("\"ok\":{\"run\":"));
        done.push(loop {
            let (op, p) = ws.recv();
            let s = String::from_utf8_lossy(&p).into_owned();
            if op == 1 && s.contains("\"event\":\"done\"") {
                break s;
            }
        });
    }
    let _ = child.kill();
    let _ = child.wait();
    assert!(
        done[0].contains("\"passed\":true") && done[0].contains("\"resumed\":null"),
        "{}",
        done[0]
    );
    assert!(
        done[1].contains("\"passed\":true")
            && done[1].contains(
                "\"resumed\":{\"index\":1,\"line\":4,\"checkpoint\":\"booted\",\"atMs\":20}"
            ),
        "{}",
        done[1]
    );
    let hash = |d: &str| d.split("\"finalHash\":").nth(1).unwrap()[..18].to_string();
    assert_eq!(hash(&done[0]), hash(&done[1]));
    // One state, named `<build>-<key>.wltstate`.
    let names: Vec<String> = std::fs::read_dir(&prefix)
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(names.len(), 1, "{names:?}");
    let (build, key) = names[0]
        .trim_end_matches(".wltstate")
        .split_once('-')
        .unwrap();
    assert_eq!((build.len(), key.len()), (16, 32), "{names:?}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// The binary's own scenarios (`wltemu serve --scenarios DIR`): real files, a
/// synthetic Mk3 image beside the scenario, a real host command.
#[cfg(unix)]
#[test]
fn the_binary_serves_a_scenario_directory() {
    use std::process::{Command, Stdio};
    let dir = std::env::temp_dir().join(format!("wltemu-serve-bin-{}", std::process::id()));
    let sc = dir.join("scenarios/mk3");
    std::fs::create_dir_all(&sc).unwrap();
    std::fs::write(sc.join("synthetic.dfu"), synthetic_mk3()).unwrap();
    std::fs::write(
        sc.join("boot.wlt"),
        "# Synthetic boot\nmodel coldcard-mk3\nimage synthetic.dfu\nrun 20ms\nhost run @t echo \"hi from $WLT_OUT\" | sed s,/.*,/,\ncapture SAID host @t output\npng boot.png\nexpect not screen lit\n",
    )
    .unwrap();
    std::fs::write(sc.join("broken.wlt"), "frobnicate\n").unwrap();
    std::fs::write(dir.join("scenarios/.hidden.wlt"), "run 1s\n").unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_wltemu"))
        .args([
            "serve",
            "--listen",
            "127.0.0.1:0",
            "--web-dir",
            "/nonexistent",
        ])
        .arg("--scenarios")
        .arg(dir.join("scenarios"))
        .arg("--runs-dir")
        .arg(dir.join("runs"))
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut err = BufReader::new(child.stderr.take().unwrap());
    let addr = loop {
        let mut l = String::new();
        assert!(err.read_line(&mut l).unwrap() > 0, "the server exited");
        if let Some(a) = l.trim().strip_prefix("wltemu serving http://") {
            break a.trim_end_matches('/').to_string();
        }
    };
    let mut ws = Ws::connect(&addr, &format!("http://{addr}")).unwrap();
    ws.call(1, "scenarios", "{}");
    let l = ws.reply(1);
    assert!(
        l.contains("{\"path\":\"mk3/boot.wlt\",\"title\":\"Synthetic boot\",\"model\":\"coldcard-mk3\",\"image\":\"synthetic.dfu\",\"font\":null,\"bootloader\":null,\"state\":null,\"steps\":5,\"hostSteps\":true,\"error\":null}"),
        "{l}"
    );
    assert!(
        l.contains("\"path\":\"mk3/broken.wlt\"") && l.contains("frobnicate"),
        "{l}"
    );
    assert!(!l.contains("hidden"), "{l}");
    ws.call(2, "runScenario", "{\"path\":\"mk3/boot.wlt\"}");
    let r = ws.reply(2);
    assert!(r.contains("\"ok\":{\"run\":"), "{r}");
    let done = loop {
        let (op, p) = ws.recv();
        let s = String::from_utf8_lossy(&p).into_owned();
        if op == 1 && s.contains("\"event\":\"variable\"") {
            assert!(
                s.contains("\"name\":\"SAID\",\"value\":\"hi from /\""),
                "{s}"
            );
        }
        if op == 1 && s.contains("\"event\":\"done\"") {
            break s;
        }
    };
    assert!(done.contains("\"passed\":true"), "{done}");
    let _ = child.kill();
    let _ = child.wait();
    let runs: Vec<_> = std::fs::read_dir(dir.join("runs"))
        .unwrap()
        .flatten()
        .collect();
    assert_eq!(runs.len(), 1);
    assert!(runs[0].path().join("boot.png").is_file());
    let _ = std::fs::remove_dir_all(&dir);
}

/// Published firmware through the server (src/serve/firmware.rs): listed and
/// fetched there, staged, booted with `open {staged}`. A fake source here;
/// the binary's own (the `wltemu fw` cache) below.
mod firmware {
    use super::*;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use wltemu::catalog::Model;
    use wltemu::serve::firmware::{Fetched, Firmware, Listed, Published};

    #[derive(Debug, Default)]
    struct Fake {
        asked_boot: AtomicBool,
    }

    impl Firmware for Fake {
        fn list(&self, model: &'static Model, source: usize) -> Result<Listed, String> {
            assert_eq!(model.id, "coldcard-mk3");
            if source == 1 {
                return Err("offline".into());
            }
            Ok(Listed {
                versions: vec![
                    Published {
                        file: "synthetic.dfu".into(),
                        label: "1.0 (factory)".into(),
                        date: "2026-12-06".into(),
                        sha256: Some("ab".repeat(32)),
                        note: "edge".into(),
                        needs_factory: false,
                    },
                    // The plain build of the same release: it boots only
                    // on what the factory one leaves in flash.
                    Published {
                        file: "plain.dfu".into(),
                        label: "1.0".into(),
                        date: "2026-12-06".into(),
                        sha256: None,
                        note: String::new(),
                        needs_factory: true,
                    },
                ],
                warnings: vec!["stale list".into()],
            })
        }

        fn fetch(
            &self,
            _: &'static Model,
            source: usize,
            file: &str,
            bootloader: bool,
        ) -> Result<Fetched, String> {
            if (source, file) != (0, "synthetic.dfu") {
                return Err(format!("{file:?} is not listed"));
            }
            self.asked_boot.store(bootloader, Ordering::Relaxed);
            // Slow, as a download is: the session answers other calls meanwhile.
            std::thread::sleep(Duration::from_millis(300));
            Ok(Fetched {
                label: "1.0 (factory)".into(),
                file: file.into(),
                bytes: synthetic_mk3(),
                sha256: "ab".repeat(32),
                verified: true,
                note: "edge".into(),
                boot: bootloader.then(|| ("boot.bin".to_string(), vec![1, 2, 3])),
                boot_verified: bootloader,
            })
        }
    }

    #[test]
    fn the_server_lists_fetches_and_opens_published_firmware() {
        let fake = Arc::new(Fake::default());
        let mut cfg = Config::new(PathBuf::from("/nonexistent"));
        cfg.firmware = Some(fake.clone());
        let addr = start_with(cfg);
        let mut ws = Ws::connect(&addr, &format!("http://{addr}")).unwrap();

        ws.call(1, "firmwareList", "{\"model\":\"coldcard-mk3\"}");
        let l = ws.reply(1);
        assert_eq!(
            l,
            format!(
                "{{\"id\":1,\"ok\":[{{\"versions\":[{{\"file\":\"synthetic.dfu\",\"label\":\"1.0 (factory)\",\"date\":\"2026-12-06\",\"sha256\":\"{}\",\"note\":\"edge\",\"needsFactory\":false}},{{\"file\":\"plain.dfu\",\"label\":\"1.0\",\"date\":\"2026-12-06\",\"sha256\":null,\"note\":\"\",\"needsFactory\":true}}],\"warnings\":[\"stale list\"]}},{{\"error\":\"offline\"}}]}}",
                "ab".repeat(32)
            )
        );
        ws.call(2, "firmwareList", "{\"model\":\"nope\"}");
        assert!(ws.reply(2).contains("\"error\":\"nope: unknown model\""));

        // Nothing staged yet; a source the model does not have; a file not listed.
        ws.call(3, "open", "{\"model\":\"coldcard-mk3\",\"staged\":true}");
        assert!(ws.reply(3).contains("\"error\":\"no staged image"));
        ws.call(
            4,
            "firmwareFetch",
            "{\"model\":\"coldcard-mk3\",\"source\":2,\"file\":\"synthetic.dfu\"}",
        );
        assert!(ws.reply(4).contains("\"error\":\"source:"));
        ws.call(
            5,
            "firmwareFetch",
            "{\"model\":\"coldcard-mk3\",\"source\":0,\"file\":\"../x\"}",
        );
        assert!(ws.reply(5).contains("is not listed"));

        // The fetch answers from its own thread: a call sent after it is
        // answered first.
        ws.call(6, "firmwareFetch", "{\"model\":\"coldcard-mk3\",\"source\":0,\"file\":\"synthetic.dfu\",\"bootloader\":true}");
        ws.call(7, "version", "{}");
        let first = loop {
            let (op, p) = ws.recv();
            if op == 1 {
                break String::from_utf8(p).unwrap();
            }
        };
        assert!(first.starts_with("{\"id\":7,"), "{first}");
        let f = ws.reply(6);
        assert!(fake.asked_boot.load(Ordering::Relaxed));
        assert!(
            f.contains("\"name\":\"Coldcard Mk3 1.0 (factory)\"")
                && f.contains(&format!("\"size\":{}", synthetic_mk3().len()))
                && f.contains("\"verified\":true")
                && f.contains("\"boot\":{\"file\":\"boot.bin\",\"size\":3,\"verified\":true}")
                && f.contains("\"report\":{\"format\":\"dfuse\""),
            "{f}"
        );

        // Staged for its own model only; then it is opened (with the boot
        // code the fake gave: whether the board takes it is the board's
        // answer, as for `open {boot}`).
        ws.call(8, "open", "{\"model\":\"coldcard-mk4\",\"staged\":true}");
        assert!(ws.reply(8).contains("the staged image is for coldcard-mk3"));
        ws.call(9, "open", "{\"model\":\"coldcard-mk3\",\"staged\":true}");
        let o = ws.reply(9);
        assert!(o.starts_with("{\"id\":9,\"ok\":{"), "{o}");
        // Taken: a second open has nothing.
        ws.call(10, "open", "{\"model\":\"coldcard-mk3\",\"staged\":true}");
        assert!(ws.reply(10).contains("no staged image"));
    }

    #[test]
    fn without_firmware_the_page_fetches_itself() {
        let addr = start(PathBuf::from("/nonexistent"));
        let mut ws = Ws::connect(&addr, &format!("http://{addr}")).unwrap();
        ws.call(1, "firmwareList", "{\"model\":\"coldcard-mk3\"}");
        assert!(ws.reply(1).contains("this server fetches no firmware"));
    }

    /// `wltemu serve --cache DIR`: the page's firmware comes from the same
    /// cache and fetcher as `wltemu fw`. Offline: a fresh CatCard list and
    /// its image are in the cache already, and the network is a dead proxy.
    #[cfg(unix)]
    #[test]
    fn the_binary_serves_its_firmware_cache() {
        use std::process::{Command, Stdio};
        let hex = |b: &[u8]| -> String { b.iter().map(|x| format!("{x:02x}")).collect() };
        let dir = std::env::temp_dir().join(format!("wltemu-serve-fw-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let img = synthetic_mk3();
        let sha = hex(&purecrypto::hash::sha256(&img));
        let file = "catcard-mk3-9.9.9.dfu";
        let list = format!(
            "[{{\"tag_name\":\"v9.9.9\",\"draft\":false,\"prerelease\":false,\"published_at\":\"2026-12-06T00:00:00Z\",\"assets\":[{{\"name\":\"{file}\",\"digest\":\"sha256:{sha}\"}}]}}]"
        );
        std::fs::create_dir_all(dir.join("lists")).unwrap();
        std::fs::create_dir_all(dir.join("files/catcard")).unwrap();
        std::fs::write(dir.join("lists/github-TibaneLabs-catcard.json"), list).unwrap();
        std::fs::write(dir.join("files/catcard").join(file), &img).unwrap();
        let mut child = Command::new(env!("CARGO_BIN_EXE_wltemu"))
            .args([
                "serve",
                "--listen",
                "127.0.0.1:0",
                "--web-dir",
                "/nonexistent",
            ])
            .arg("--cache")
            .arg(&dir)
            .env("https_proxy", "http://127.0.0.1:1")
            .env_remove("HTTPS_PROXY")
            .env_remove("all_proxy")
            .env_remove("ALL_PROXY")
            .env_remove("no_proxy")
            .env_remove("NO_PROXY")
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let mut err = BufReader::new(child.stderr.take().unwrap());
        let addr = loop {
            let mut l = String::new();
            assert!(err.read_line(&mut l).unwrap() > 0, "the server exited");
            if let Some(a) = l.trim().strip_prefix("wltemu serving http://") {
                break a.trim_end_matches('/').to_string();
            }
        };
        let mut ws = Ws::connect(&addr, &format!("http://{addr}")).unwrap();
        ws.call(1, "firmwareList", "{\"model\":\"coldcard-mk3\"}");
        let l = ws.reply(1);
        // Coinkite's list needs the network; CatCard's is cached.
        assert!(l.contains("\"ok\":[{\"error\":"), "{l}");
        assert!(
            l.contains(&format!(
                "{{\"versions\":[{{\"file\":\"{file}\",\"label\":\"9.9.9\",\"date\":\"2026-12-06\",\"sha256\":\"{sha}\""
            )),
            "{l}"
        );
        let fetch = format!("{{\"model\":\"coldcard-mk3\",\"source\":1,\"file\":\"{file}\"}}");
        ws.call(2, "firmwareFetch", &fetch);
        let f = ws.reply(2);
        assert!(
            f.contains("\"verified\":true") && f.contains("\"boot\":null"),
            "{f}"
        );
        ws.call(3, "open", "{\"model\":\"coldcard-mk3\",\"staged\":true}");
        assert_eq!(
            ws.reply(3),
            "{\"id\":3,\"ok\":{\"ok\":true,\"boot\":\"image\",\"engine\":\"interp\",\"engineAsked\":\"interp\"}}"
        );
        // A tampered cached copy is refused (and the refetch has no network).
        std::fs::write(dir.join("files/catcard").join(file), b"evil").unwrap();
        ws.call(4, "firmwareFetch", &fetch);
        assert!(ws.reply(4).contains("\"error\":"));
        let _ = child.kill();
        let _ = child.wait();
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// What the lens sees, over the WebSocket: `camera {qr}`, `camera {image}`
/// with the pixels as the binary message before it, and `camera {}` to
/// take it away; a board without a camera says so.
#[test]
fn the_camera_over_the_websocket() {
    let addr = start(PathBuf::from("/nonexistent"));
    let mut ws = Ws::connect(&addr, &format!("http://{addr}")).unwrap();
    ws.call(1, "camera", "{\"qr\":\"hello\"}");
    assert_eq!(ws.reply(1), "{\"id\":1,\"error\":\"no session\"}");

    ws.send(2, &synthetic_mk3());
    ws.call(2, "open", "{\"model\":\"coldcard-mk3\"}");
    ws.reply(2);
    ws.call(3, "camera", "{\"qr\":\"hello\"}");
    let r = ws.reply(3);
    assert!(r.contains("\"error\":") && r.contains("camera"), "{r}");

    #[cfg(feature = "passport")]
    {
        // tests/passport.rs's image: a `b .` at its reset vector.
        let mut code = vec![0u8; 0x44];
        code[0..4].copy_from_slice(&0x2408_0000u32.to_le_bytes());
        code[4..8].copy_from_slice(&0x0802_0841u32.to_le_bytes());
        code[0x40..0x42].copy_from_slice(&[0xfe, 0xe7]);
        let mut img = vec![0u8; 0x800];
        img[..4].copy_from_slice(b"SSAP");
        img[8..20].copy_from_slice(b"Dec 06, 2026");
        img[0x16..0x1b].copy_from_slice(b"0.0.1");
        img[0x1e..0x22].copy_from_slice(&(code.len() as u32).to_le_bytes());
        img.extend_from_slice(&code);
        ws.send(2, &img);
        ws.call(4, "open", "{\"model\":\"passport-founders\"}");
        let r = ws.reply(4);
        assert!(r.contains("\"ok\":true"), "{r}");

        ws.call(5, "camera", "{\"qr\":\"UR:BYTES/HELLO\"}");
        assert_eq!(ws.reply(5), "{\"id\":5,\"ok\":null}");
        // A 4 x 2 RGB picture, a grey one, then one of neither size.
        ws.send(2, &[0x80; 4 * 2 * 3]);
        ws.call(6, "camera", "{\"image\":{\"width\":4,\"height\":2}}");
        assert_eq!(ws.reply(6), "{\"id\":6,\"ok\":null}");
        ws.send(2, &[0x80; 4 * 2]);
        ws.call(7, "camera", "{\"image\":{\"width\":4,\"height\":2}}");
        assert_eq!(ws.reply(7), "{\"id\":7,\"ok\":null}");
        ws.send(2, &[0x80; 5]);
        ws.call(8, "camera", "{\"image\":{\"width\":4,\"height\":2}}");
        let r = ws.reply(8);
        assert!(r.contains("grey or RGB"), "{r}");
        ws.call(9, "camera", "{}");
        assert_eq!(ws.reply(9), "{\"id\":9,\"ok\":null}");
    }
}

/// `showCode` holds a code up to a Specter DIY's QR scanner (the module
/// reads it at once in its continuous mode), as text or as the binary
/// message sent before it; a board with no scanner says so.
#[cfg(feature = "specter")]
#[test]
fn show_code_reaches_the_qr_scanner() {
    let addr = start(PathBuf::from("/nonexistent"));
    let mut ws = Ws::connect(&addr, &format!("http://{addr}")).unwrap();
    ws.call(1, "showCode", "{\"code\":\"x\"}");
    assert!(ws.reply(1).contains("\"error\":\"no session"));

    // tests/specter.rs's synthetic image: a vector table and a `b .`.
    let mut img = vec![0u8; 0x44];
    img[0..4].copy_from_slice(&0x2005_0000u32.to_le_bytes());
    for v in 1..16 {
        img[v * 4..v * 4 + 4].copy_from_slice(&0x0800_0041u32.to_le_bytes());
    }
    img[0x40..0x42].copy_from_slice(&[0xfe, 0xe7]);
    ws.send(2, &img);
    ws.call(2, "open", "{\"model\":\"specter-diy\"}");
    assert!(ws.reply(2).contains("\"ok\":{\"ok\":true"));
    ws.call(3, "pause", "{\"paused\":true}");
    ws.reply(3);

    ws.call(4, "showCode", "{\"code\":\"bitcoin:bc1qtest\"}");
    assert_eq!(ws.reply(4), "{\"id\":4,\"ok\":null}");
    ws.send(2, &[0, 1, 2, 0xff]);
    ws.call(5, "showCode", "{\"upload\":true}");
    assert_eq!(ws.reply(5), "{\"id\":5,\"ok\":null}");
    ws.call(6, "showCode", "{}");
    assert!(ws.reply(6).contains("\"error\":\"showCode: no code"));
    ws.call(7, "run", "{\"us\":5000}");
    ws.reply(7);
    ws.call(8, "diag", "{}");
    let d = ws.reply(8);
    assert!(d.contains("qr-reads=2"), "{d}");

    // A Coldcard has no scanner.
    ws.send(2, &synthetic_mk3());
    ws.call(9, "open", "{\"model\":\"coldcard-mk3\"}");
    ws.reply(9);
    ws.call(10, "showCode", "{\"code\":\"x\"}");
    assert!(
        ws.reply(10).contains("QR scanner"),
        "showCode on a Coldcard"
    );
}
