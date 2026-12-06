//! KeepKey firmware images, and the boot code a KeepKey runs before them.
//!
//! **Provenance.** The KeepKey firmware is LGPL-3.0 and derives from
//! Trezor's GPL-3.0 code, so its source, its protobuf definitions and its
//! documentation are off limits here (CLAUDE.md). Everything below was
//! established black-box from the images published as GitHub release assets
//! of `keepkey/keepkey-firmware`, and from the flash map in the KeepKey DIY
//! guide (`keepkey/keepkey-diy`, MIT, `readme.md`, *Software*: "bootstrap.bin
//! @ 0x08000000, variant @ 0x08010000, bootloader.bin @ 0x08020000,
//! firmware.keepkey.bin @ 0x08060000"); docs/wallets/keepkey.md has the
//! account.
//!
//! # The `KPKY` header (every release, 1.0.3 to 7.14.x)
//!
//! | offset | size | what | checked against |
//! |---|---|---|---|
//! | 0 | 4 | `KPKY` | every release |
//! | 4 | 4 | code length, LE | file length = 256 + code length, every release |
//! | 8 | 3 | three small numbers, `01 02 03` in every release seen | the release notes' "signed by key slots" ([`KeepKeyImage::slots`]) |
//! | 11 | 1 | `01` in a firmware, `03` in a bootloader updater | ([`KeepKeyImage::flags`]) |
//! | 64 | 192 | three 64-byte signatures | `v7.14.2/HASHES.txt`: "Signed by firmware key slots 1, 2, 3" |
//! | 256 | — | the code: a Cortex-M vector table first | its reset vector lies just past `0x0806_0100` |
//!
//! `HASHES.txt` (v7.14.x) names the SHA-256 of "the payload, tail -c +257"
//! as the device-verifiable hash, which confirms the 256-byte header. The
//! version is not in the header: every image carries a `VERSION<x.y.z>`
//! string, which [`KeepKeyImage::version`] reads.
//!
//! # Bootloader updaters
//!
//! A `blupdater.bin` is a signed `KPKY` image that runs where firmware runs
//! and rewrites the bootloader. It carries the new bootloader verbatim:
//! `bl_v2.0.0`'s at file offset `0x2EDF`, `v7.3.2`'s at `0x3204`, each 256
//! KiB (a pair of words in the updater's literal pool, `start` and
//! `start + 0x40000`, bound it). `v7.3.2`'s blob is byte for byte the
//! `bootloader.bin` of `keepkey-diy/build_bl2.1.4_release`, and both blobs'
//! double SHA-256 is the hash KeepKey lists for bootloader 2.0.0 and 2.1.4.
//! [`bootloader_in`] finds it by its vector table.

use alloc::string::String;

use super::le32;
use crate::{Error, Result};

/// The header length: the code follows it.
pub const HEADER_LEN: u32 = 256;

/// Where the image goes in flash (header first; DIY guide).
pub const FIRMWARE_BASE: u32 = 0x0806_0000;
/// Where the bootloader goes (DIY guide), and its size: the 256 KiB of
/// sectors 5 and 6 (RM0033 §2.3.3, Table 4).
pub const BOOTLOADER_BASE: u32 = 0x0802_0000;
/// The bootloader region's size.
pub const BOOTLOADER_LEN: usize = 256 * 1024;
/// Where the bootstrap goes: the reset vector of the part (DIY guide).
pub const BOOTSTRAP_BASE: u32 = 0x0800_0000;
/// Where the "variant" (the boot logo and name, `KKWL`) goes (DIY guide).
pub const VARIANT_BASE: u32 = 0x0801_0000;
/// The variant's magic (seen in every `variant.*.bin` of keepkey-diy).
pub const VARIANT_MAGIC: &[u8; 4] = b"KKWL";

/// A recognised KeepKey image.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeepKeyImage {
    /// Code length in bytes (after the 256-byte header).
    pub code_len: u32,
    /// The three bytes at +8 (`01 02 03` in every release: the key slots
    /// that signed it, per the v7.14.x release notes).
    pub slots: [u8; 3],
    /// The byte at +11: `01` in firmware, `03` in a bootloader updater.
    pub flags: u8,
    /// The `VERSION<x.y.z>` string the image carries, if it carries one.
    pub version: Option<String>,
    /// Whether it carries a bootloader (a `blupdater.bin`).
    pub updater: bool,
}

