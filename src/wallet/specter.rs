//! Specter DIY (docs/wallets/specter.md): rsemu's STM32F469I-DISCO machine
//! with the wiring in `machines/specter-diy.board`.
//!
//! A published `initial_firmware_v*.bin` is the flash from `0x08000000`:
//! the non-upgradable start-up code, the bootloader and the firmware
//! (Specter's docs/security-model.md describes the chain). It is programmed
//! as is and the real chain runs; nothing is entered directly.
//!
//! The firmware is MIT; it is run, not read (docs/wallets/specter.md lists
//! what was consulted).

use alloc::boxed::Box;
use alloc::vec;
use alloc::vec::Vec;

use crate::catalog::Model;
use crate::wallet::{EntropyCount, Frame, InputEvent, Wallet};
use crate::{Error, Result};

use super::specter_board::{Board, Spec};

/// The MCU.
const MCU: &str = "stm32f469";
/// The wiring.
const FRAGMENT: &str = include_str!("../../machines/specter-diy.board");
/// The RNG's device path.
const ENTROPY: &[&str] = &["rng"];
/// The FT6x06's touch port (the MCU file's `touch` object opens the default
/// port name).
const TOUCH: &str = "touch";
/// The GM65's code port (the fragment's `qr`).
const SCANNER: &str = "scanner";
/// USB CDC data class (USB CDC 1.2 §4.5): the text protocol rides on the
/// data interface's bulk endpoints.
const CDC_DATA: u8 = 0x0a;

/// What the board changes inside the MCU file: USART6 on the scanner's link
/// rather than a host character port.
const EDITS: &[crate::board::Edit] = &[
    crate::board::Edit {
        find: "object usart6 \"st.usart\" { clock = uartclk / 160, variant = \"f4\", port = \"usart6\" }",
        replace: "object usart6 \"st.usart\" { clock = uartclk / 160, variant = \"f4\", link = \"qr\" }",
        why: "USART6 wired to the QR scanner",
    },
    // STOP-GAP (rsemu#210): rsemu 0.0.29's stm32f469 wires
    // SYSRESETREQ (and both watchdogs) to `cpu.reset` alone, so a software
    // reset restarts the core with every peripheral as it was. On the part
    // it is a system reset, "all registers to their reset values except the
    // reset flags in the clock controller CSR register and the registers in
    // the Backup domain" (RM0386 §6.1.2); the RCC's `system-reset` resets
    // the machine that way, as `stm32f205` has it. Without it the firmware
    // comes back from its "Reboot required" with its QR scanner dead
    // (docs/wallets/specter.md, *Stop-gaps*).
    crate::board::Edit {
        find: "    rtcclk  = \"rtcclk\"\n  }",
        replace: "    rtcclk  = \"rtcclk\"\n    system-reset = true\n  }",
        why: "a software reset resets the peripherals too (the RCC's system reset)",
    },
];

/// The layout of the board's save-state section.
const STATE_TAG: &str = "specter-diy/3";

/// The flash array.
pub const FLASH_BASE: u32 = 0x0800_0000;
/// 2 MiB on the STM32F469NI.
pub const FLASH_SIZE: usize = 2 << 20;

/// Whether `bytes` looks like a Specter `initial_firmware`: a Cortex-M
/// vector table at offset 0 whose stack lies in SRAM and whose reset vector
/// is a Thumb address in the first flash sector, and a size that fits the
/// flash. (Black-box, from the published files: the initial stack is
/// `0x20050000`, the top of the F469's 320 KiB of SRAM, and the reset
/// vector `0x0800063d`.)
pub fn is_initial_firmware(bytes: &[u8]) -> bool {
    let word = |at: usize| {
        bytes
            .get(at..at + 4)
            .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    };
    let (Some(sp), Some(reset)) = (word(0), word(4)) else {
        return false;
    };
    bytes.len() <= FLASH_SIZE
        && (0x2000_0000..=0x2005_0000).contains(&sp)
        && reset & 1 == 1
        && (FLASH_BASE..FLASH_BASE + 0x4000).contains(&(reset & !1))
}

/// The flash contents: the image from the base, the rest erased.
pub fn flash_image(bytes: &[u8]) -> Result<Vec<u8>> {
    if !is_initial_firmware(bytes) {
        return Err(Error::BadImage(
            "not a Specter initial_firmware image (vector table at 0x08000000)",
        ));
    }
    let mut flash = vec![0xFFu8; FLASH_SIZE];
    flash[..bytes.len()].copy_from_slice(bytes);
    Ok(flash)
}

pub(crate) fn open(
    model: &'static Model,
    bytes: &[u8],
    engine: crate::wallet::Engine,
) -> Result<Box<dyn Wallet>> {
    let board = Board::build(Spec {
        name: model.id,
        mcu: MCU,
        edits: EDITS,
        fragment: FRAGMENT,
        media: vec![("firmware", flash_image(bytes)?)],
        entropy: ENTROPY,
        touch: Some(TOUCH),
        scanner: Some(SCANNER),
        ptc: None,
        usb: Some(("usb", Some(CDC_DATA))),
        sd_slot: Some("sd0"),
        install: None,
        panel: true,
        engine,
    })?;
    Ok(Box::new(Specter { model, board }))
}

/// A running Specter DIY.
#[derive(Debug)]
pub struct Specter {
    model: &'static Model,
    board: Board,
}

impl Wallet for Specter {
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
        self.board.diag()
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

    fn show_code(&mut self, code: &[u8]) -> Result<()> {
        if self.board.show_code(code) {
            Ok(())
        } else {
            Err(Error::Unimplemented("a QR scanner on this board"))
        }
    }

    /// One: the DISCO board's microSD socket (UM1932, SDIO).
    fn card_slots(&self) -> usize {
        self.board.card_slots()
    }

    fn insert_card(&mut self, slot: usize, image: &[u8]) -> Result<()> {
        self.board.insert_card(slot, image)
    }

    fn card(&self, slot: usize) -> Option<Vec<u8>> {
        self.board.card(slot)
    }

    fn eject_card(&mut self, slot: usize) -> Result<Vec<u8>> {
        self.board.eject_card(slot)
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

    fn image(sp: u32, reset: u32) -> Vec<u8> {
        let mut b = vec![0u8; 0x400];
        b[..4].copy_from_slice(&sp.to_le_bytes());
        b[4..8].copy_from_slice(&reset.to_le_bytes());
        b
    }

    #[test]
    fn recognises_an_initial_firmware() {
        // What the published files start with (docs/wallets/specter.md).
        let ok = image(0x2005_0000, 0x0800_063d);
        assert!(is_initial_firmware(&ok));
        let flash = flash_image(&ok).unwrap();
        assert_eq!(flash.len(), FLASH_SIZE);
        assert_eq!(&flash[..8], &ok[..8]);
        assert!(flash[ok.len()..].iter().all(|&b| b == 0xff));
    }

    #[test]
    fn refuses_what_is_not_one() {
        // An upgrade file (no vector table at 0), an ARM image linked
        // elsewhere, a Thumb bit missing.
        assert!(!is_initial_firmware(&image(0x5350_4543, 0x5452_0000)));
        assert!(!is_initial_firmware(&image(0x2005_0000, 0x0802_063d)));
        assert!(!is_initial_firmware(&image(0x2005_0000, 0x0800_063c)));
        assert!(flash_image(&[0u8; 4]).is_err());
    }
}
