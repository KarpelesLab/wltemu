//! The WebSocket wire format, by hand: the RFC 6455 opening handshake (§4.2.2:
//! SHA-1 of the key and a fixed GUID, base64-encoded) and the framing (§5).
//! Both are small enough that a dependency would cost more than it saves.
//!
//! SHA-1 is FIPS 180-4 §6.1; base64 is RFC 4648 §4. SHA-1 is used here only
//! because RFC 6455 says so: it proves nothing about the peer.

use std::io::{self, Read, Write};

/// RFC 6455 §1.3: the GUID appended to `Sec-WebSocket-Key`.
const GUID: &str = "258EAFA5-E914-47DA-95CA-C5AB0DC85B11";

/// Largest message the server accepts from a page: a firmware image with room
/// to spare (the biggest published images are a few MiB).
pub const MAX_MESSAGE: usize = 64 << 20;

/// FIPS 180-4 SHA-1.
pub fn sha1(data: &[u8]) -> [u8; 20] {
    let mut h: [u32; 5] = [
        0x6745_2301,
        0xEFCD_AB89,
        0x98BA_DCFE,
        0x1032_5476,
        0xC3D2_E1F0,
    ];
    let mut msg = data.to_vec();
    let bits = (data.len() as u64).wrapping_mul(8);
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bits.to_be_bytes());
    for block in msg.as_chunks::<64>().0 {
        let mut w = [0u32; 80];
        for (i, c) in block.as_chunks::<4>().0.iter().enumerate() {
            w[i] = u32::from_be_bytes(*c);
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }
        let [mut a, mut b, mut c, mut d, mut e] = h;
        for (i, wi) in w.iter().enumerate() {
            let (f, k) = match i {
                0..20 => ((b & c) | (!b & d), 0x5A82_7999),
                20..40 => (b ^ c ^ d, 0x6ED9_EBA1),
                40..60 => ((b & c) | (b & d) | (c & d), 0x8F1B_BCDC),
                _ => (b ^ c ^ d, 0xCA62_C1D6),
            };
            let t = a
                .rotate_left(5)
                .wrapping_add(f)
                .wrapping_add(e)
                .wrapping_add(k)
                .wrapping_add(*wi);
            e = d;
            d = c;
            c = b.rotate_left(30);
            b = a;
            a = t;
        }
        for (x, y) in h.iter_mut().zip([a, b, c, d, e]) {
            *x = x.wrapping_add(y);
        }
    }
    let mut out = [0u8; 20];
    for (o, x) in out.as_chunks_mut::<4>().0.iter_mut().zip(h) {
        o.copy_from_slice(&x.to_be_bytes());
    }
    out
}

