//! FAT card images: the files on a microSD card a scenario inserts.
//!
//! A host puts a card in a wallet with [`crate::wallet::Wallet::insert_card`]
//! and takes it back with [`crate::wallet::Wallet::card`] or
//! [`eject_card`](crate::wallet::Wallet::eject_card), as whole images. What a
//! scenario wants to say is "put `unsigned.psbt` on a fresh card" and "take
//! `*-signed.psbt` off it": these helpers turn one into the other.
//!
//! The filesystem driver is fstool's allocator-free FAT12/16/32 driver
//! (`fstool::fs::fat::Volume`, first-party, with long names); this module
//! is a thin layer that gives it an image in memory as its sector device,
//! lays a card out the way an SD card is shipped, and works by path.
//!
//! **A fresh card** ([`format`]) is laid out as the SD Association's
//! formatter lays out a card (Physical Layer Simplified Specification,
//! Part 2 File System Specification, as summarised by CatCard's
//! `catcard-sd/src/format.rs`): an MBR with one primary partition, starting
//! 1 MiB in on a card of 16 MiB or more, and a FAT volume in it. Every value
//! that would differ between two real cards (volume serial, timestamps) is
//! fixed here, so the same call always makes the same bytes and a scenario
//! replays bit-identically.
//!
//! Images that come from elsewhere (a real card's dump, a firmware's own
//! format) are mounted as they are: a whole-device volume, an MBR or a GPT
//! (`Volume::mount_auto`).

use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec;
use alloc::vec::Vec;

use fstool::fs::fat::{Error as FatError, FatKind, FormatOpts, Timestamp, Volume};

/// Bytes per sector, as on every SD card.
pub const SECTOR: usize = 512;
/// The size [`format`] is usually asked for: what the Coldcard boards'
/// card holds (`machines/coldcard-*.board`).
pub const DEFAULT_CARD: usize = 32 << 20;
/// Where the partition starts on a card of 16 MiB or more (1 MiB in, the
/// alignment modern formatters use); smaller cards start at sector 63.
const ALIGNED_START: u64 = 2048;
/// The volume serial number of every card [`format`] makes: "WEMU". A real
/// formatter derives one from the clock; a replayable run cannot.
const VOLUME_ID: u32 = 0x5745_4d55;
/// What files written here are stamped with: a fixed instant, for the same
/// reason.
fn stamp() -> Timestamp {
    Timestamp::from_ymd_hms(2024, 1, 1, 0, 0, 0)
}

/// What went wrong on an image.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FatErr(pub String);

impl core::fmt::Display for FatErr {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(&self.0)
    }
}

/// The image is not a whole number of sectors, or a request ran off it.
/// fstool checks every request against the geometry, so this only reports
/// an image that is shorter than its own volume says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OffImage;

impl core::fmt::Display for OffImage {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("past the end of the image")
    }
}

/// An image in memory as fstool's sector device. Read-only images refuse
/// writes, which mounting and reading never make.
enum Mem<'a> {
    Ro(&'a [u8]),
    Rw(&'a mut [u8]),
}

impl Mem<'_> {
    fn bytes(&self) -> &[u8] {
        match self {
            Mem::Ro(b) => b,
            Mem::Rw(b) => b,
        }
    }
}

impl fstool::device::SectorDriver for Mem<'_> {
    type Error = OffImage;

    fn sector_size(&self) -> u32 {
        SECTOR as u32
    }

    fn sector_count(&self) -> u64 {
        (self.bytes().len() / SECTOR) as u64
    }

    fn read_sectors(&mut self, lba: u64, buf: &mut [u8]) -> Result<(), OffImage> {
        let at = usize::try_from(lba).map_err(|_| OffImage)? * SECTOR;
        let src = self.bytes().get(at..at + buf.len()).ok_or(OffImage)?;
        buf.copy_from_slice(src);
        Ok(())
    }

    fn write_sectors(&mut self, lba: u64, buf: &[u8]) -> Result<(), OffImage> {
        let at = usize::try_from(lba).map_err(|_| OffImage)? * SECTOR;
        match self {
            Mem::Ro(_) => Err(OffImage),
            Mem::Rw(b) => {
                b.get_mut(at..at + buf.len())
                    .ok_or(OffImage)?
                    .copy_from_slice(buf);
                Ok(())
            }
        }
    }
}

