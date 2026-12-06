//! Krux releases: the release zip, the `kboot.kfpkg` inside it, and the
//! flash a K210 board boots from.
//!
//! Krux (`selfcustody/krux`, MIT/Apache-2.0) publishes one zip per release,
//! `krux-v<version>.zip`, holding a directory per board (`maixpy_m5stickv/`,
//! `maixpy_amigo/`, ...). Each has `firmware.bin`, the MaixPy application
//! with Krux frozen in, and `kboot.kfpkg`, the package `ktool` (Krux's
//! flasher, a kflash.py derivative) writes to a device: itself a zip with a
//! `flash-list.json` naming each file's flash address and whether the
//! flasher wraps it (`sha256Prefix`):
//!
//! ```text
//!   0x00000  bootloader_lo.bin   wrapped   the boot ROM loads this (Kboot stage 1)
//!   0x01000  bootloader_hi.bin   wrapped   Kboot stage 2
//!   0x04000  config.bin          raw       Kboot's table of applications
//!   0x05000  config.bin          raw       (its backup copy)
//!   0x80000  firmware.bin        wrapped   the application Kboot starts
//! ```
//!
//! "Wrapped" is kflash.py's image format, the one the K210 boot ROM reads at
//! flash address 0 (rsemu's `k210.boot`): an AES flag byte (0, plain), the
//! length as a little-endian u32, the bytes, and a SHA-256 over all of that.
//! Established from the v24.11.1 and v26.11.0 release files (2026-12-06);
//! kflash.py (MIT) documents the wrapper.
//!
//! So a board here programs the whole 16 MiB NOR the way `ktool` would and
//! boots through the boot ROM and Kboot, the real chain. The rest of the
//! flash is erased (0xFF): MaixPy formats its filesystem on first boot, as
//! it does on a freshly flashed device.

use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;

use crate::firmware::{le16, le32};
use crate::{Error, Result};

/// The largest member we inflate: a kfpkg is about 1 MiB, a board's
/// `firmware.bin` about 2 MiB.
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
            8 => {
                compcol::vec::decompress_to_vec_capped::<compcol::deflate::Deflate>(raw, MEMBER_MAX)
                    .map_err(|_| Error::BadImage("zip: bad deflate stream"))?
            }
            _ => return Err(Error::BadImage("zip: unsupported compression method")),
        };
        if out.len() != m.size as usize || crc32(&out) != m.crc {
            return Err(Error::BadImage("zip: member fails its CRC"));
        }
        Ok(out)
    }
}

fn crc32(data: &[u8]) -> u32 {
    !crate::firmware::crc32_dfu(data)
}

/// What a Krux file is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Kind {
    /// The release zip: one `maixpy_<board>/` directory per board.
    Release {
        /// The release's top directory (`krux-v24.11.1`), whose suffix is the
        /// version.
        root: String,
        /// The boards it carries (`m5stickv`, `amigo`, ...).
        boards: Vec<String>,
    },
    /// One board's `kboot.kfpkg`.
    Kfpkg,
}

/// A Krux release zip or kfpkg, as [`crate::firmware::identify`] found it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KruxImage {
    /// Which of the two.
    pub kind: Kind,
    /// Its directory.
    pub zip: Zip,
}

impl KruxImage {
    /// The version a release zip names (`24.11.1`).
    pub fn version(&self) -> Option<&str> {
        match &self.kind {
            Kind::Release { root, .. } => root.strip_prefix("krux-v"),
            Kind::Kfpkg => None,
        }
    }
}

/// Recognise a zip as a Krux release or a kfpkg. `Ok(None)` for any other
/// zip.
pub fn parse(bytes: &[u8]) -> Result<Option<KruxImage>> {
    if !bytes.starts_with(MAGIC) {
        return Ok(None);
    }
    let zip = Zip::parse(bytes)?;
    if zip.find("flash-list.json").is_some() {
        return Ok(Some(KruxImage {
            kind: Kind::Kfpkg,
            zip,
        }));
    }
    let mut root = None;
    let mut boards = Vec::new();
    for m in &zip.members {
        let mut parts = m.name.split('/');
        let (Some(top), Some(dir), Some("kboot.kfpkg")) =
            (parts.next(), parts.next(), parts.next())
        else {
            continue;
        };
        if let Some(b) = dir.strip_prefix("maixpy_") {
            root.get_or_insert_with(|| String::from(top));
            boards.push(String::from(b));
        }
    }
    Ok(root.map(|root| KruxImage {
        kind: Kind::Release { root, boards },
        zip,
    }))
}

