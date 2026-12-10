//! The Trezor Safe 3 rev. A (T2B1): rsemu's STM32F427 with the board wiring
//! in `machines/trezor-t2b1.board`.
//!
//! The Safe 3's first revision is a Model T board in its boot chain and its
//! flash layout (established black-box from the published images,
//! docs/wallets/trezor.md, *Safe 3 rev. A*): the same F4 with CCM RAM, a
//! bootloader (`TRZB`, tag `T2B1`) in sector 5 at `0x08020000`, the firmware's
//! vendor header at `0x08040000` with its vector table after the two headers
//! (`0x08040600`), and the part of the image past 768 KiB at `0x08120000`.
//! The boardloader is not published, so sector 0 holds our stand-in
//! ([`direct`]), which leaves [`handoff`] (the clock tree, the RNG and the
//! OLED up) and enters the bootloader (or, with none given, the firmware:
//! direct boot, lower fidelity).
//!
//! Its face is the Safe 3 rev. B's: a 128x64 OLED and two buttons, and an
//! OPTIGA Trust M.

use alloc::boxed::Box;
use alloc::vec;
use alloc::vec::Vec;

use super::board::{Board, Spec};
use super::boot;
use super::direct::{self, Step};
use super::t2;
use crate::catalog::{Input, Model};
use crate::firmware::trezor::TrezorImage;
use crate::wallet::{EntropyCount, Frame, InputEvent, Wallet};
use crate::{Error, Result};

/// The MCU: rsemu's STM32F427VIT6.
const MCU: &str = "stm32f427";
/// The wiring.
const FRAGMENT: &str = include_str!("../../../machines/trezor-t2b1.board");
/// The TRNGs' device paths, in the catalog's order: the MCU's RNG, then the
/// OPTIGA's.
const ENTROPY: &[&str] = &["rng", "optiga"];
/// What the Safe 3 rev. A changes inside the MCU file: the I2C link
/// modelled one call per bus event, so the OPTIGA on I2C2 is reached through
/// the board's tap ([`super::tap`]) on the named bus. A transfer costs the
/// firmware the same virtual time either way (the MCU file's note on
/// `i2clink`), and nothing else sits on an I2C bus here.
const EDITS: &[crate::board::Edit] = &[crate::board::Edit {
    find: "  param i2clink = \"wired\"",
    replace: "  param i2clink = \"transactional\"",
    why: "the OPTIGA reached on the named bus i2c2",
}];

const FLASH_BASE: u32 = 0x0800_0000;
/// The board-capabilities block ([`boot::capabilities`]): the last 256
/// bytes of the boardloader's sectors 0–2, where firmware 2.5.2 and later
/// read it (the address from the image's code, as on the U5 boards).
const CAPABILITIES: u32 = 0x0800_bf00;
const RCC: u32 = 0x4002_3800;

/// The first part of what our boardloader stand-in leaves: the clock tree,
/// the clocks to the GPIO ports, CCM RAM and the RNG, the RNG running, the
/// FPU on (RM0090, ARMv7-M; the Model T's [`t2::HANDOFF`] without its
/// panel), and the OLED's pins and SPI.
pub const HANDOFF: &[Step] = &[
    Step::Word(RCC, 1 << 16),
    Step::Wait(RCC, 1 << 17),
    Step::Word(RCC + 0x04, 0x0740_5408),
    Step::Word(RCC, (1 << 16) | (1 << 24)),
    Step::Wait(RCC, 1 << 25),
    Step::Word(0x4002_3c00, 0x0000_0705),
    Step::Word(RCC + 0x08, 0x0000_9402),
    Step::Wait(RCC + 0x08, 0x8),
    Step::Word(RCC + 0x30, 0x0010_001f),
    Step::Word(RCC + 0x34, 1 << 6),
    Step::Word(0x5006_0800, 1 << 2),
    Step::Word(0xe000_ed88, 0x00f0_0000),
    // The OLED's pins and SPI4 as 2.13.1 leaves them (see [`handoff`]): SPI4
    // clocked (RCC_APB2ENR.SPI4EN, bit 13); PD1 (RES) high, PD0 (D/C) and
    // PD1 outputs; PE4 (CS) high, an output, PE2 and PE6 on AF5; SPI4 master
    // with SSOE, PCLK/16, enabled (CR2 = 0x4, CR1 = 0x15C).
    Step::Word(RCC + 0x44, 1 << 13),
    Step::Word(GPIOD + 0x14, 1 << 1),
    Step::Word(GPIOD, 0x0000_0005),
    Step::Word(GPIOE + 0x14, 1 << 4),
    Step::Word(GPIOE + 0x20, 0x0500_0500),
    Step::Word(GPIOE, 0x0000_2120),
    Step::Word(SPI4 + 0x04, 0x4),
    Step::Word(SPI4, 0x15c),
];

