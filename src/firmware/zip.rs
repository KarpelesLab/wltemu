//! Zip archives: enough of the format to find a member and inflate it.
//!
//! Shared by the Krux releases (`krux-v<version>.zip` and the `kboot.kfpkg`
//! inside it, `super::krux`) and the OneKey Touch's resource packages
//! (`res-<version>.zip`, `crate::wallet::onekey`). From PKWARE's
//! APPNOTE.TXT (sections 4.3.7, 4.3.12, 4.3.16): the end-of-central-directory
//! record, the central directory entries and the local file headers.

use alloc::string::String;
use alloc::vec::Vec;

use crate::firmware::{le16, le32};
use crate::{Error, Result};

/// The largest member [`Zip::read`] inflates: a kfpkg is about 1 MiB, a
/// board's `firmware.bin` about 2 MiB. [`Zip::read_capped`] takes its own.
const MEMBER_MAX: u64 = 16 << 20;

/// A zip archive's central directory: enough to find and inflate a member.
/// Stored and deflated members only (what Krux's release and kfpkg files
/// use); no zip64, no encryption.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Zip {
    /// Every member, in directory order.
    pub members: Vec<Member>,
}

/// One file in a [`Zip`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Member {
    /// Its path in the archive.
    pub name: String,
    /// 0 stored, 8 deflated.
    pub method: u16,
    /// Bytes in the archive.
    pub compressed: u32,
    /// Bytes once inflated.
    pub size: u32,
    /// CRC-32 of the inflated bytes.
    pub crc: u32,
    /// Offset of its local header.
    pub local: u32,
}

/// The zip local-file-header magic, `PK\x03\x04`.
pub const MAGIC: &[u8; 4] = b"PK\x03\x04";

impl Zip {
    /// Read the central directory of `bytes`.
    pub fn parse(bytes: &[u8]) -> Result<Zip> {
        if !bytes.starts_with(MAGIC) {
            return Err(Error::BadImage("not a zip archive"));
        }
        // The end-of-central-directory record: 22 bytes plus a comment of at
        // most 64 KiB, at the end.
        let lo = bytes.len().saturating_sub(22 + 0xFFFF);
        let eocd = (lo..bytes.len().saturating_sub(21))
            .rev()
            .find(|&i| bytes[i..].starts_with(b"PK\x05\x06"))
            .ok_or(Error::BadImage("zip: no end of central directory"))?;
        let count = le16(bytes, eocd + 10).ok_or(Error::BadImage("zip: short"))?;
        let mut at = le32(bytes, eocd + 16).ok_or(Error::BadImage("zip: short"))? as usize;
        let mut members = Vec::with_capacity(usize::from(count));
        for _ in 0..count {
            let field = |off: usize| le32(bytes, at + off).ok_or(Error::BadImage("zip: short"));
            let half = |off: usize| le16(bytes, at + off).ok_or(Error::BadImage("zip: short"));
            if !bytes
                .get(at..)
                .is_some_and(|b| b.starts_with(b"PK\x01\x02"))
            {
                return Err(Error::BadImage("zip: bad central directory entry"));
            }
            let method = half(10)?;
            let crc = field(16)?;
            let compressed = field(20)?;
            let size = field(24)?;
            let nlen = usize::from(half(28)?);
            let elen = usize::from(half(30)?);
            let clen = usize::from(half(32)?);
            let local = field(42)?;
            let name = bytes
                .get(at + 46..at + 46 + nlen)
                .ok_or(Error::BadImage("zip: short"))?;
            members.push(Member {
                name: String::from_utf8_lossy(name).into_owned(),
                method,
                compressed,
                size,
                crc,
                local,
            });
            at += 46 + nlen + elen + clen;
        }
        Ok(Zip { members })
    }

    /// The member called `name`.
    pub fn find(&self, name: &str) -> Option<&Member> {
        self.members.iter().find(|m| m.name == name)
    }

    /// The inflated bytes of `m`, CRC-checked.
    pub fn read(&self, bytes: &[u8], m: &Member) -> Result<Vec<u8>> {
        self.read_capped(bytes, m, MEMBER_MAX)
    }

    /// [`Zip::read`], for a member of up to `cap` bytes inflated.
    pub fn read_capped(&self, bytes: &[u8], m: &Member, cap: u64) -> Result<Vec<u8>> {
        let at = m.local as usize;
        if !bytes.get(at..).is_some_and(|b| b.starts_with(MAGIC)) {
            return Err(Error::BadImage("zip: bad local header"));
        }
        let nlen = usize::from(le16(bytes, at + 26).ok_or(Error::BadImage("zip: short"))?);
        let elen = usize::from(le16(bytes, at + 28).ok_or(Error::BadImage("zip: short"))?);
        let start = at + 30 + nlen + elen;
        let raw = bytes
            .get(start..start + m.compressed as usize)
            .ok_or(Error::BadImage("zip: member runs past the end"))?;
        let out = match m.method {
            0 => raw.to_vec(),
            8 => compcol::vec::decompress_to_vec_capped::<compcol::deflate::Deflate>(raw, cap)
                .map_err(|_| Error::BadImage("zip: bad deflate stream"))?,
            _ => return Err(Error::BadImage("zip: unsupported compression method")),
        };
        if out.len() != m.size as usize || crc32(&out) != m.crc {
            return Err(Error::BadImage("zip: member fails its CRC"));
        }
        Ok(out)
    }
}

pub(crate) fn crc32(data: &[u8]) -> u32 {
    !crate::firmware::crc32_dfu(data)
}
