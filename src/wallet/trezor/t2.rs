//! The Trezor Model T (T2T1): rsemu's STM32F427VI with the board wiring in
//! `machines/trezor-t2t1.board`.
//!
//! # Direct boot (lower fidelity)
//!
//! A published Model T image is the vendor header (`TRZV`) and firmware
//! header (`TRZF`) followed by the code; it carries neither the boardloader
//! nor the bootloader, and no first-party binary of either is published
//! (docs/wallets/trezor.md, *Boot*). So the board does not run the real boot
//! chain. Instead:
//!
//! * the image is programmed where its own pointers say it runs: the vendor
//!   header at `0x08040000`, so the vector table, right after the two
//!   headers, at `0x08041600` for every release seen. Established black-box:
//!   the literal pools hold absolute pointers to strings at the file offset
//!   that base implies, and the reset vector falls inside the code. Only the
//!   first 768 KiB go there, up to the end of flash bank 1; the rest of the
//!   image goes at `0x08120000` ([`FIRMWARE_HIGH`]), as its own pointers
//!   into bank 2 show;
//! * sector 0 (`0x08000000`, where the boardloader would be) holds our
//!   direct-boot stub ([`direct`]) with the Model T's hand-off table
//!   [`HANDOFF`]: the peripheral state the firmware expects a bootloader to
//!   leave, then a jump to its reset vector with `FAULTMASK` set, as the
//!   bootloader jumps ([`direct::image_masked`]);
//! * the bootloader's sectors stay erased.
//!
//! What a real boot chain does and this does not: verify signatures, show the
//! bootloader's screens, hand over any state in RAM, and set the flash option
//! bytes and write protection.

use alloc::boxed::Box;
use alloc::vec;
use alloc::vec::Vec;

use super::board::{Board, Spec};
use super::boot;
use super::direct::{self, Step};
use crate::catalog::Model;
use crate::firmware::trezor::TrezorImage;
use crate::wallet::{EntropyCount, Frame, InputEvent, Wallet};
use crate::{Error, Result};

/// The MCU: rsemu's STM32F427VIT6 with the ST7789V on the FMC's NE1.
const MCU: &str = "stm32f427";
/// The wiring.
const FRAGMENT: &str = include_str!("../../../machines/trezor-t2t1.board");
/// The RNG's device path.
const ENTROPY: &[&str] = &["rng"];
/// The touch port the fragment's FT6x06 opens.
const TOUCH: &str = "touch";
/// What the Model T changes inside the MCU file: the ST7789V drives its
/// tearing-effect output, which the firmware waits on before it draws. The
/// clock stands for the part's internal oscillator, 10 MHz nominal (ST7789VW
/// §9.2.18 note 1); it is not derived from the HSE on the board, but the
/// machine language takes a clock from an oscillator it has.
const EDITS: &[crate::board::Edit] = &[crate::board::Edit {
    find: "    width     = 240\n    height    = 240\n  }\n  map fmcbus",
    replace: "    width     = 240\n    height    = 240\n    te        = true\n    clock     = hse * 5 / 4\n  }\n  map fmcbus",
    why: "the ST7789V's tearing-effect output",
}];

/// The flash array: 2 MiB from `0x08000000`.
const FLASH_BASE: u32 = 0x0800_0000;
const FLASH_SIZE: usize = 2 << 20;
/// Where the vendor header of a firmware image sits (sector 6), and how much
/// of the image goes there: sectors 6-11, up to the end of bank 1.
pub const FIRMWARE_BASE: u32 = 0x0804_0000;
const FIRMWARE_LOW_LEN: usize = 0xc_0000;
/// Where the rest of the image goes: sector 17 of bank 2 onwards
/// (`0x08120000`), not straight after the first part. Black-box: in 2.13.1,
/// 10048 pointers into bank 2 land on the start of a string with this
/// layout, 401 with the image contiguous (and with any other gap tried).
pub const FIRMWARE_HIGH: u32 = 0x0812_0000;

