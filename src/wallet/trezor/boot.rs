//! Boot helpers every Trezor board shares: putting images into a flash
//! array, finding a bootloader a published image carries inside it, and the
//! direct-boot stub for when there is no bootloader to run.
//!
//! Nothing here knows a particular model; the per-model code
//! (`trezor/t1.rs`, ...) says where things go.
//!
//! **Provenance.** Everything here was established black-box from published
//! images and from running them (docs/wallets/trezor.md, docs/firmware.md);
//! the Trezor source is GPL-3.0 and is not read (CLAUDE.md). The stub is our
//! own code, assembled by hand from the ARMv7-M Architecture Reference Manual
//! (DDI 0403E, §A7.7 for each Thumb encoding used).

use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;

use crate::{Error, Result};

/// Copy `bytes` into `flash` (whose first byte is at address `base`) at
/// address `at`. Fails rather than truncating.
pub(crate) fn place(flash: &mut [u8], base: u32, at: u32, bytes: &[u8]) -> Result<()> {
    let off = at.checked_sub(base).map(|o| o as usize);
    let range = off.and_then(|o| Some(o..o.checked_add(bytes.len())?));
    let range = range
        .filter(|r| r.end <= flash.len())
        .ok_or(Error::BadImage("image does not fit the flash"))?;
    flash[range].copy_from_slice(bytes);
    Ok(())
}

/// What a bootloader's vector table looks like, for [`find_embedded`].
#[derive(Debug, Clone, Copy)]
pub(crate) struct BootShape {
    /// Values its initial stack pointer is seen to take.
    pub sp: &'static [u32],
    /// Where its exception handlers live: `[start, end)`.
    pub code: (u32, u32),
    /// Its size in bytes, as the vendor publishes it.
    pub len: usize,
}

/// Where in `image` a bootloader of `shape` is carried verbatim, if one is.
///
/// Published Trezor firmware carries the bootloader it ships with as a blob
/// (docs/firmware.md: found by comparing the published bootloader files with
/// the published firmware images, byte for byte). It is recognised by its
/// vector table: an initial SP from `shape.sp`, then the reset, NMI,
/// HardFault, MemManage, BusFault and UsageFault vectors all Thumb addresses
/// inside `shape.code`. The blob is not word-aligned inside the image, so
/// every byte offset is tried.
pub(crate) fn find_embedded(image: &[u8], shape: &BootShape) -> Option<usize> {
    let word = |o: usize| -> u32 {
        u32::from_le_bytes([image[o], image[o + 1], image[o + 2], image[o + 3]])
    };
    let last = image.len().checked_sub(shape.len)?;
    (0..=last).find(|&o| {
        shape.sp.contains(&word(o))
            && (1..7).all(|v| {
                let a = word(o + 4 * v);
                a & 1 == 1 && (shape.code.0..shape.code.1).contains(&a)
            })
    })
}

/// The version a bootloader blob names itself by, as it draws it: the text
/// after `Loader ` in the older ones, or a NUL-delimited `1.x.y` string in the
/// later ones. `None` if neither is there.
pub(crate) fn version_text(blob: &[u8]) -> Option<String> {
    let is_ver = |s: &[u8]| {
        let parts: Vec<&[u8]> = s.split(|&c| c == b'.').collect();
        parts.len() == 3
            && parts
                .iter()
                .all(|p| !p.is_empty() && p.len() <= 3 && p.iter().all(u8::is_ascii_digit))
    };
    let text = |s: &[u8]| String::from(core::str::from_utf8(s).unwrap_or("?"));
    if let Some(at) = blob.windows(7).position(|w| w == b"Loader ") {
        let rest = &blob[at + 7..];
        let end = rest
            .iter()
            .position(|&c| !(c.is_ascii_digit() || c == b'.'))
            .unwrap_or(rest.len());
        if is_ver(&rest[..end]) {
            return Some(text(&rest[..end]));
        }
    }
    blob.split(|&c| c == 0).find(|s| is_ver(s)).map(text)
}

/// The boardloader version our stand-in reports in [`capabilities`] [?]: a
/// real boardloader's is not known (none is published), and no firmware
/// seen does more with it than keep a copy.
pub(crate) const BOARDLOADER_VERSION: [u8; 4] = [1, 0, 0, 0];