/// SysTick at 1 ms of the 168 MHz core, interrupt on (ARMv7-M B3.3). Last,
/// once the stub is done, as an interrupt in the stub would find no vector
/// table. Bootloader 2.1.4 waits on a tick count without starting SysTick
/// itself (it sat in a loop touching no peripheral for good); with this it
/// starts the firmware. So the boardloader leaves SysTick running [?];
/// 2.1.16 and later program it themselves.
const SYSTICK: &[Step] = &[
    Step::Word(0xe000_e014, 168_000 - 1),
    Step::Word(0xe000_e018, 0),
    Step::Word(0xe000_e010, 0x7),
];

const GPIOD: u32 = 0x4002_0c00;
const GPIOE: u32 = 0x4002_1000;
const SPI4: u32 = 0x4001_3400;

/// What our boardloader stand-in leaves: [`HANDOFF`], then the OLED
/// initialised as the firmware initialises it ([`super::t3::OLED_INIT`]:
/// 2.13.1 sends the Safe 3 rev. B's 25 bytes, byte for byte), with D/C low
/// and the select down, a byte at a time (RM0090, SPI: write `DR`, wait for
/// `RXNE`, read `DR`), then [`SYSTICK`].
///
/// Bootloader 2.1.4 (the one firmware 2.6.3–2.8.0 name) never sets up the
/// display: SPI4 unclocked, its pins at their reset values, and it waits on
/// SPI4 forever. So the boardloader leaves the OLED up, as on the Safe 3
/// rev. B [?]; 2.1.16 and later, and the firmware, set it up themselves.
pub fn handoff() -> Vec<Step> {
    let mut v = HANDOFF.to_vec();
    v.push(Step::Word(GPIOD + 0x18, 1 << 16));
    v.push(Step::Word(GPIOE + 0x18, 1 << (4 + 16)));
    for &b in super::t3::OLED_INIT {
        v.push(Step::Byte(SPI4 + 0x0c, b));
        v.push(Step::Wait(SPI4 + 0x08, 1));
        // A read of DR (a wait on no bits), which clears RXNE.
        v.push(Step::Wait(SPI4 + 0x0c, 0));
    }
    v.push(Step::Word(GPIOE + 0x18, 1 << 4));
    v.extend_from_slice(SYSTICK);
    v
}

/// How the board was started.
pub use t2::Boot;

/// A Safe 3 rev. A bootloader (`TRZB`, tag `T2B1`): its header length and
/// version.
pub fn bootloader(bytes: &[u8]) -> Option<(u32, [u8; 3])> {
    t2::bootloader_tagged(bytes, &[b"T2B1"])
}

/// The flash contents: the firmware as on the Model T, the bootloader (if
/// any) in sector 5, our stub in sector 0 entering `vectors` with
/// `FAULTMASK` set ([`direct::image_masked`]), as every stage of the chain
/// hands over. From the image's code: the jump of bootloaders 2.1.4
/// (`0x0802D646`), 2.1.16 (`0x0802C218`) and 2.1.18 (`0x0802F2C8`) runs
/// `cpsid f` first, and the reset handlers of all three (`0x0802F67A` in
/// 2.1.18) and of the firmware end their RAM set-up with `cpsie f`. With
/// [`SYSTICK`] running, an unmasked entry lets the first tick land while a
/// reset handler still zeroes RAM (the Model T's *Direct boot of 2.4+*).
fn flash_image(bytes: &[u8], bootloader_image: Option<&[u8]>, vectors: u32) -> Result<Vec<u8>> {
    let mut flash = t2::firmware_flash(bytes)?;
    if let Some(bl) = bootloader_image {
        boot::place(&mut flash, FLASH_BASE, t2::BOOTLOADER_BASE, bl)?;
    }
    let stub = direct::image_masked(FLASH_BASE, vectors, &handoff());
    boot::place(&mut flash, FLASH_BASE, FLASH_BASE, &stub)?;
    boot::place(
        &mut flash,
        FLASH_BASE,
        CAPABILITIES,
        &boot::capabilities(b"T2B1"),
    )?;
    Ok(flash)
}