/// The hand-off table (see [`direct`]): what the firmware finds already set
/// up when a bootloader starts it, as observed black-box (it uses these
/// blocks without configuring them). Values are RM0090's.
pub const HANDOFF: &[Step] = &[
    // Clock tree: HSE on, PLL from HSE at M=8, N=336, P=2, Q=7 (168 MHz from
    // the 8 MHz crystal of rsemu's board, 48 MHz for USB, SDIO and the RNG),
    // five wait states, AHB /1, APB1 /4, APB2 /2, then SYSCLK from the PLL
    // (RM0090 6.3.1-6.3.3, 3.5.1).
    Step::Word(RCC, 1 << 16),
    Step::Wait(RCC, 1 << 17),
    Step::Word(RCC + 0x04, 0x0740_5408),
    Step::Word(RCC, (1 << 16) | (1 << 24)),
    Step::Wait(RCC, 1 << 25),
    Step::Word(0x4002_3c00, 0x0000_0705),
    Step::Word(RCC + 0x08, 0x0000_9402),
    Step::Wait(RCC + 0x08, 0x8),
    // Clocks to GPIOA-E, CCM RAM, the RNG and the FMC (6.3.10-6.3.12).
    Step::Word(RCC + 0x30, 0x0010_001f),
    Step::Word(RCC + 0x34, 1 << 6),
    Step::Word(RCC + 0x38, 1),
    // The RNG running (RNG_CR.RNGEN, 24.4.1).
    Step::Word(0x5006_0800, 1 << 2),
    // The FMC's pins: D0-D7 on PD14, PD15, PD0, PD1, PE7-PE10, NOE PD4, NWE
    // PD5, NE1 PD7, A16 (the panel's D/CX) PD11, all AF12 (the STM32F427
    // datasheet's alternate-function table). PD12 stays an input: the
    // panel's TE line (black-box: the firmware polls it before a frame).
    Step::Word(GPIOD, 0xa080_8a0a),
    Step::Word(GPIOD + 0x20, 0xc0cc_00cc),
    Step::Word(GPIOD + 0x24, 0xcc00_c000),
    Step::Word(GPIOE, 0x002a_8000),
    Step::Word(GPIOE + 0x20, 0xc000_0000),
    Step::Word(GPIOE + 0x24, 0x0000_0ccc),
    // NE1 as an 8-bit SRAM-type bank with writes enabled (RM0090 37.5.6).
    Step::Word(0xa000_0000, 0x0000_1081),
    Step::Word(0xa000_0004, 0x0010_0602),
    // The panel awake and on, 16-bit colour, its tearing-effect output on
    // in V-blank mode (ST7789V datasheet: SLPOUT 11h, COLMOD 3Ah = 55h, TEON
    // 35h with TEM = 0, DISPON 29h); the firmware draws without doing this,
    // and bootloaders 2.1.4 and 2.1.8 wait on TE without turning it on.
    Step::Byte(LCD_CMD, 0x11),
    Step::Byte(LCD_CMD, 0x3a),
    Step::Byte(LCD_DATA, 0x55),
    Step::Byte(LCD_CMD, 0x35),
    Step::Byte(LCD_DATA, 0x00),
    Step::Byte(LCD_CMD, 0x29),
    // The FPU on (CPACR CP10/CP11 full access, ARMv7-M B3.2.20): later
    // releases execute FP instructions without enabling it (a NOCP UsageFault
    // otherwise).
    Step::Word(0xe000_ed88, 0x00f0_0000),
    // SysTick at 1 ms of the 168 MHz core (ARMv7-M B3.3): the firmware's
    // delays count its interrupts and it does not start it itself. The
    // stub jumps with FAULTMASK set, so the first tick waits for the
    // firmware's `cpsie f`, after its RAM set-up (2.4 and 2.5 otherwise
    // took it while `.data` was still zero and stopped on
    // "drbg_initialized").
    Step::Word(0xe000_e014, 168_000 - 1),
    Step::Word(0xe000_e018, 0),
    Step::Word(0xe000_e010, 0x7),
];

const GPIOD: u32 = 0x4002_0c00;
const GPIOE: u32 = 0x4002_1000;
/// The panel's command and data addresses: NE1, with A16 (D/CX) low or high.
const LCD_CMD: u32 = 0x6000_0000;
const LCD_DATA: u32 = 0x6001_0000;

const RCC: u32 = 0x4002_3800;

/// What the stock bootloader finds when the boardloader starts it, in the
/// boot path with a bootloader. The boardloader is not published either, so
/// our stub ([`direct`]) stands in for it. Black-box: with this, bootloaders
/// 2.0.2 to 2.1.16 draw and start the firmware; 2.1.16 needs only the clock
/// tree and NE1, the older ones also the panel awake and the FPU on, and
/// 2.0.2 and 2.0.3 SysTick running too: they wait on a tick count in CCM RAM
/// (`0x100009f4`, which only their SysTick handler increments) and program
/// no SysTick register (no `0xe000e01x` literal in either image), so without
/// it they spin there for good on a black screen, as the Safe 3 rev. A's
/// bootloader 2.1.4 does ([`super::t2b1`]). So the boardloader leaves SysTick
/// running [?], and the stand-in is all of [`HANDOFF`]; later bootloaders
/// program SysTick over it.
pub fn boardloader_handoff() -> Vec<Step> {
    HANDOFF.to_vec()
}

/// Where a Model T bootloader goes (sector 5), and the most it may take.
pub const BOOTLOADER_BASE: u32 = 0x0802_0000;
const BOOTLOADER_MAX: usize = 0x2_0000;
/// The bootloader image's header magic.
const TRZB: &[u8; 4] = b"TRZB";

/// How the board was started.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Boot {
    /// A stock bootloader runs (behind our boardloader stand-in) and checks
    /// and starts the firmware.
    Stock {
        /// Its version, from its header.
        version: [u8; 3],
    },
    /// Direct boot: no bootloader, our stub enters the firmware.
    Direct,
}

/// A Model T bootloader image: `TRZB`, its header length at +4 (the vector
/// table follows the header), its version at +16, and a model tag at +24
/// that is `T2T1` or zero (older ones). Established from the files
/// `data.trezor.io/bootloader/t2t1/` serves (docs/firmware.md).
pub fn bootloader(bytes: &[u8]) -> Option<(u32, [u8; 3])> {
    bootloader_tagged(bytes, &[b"T2T1", &[0; 4]])
}

