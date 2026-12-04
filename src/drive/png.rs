//! A tiny PNG writer and reader, enough for screenshots and contact sheets.
//!
//! The writer emits 8-bit RGB, non-interlaced, with the image data in
//! **stored** (uncompressed) deflate blocks (RFC 1951 §3.2.4) inside a zlib
//! stream (RFC 1950): every PNG reader accepts it, it needs no compressor, and
//! the crate stays `no_std` with no dependency. A 128×64 screen is 24 KiB; a
//! contact sheet of every Coldcard release a few MiB. rsemu's `display-png`
//! (a real compressor) is the upgrade path if size ever matters.
//!
//! The reader is the inverse, for the files the writer makes (and PPM, in the
//! CLI): it accepts 8-bit grey, RGB or RGBA, non-interlaced, every filter type,
//! but only stored deflate blocks. A PNG from another tool is refused with a
//! message saying so.
//!
//! Format: the PNG specification (W3C, 3rd edition), §5 (chunks), §7.3 and
//! §9 (filters), §10 (zlib).

use alloc::vec::Vec;

const SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', b'\r', b'\n', 0x1a, b'\n'];

/// CRC-32 as PNG uses it (ISO 3309, reflected 0xEDB88320).
fn crc32(parts: &[&[u8]]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for p in parts {
        for &b in *p {
            crc ^= u32::from(b);
            for _ in 0..8 {
                crc = (crc >> 1) ^ (0xEDB8_8320 & (crc & 1).wrapping_neg());
            }
        }
    }
    !crc
}

fn adler32(data: &[u8]) -> u32 {
    let (mut a, mut b) = (1u32, 0u32);
    for chunk in data.chunks(5552) {
        for &x in chunk {
            a += u32::from(x);
            b += a;
        }
        a %= 65521;
        b %= 65521;
    }
    (b << 16) | a
}

fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    out.extend_from_slice(&crc32(&[kind, data]).to_be_bytes());
}

/// Encode `rgba` (`width * height * 4` bytes, row-major) as an RGB PNG. Alpha
/// is dropped: a wallet screen is opaque.
pub fn encode(width: u32, height: u32, rgba: &[u8]) -> Vec<u8> {
    let (w, h) = (width as usize, height as usize);
    // Raw scanlines: filter byte 0 (None), then RGB.
    let mut raw = Vec::with_capacity(h * (1 + w * 3));
    for y in 0..h {
        raw.push(0);
        for x in 0..w {
            let i = (y * w + x) * 4;
            raw.extend_from_slice(rgba.get(i..i + 3).unwrap_or(&[0, 0, 0]));
        }
    }
    // zlib header: CM 8, CINFO 7, no dictionary, FCHECK so the pair is a
    // multiple of 31 (0x78 0x01).
    let mut z = Vec::with_capacity(raw.len() + raw.len() / 65535 * 5 + 16);
    z.extend_from_slice(&[0x78, 0x01]);
    let mut blocks = raw.chunks(65535).peekable();
    if blocks.peek().is_none() {
        z.extend_from_slice(&[1, 0, 0, 0xff, 0xff]);
    }
    while let Some(b) = blocks.next() {
        z.push(u8::from(blocks.peek().is_none()));
        let len = b.len() as u16;
        z.extend_from_slice(&len.to_le_bytes());
        z.extend_from_slice(&(!len).to_le_bytes());
        z.extend_from_slice(b);
    }
    z.extend_from_slice(&adler32(&raw).to_be_bytes());

    let mut out = Vec::with_capacity(z.len() + 64);
    out.extend_from_slice(&SIGNATURE);
    let mut ihdr = [0u8; 13];
    ihdr[0..4].copy_from_slice(&width.to_be_bytes());
    ihdr[4..8].copy_from_slice(&height.to_be_bytes());
    ihdr[8] = 8; // bit depth
    ihdr[9] = 2; // colour type: RGB
    chunk(&mut out, b"IHDR", &ihdr);
    chunk(&mut out, b"IDAT", &z);
    chunk(&mut out, b"IEND", &[]);
    out
}

/// A decoded picture: RGBA8888, row-major.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Picture {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// `width * height * 4` bytes.
    pub rgba: Vec<u8>,
}