/// RFC 4648 §4 base64, padded.
pub fn base64(data: &[u8]) -> String {
    const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for c in data.chunks(3) {
        let n = (u32::from(c[0]) << 16)
            | (u32::from(*c.get(1).unwrap_or(&0)) << 8)
            | u32::from(*c.get(2).unwrap_or(&0));
        for i in 0..4 {
            if i <= c.len() {
                out.push(A[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// `Sec-WebSocket-Accept` for a `Sec-WebSocket-Key` (RFC 6455 §4.2.2 item 5.4).
pub fn accept_key(key: &str) -> String {
    base64(&sha1(format!("{}{GUID}", key.trim()).as_bytes()))
}

/// One whole message from the peer.
#[derive(Debug, PartialEq, Eq)]
pub enum Message {
    /// A text message (opcode 1), UTF-8.
    Text(String),
    /// A binary message (opcode 2).
    Binary(Vec<u8>),
    /// The peer closed the connection (opcode 8, or EOF).
    Close,
}

/// Read one message, reassembling fragments. Ping payloads met on the way are
/// pushed onto `pings`: the caller owes each a pong, written by whoever owns
/// the socket's write side (so frames never interleave).
/// RFC 6455 §5.1: a client's frames are always masked; unmasked ones fail
/// the connection.
pub fn read_message(r: &mut impl Read, pings: &mut Vec<Vec<u8>>) -> io::Result<Message> {
    let mut buf = Vec::new();
    let mut kind = None;
    loop {
        let mut h = [0u8; 2];
        if let Err(e) = r.read_exact(&mut h) {
            return if e.kind() == io::ErrorKind::UnexpectedEof {
                Ok(Message::Close)
            } else {
                Err(e)
            };
        }
        let fin = h[0] & 0x80 != 0;
        let op = h[0] & 0x0F;
        if h[1] & 0x80 == 0 {
            return Err(bad("unmasked client frame"));
        }
        let len = match h[1] & 0x7F {
            126 => {
                let mut b = [0u8; 2];
                r.read_exact(&mut b)?;
                u64::from(u16::from_be_bytes(b))
            }
            127 => {
                let mut b = [0u8; 8];
                r.read_exact(&mut b)?;
                u64::from_be_bytes(b)
            }
            n => u64::from(n),
        };
        if len > (MAX_MESSAGE - buf.len()) as u64 {
            return Err(bad("message too large"));
        }
        let mut mask = [0u8; 4];
        r.read_exact(&mut mask)?;
        let mut payload = vec![0u8; len as usize];
        r.read_exact(&mut payload)?;
        for (i, b) in payload.iter_mut().enumerate() {
            *b ^= mask[i & 3];
        }
        match op {
            // Control frames may arrive between fragments (§5.4).
            0x8 => return Ok(Message::Close),
            0x9 => pings.push(payload),
            0xA => {}
            0x0..=0x2 => {
                if op != 0 {
                    if kind.is_some() {
                        return Err(bad("new message inside a fragmented one"));
                    }
                    kind = Some(op);
                } else if kind.is_none() {
                    return Err(bad("continuation without a message"));
                }
                buf.extend_from_slice(&payload);
                if fin {
                    return Ok(if kind == Some(1) {
                        Message::Text(String::from_utf8(buf).map_err(|_| bad("text is not UTF-8"))?)
                    } else {
                        Message::Binary(buf)
                    });
                }
            }
            _ => return Err(bad("unknown opcode")),
        }
    }
}

/// Write one unfragmented, unmasked frame (servers never mask, §5.1).
pub fn write_frame(w: &mut impl Write, opcode: u8, payload: &[u8]) -> io::Result<()> {
    let mut h = Vec::with_capacity(10 + payload.len());
    h.push(0x80 | opcode);
    match payload.len() {
        n @ 0..126 => h.push(n as u8),
        n @ 126..65536 => {
            h.push(126);
            h.extend_from_slice(&(n as u16).to_be_bytes());
        }
        n => {
            h.push(127);
            h.extend_from_slice(&(n as u64).to_be_bytes());
        }
    }
    h.extend_from_slice(payload);
    w.write_all(&h)?;
    w.flush()
}

/// A text message.
pub fn write_text(w: &mut impl Write, s: &str) -> io::Result<()> {
    write_frame(w, 0x1, s.as_bytes())
}

/// A binary message.
pub fn write_binary(w: &mut impl Write, b: &[u8]) -> io::Result<()> {
    write_frame(w, 0x2, b)
}

fn bad(why: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, why)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sha1_vectors() {
        // FIPS 180-2 appendix A.1 and the empty string.
        let hex = |b: [u8; 20]| b.iter().map(|x| format!("{x:02x}")).collect::<String>();
        assert_eq!(
            hex(sha1(b"abc")),
            "a9993e364706816aba3e25717850c26c9cd0d89d"
        );
        assert_eq!(hex(sha1(b"")), "da39a3ee5e6b4b0d3255bfef95601890afd80709");
        assert_eq!(
            hex(sha1(
                b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"
            )),
            "84983e441c3bd26ebaae4aa1f95129e5e54670f1"
        );
    }

    #[test]
    fn base64_vectors() {
        // RFC 4648 §10.
        for (i, o) in [
            ("", ""),
            ("f", "Zg=="),
            ("fo", "Zm8="),
            ("foo", "Zm9v"),
            ("foob", "Zm9vYg=="),
            ("fooba", "Zm9vYmE="),
            ("foobar", "Zm9vYmFy"),
        ] {
            assert_eq!(base64(i.as_bytes()), o);
        }
    }

    #[test]
    fn handshake_example() {
        // RFC 6455 §1.3.
        assert_eq!(
            accept_key("dGhlIHNhbXBsZSBub25jZQ=="),
            "s3pPLMBiTxaQ9kYGzzhZRbK+xOo="
        );
    }

    #[test]
    fn masked_fragments_reassemble() {
        let mask = [1u8, 2, 3, 4];
        let frame = |fin: bool, op: u8, p: &[u8]| {
            let mut f = vec![(u8::from(fin) << 7) | op, 0x80 | p.len() as u8];
            f.extend_from_slice(&mask);
            f.extend(p.iter().enumerate().map(|(i, b)| b ^ mask[i & 3]));
            f
        };
        let mut wire = frame(false, 1, b"hel");
        wire.extend(frame(true, 9, b"p"));
        wire.extend(frame(true, 0, b"lo"));
        let mut pings = Vec::new();
        let m = read_message(&mut wire.as_slice(), &mut pings).unwrap();
        assert_eq!(m, Message::Text("hello".into()));
        assert_eq!(pings, [b"p".to_vec()]);
    }
}