/// Build a Safe 3 rev. A. `bootloader`: `None` or an empty slice boots
/// directly; otherwise a bootloader file (`bootloader-t2b1-<v>.bin`).
pub(crate) fn open(
    model: &'static Model,
    bytes: &[u8],
    img: &TrezorImage,
    bootloader_image: Option<&[u8]>,
    seed: Option<u64>,
    engine: crate::wallet::Engine,
) -> Result<Box<dyn Wallet>> {
    Ok(Box::new(build(
        model,
        bytes,
        img,
        bootloader_image,
        seed,
        engine,
    )?))
}

fn build(
    model: &'static Model,
    bytes: &[u8],
    img: &TrezorImage,
    bootloader_image: Option<&[u8]>,
    seed: Option<u64>,
    engine: crate::wallet::Engine,
) -> Result<SafeF4> {
    let (flash, how) = match bootloader_image {
        Some(bl) if !bl.is_empty() => {
            let (hdr, version) = bootloader(bl).ok_or(Error::BadImage(
                "not a Safe 3 rev. A bootloader (TRZB, tag T2B1)",
            ))?;
            let flash = flash_image(bytes, Some(bl), t2::BOOTLOADER_BASE + hdr)?;
            (flash, Boot::Stock { version })
        }
        _ => (
            flash_image(bytes, None, t2::FIRMWARE_BASE + img.code_offset)?,
            Boot::Direct,
        ),
    };
    let board = Board::build(Spec {
        name: model.id,
        mcu: MCU,
        edits: EDITS,
        fragment: FRAGMENT,
        media: vec![("firmware", flash)],
        entropy: ENTROPY,
        touch: None,
        usb: Some("usbhs"),
        seed,
        engine,
        optiga: Some("i2c2"),
        buttons: true,
    })?;
    Ok(SafeF4 { model, board, how })
}

/// A running Safe 3 rev. A.
#[derive(Debug)]
pub struct SafeF4 {
    model: &'static Model,
    board: Board,
    how: Boot,
}

impl SafeF4 {
    /// How it was started.
    pub fn boot(&self) -> &Boot {
        &self.how
    }

    /// A debugger's read of a word of the MCU's address space.
    pub fn peek32(&self, addr: u32) -> Option<u32> {
        self.board.peek32(addr)
    }
}

impl Wallet for SafeF4 {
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
        if let InputEvent::Button { index, down } = ev {
            let labels = self.model.input.iter().find_map(|i| match i {
                Input::Buttons(l) => Some(*l),
                _ => None,
            });
            if let Some(name) = labels.and_then(|l| l.get(usize::from(index))) {
                self.board.press(name, down);
            }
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

    fn power_cycle(&mut self) -> Result<()> {
        self.board.power_cycle();
        Ok(())
    }

    fn load_board(&mut self, bytes: &[u8]) -> Result<()> {
        self.board.load(self.model.id, bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// rsemu#232, fixed in 0.0.32: the board file's `wire gpiod.p9 ->
    /// optiga.rst` reaches the part. PD9 driven low holds it in reset,
    /// driven high lets it go; nothing in wltemu stands in for the pin.
    #[test]
    fn pd9_low_holds_the_optiga_in_reset() {
        let flash = flash_image(&[0u8; 0x1000], None, t2::FIRMWARE_BASE + 0x400).unwrap();
        let mut board = Board::build(Spec {
            name: "trezor-t2b1",
            mcu: MCU,
            edits: EDITS,
            fragment: FRAGMENT,
            media: vec![("firmware", flash)],
            entropy: ENTROPY,
            touch: None,
            usb: Some("usbhs"),
            seed: None,
            engine: crate::wallet::Engine::default(),
            optiga: Some("i2c2"),
            buttons: true,
        })
        .unwrap();
        board.run_for(1_000_000).unwrap();
        assert!(!board.optiga_held_in_reset(), "pulled up at power-on");
        // GPIOD clocked (RCC_AHB1ENR.GPIODEN), PD9 an output (MODER 01),
        // driven low (ODR), as the firmware's OPTIGA start-up does.
        board.poke32(RCC + 0x30, 1 << 3);
        board.poke32(GPIOD + 0x14, 0);
        board.poke32(GPIOD, 1 << 18);
        board.run_for(1_000_000).unwrap();
        assert!(board.optiga_held_in_reset());
        board.poke32(GPIOD + 0x14, 1 << 9);
        board.run_for(1_000_000).unwrap();
        assert!(!board.optiga_held_in_reset());
    }
}