/// The board-capabilities block a boardloader leaves in the last 256 bytes
/// of its flash area (`0x0800BF00` on the STM32F4 boards, `0x0C00FF00` on
/// the STM32U5 ones), for the model tagged `model`.
///
/// From the image's code (firmware 2.13.1 of the Safe 3 rev. A and B and
/// the Safe 5, `0x0C055638` in the rev. B's; every firmware from 2.5.2 has
/// the same reader): the magic `TRZC`, then entries of a tag byte, a length
/// byte and the value, read until tag 0 or the end of the area. Tag 2 with
/// 4 bytes is the hardware model, tag 3 with 4 bytes the boardloader's
/// version; others are skipped. The model is what the firmware checks the
/// bootloader it carries against before it installs it (docs/wallets/
/// trezor.md, *Bootloader mode, and installing firmware*): with no block it
/// takes the board for a Model T and stops on "Incompatible embedded
/// bootloader". The entries' order and the terminator are ours [?].
pub(crate) fn capabilities(model: &[u8; 4]) -> Vec<u8> {
    let mut out = Vec::from(*b"TRZC");
    out.extend_from_slice(&[2, 4]);
    out.extend_from_slice(model);
    out.extend_from_slice(&[3, 4]);
    out.extend_from_slice(&BOARDLOADER_VERSION);
    out.extend_from_slice(&[0, 0]);
    out
}

/// One step of the direct-boot stub's register programme.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Step {
    /// Store this word at this address.
    Write(u32, u32),
    /// Spin until `*addr & mask == mask` (a ready flag).
    Wait(u32, u32),
    /// Load the word at this address and discard it (a read that clears a
    /// flag, such as draining an SPI data register).
    Read(u32),
}