/// A bootloader for sector 5 of an F4 Trezor whose model tag (+24) is one
/// of `tags`.
pub(crate) fn bootloader_tagged(bytes: &[u8], tags: &[&[u8; 4]]) -> Option<(u32, [u8; 3])> {
    if !bytes.starts_with(TRZB) || bytes.len() > BOOTLOADER_MAX {
        return None;
    }
    let tag = bytes.get(24..28)?;
    if !tags.iter().any(|t| tag == t.as_slice()) {
        return None;
    }
    let hdr = u32::from_le_bytes(bytes.get(4..8)?.try_into().ok()?);
    let v = bytes.get(16..19)?;
    ((hdr as usize) < bytes.len()).then_some((hdr, [v[0], v[1], v[2]]))
}

/// The flash contents a Model T starts from with `bytes` installed and
/// direct boot.
pub fn flash_image(img: &TrezorImage, bytes: &[u8]) -> Result<Vec<u8>> {
    flash_image_with(img, bytes, HANDOFF)
}

/// The firmware placed in a blank array (both halves; see [`FIRMWARE_HIGH`]).
pub(crate) fn firmware_flash(bytes: &[u8]) -> Result<Vec<u8>> {
    let mut flash = vec![0xFFu8; FLASH_SIZE];
    let (low, high) = bytes.split_at(bytes.len().min(FIRMWARE_LOW_LEN));
    boot::place(&mut flash, FLASH_BASE, FIRMWARE_BASE, low)?;
    boot::place(&mut flash, FLASH_BASE, FIRMWARE_HIGH, high)?;
    Ok(flash)
}

/// [`flash_image`] with another hand-off table (a bring-up aid).
pub fn flash_image_with(img: &TrezorImage, bytes: &[u8], handoff: &[Step]) -> Result<Vec<u8>> {
    let mut flash = firmware_flash(bytes)?;
    let stub = direct::image_masked(FLASH_BASE, FIRMWARE_BASE + img.code_offset, handoff);
    if stub.len() > 0x4000 {
        return Err(Error::BadImage(
            "the hand-off table does not fit in sector 0",
        ));
    }
    boot::place(&mut flash, FLASH_BASE, FLASH_BASE, &stub)?;
    Ok(flash)
}

/// The flash contents with a stock bootloader in sector 5 and our
/// boardloader stand-in in sector 0.
pub fn flash_image_stock(bytes: &[u8], bootloader_image: &[u8]) -> Result<Vec<u8>> {
    let (hdr, _) = bootloader(bootloader_image)
        .ok_or(Error::BadImage("not a Model T bootloader (TRZB, tag T2T1)"))?;
    let mut flash = firmware_flash(bytes)?;
    boot::place(&mut flash, FLASH_BASE, BOOTLOADER_BASE, bootloader_image)?;
    let vectors = BOOTLOADER_BASE + hdr;
    let stub = direct::image_masked(FLASH_BASE, vectors, &boardloader_handoff());
    boot::place(&mut flash, FLASH_BASE, FLASH_BASE, &stub)?;
    Ok(flash)
}

/// Build a Model T. `bootloader`: `None` or an empty slice boots directly
/// (no Model T image carries its bootloader in a form we can lift out);
/// otherwise a bootloader file (`bootloader-t2t1-<v>.bin`).
pub(crate) fn open(
    model: &'static Model,
    bytes: &[u8],
    img: &TrezorImage,
    bootloader_image: Option<&[u8]>,
    seed: Option<u64>,
    engine: crate::wallet::Engine,
) -> Result<Box<dyn Wallet>> {
    let (flash, how) = match bootloader_image {
        Some(bl) if !bl.is_empty() => {
            let (_, version) = bootloader(bl)
                .ok_or(Error::BadImage("not a Model T bootloader (TRZB, tag T2T1)"))?;
            (flash_image_stock(bytes, bl)?, Boot::Stock { version })
        }
        _ => (flash_image(img, bytes)?, Boot::Direct),
    };
    let board = Board::build(Spec {
        name: model.id,
        mcu: MCU,
        edits: EDITS,
        fragment: FRAGMENT,
        media: vec![("firmware", flash)],
        entropy: ENTROPY,
        touch: Some(TOUCH),
        usb: Some("usbhs"),
        seed,
        engine,
        optiga: None,
        buttons: false,
    })?;
    Ok(Box::new(ModelT { model, board, how }))
}

/// A running Model T.
#[derive(Debug)]
pub struct ModelT {
    model: &'static Model,
    board: Board,
    how: Boot,
}

impl ModelT {
    /// How it was started.
    pub fn boot(&self) -> &Boot {
        &self.how
    }
}

impl Wallet for ModelT {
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
        self.board.save("trezor-t2t1/1")
    }

    fn power_cycle(&mut self) -> Result<()> {
        self.board.power_cycle();
        Ok(())
    }

    fn load_board(&mut self, bytes: &[u8]) -> Result<()> {
        self.board.load("trezor-t2t1/1", bytes)
    }
}