/// Decode a PNG this module wrote (or any 8-bit grey/RGB/RGBA PNG whose
/// deflate stream uses stored blocks only).
pub fn decode(png: &[u8]) -> Result<Picture, &'static str> {
    let body = png.strip_prefix(&SIGNATURE[..]).ok_or("not a PNG file")?;
    let (mut at, mut hdr, mut z) = (0usize, None, Vec::new());
    while at + 12 <= body.len() {
        let len = u32::from_be_bytes(body[at..at + 4].try_into().unwrap()) as usize;
        let kind = &body[at + 4..at + 8];
        let data = body.get(at + 8..at + 8 + len).ok_or("truncated chunk")?;
        match kind {
            b"IHDR" if len == 13 => hdr = Some(data),
            b"IDAT" => z.extend_from_slice(data),
            b"IEND" => break,
            _ => {}
        }
        at += 12 + len;
    }
    let h = hdr.ok_or("no IHDR")?;
    let width = u32::from_be_bytes(h[0..4].try_into().unwrap());
    let height = u32::from_be_bytes(h[4..8].try_into().unwrap());
    let channels = match (h[8], h[9], h[12]) {
        (8, 0, 0) => 1,
        (8, 2, 0) => 3,
        (8, 6, 0) => 4,
        _ => return Err("only 8-bit grey, RGB or RGBA, non-interlaced PNGs are read"),
    };
    // zlib, then stored blocks only.
    let mut raw = Vec::new();
    let mut p = 2usize;
    if z.len() < 2 || z[0] & 0x0f != 8 {
        return Err("bad zlib stream");
    }
    loop {
        let head = *z.get(p).ok_or("truncated deflate stream")?;
        if head & 0b110 != 0 {
            return Err(
                "compressed PNG: only wltemu's own (stored) PNGs are read; save frames with `png` in a scenario",
            );
        }
        let len = u16::from_le_bytes(z.get(p + 1..p + 3).ok_or("truncated")?.try_into().unwrap());
        let data = z
            .get(p + 5..p + 5 + usize::from(len))
            .ok_or("truncated stored block")?;
        raw.extend_from_slice(data);
        p += 5 + usize::from(len);
        if head & 1 != 0 {
            break;
        }
    }
    let (w, hgt) = (width as usize, height as usize);
    let stride = w * channels;
    if raw.len() < hgt * (stride + 1) {
        return Err("image data too short");
    }
    let mut prev = alloc::vec![0u8; stride];
    let mut rgba = Vec::with_capacity(w * hgt * 4);
    for y in 0..hgt {
        let line = &raw[y * (stride + 1)..(y + 1) * (stride + 1)];
        let (ft, src) = (line[0], &line[1..]);
        let mut cur = alloc::vec![0u8; stride];
        for i in 0..stride {
            let a = if i >= channels { cur[i - channels] } else { 0 };
            let b = prev[i];
            let c = if i >= channels { prev[i - channels] } else { 0 };
            let pred = match ft {
                0 => 0,
                1 => a,
                2 => b,
                3 => ((u16::from(a) + u16::from(b)) / 2) as u8,
                4 => {
                    let pa = (i16::from(b) - i16::from(c)).abs();
                    let pb = (i16::from(a) - i16::from(c)).abs();
                    let pc = (i16::from(a) + i16::from(b) - 2 * i16::from(c)).abs();
                    if pa <= pb && pa <= pc {
                        a
                    } else if pb <= pc {
                        b
                    } else {
                        c
                    }
                }
                _ => return Err("bad filter type"),
            };
            cur[i] = src[i].wrapping_add(pred);
        }
        for px in cur.chunks(channels) {
            match channels {
                1 => rgba.extend_from_slice(&[px[0], px[0], px[0], 255]),
                3 => rgba.extend_from_slice(&[px[0], px[1], px[2], 255]),
                _ => rgba.extend_from_slice(px),
            }
        }
        prev = cur;
    }
    Ok(Picture {
        width,
        height,
        rgba,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip() {
        let (w, h) = (300u32, 250u32); // > 65535 raw bytes: several blocks
        let rgba: Vec<u8> = (0..w * h)
            .flat_map(|i| [(i % 251) as u8, (i % 13) as u8, (i / 300) as u8, 255])
            .collect();
        let png = encode(w, h, &rgba);
        assert_eq!(&png[..8], &SIGNATURE);
        let p = decode(&png).unwrap();
        assert_eq!((p.width, p.height), (w, h));
        assert_eq!(p.rgba, rgba);
    }

    #[test]
    fn known_crc() {
        // The CRC of an empty IEND chunk is fixed by the spec: AE 42 60 82.
        assert_eq!(crc32(&[b"IEND"]), 0xAE42_6082);
        assert_eq!(adler32(b"Wikipedia"), 0x11E6_0398);
    }
}
