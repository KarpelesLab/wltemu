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

use crate::{Error, Result};

pub use super::zip::{MAGIC, Member, Zip};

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
    use super::super::zip::crc32;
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