fn err(e: FatError<OffImage>) -> FatErr {
    FatErr(match e {
        FatError::NotFat => "no FAT volume on the image".to_string(),
        FatError::NotFound => "no such file".to_string(),
        e => format!("{e}"),
    })
}

/// fstool wants absolute paths; a scenario writes `unsigned.psbt`.
fn abs(path: &str) -> String {
    if path.starts_with('/') {
        path.to_string()
    } else {
        format!("/{path}")
    }
}

fn mount<'a>(dev: Mem<'a>) -> Result<Volume<Mem<'a>, SECTOR>, FatErr> {
    let mut v = Volume::mount_auto(dev).map_err(err)?;
    v.set_time(stamp());
    Ok(v)
}

/// A blank card of `bytes` (rounded down to whole sectors): an MBR with one
/// partition over the rest of the card, FAT-formatted, labelled `label` (up
/// to 11 characters, upper-cased; empty for none). fstool picks FAT12, 16
/// or 32 from the size; the partition type byte says which.
pub fn format(bytes: usize, label: &str) -> Result<Vec<u8>, FatErr> {
    let sectors = (bytes / SECTOR) as u64;
    let start = if sectors >= 32768 { ALIGNED_START } else { 63 };
    if sectors <= start + 64 {
        return Err(FatErr(format!("{bytes} bytes is too small for a card")));
    }
    let mut img = vec![0u8; sectors as usize * SECTOR];
    let part = sectors - start;
    let mut opts = FormatOpts::default();
    opts.volume_id = VOLUME_ID;
    opts.time = stamp();
    if !label.is_empty() {
        let mut l = *b"           ";
        for (d, s) in l.iter_mut().zip(label.bytes().filter(u8::is_ascii_graphic)) {
            *d = s.to_ascii_uppercase();
        }
        opts.label = l;
    }
    let kind = Volume::<Mem<'_>, SECTOR>::format_at(Mem::Rw(&mut img), start, part, &opts)
        .map_err(err)?
        .kind();
    // The MBR: one primary partition, LBA addressed, with the type byte the
    // filesystem's kind and size call for (0x01 FAT12, 0x04 FAT16 under
    // 32 MiB, 0x06 FAT16, 0x0C FAT32 LBA). CHS fields are 0xFE 0xFF 0xFF
    // ("use the LBA fields"), as on any large partition.
    let type_byte = match kind {
        FatKind::Fat12 => 0x01,
        FatKind::Fat16 if part < 65536 => 0x04,
        FatKind::Fat16 => 0x06,
        FatKind::Fat32 => 0x0C,
    };
    let e = &mut img[446..462];
    e[0] = 0x00;
    e[1..4].copy_from_slice(&[0xFE, 0xFF, 0xFF]);
    e[4] = type_byte;
    e[5..8].copy_from_slice(&[0xFE, 0xFF, 0xFF]);
    e[8..12].copy_from_slice(&(start as u32).to_le_bytes());
    e[12..16].copy_from_slice(&(part as u32).to_le_bytes());
    img[510] = 0x55;
    img[511] = 0xAA;
    Ok(img)
}

/// One entry of a directory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// Its name, long name if it has one.
    pub name: String,
    /// Size in bytes (0 for a directory).
    pub len: u32,
    /// A directory.
    pub dir: bool,
}

