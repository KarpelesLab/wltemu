//! The Trezor Safe 3 rev. B (T3B1) and Safe 5 (T3T1): rsemu's STM32U585 with
//! TrustZone enabled (`stm32u585-tz`), with the board wiring in
//! `machines/trezor-t3b1.board` and `machines/trezor-t3t1.board`.
//!
//! # Boot
//!
//! Both models run every stage Secure: the bootloader's and the firmware's
//! vector tables point into the flash's Secure alias (`0x0C000000`) and their
//! initial SP into Secure SRAM (`0x30000000`). Established black-box from the
//! published images (docs/wallets/trezor.md, *Safe 5 and Safe 3 rev. B*):
//!
//! * the firmware's vendor header goes at `0x0C050000` ([`FIRMWARE_BASE`]),
//!   its vector table after the two headers, the image contiguous;
//! * a published bootloader (`bootloader-<slug>-<v>.bin`, `TRZB`) goes at
//!   `0x0C010000` ([`BOOTLOADER_BASE`]), its vector table at the header's
//!   length (+0x400): 125 (Safe 3, 2.1.18) and 174 (Safe 5, 2.1.16) pointers
//!   land on string starts with that base, at most 6 with any other tried;
//! * the boardloader is not published, so the first 64 KiB hold our stub
//!   ([`direct`]), which enters the bootloader (or, with none given, the
//!   firmware: direct boot, lower fidelity). It replays no hand-off table:
//!   both the bootloaders and the firmware set up their clocks, pins, the
//!   FSMC and the panel themselves (the same screens with and without one).
//!
//! What a real boot chain does and this does not: verify signatures, set the
//! option bytes, the watermarks and write protection, and whatever else the
//! boardloader leaves in the TrustZone controllers and the secret areas.
//!
//! # How far it gets (rsemu 0.0.27)
//!
//! Not far; docs/wallets/trezor.md has the account. The Safe 5's bootloader
//! hashes the firmware and stops on "version_check.c:29"; direct boot reaches
//! the firmware's "Invalid bootloader header" screen; colours show inverted
//! (the ST7789 model has no IPS glass polarity). The Safe 3's OLED is not
//! wired to the U5 SPI rsemu now has, so it draws nothing.

use alloc::boxed::Box;
use alloc::vec;
use alloc::vec::Vec;

use super::board::{Board, Spec};
use super::boot;
use super::direct;
use crate::catalog::Model;
use crate::firmware::trezor::TrezorImage;
use crate::wallet::{EntropyCount, Frame, InputEvent, Wallet};
use crate::{Error, Result};

/// The MCU: rsemu's STM32U585 with TZEN = 1.
const MCU: &str = "stm32u585-tz";
/// The TRNGs' device paths, in the catalog's order: the MCU's RNG, then the
/// OPTIGA's.
const ENTROPY: &[&str] = &["rng", "optiga"];

/// The flash array, at its Secure alias: 2 MiB.
const FLASH_BASE: u32 = 0x0c00_0000;
const FLASH_SIZE: usize = 2 << 20;
/// Where a firmware image's vendor header goes.
pub const FIRMWARE_BASE: u32 = 0x0c05_0000;
/// Where a bootloader image's `TRZB` header goes.
pub const BOOTLOADER_BASE: u32 = 0x0c01_0000;
/// The bootloader's room: up to the firmware.
const BOOTLOADER_MAX: usize = (FIRMWARE_BASE - BOOTLOADER_BASE) as usize;
/// The stub's room (the boardloader's 64 KiB).
const STUB_MAX: usize = (BOOTLOADER_BASE - FLASH_BASE) as usize;

/// One of the two U5 models.
struct Variant {
    tag: &'static [u8; 4],
    fragment: &'static str,
    touch: Option<&'static str>,
}

const T3B1: Variant = Variant {
    tag: b"T3B1",
    fragment: include_str!("../../../machines/trezor-t3b1.board"),
    touch: None,
};

const T3T1: Variant = Variant {
    tag: b"T3T1",
    fragment: include_str!("../../../machines/trezor-t3t1.board"),
    touch: Some("touch"),
};

fn variant(model: &Model) -> Result<&'static Variant> {
    match model.internal {
        "T3B1" => Ok(&T3B1),
        "T3T1" => Ok(&T3T1),
        _ => Err(Error::WrongModel),
    }
}

/// How the board was started.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Boot {
    /// A stock bootloader runs behind our boardloader stand-in.
    Stock {
        /// Its version, from its header.
        version: [u8; 3],
    },
    /// Direct boot: no bootloader, our stub enters the firmware.
    Direct,
}

/// A bootloader image for the model tagged `tag`: `TRZB`, its header length
/// at +4, its version at +16 and the model tag at +24, as on the Model T
/// (the files `data.trezor.io/bootloader/<slug>/` serves).
pub fn bootloader(bytes: &[u8], tag: &[u8; 4]) -> Option<(u32, [u8; 3])> {
    if !bytes.starts_with(b"TRZB") || bytes.len() > BOOTLOADER_MAX {
        return None;
    }
    if bytes.get(24..28)? != tag {
        return None;
    }
    let hdr = u32::from_le_bytes(bytes.get(4..8)?.try_into().ok()?);
    let v = bytes.get(16..19)?;
    ((hdr as usize) < bytes.len()).then_some((hdr, [v[0], v[1], v[2]]))
}