/// The stub's own vector table, code and register programme, placed at the
/// start of flash, in place of a bootloader.
///
/// It runs `steps` in order (register writes, ready-flag waits, reads), then
/// does what a Cortex-M bootloader does to start an application: point
/// `VTOR` at the application's vector table, load its initial SP and branch
/// to its reset vector. Returns the stub's bytes, to be placed at the boot
/// address `boot_base` (the stub is position-dependent: its vectors are
/// absolute).
///
/// ```text
///   0x00  vectors: SP = sp, reset = base+0x41, every fault = base+0x67
///   0x40  ldr  r2, =programme          ; 4A0F
///   0x42  L0: ldmia r2!, {r0, r1}      ; CA03   r0 = address|kind, r1 = value
///   0x44  cmp  r0, #0                  ; 2800
///   0x46  beq  enter                   ; D00F
///   0x48  lsrs r3, r0, #1              ; 0843   carry = bit 0: a wait
///   0x4a  bcs  wait                    ; D203
///   0x4c  lsrs r3, r0, #2              ; 0883   carry = bit 1: a read
///   0x4e  bcs  read                    ; D207
///   0x50  str  r1, [r0]                ; 6001
///   0x52  b    L0                      ; E7F6
///   0x54  wait: subs r0, #1            ; 3801
///   0x56  P1: ldr r3, [r0]             ; 6803
///   0x58  ands r3, r1                  ; 400B
///   0x5a  cmp  r3, r1                  ; 428B
///   0x5c  bne  P1                      ; D1FB
///   0x5e  b    L0                      ; E7F0
///   0x60  read: subs r0, #2            ; 3802
///   0x62  ldr  r3, [r0]                ; 6803
///   0x64  b    L0                      ; E7ED
///   0x66  b    .                       ; E7FE   any fault in the stub
///   0x68  enter: ldr r0, =app_vectors  ; 4806
///   0x6a  ldr  r1, =VTOR               ; 4907
///   0x6c  str  r0, [r1]                ; 6008
///   0x6e  ldr  r1, [r0]                ; 6801
///   0x70  mov  sp, r1                  ; 468D
///   0x72  ldr  r1, [r0, #4]            ; 6841
///   0x74  bx   r1                      ; 4708
///   0x80  .word programme, app_vectors, 0xE000ED08
///   0x100 programme: (address | kind, value) pairs, ended by (0, 0)
/// ```
pub(crate) fn direct_boot_stub(
    boot_base: u32,
    sp: u32,
    app_vectors: u32,
    steps: &[Step],
) -> Vec<u8> {
    const CODE: [u16; 27] = [
        0x4A0F, 0xCA03, 0x2800, 0xD00F, 0x0843, 0xD203, 0x0883, 0xD207, 0x6001, 0xE7F6, 0x3801,
        0x6803, 0x400B, 0x428B, 0xD1FB, 0xE7F0, 0x3802, 0x6803, 0xE7ED, 0xE7FE, 0x4806, 0x4907,
        0x6008, 0x6801, 0x468D, 0x6841, 0x4708,
    ];
    const PROGRAMME: usize = 0x100;
    let mut out = vec![0xFFu8; PROGRAMME + 8 * (steps.len() + 1)];
    let mut put = |at: usize, v: u32| out[at..at + 4].copy_from_slice(&v.to_le_bytes());
    put(0, sp);
    put(4, boot_base + 0x41);
    // NMI .. SysTick: anything that fires inside the stub parks at `b .`.
    for v in 2..16 {
        put(4 * v, boot_base + 0x67);
    }
    put(0x80, boot_base + PROGRAMME as u32);
    put(0x84, app_vectors);
    put(0x88, 0xE000_ED08);
    for (i, s) in steps.iter().enumerate() {
        let (a, v) = match *s {
            Step::Write(a, v) => (a, v),
            Step::Wait(a, m) => (a | 1, m),
            Step::Read(a) => (a | 2, 0),
        };
        put(PROGRAMME + 8 * i, a);
        put(PROGRAMME + 8 * i + 4, v);
    }
    let end = PROGRAMME + 8 * steps.len();
    put(end, 0);
    put(end + 4, 0);
    for (i, h) in CODE.iter().enumerate() {
        out[0x40 + 2 * i..0x42 + 2 * i].copy_from_slice(&h.to_le_bytes());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capabilities_name_the_model() {
        let c = capabilities(b"T3B1");
        assert_eq!(&c[..4], b"TRZC");
        assert_eq!(&c[4..10], &[2, 4, b'T', b'3', b'B', b'1']);
        assert_eq!(c[10..12], [3, 4]);
        assert_eq!(&c[c.len() - 2..], &[0, 0]);
    }

    #[test]
    fn finds_a_blob_at_an_odd_offset() {
        let shape = BootShape {
            sp: &[0x2001_fff8],
            code: (0x0800_0000, 0x0800_8000),
            len: 64,
        };
        let mut img = vec![0u8; 3 + 64 + 5];
        let mut at = 3;
        for w in [
            0x2001_fff8u32,
            0x0800_0101,
            0x0800_0201,
            0x0800_0201,
            0x0800_0201,
            0x0800_0201,
            0x0800_0201,
        ] {
            img[at..at + 4].copy_from_slice(&w.to_le_bytes());
            at += 4;
        }
        assert_eq!(find_embedded(&img, &shape), Some(3));
        img[7] = 0; // reset vector now even: not code
        assert_eq!(find_embedded(&img, &shape), None);
    }

    #[test]
    fn version_texts() {
        assert_eq!(
            version_text(b"xx\0Loader 1.6.1\0").as_deref(),
            Some("1.6.1")
        );
        assert_eq!(
            version_text(b"Bootloader\x001.12.1\0").as_deref(),
            Some("1.12.1")
        );
        assert_eq!(version_text(b"1.2\0abc"), None);
    }

    #[test]
    fn stub_layout() {
        let s = direct_boot_stub(
            0x0800_0000,
            0x2002_0000,
            0x0801_0400,
            &[Step::Wait(0x4002_3800, 1 << 17)],
        );
        assert_eq!(&s[0..8], &[0, 0, 2, 0x20, 0x41, 0, 0, 8]);
        assert_eq!(&s[0x40..0x42], &[0x0F, 0x4A]);
        assert_eq!(&s[0x84..0x88], &0x0801_0400u32.to_le_bytes());
        assert_eq!(&s[0x100..0x108], &[0x01, 0x38, 0x02, 0x40, 0, 0, 2, 0]);
        assert_eq!(&s[0x108..0x110], &[0; 8]);
    }
}