/// What is in directory `dir` (`/` or `` for the root), `.` and `..` left out.
pub fn list(img: &[u8], dir: &str) -> Result<Vec<Entry>, FatErr> {
    let mut v = mount(Mem::Ro(img))?;
    let d = if dir.trim_matches('/').is_empty() {
        v.root()
    } else {
        v.open_dir(&abs(dir)).map_err(err)?
    };
    let mut out = Vec::new();
    let mut it = v.iter_dir(d);
    while let Some(e) = it.next().map_err(err)? {
        if e.is_dot() {
            continue;
        }
        out.push(Entry {
            name: e.name().to_string(),
            len: e.len(),
            dir: e.is_dir(),
        });
    }
    Ok(out)
}

/// The contents of the file at `path`.
pub fn read(img: &[u8], path: &str) -> Result<Vec<u8>, FatErr> {
    let mut v = mount(Mem::Ro(img))?;
    let mut f = v.open_file(&abs(path)).map_err(err)?;
    let mut out = vec![0u8; f.len() as usize];
    f.read_exact(&mut v, &mut out).map_err(err)?;
    Ok(out)
}

/// Write `data` as the file at `path`, replacing one that is there. The
/// directories on the way must exist.
pub fn write(img: &mut [u8], path: &str, data: &[u8]) -> Result<(), FatErr> {
    let mut v = mount(Mem::Rw(img))?;
    let p = abs(path);
    let mut f = v.open_or_create_file(&p).map_err(err)?;
    f.set_len(&mut v, 0).map_err(err)?;
    f.write_all(&mut v, data).map_err(err)?;
    f.flush(&mut v).map_err(err)?;
    v.unmount().map_err(err)?;
    Ok(())
}

/// Make the directory at `path`; its parent must exist.
pub fn mkdir(img: &mut [u8], path: &str) -> Result<(), FatErr> {
    let mut v = mount(Mem::Rw(img))?;
    v.create_dir(&abs(path)).map_err(err)?;
    v.unmount().map_err(err)?;
    Ok(())
}

/// Remove the file at `path`.
pub fn remove(img: &mut [u8], path: &str) -> Result<(), FatErr> {
    let mut v = mount(Mem::Rw(img))?;
    v.remove_file(&abs(path)).map_err(err)?;
    v.unmount().map_err(err)?;
    Ok(())
}

/// Whether `name` matches `pattern`, where `*` is any run of characters and
/// `?` any one; letters compare without case, as FAT names do.
pub fn matches(pattern: &str, name: &str) -> bool {
    fn go(p: &[char], n: &[char]) -> bool {
        match (p.first(), n.first()) {
            (None, None) => true,
            (Some('*'), _) => go(&p[1..], n) || (!n.is_empty() && go(p, &n[1..])),
            (Some('?'), Some(_)) => go(&p[1..], &n[1..]),
            (Some(a), Some(b)) if a.eq_ignore_ascii_case(b) => go(&p[1..], &n[1..]),
            _ => false,
        }
    }
    let p: Vec<char> = pattern.chars().collect();
    let n: Vec<char> = name.chars().collect();
    go(&p, &n)
}