/// The flash contents: the firmware at [`FIRMWARE_BASE`], the bootloader (if
/// any) at [`BOOTLOADER_BASE`], our stub at the start, entering `vectors`.
fn flash_image(bytes: &[u8], bootloader_image: Option<&[u8]>, vectors: u32) -> Result<Vec<u8>> {
    let mut flash = vec![0xFFu8; FLASH_SIZE];
    boot::place(&mut flash, FLASH_BASE, FIRMWARE_BASE, bytes)?;
    if let Some(bl) = bootloader_image {
        boot::place(&mut flash, FLASH_BASE, BOOTLOADER_BASE, bl)?;
    }
    let stub = direct::image(FLASH_BASE, vectors, &[]);
    debug_assert!(stub.len() <= STUB_MAX);
    boot::place(&mut flash, FLASH_BASE, FLASH_BASE, &stub)?;
    Ok(flash)
}

/// Build a Safe 3 rev. B or Safe 5. `bootloader`: `None` or an empty slice
/// boots directly; otherwise a bootloader file (`bootloader-<slug>-<v>.bin`).
pub(crate) fn open(
    model: &'static Model,
    bytes: &[u8],
    img: &TrezorImage,
    bootloader_image: Option<&[u8]>,
    seed: Option<u64>,
) -> Result<Box<dyn Wallet>> {
    Ok(Box::new(build(model, bytes, img, bootloader_image, seed)?))
}

fn build(
    model: &'static Model,
    bytes: &[u8],
    img: &TrezorImage,
    bootloader_image: Option<&[u8]>,
    seed: Option<u64>,
) -> Result<SafeU5> {
    let v = variant(model)?;
    let (flash, how) = match bootloader_image {
        Some(bl) if !bl.is_empty() => {
            let (hdr, version) = bootloader(bl, v.tag)
                .ok_or(Error::BadImage("not a bootloader for this model (TRZB)"))?;
            let flash = flash_image(bytes, Some(bl), BOOTLOADER_BASE + hdr)?;
            (flash, Boot::Stock { version })
        }
        _ => (
            flash_image(bytes, None, FIRMWARE_BASE + img.code_offset)?,
            Boot::Direct,
        ),
    };
    let board = Board::build(Spec {
        name: model.id,
        mcu: MCU,
        edits: &[],
        fragment: v.fragment,
        media: vec![("firmware", flash)],
        entropy: ENTROPY,
        touch: v.touch,
        usb: Some("usb"),
        seed,
    })?;
    Ok(SafeU5 { model, board, how })
}

/// A running Safe 3 rev. B or Safe 5.
#[derive(Debug)]
pub struct SafeU5 {
    model: &'static Model,
    board: Board,
    how: Boot,
}

impl SafeU5 {
    /// Build one by model id, as [`crate::wallet::open_with`] does, but keep
    /// the concrete type (tests and bring-up tools read registers through
    /// [`SafeU5::peek32`]). `bootloader`: as in [`open`].
    pub fn open(id: &str, image: &[u8], bootloader: Option<&[u8]>) -> Result<SafeU5> {
        let model = crate::catalog::model(id).ok_or(Error::UnknownModel)?;
        let crate::firmware::Image::Trezor(img) = crate::firmware::identify(image)? else {
            return Err(Error::WrongModel);
        };
        if img.model != Some(*variant(model)?.tag) {
            return Err(Error::WrongModel);
        }
        build(model, image, &img, bootloader, None)
    }

    /// How it was started.
    pub fn boot(&self) -> &Boot {
        &self.how
    }

    /// A debugger's read of a word of the MCU's address space.
    pub fn peek32(&self, addr: u32) -> Option<u32> {
        self.board.peek32(addr)
    }
}

impl Wallet for SafeU5 {
    fn model(&self) -> &'static Model {
        self.model
    }

    fn run_for(&mut self, ns: u64) -> Result<()> {
        self.board.run_for(ns)
    }

    fn frame(&self) -> Frame<'_> {
        self.board.frame()
    }

    fn input(&mut self, ev: InputEvent) {
        if let InputEvent::Touch { x, y, down } = ev {
            self.board.touch(x, y, down);
        }
    }

    fn entropy(&self) -> Vec<EntropyCount> {
        self.board.entropy()
    }

    fn diag(&self) -> alloc::string::String {
        let how = match &self.how {
            Boot::Stock { version: [a, b, c] } => {
                alloc::format!("boot=stock-bootloader-{a}.{b}.{c}")
            }
            Boot::Direct => alloc::string::String::from("boot=direct (lower fidelity)"),
        };
        alloc::format!("{} {how}", self.board.diag())
    }

    fn usb_take(&mut self) -> Box<[u8]> {
        self.board.usb_take()
    }

    fn usb_send(&mut self, data: &[u8]) {
        self.board.usb_send(data);
    }

    fn usb_ready(&self) -> bool {
        self.board.usb_ready()
    }

    fn save_board(&self) -> Result<Vec<u8>> {
        self.board.save(self.model.id)
    }

    fn load_board(&mut self, bytes: &[u8]) -> Result<()> {
        self.board.load(self.model.id, bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bootloader_must_carry_the_model_tag() {
        let mut bl = vec![0u8; 0x500];
        bl[..4].copy_from_slice(b"TRZB");
        bl[4..8].copy_from_slice(&0x400u32.to_le_bytes());
        bl[16..19].copy_from_slice(&[2, 1, 16]);
        bl[24..28].copy_from_slice(b"T3T1");
        assert_eq!(bootloader(&bl, b"T3T1"), Some((0x400, [2, 1, 16])));
        assert_eq!(bootloader(&bl, b"T3B1"), None);
    }

    #[test]
    fn the_stub_resets_into_the_secure_alias() {
        let flash = flash_image(&[0u8; 0x900], None, FIRMWARE_BASE + 0x800).unwrap();
        assert_eq!(&flash[4..8], &0x0c00_0009u32.to_le_bytes());
        assert_eq!(&flash[0x54..0x58], &0x0c05_0800u32.to_le_bytes());
        assert_eq!(flash[0x5_0000], 0);
    }
}