/// Recognise a KeepKey image. `Ok(None)` when the magic is not `KPKY`.
pub fn parse(b: &[u8]) -> Result<Option<KeepKeyImage>> {
    if !b.starts_with(b"KPKY") {
        return Ok(None);
    }
    let code_len = le32(b, 4).ok_or(Error::BadImage("truncated KPKY header"))?;
    if b.len() < HEADER_LEN as usize
        || u64::from(HEADER_LEN) + u64::from(code_len) != b.len() as u64
    {
        return Err(Error::BadImage(
            "KeepKey header length does not match the file",
        ));
    }
    Ok(Some(KeepKeyImage {
        code_len,
        slots: [b[8], b[9], b[10]],
        flags: b[11],
        version: version_in(b),
        updater: bootloader_in(b).is_some(),
    }))
}

/// The text after the first `VERSION` that reads `x.y.z`.
pub fn version_in(b: &[u8]) -> Option<String> {
    let mut from = 0;
    while let Some(at) = b[from..].windows(7).position(|w| w == b"VERSION") {
        let s = &b[from + at + 7..];
        let end = s
            .iter()
            .position(|&c| !(c.is_ascii_digit() || c == b'.'))
            .unwrap_or(s.len());
        let t = &s[..end];
        if t.split(|&c| c == b'.').count() == 3
            && t.split(|&c| c == b'.')
                .all(|p| !p.is_empty() && p.len() <= 3)
        {
            return core::str::from_utf8(t).ok().map(String::from);
        }
        from += at + 7;
    }
    None
}

/// A Cortex-M vector table at `o`: an initial SP in SRAM, then six Thumb
/// handlers inside `[lo, hi)`.
fn vectors_at(b: &[u8], o: usize, lo: u32, hi: u32) -> bool {
    let w = |i: usize| le32(b, o + 4 * i);
    let Some(sp) = w(0) else { return false };
    (0x2000_0000..=0x2002_0000).contains(&sp)
        && (1..7).all(|i| w(i).is_some_and(|a| a & 1 == 1 && (lo..hi).contains(&a)))
}

/// Where a bootloader sits in `b`: at 0 when `b` is a 256 KiB bootloader
/// file (its vectors point into `0x0802_0000..0x0806_0000`), or carried
/// inside a bootloader updater (a `KPKY` image). The blob is not
/// word-aligned in an updater, so every byte offset is tried; its length is
/// [`carried_len`]'s.
pub fn bootloader_in(b: &[u8]) -> Option<&[u8]> {
    let hi = BOOTLOADER_BASE + BOOTLOADER_LEN as u32;
    if !b.starts_with(b"KPKY") {
        let w = b.get(..BOOTLOADER_LEN)?;
        return vectors_at(w, 0, BOOTLOADER_BASE, hi).then_some(w);
    }
    let last = b.len().checked_sub(28)?;
    let o = (HEADER_LEN as usize..=last).find(|&o| vectors_at(b, o, BOOTLOADER_BASE, hi))?;
    b.get(o..o + carried_len(b, o)?)
}

/// How long the bootloader an updater carries at file offset `o` is. The
/// updater runs from `0x0806_0000`, header included, so the blob is at
/// `start = 0x0806_0000 + o`, and the updater's literal pool says where it
/// ends (observed):
///
/// - `bl_v2.0.0` and `v7.3.2`: the words `start` and `start + 0x40000`,
///   side by side: 256 KiB.
/// - `bl_v1.1.0`: the words `len` (`0x2AF00`), `0x0802_0000` (where it
///   writes the blob) and `start + len` (the blob's SHA-256 is stored
///   there): 175,872 bytes.
///
/// So: the shortest `len` of at least 16 KiB and at most 256 KiB for which
/// `start + len` is a word of the code before the blob, and `len` is one
/// too or is the whole 256 KiB. Failing that (an updater laid out
/// otherwise), 256 KiB if the file holds that much.
pub fn carried_len(b: &[u8], o: usize) -> Option<usize> {
    let start = FIRMWARE_BASE + o as u32;
    let words: alloc::vec::Vec<u32> = (HEADER_LEN as usize..o.saturating_sub(3))
        .step_by(4)
        .filter_map(|p| le32(b, p))
        .collect();
    let found = words
        .iter()
        .filter_map(|&w| w.checked_sub(start))
        .filter(|&len| {
            len >= 16 * 1024
                && len as usize <= BOOTLOADER_LEN
                && (len as usize == BOOTLOADER_LEN || words.contains(&len))
        })
        .min()
        .map(|l| l as usize);
    found
        .or((b.len() >= o + BOOTLOADER_LEN).then_some(BOOTLOADER_LEN))
        .filter(|&l| o + l <= b.len())
}

