//! DfuSe containers — ST UM0391, "DfuSe File Format Specification".
//!
//! Layout (all little-endian):
//!
//! - prefix, 11 bytes: `"DfuSe"`, version (`0x01`), total size excluding the
//!   suffix (u32), number of targets (u8);
//! - per target, a 274-byte prefix: `"Target"`, alternate setting (u8),
//!   `bTargetNamed` (u32), name (255 bytes, NUL padded), size of the target's
//!   elements (u32), number of elements (u32); then the elements, each an
//!   address (u32), a size (u32) and that many bytes;
//! - the 16-byte DFU suffix of USB DFU 1.1: `bcdDevice`, `idProduct`,
//!   `idVendor`, `bcdDFU` (`0x011A` for DfuSe), `"UFD"`, `bLength` (16), and
//!   `dwCRC` over everything before it.
//!
//! A Coldcard release carries two elements in one target: the application at
//! the firmware base and the factory bootloader at `0x08000000`
//! (../coldcard/coldcard-emu/README.md has the table).

use alloc::string::String;
use alloc::vec::Vec;

use super::{crc32_dfu, le16, le32};
use crate::{Error, Result};

/// The prefix magic.
pub const MAGIC: &[u8] = b"DfuSe";

/// One contiguous block to program at `address`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Element {
    /// Target address in the device's memory map.
    pub address: u32,
    /// The bytes.
    pub data: Vec<u8>,
}

/// One alternate setting's worth of elements.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    /// DFU alternate setting.
    pub alt: u8,
    /// Target name, if the file names it.
    pub name: Option<String>,
    /// Elements in file order.
    pub elements: Vec<Element>,
}

/// A parsed DfuSe file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DfuSe {
    /// Targets in file order.
    pub targets: Vec<Target>,
    /// `idVendor` from the suffix.
    pub vid: u16,
    /// `idProduct` from the suffix.
    pub pid: u16,
    /// `bcdDevice` from the suffix.
    pub bcd_device: u16,
}

impl DfuSe {
    /// Every element of every target.
    pub fn elements(&self) -> impl Iterator<Item = &Element> {
        self.targets.iter().flat_map(|t| t.elements.iter())
    }
}

