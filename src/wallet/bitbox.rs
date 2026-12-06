//! BitBox02 and BitBox02 Nova (docs/wallets/bitbox02.md): rsemu's ATSAMD51J20A
//! with the wiring in `machines/bitbox02.board`.
//!
//! **Bring-up stage.** The board builds and runs the firmware; the display,
//! the secure chip and the touch sliders are not wired yet (their buses and
//! controllers are open questions in docs/wallets/bitbox02.md, and the
//! sliders need the SAMD51's PTC, which rsemu does not model: rsemu#173;
//! the OLED is an SH1107 [?], which it has no model of: rsemu#172).
//!
//! # Images
//!
//! A release `firmware*.signed.bin` is a 588-byte signing header followed by
//! the application, byte for byte the unsigned `firmware*.bin` of the same
//! release (black-box: the two files compared). The application's vector
//! table says where it runs: an initial stack in SRAM and a reset vector
//! above `0x10000`, so the application is programmed at `0x10000`
//! ([`APP_BASE`]), behind the 64 KiB the bootloader occupies.
//!
//! # Boot
//!
//! With a bootloader (`bootloader_*.bin`, published for 1.0.0 and 1.0.1), it
//! goes at `0x0` and runs. Without one, **direct boot (lower fidelity)**: the
//! application's own vector table is copied to `0x0`, so the core starts in
//! the application with every handler where the application put it. What
//! the bootloader would have done first (verify the signatures, set up the
//! clocks and the MPU, hand over state) is not done.

use alloc::boxed::Box;
use alloc::vec;
use alloc::vec::Vec;

use crate::catalog::Model;
use crate::wallet::{EntropyCount, Frame, InputEvent, Wallet};
use crate::{Error, Result};

use super::specter_board::{Board, Spec};

/// The MCU.
const MCU: &str = "samd51j20a";
/// The wiring.
const FRAGMENT: &str = include_str!("../../machines/bitbox02.board");
/// The TRNG's device path.
const ENTROPY: &[&str] = &["trng"];

/// The layout of the board's save-state section.
const STATE_TAG: &str = "bitbox02/1";

/// The flash array: 1 MiB at `0x0`.
pub const FLASH_SIZE: usize = 1 << 20;
/// Where the application runs.
pub const APP_BASE: usize = 0x1_0000;
/// The signing header in front of the application in a `.signed.bin`.
pub const SIGNED_HEADER: usize = 588;

/// How the board was started.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Boot {
    /// A bootloader at `0x0`.
    Bootloader,
    /// Direct boot into the application (lower fidelity).
    Direct,
}

/// A Cortex-M vector table for an application at [`APP_BASE`]: the initial
/// stack in the SAMD51's SRAM, the reset vector a Thumb address inside the
/// flash above the base.
fn app_vectors(bytes: &[u8]) -> bool {
    let word = |at: usize| {
        bytes
            .get(at..at + 4)
            .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    };
    let (Some(sp), Some(reset)) = (word(0), word(4)) else {
        return false;
    };
    (0x2000_0000..=0x2004_0000).contains(&sp)
        && reset & 1 == 1
        && (APP_BASE as u32..FLASH_SIZE as u32).contains(&(reset & !1))
}

/// The application in `bytes`: the whole file if it starts with a vector
/// table, or what follows the signing header of a `.signed.bin`.
pub fn application(bytes: &[u8]) -> Result<&[u8]> {
    if app_vectors(bytes) {
        return Ok(bytes);
    }
    match bytes.get(SIGNED_HEADER..) {
        Some(app) if app_vectors(app) => Ok(app),
        _ => Err(Error::BadImage(
            "not a BitBox02 firmware (no vector table at 0 or after the 588-byte signing header)",
        )),
    }
}

/// The flash contents.
pub fn flash_image(bytes: &[u8], bootloader: Option<&[u8]>) -> Result<(Vec<u8>, Boot)> {
    let app = application(bytes)?;
    if app.len() > FLASH_SIZE - APP_BASE {
        return Err(Error::BadImage("the application does not fit in flash"));
    }
    let mut flash = vec![0xFFu8; FLASH_SIZE];
    flash[APP_BASE..APP_BASE + app.len()].copy_from_slice(app);
    let how = match bootloader {
        Some(bl) if !bl.is_empty() => {
            if bl.len() > APP_BASE {
                return Err(Error::BadImage("the bootloader is larger than 64 KiB"));
            }
            flash[..bl.len()].copy_from_slice(bl);
            Boot::Bootloader
        }
        _ => {
            // The table runs to the first word that is neither a handler
            // address nor zero; 0x200 bytes cover the SAMD51's 137 vectors
            // (DS60001507 Table 10-1).
            let n = 0x250.min(app.len());
            flash[..n].copy_from_slice(&app[..n]);
            Boot::Direct
        }
    };
    Ok((flash, how))
}

pub(crate) fn open(
    model: &'static Model,
    image: &[u8],
    bootloader: Option<&[u8]>,
) -> Result<Box<dyn Wallet>> {
    let (flash, how) = flash_image(image, bootloader)?;
    let board = Board::build(Spec {
        name: model.id,
        mcu: MCU,
        edits: &[],
        fragment: FRAGMENT,
        media: vec![("firmware", flash)],
        entropy: ENTROPY,
        touch: None,
        scanner: None,
        usb: Some(("usb", None)),
        sd_slot: None,
        install: None,
        panel: true,
    })?;
    Ok(Box::new(BitBox02 { model, board, how }))
}

/// A running BitBox02.
#[derive(Debug)]
pub struct BitBox02 {
    model: &'static Model,
    board: Board,
    how: Boot,
}

impl Wallet for BitBox02 {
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
        // The sliders need the PTC (rsemu#173).
        let _ = ev;
    }

    fn entropy(&self) -> Vec<EntropyCount> {
        let mut e = self.board.entropy();
        e.resize(
            self.model.entropy_sources().count(),
            EntropyCount::default(),
        );
        e
    }

    fn diag(&self) -> alloc::string::String {
        let how = match self.how {
            Boot::Bootloader => "boot=bootloader",
            Boot::Direct => "boot=direct (lower fidelity)",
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

    fn power_cycle(&mut self) -> Result<()> {
        self.board.power_cycle();
        Ok(())
    }

    fn save_board(&self) -> Result<Vec<u8>> {
        self.board.save(STATE_TAG)
    }

    fn load_board(&mut self, bytes: &[u8]) -> Result<()> {
        self.board.load(STATE_TAG, bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app() -> Vec<u8> {
        let mut a = vec![0u8; 0x400];
        a[..4].copy_from_slice(&0x2001_b240u32.to_le_bytes());
        a[4..8].copy_from_slice(&0x0002_8679u32.to_le_bytes());
        a
    }

    #[test]
    fn signed_and_unsigned_images_place_the_same_application() {
        let plain = app();
        let mut signed = vec![0x11u8; SIGNED_HEADER];
        signed.extend_from_slice(&plain);
        let (a, how) = flash_image(&plain, None).unwrap();
        let (b, _) = flash_image(&signed, None).unwrap();
        assert_eq!(a, b);
        assert_eq!(how, Boot::Direct);
        assert_eq!(&a[APP_BASE..APP_BASE + 8], &plain[..8]);
        // Direct boot: the application's table at 0.
        assert_eq!(&a[..8], &plain[..8]);
    }

    #[test]
    fn rejects_what_is_not_an_application() {
        assert!(flash_image(&[0u8; 2048], None).is_err());
    }
}