/// The file in the root directory whose name matches `pattern` (see
/// [`matches`]). More than one match is an error that names them: a
/// scenario that asks for `*-signed.psbt` means one file.
pub fn find(img: &[u8], pattern: &str) -> Result<String, FatErr> {
    let (dir, leaf) = match pattern.rsplit_once('/') {
        Some((d, l)) => (d, l),
        None => ("", pattern),
    };
    let hits: Vec<String> = list(img, dir)?
        .into_iter()
        .filter(|e| !e.dir && matches(leaf, &e.name))
        .map(|e| {
            if dir.is_empty() {
                e.name
            } else {
                format!("{dir}/{}", e.name)
            }
        })
        .collect();
    match hits.as_slice() {
        [one] => Ok(one.clone()),
        [] => Err(FatErr(format!("no file matches {pattern:?}"))),
        many => Err(FatErr(format!("{pattern:?} matches {}", many.join(", ")))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fresh_card_is_partitioned_and_empty() {
        let img = format(DEFAULT_CARD, "wltemu").unwrap();
        assert_eq!(img.len(), DEFAULT_CARD);
        assert_eq!(&img[510..512], &[0x55, 0xAA]);
        // One partition, 1 MiB in, FAT16; type 0x04 because the partition is
        // under 32 MiB (65536 sectors).
        assert_eq!(img[446 + 4], 0x04);
        assert_eq!(u32::from_le_bytes(img[454..458].try_into().unwrap()), 2048);
        // The volume's own boot sector is where the MBR says.
        let bs = &img[2048 * SECTOR..2049 * SECTOR];
        assert_eq!(&bs[510..512], &[0x55, 0xAA]);
        assert_eq!(&bs[54..62], b"FAT16   ");
        assert!(list(&img, "/").unwrap().is_empty());
        // The same call makes the same bytes.
        assert_eq!(img, format(DEFAULT_CARD, "wltemu").unwrap());
    }

    #[test]
    fn small_and_large_cards_get_the_right_kind() {
        let img = format(1 << 20, "").unwrap();
        assert_eq!(img[446 + 4], 0x01, "a 1 MiB card is FAT12");
        assert_eq!(u32::from_le_bytes(img[454..458].try_into().unwrap()), 63);
        let img = format(300 << 20, "").unwrap();
        assert!(matches!(img[446 + 4], 0x06 | 0x0C));
        assert!(format(16 * SECTOR, "").is_err());
    }

    #[test]
    fn files_go_on_and_come_off_with_long_names() {
        let mut img = format(DEFAULT_CARD, "").unwrap();
        let psbt: Vec<u8> = (0..5000u32).map(|i| (i * 7) as u8).collect();
        write(&mut img, "unsigned.psbt", &psbt).unwrap();
        write(&mut img, "/README.TXT", b"hello").unwrap();
        assert_eq!(read(&img, "unsigned.psbt").unwrap(), psbt);
        assert_eq!(
            read(&img, "/UNSIGNED.PSBT").unwrap(),
            psbt,
            "names fold case"
        );
        let mut names: Vec<(String, u32)> = list(&img, "")
            .unwrap()
            .into_iter()
            .map(|e| (e.name, e.len))
            .collect();
        names.sort();
        assert_eq!(
            names,
            [
                (String::from("README.TXT"), 5),
                (String::from("unsigned.psbt"), 5000)
            ]
        );
        // Replacing a file truncates it.
        write(&mut img, "unsigned.psbt", b"short").unwrap();
        assert_eq!(read(&img, "unsigned.psbt").unwrap(), b"short");
        remove(&mut img, "README.TXT").unwrap();
        assert!(read(&img, "README.TXT").is_err());
    }

    #[test]
    fn find_takes_a_glob_and_wants_one_match() {
        let mut img = format(DEFAULT_CARD, "").unwrap();
        write(&mut img, "unsigned.psbt", b"a").unwrap();
        write(&mut img, "unsigned-part-signed.psbt", b"b").unwrap();
        assert_eq!(
            find(&img, "*-signed.psbt").unwrap(),
            "unsigned-part-signed.psbt"
        );
        assert!(find(&img, "*.psbt").unwrap_err().0.contains("matches"));
        assert!(find(&img, "*.txn").is_err());
        assert!(matches("*-SIGNED.psbt", "x-signed.PSBT"));
        assert!(matches("a?c", "abc"));
        assert!(!matches("a?c", "ac"));
    }

    #[test]
    fn a_whole_device_volume_mounts_too() {
        // A card formatted without a partition table ("superfloppy"), as a
        // camera or a firmware might leave it.
        let mut img = vec![0u8; 4 << 20];
        Volume::<Mem<'_>, SECTOR>::format(Mem::Rw(&mut img), &FormatOpts::default())
            .unwrap()
            .unmount()
            .unwrap();
        write(&mut img, "a.txt", b"x").unwrap();
        assert_eq!(read(&img, "a.txt").unwrap(), b"x");
        assert!(read(&[0u8; 4096], "a.txt").is_err());
    }
}