/// Parse and CRC-check a DfuSe file.
pub fn parse(b: &[u8]) -> Result<DfuSe> {
    const PREFIX: usize = 11;
    const SUFFIX: usize = 16;
    const TARGET: usize = 274;

    if b.len() < PREFIX + SUFFIX || !b.starts_with(MAGIC) {
        return Err(Error::BadImage("not a DfuSe file"));
    }
    if b[5] != 1 {
        return Err(Error::BadImage("unsupported DfuSe version"));
    }
    let image_size = le32(b, 6).ok_or(Error::BadImage("truncated prefix"))? as usize;
    if image_size != b.len() - SUFFIX {
        return Err(Error::BadImage("DfuSe size does not match the file"));
    }

    let s = &b[b.len() - SUFFIX..];
    if &s[8..11] != b"UFD" || s[11] != 16 {
        return Err(Error::BadImage("bad DFU suffix"));
    }
    if le16(s, 6) != Some(0x011A) {
        return Err(Error::BadImage(
            "DFU suffix is not DfuSe (bcdDFU != 0x011A)",
        ));
    }
    if le32(s, 12) != Some(crc32_dfu(&b[..b.len() - 4])) {
        return Err(Error::BadImage("DFU suffix CRC mismatch"));
    }
    let bcd_device = le16(s, 0).unwrap_or(0);
    let pid = le16(s, 2).unwrap_or(0);
    let vid = le16(s, 4).unwrap_or(0);

    let body = &b[..image_size];
    let mut at = PREFIX;
    let mut targets = Vec::with_capacity(usize::from(b[10]));
    for _ in 0..b[10] {
        let t = body
            .get(at..at + TARGET)
            .ok_or(Error::BadImage("truncated target prefix"))?;
        if &t[..6] != b"Target" {
            return Err(Error::BadImage("bad target signature"));
        }
        let alt = t[6];
        let named = le32(t, 7).unwrap_or(0) != 0;
        let name = named.then(|| {
            let raw = &t[11..266];
            let end = raw.iter().position(|&c| c == 0).unwrap_or(raw.len());
            String::from_utf8_lossy(&raw[..end]).into_owned()
        });
        let size = le32(t, 266).unwrap_or(0) as usize;
        let count = le32(t, 270).unwrap_or(0);
        at += TARGET;
        let end = at.checked_add(size).filter(|&e| e <= body.len());
        let end = end.ok_or(Error::BadImage("target overruns the file"))?;

        let mut elements = Vec::new();
        for _ in 0..count {
            let address = le32(body, at).ok_or(Error::BadImage("truncated element"))?;
            let len = le32(body, at + 4).ok_or(Error::BadImage("truncated element"))? as usize;
            let data = body
                .get(at + 8..at + 8 + len)
                .filter(|_| at + 8 + len <= end)
                .ok_or(Error::BadImage("element overruns its target"))?;
            elements.push(Element {
                address,
                data: data.to_vec(),
            });
            at += 8 + len;
        }
        if at != end {
            return Err(Error::BadImage("target size does not match its elements"));
        }
        targets.push(Target {
            alt,
            name,
            elements,
        });
    }
    if at != body.len() {
        return Err(Error::BadImage("trailing bytes after the last target"));
    }
    Ok(DfuSe {
        targets,
        vid,
        pid,
        bcd_device,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Build a DfuSe file the way UM0391 describes it.
    fn build(elements: &[(u32, &[u8])]) -> Vec<u8> {
        let mut el = Vec::new();
        for (a, d) in elements {
            el.extend_from_slice(&a.to_le_bytes());
            el.extend_from_slice(&(d.len() as u32).to_le_bytes());
            el.extend_from_slice(d);
        }
        let mut t = Vec::from(&b"Target"[..]);
        t.push(0);
        t.extend_from_slice(&1u32.to_le_bytes());
        let mut name = [0u8; 255];
        name[..3].copy_from_slice(b"ST.");
        t.extend_from_slice(&name);
        t.extend_from_slice(&(el.len() as u32).to_le_bytes());
        t.extend_from_slice(&(elements.len() as u32).to_le_bytes());
        t.extend_from_slice(&el);

        let mut f = Vec::from(&b"DfuSe\x01"[..]);
        f.extend_from_slice(&((11 + t.len()) as u32).to_le_bytes());
        f.push(1);
        f.extend_from_slice(&t);
        f.extend_from_slice(&[0x00, 0x00, 0x11, 0xdf, 0x83, 0x04, 0x1a, 0x01]);
        f.extend_from_slice(b"UFD\x10");
        let crc = crc32_dfu(&f);
        f.extend_from_slice(&crc.to_le_bytes());
        f
    }

    #[test]
    fn round_trip() {
        let f = build(&[(0x0800_8000, &[1, 2, 3, 4]), (0x0800_0000, &[9; 7])]);
        let d = parse(&f).unwrap();
        assert_eq!((d.vid, d.pid), (0x0483, 0xdf11));
        assert_eq!(d.targets[0].name.as_deref(), Some("ST."));
        let e: Vec<_> = d.elements().map(|e| (e.address, e.data.len())).collect();
        assert_eq!(e, [(0x0800_8000, 4), (0x0800_0000, 7)]);
    }

    #[test]
    fn rejects_bad_crc_and_truncation() {
        let mut f = build(&[(0x0800_0000, &[0xAA; 16])]);
        let last = f.len() - 1;
        f[last] ^= 1;
        assert_eq!(parse(&f), Err(Error::BadImage("DFU suffix CRC mismatch")));
        let f = build(&[(0x0800_0000, &[0xAA; 16])]);
        assert!(parse(&f[..f.len() - 20]).is_err());
    }
}