/// A bootloader file of any length up to 256 KiB, as KeepKey published
/// 1.0.x (`v4.0.1/bootloader_main.bin`, 152,264 bytes): its vectors at 0
/// point into the bootloader's sectors.
pub fn is_bootloader(b: &[u8]) -> bool {
    vectors_at(
        b,
        0,
        BOOTLOADER_BASE,
        BOOTLOADER_BASE + BOOTLOADER_LEN as u32,
    )
}

/// A bootstrap file: its vectors point into the first 16 KiB sector.
pub fn is_bootstrap(b: &[u8]) -> bool {
    b.len() <= 16 * 1024 && vectors_at(b, 0, BOOTSTRAP_BASE, BOOTSTRAP_BASE + 16 * 1024)
}

/// The bootloader version a bootloader names itself by: the `VERSION`
/// string 2.x carries.
pub fn bootloader_version(blob: &[u8]) -> Option<String> {
    version_in(blob)
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    fn image(code: &[u8]) -> alloc::vec::Vec<u8> {
        let mut f = vec![0u8; 256];
        f[..4].copy_from_slice(b"KPKY");
        f[4..8].copy_from_slice(&(code.len() as u32).to_le_bytes());
        f[8..12].copy_from_slice(&[1, 2, 3, 1]);
        f.extend_from_slice(code);
        f
    }

    #[test]
    fn header() {
        let f = image(b"xxVERSION1.2\0VERSION7.14.2\0");
        let i = parse(&f).unwrap().unwrap();
        assert_eq!(i.code_len, 27);
        assert_eq!(i.slots, [1, 2, 3]);
        assert_eq!(i.flags, 1);
        assert_eq!(i.version.as_deref(), Some("7.14.2"));
        assert!(!i.updater);
        let mut g = f.clone();
        g.push(0);
        assert!(parse(&g).is_err());
        assert_eq!(parse(b"TRZR"), Ok(None));
    }

    #[test]
    fn carried_bootloader() {
        let mut code = vec![0u8; 3 + BOOTLOADER_LEN];
        let mut at = 3;
        for w in [
            0x2001_fee8u32,
            0x0802_0dd3,
            0x0802_1489,
            0x0802_a3c9,
            0x0802_1021,
            0x0802_a3c9,
            0x0802_a3c9,
        ] {
            code[at..at + 4].copy_from_slice(&w.to_le_bytes());
            at += 4;
        }
        let f = image(&code);
        let bl = bootloader_in(&f).unwrap();
        assert_eq!(bl.len(), BOOTLOADER_LEN);
        assert_eq!(&bl[..4], &0x2001_fee8u32.to_le_bytes());
        assert!(parse(&f).unwrap().unwrap().updater);
        assert!(bootloader_in(bl).is_some());
        assert!(!is_bootstrap(bl));
    }

    /// The 1.1.0 updater's layout: `len`, the destination and `start + len`
    /// in its literal pool, a shorter blob, its hash after it.
    #[test]
    fn carried_short_bootloader() {
        let len = 0x2AF00usize;
        let at = 0x300; // code offset of the blob
        let mut code = vec![0u8; at + len + 32];
        let start = FIRMWARE_BASE + HEADER_LEN + at as u32;
        for (i, w) in [len as u32, BOOTLOADER_BASE, start + len as u32, start]
            .into_iter()
            .enumerate()
        {
            code[0x40 + 4 * i..0x44 + 4 * i].copy_from_slice(&w.to_le_bytes());
        }
        let mut o = at;
        for w in [0x2001_fff8u32, 0x0802_36a7, 0x0802_0d85, 0x0802_d4a5]
            .into_iter()
            .chain([0x0802_d4a5; 3])
        {
            code[o..o + 4].copy_from_slice(&w.to_le_bytes());
            o += 4;
        }
        let f = image(&code);
        let bl = bootloader_in(&f).expect("carried");
        assert_eq!(bl.len(), len);
        assert_eq!(&bl[..4], &0x2001_fff8u32.to_le_bytes());
        assert!(is_bootloader(bl));
    }
}