/// The `kboot.kfpkg` for `board` (`m5stickv`): the file itself when `img` is
/// one, else the member of the release zip.
pub fn kfpkg(img: &KruxImage, bytes: &[u8], board: &str) -> Result<Vec<u8>> {
    match &img.kind {
        Kind::Kfpkg => Ok(bytes.to_vec()),
        Kind::Release { root, .. } => {
            let name = alloc::format!("{root}/maixpy_{board}/kboot.kfpkg");
            let m = img.zip.find(&name).ok_or(Error::WrongModel)?;
            img.zip.read(bytes, m)
        }
    }
}

/// The application a kfpkg installs: the file it programs at the highest
/// address (`firmware.bin`, at `0x80000`, behind Kboot), unwrapped.
pub fn application(kfpkg: &[u8]) -> Result<Vec<u8>> {
    let zip = Zip::parse(kfpkg)?;
    let list = zip
        .find("flash-list.json")
        .ok_or(Error::BadImage("kfpkg: no flash-list.json"))?;
    let list = zip.read(kfpkg, list)?;
    let list =
        crate::json::parse(&list).map_err(|_| Error::BadImage("kfpkg: bad flash-list.json"))?;
    let top = list
        .get("files")
        .arr()
        .iter()
        .filter_map(|f| Some((f.get("address").num()? as u64, f.get("bin").str()?)))
        .max_by_key(|&(a, _)| a)
        .ok_or(Error::BadImage("kfpkg: flash-list.json lists no files"))?;
    let m = zip.find(top.1).ok_or(Error::BadImage(
        "kfpkg: flash-list.json names a missing file",
    ))?;
    zip.read(kfpkg, m)
}

/// kflash.py's wrapper: AES flag 0, length, the bytes, SHA-256 of all that.
pub fn wrap(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len() + 37);
    out.push(0);
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out.extend_from_slice(data);
    let digest = purecrypto::hash::sha256(&out);
    out.extend_from_slice(&digest);
    out
}

