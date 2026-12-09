//! Trezor firmware images.
//!
//! **Provenance.** The Trezor firmware is GPL-3.0, so its source (and the
//! format documentation in its repository) is off limits here (CLAUDE.md).
//! Everything below was established black-box, by reading the headers of
//! images published at `data.trezor.io` and checking each field against
//! something independent: the file length, the version in `releases.json`, and
//! the model slug in the URL. Only those fields are parsed.
//!
//! Three shapes have been seen:
//!
//! | magic | where | header | fields relied on |
//! |---|---|---|---|
//! | `TRZR` | Model One up to 1.7.x | 256 bytes | code length at +4 (file = 256 + code) |
//! | `TRZF` | Model One from 1.8 | 1024 bytes | code length +12, version +16, model tag +24 |
//! | `TRZV` | Model T and every later model | vendor header (its length at +4), then a 1024-byte `TRZF` | as `TRZF`, at the vendor header's end |
//!
//! Version bytes are `major, minor, patch, build`. The 4-byte model tag
//! (`T1B1`, `T2T1`, ...) is zero in older images; there the model is inferred
//! from the shape alone.
//!
//! **OneKey** images descend from this format and were checked the same way
//! against their GitHub release assets: the Classic 1S ships a plain `TRZF`
//! (model tag `C2B2`), the Pro an `OKTV` vendor header followed by a `TC2F`
//! firmware header, laid out as `TRZV` + `TRZF`. Their header version reads
//! `2.99.99` whatever the release, so the real version comes from the asset
//! name. The Pro's header carries no model tag where `TRZF` has one.

use super::le32;
use crate::{Error, Result};

/// Which header shape the image has.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shape {
    /// `TRZR`: the original Model One header.
    Legacy,
    /// `TRZF` with no vendor header: Model One, 1.8 onwards.
    Firmware,
    /// `TRZV` + `TRZF`: Model T and later.
    Vendor,
}

/// A recognised Trezor image.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrezorImage {
    /// The header shape.
    pub shape: Shape,
    /// The firmware header's magic: `TRZR`, `TRZF` or `TC2F` (OneKey).
    pub magic: [u8; 4],
    /// Byte offset of the code (after every header).
    pub code_offset: u32,
    /// Code length in bytes.
    pub code_len: u32,
    /// `major, minor, patch, build`, when the header carries one.
    pub version: Option<[u8; 4]>,
    /// The model tag (`T2T1`, ...), when the header carries one.
    pub model: Option<[u8; 4]>,
}

const TRZF_LEN: u32 = 1024;

/// Recognise a Trezor image. `Ok(None)` when the magic is not a Trezor one.
pub fn parse(b: &[u8]) -> Result<Option<TrezorImage>> {
    let magic = match b.get(..4) {
        Some(m) => m,
        None => return Ok(None),
    };
    let img = match magic {
        b"TRZR" => {
            let code_len = le32(b, 4).ok_or(Error::BadImage("truncated TRZR header"))?;
            let magic = *b"TRZR";
            TrezorImage {
                shape: Shape::Legacy,
                magic,
                code_offset: 256,
                code_len,
                version: None,
                model: None,
            }
        }
        b"TRZF" | b"TC2F" | b"OKTF" => trzf(b, 0, Shape::Firmware)?,
        b"TRZV" | b"OKTV" => {
            let vlen = le32(b, 4).ok_or(Error::BadImage("truncated vendor header"))?;
            match b.get(vlen as usize..vlen as usize + 4) {
                Some(b"TRZF" | b"TC2F" | b"OKTF") => {}
                _ => {
                    return Err(Error::BadImage(
                        "no firmware header after the vendor header",
                    ));
                }
            }
            trzf(b, vlen, Shape::Vendor)?
        }
        _ => return Ok(None),
    };
    let end = u64::from(img.code_offset) + u64::from(img.code_len);
    // OneKey publishes 1S images with the SE's encrypted app (`TF89`)
    // appended (3.10.x only so; 3.14.0's bare file is damaged): the header
    // bounds the MCU image, the rest is not loaded (docs/wallets/onekey.md,
    // *Classic 1S: across releases*).
    let se_app = usize::try_from(end)
        .ok()
        .and_then(|e| b.get(e..e + 4))
        .is_some_and(|m| m == b"TF89");
    if end != b.len() as u64 && !se_app {
        return Err(Error::BadImage(
            "Trezor header length does not match the file",
        ));
    }
    Ok(Some(img))
}

fn trzf(b: &[u8], at: u32, shape: Shape) -> Result<TrezorImage> {
    let a = at as usize;
    let h = b
        .get(a..a + TRZF_LEN as usize)
        .ok_or(Error::BadImage("truncated TRZF header"))?;
    let code_len = le32(h, 12).unwrap_or(0);
    let version = h[16..20].try_into().ok();
    let tag: [u8; 4] = h[24..28].try_into().unwrap_or([0; 4]);
    // Only a printable tag is one: the OneKey Pro's `TC2F` has other data there.
    let model = tag.iter().all(u8::is_ascii_alphanumeric).then_some(tag);
    let magic = h[..4].try_into().unwrap_or([0; 4]);
    Ok(TrezorImage {
        shape,
        magic,
        code_offset: at + TRZF_LEN,
        code_len,
        version,
        model,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    #[test]
    fn legacy() {
        let mut f = vec![0u8; 256 + 10];
        f[..4].copy_from_slice(b"TRZR");
        f[4] = 10;
        let i = parse(&f).unwrap().unwrap();
        assert_eq!(
            (i.shape, i.code_offset, i.code_len),
            (Shape::Legacy, 256, 10)
        );
    }

    #[test]
    fn vendor_then_firmware() {
        let mut f = vec![0u8; 0x1200 + 1024 + 32];
        f[..4].copy_from_slice(b"TRZV");
        f[4..8].copy_from_slice(&0x1200u32.to_le_bytes());
        let h = &mut f[0x1200..];
        h[..4].copy_from_slice(b"TRZF");
        h[12..16].copy_from_slice(&32u32.to_le_bytes());
        h[16..20].copy_from_slice(&[2, 13, 1, 0]);
        h[24..28].copy_from_slice(b"T2T1");
        let i = parse(&f).unwrap().unwrap();
        assert_eq!(i.shape, Shape::Vendor);
        assert_eq!(i.version, Some([2, 13, 1, 0]));
        assert_eq!(i.model, Some(*b"T2T1"));
        assert_eq!(i.magic, *b"TRZF");
        f.push(0);
        assert!(parse(&f).is_err());
    }

    #[test]
    fn not_trezor() {
        assert_eq!(parse(b"DfuSe"), Ok(None));
    }
}
