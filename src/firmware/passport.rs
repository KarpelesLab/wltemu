//! Foundation Passport firmware images (`v<version>-founders-passport.bin`,
//! `v<version>-passport.bin`).
//!
//! Established black-box from the published images (v2.3.5, v2.4.0;
//! 2026-12-06). The firmware's source is not read (CLAUDE.md: it derives from
//! Coldcard's and is partly GPL).
//!
//! ```text
//!   0x000  4   magic "SSAP" ("PASS" read as a little-endian u32)
//!   0x004  4   build time, Unix seconds, little-endian
//!   0x008  14  build date, ASCII, NUL-padded ("Feb 09, 2026")
//!   0x016  8   version, ASCII, NUL-padded ("2.4.0")
//!   0x01E  4   length of the code that follows the header, little-endian
//!   0x022  ... signatures and key indices (not interpreted here)
//!   0x800      the code: a Cortex-M vector table, linked at 0x08020800
//! ```
//!
//! The length field equals the file length less the 2 KiB header in every
//! image looked at. The link address: of the words in the code that point
//! into it, 3177 land on the start of a NUL-preceded string with the vector
//! table at `0x08020800`, against at most 463 for any other base tried (so
//! the header itself sits at `0x08020000`, sector 1 of bank 1, with the
//! bootloader's 128 KiB sector 0 below it).

use alloc::string::String;

use super::le32;
use crate::{Error, Result};

/// The header magic.
pub const MAGIC: &[u8; 4] = b"SSAP";
/// The header's length: the code starts here.
pub const HEADER_LEN: usize = 0x800;
/// Where the header is programmed; the vector table follows it at
/// `+HEADER_LEN`.
pub const BASE: u32 = 0x0802_0000;

/// A parsed image header.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PassportImage {
    /// Build time, Unix seconds.
    pub timestamp: u32,
    /// Build date as printed (`Feb 09, 2026`).
    pub date: String,
    /// Version (`2.4.0`).
    pub version: String,
    /// Length of the code after the header.
    pub code_len: u32,
}

fn text(b: &[u8]) -> String {
    let end = b.iter().position(|&c| c == 0).unwrap_or(b.len());
    String::from_utf8_lossy(&b[..end]).into_owned()
}

/// Parse `bytes` as a Passport image. `Ok(None)` when the magic is not
/// there.
pub fn parse(bytes: &[u8]) -> Result<Option<PassportImage>> {
    if !bytes.starts_with(MAGIC) {
        return Ok(None);
    }
    if bytes.len() <= HEADER_LEN {
        return Err(Error::BadImage("Passport image shorter than its header"));
    }
    let code_len = le32(bytes, 0x1e).ok_or(Error::BadImage("Passport header"))?;
    if code_len as usize != bytes.len() - HEADER_LEN {
        return Err(Error::BadImage(
            "Passport image length does not match its header",
        ));
    }
    Ok(Some(PassportImage {
        timestamp: le32(bytes, 4).ok_or(Error::BadImage("Passport header"))?,
        date: text(&bytes[0x08..0x16]),
        version: text(&bytes[0x16..0x1e]),
        code_len,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn header() {
        let mut b = alloc::vec![0u8; HEADER_LEN + 8];
        b[..4].copy_from_slice(MAGIC);
        b[4..8].copy_from_slice(&0x698a_480eu32.to_le_bytes());
        b[8..20].copy_from_slice(b"Feb 09, 2026");
        b[0x16..0x1b].copy_from_slice(b"2.4.0");
        b[0x1e..0x22].copy_from_slice(&8u32.to_le_bytes());
        let p = parse(&b).unwrap().unwrap();
        assert_eq!(p.version, "2.4.0");
        assert_eq!(p.date, "Feb 09, 2026");
        assert_eq!(p.code_len, 8);
        b.push(0);
        assert!(parse(&b).is_err());
        assert!(parse(b"PK\x03\x04").unwrap().is_none());
    }
}