/// The NOR flash (`size` bytes, erased to 0xFF) a kfpkg programs.
pub fn flash(kfpkg: &[u8], size: usize) -> Result<Vec<u8>> {
    let zip = Zip::parse(kfpkg)?;
    let list = zip
        .find("flash-list.json")
        .ok_or(Error::BadImage("kfpkg: no flash-list.json"))?;
    let list = zip.read(kfpkg, list)?;
    let list =
        crate::json::parse(&list).map_err(|_| Error::BadImage("kfpkg: bad flash-list.json"))?;
    let mut flash = vec![0xFFu8; size];
    let files = list.get("files").arr();
    if files.is_empty() {
        return Err(Error::BadImage("kfpkg: flash-list.json lists no files"));
    }
    for f in files {
        let addr = f
            .get("address")
            .num()
            .ok_or(Error::BadImage("kfpkg: a file has no address"))? as usize;
        let name = f
            .get("bin")
            .str()
            .ok_or(Error::BadImage("kfpkg: a file has no name"))?;
        let m = zip.find(name).ok_or(Error::BadImage(
            "kfpkg: flash-list.json names a missing file",
        ))?;
        let mut data = zip.read(kfpkg, m)?;
        if f.get("sha256Prefix").truthy() {
            data = wrap(&data);
        }
        flash
            .get_mut(addr..addr + data.len())
            .ok_or(Error::BadImage("kfpkg: a file does not fit the flash"))?
            .copy_from_slice(&data);
    }
    Ok(flash)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A stored-only zip of `files`, as a test fixture.
    pub(crate) fn zip(files: &[(&str, &[u8])]) -> Vec<u8> {
        let mut out = Vec::new();
        let mut dir = Vec::new();
        for (name, data) in files {
            let at = out.len() as u32;
            let crc = crc32(data);
            let mut hdr = Vec::new();
            hdr.extend_from_slice(MAGIC);
            hdr.extend_from_slice(&[20, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
            hdr.extend_from_slice(&crc.to_le_bytes());
            hdr.extend_from_slice(&(data.len() as u32).to_le_bytes());
            hdr.extend_from_slice(&(data.len() as u32).to_le_bytes());
            hdr.extend_from_slice(&(name.len() as u16).to_le_bytes());
            hdr.extend_from_slice(&[0, 0]);
            hdr.extend_from_slice(name.as_bytes());
            out.extend_from_slice(&hdr);
            out.extend_from_slice(data);
            dir.extend_from_slice(b"PK\x01\x02");
            dir.extend_from_slice(&[20, 0, 20, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
            dir.extend_from_slice(&crc.to_le_bytes());
            dir.extend_from_slice(&(data.len() as u32).to_le_bytes());
            dir.extend_from_slice(&(data.len() as u32).to_le_bytes());
            dir.extend_from_slice(&(name.len() as u16).to_le_bytes());
            dir.extend_from_slice(&[0; 12]);
            dir.extend_from_slice(&at.to_le_bytes());
            dir.extend_from_slice(name.as_bytes());
        }
        let cd = out.len() as u32;
        out.extend_from_slice(&dir);
        out.extend_from_slice(b"PK\x05\x06\0\0\0\0");
        out.extend_from_slice(&(files.len() as u16).to_le_bytes());
        out.extend_from_slice(&(files.len() as u16).to_le_bytes());
        out.extend_from_slice(&(dir.len() as u32).to_le_bytes());
        out.extend_from_slice(&cd.to_le_bytes());
        out.extend_from_slice(&[0, 0]);
        out
    }

    #[test]
    fn kfpkg_to_flash() {
        let list = br#"{"version":"0.1.1","files":[
            {"address":0,"bin":"lo.bin","sha256Prefix":true},
            {"address":48,"bin":"cfg.bin","sha256Prefix":false}]}"#;
        let pkg = zip(&[
            ("flash-list.json", list),
            ("lo.bin", b"\x6f\x00"),
            ("cfg.bin", b"ZZ"),
        ]);
        let img = parse(&pkg).unwrap().unwrap();
        assert_eq!(img.kind, Kind::Kfpkg);
        let f = flash(&pkg, 64).unwrap();
        assert_eq!(&f[..7], &[0, 2, 0, 0, 0, 0x6f, 0]);
        assert_eq!(&f[7..39], &purecrypto::hash::sha256(&f[..7])[..]);
        assert_eq!(&f[39..41], &[0xFF, 0xFF]);
        // The config is not wrapped, and goes where it is told.
        assert_eq!(&f[48..50], b"ZZ");
        // The application is the file at the highest address, unwrapped.
        assert_eq!(application(&pkg).unwrap(), b"ZZ");
    }

    #[test]
    fn release_zip() {
        let pkg = zip(&[("flash-list.json", b"{\"files\":[]}")]);
        let rel = zip(&[
            ("krux-v1.2.3/maixpy_m5stickv/kboot.kfpkg", &pkg),
            ("krux-v1.2.3/maixpy_m5stickv/firmware.bin", b"x"),
            ("krux-v1.2.3/maixpy_amigo/kboot.kfpkg", &pkg),
        ]);
        let img = parse(&rel).unwrap().unwrap();
        assert_eq!(img.version(), Some("1.2.3"));
        assert_eq!(
            img.kind,
            Kind::Release {
                root: "krux-v1.2.3".into(),
                boards: alloc::vec!["m5stickv".into(), "amigo".into()]
            }
        );
        assert_eq!(kfpkg(&img, &rel, "amigo").unwrap(), pkg);
        assert_eq!(kfpkg(&img, &rel, "dock"), Err(Error::WrongModel));
        assert!(parse(&zip(&[("a.txt", b"")])).unwrap().is_none());
    }
}
