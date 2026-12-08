//! Coinkite Coldcard boards (docs/wallets/coldcard.md).
//!
//! One rsemu machine per board generation, composed by [`crate::board`] from
//! rsemu's MCU machine and our wiring in `machines/coldcard-<gen>.board`.
//!
//! **Mk3** is built: rsemu's STM32L496RG (firewall enforced), the SSD1306
//! on SPI1, the numpad matrix, the SPI NOR on SPI2, the ATECC608A on UART4's
//! single-wire link, and the microSD slot. The release `.dfu` carries both the
//! application and the real bootloader, and both are programmed into flash,
//! so the stock boot chain runs from reset.
//!
//! **A Mk3 starts factory-fresh**: the pairing-secret page is erased and SE1
//! is unconfigured, so the stock bootloader provisions SE1 itself on its first
//! boot. It picks the pairing secret from the MCU's TRNG, writes and locks
//! SE1's configuration and data zones, commits the secret to flash, and asks
//! for a replug, which wltemu gives it ([`Coldcard::replug_if_asked`]). This
//! is route (A) of coldcard-emu `BOOTLOADER.md` §4.1, the ground truth for
//! what a provisioned unit holds.
//!
//! On every generation, [`se::Se1Tap`] sits on SE1's single wire and decodes
//! the traffic for bring-up (`WLTEMU_SE1=1`).
//!
//! **Mk4 and Mk5** are built, one board with two straps: rsemu's STM32L4S5VI,
//! the SSD1306 on SPI1, the numpad on its Mk4 pins, the ATECC608B on UART4's
//! single-wire link, the DS28C36B on I2C2, the ST25DV64KC on the bit-banged
//! I2C1, the PSRAM on OCTOSPI1 and the microSD slot. Plain Mk4+ releases carry
//! no bootloader, so these boot from a `-factory` image. Its bootloader
//! provisions both secure elements, writes the pairing secret and asks for a
//! replug, which wltemu gives it as it does the Mk3's; the second boot stops
//! where rsemu still falls short (docs/wallets/coldcard.md, "Bring-up
//! status").
//!
//! **Q** is built on the same MCU wiring, with the ST7789 on SPI1 and the
//! 10x6 keyboard, its STM32C011 GPU co-processor (rsemu's chip template,
//! [`gpu_template`]), the QR scanner ([`qr`]) and two microSD slots behind
//! a mux ([`sdmux`]; slot B is card slot 1) (docs/wallets/coldcard.md).
//! Its bootloader powers the unit off where the Mk4's asks for a replug; the
//! replug wltemu gives it stands for the press of POWER that follows.
//!
//! **Host I/O**, on every generation: the MCU's OTG FS core is on a USB bus
//! with wltemu's small host ([`super::usb`]) at the other end, which moves
//! 64-byte reports on the firmware's HID interface ([`Wallet::usb_send`],
//! [`Wallet::usb_take`]; `wltemu run --bridge ckcc` hands them to Coinkite's
//! tools). The microSD socket takes card images from the host
//! ([`Wallet::insert_card`], [`Wallet::card`], [`Wallet::eject_card`]), and
//! its card-detect switch drives the board's detect pin.

use alloc::boxed::Box;
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec;
use alloc::vec::Vec;

use rsemu::bus::swi::{SwiSlave, links};
use rsemu::core::Captured;
use rsemu::core::clock::GlobalTime;
use rsemu::core::entropy::EntropyMeter;
use rsemu::cpu::arm::v7m::ArmV7m;
use rsemu::dev::atmel::atecc::Atecc;
use rsemu::dev::keypad::{DEFAULT_KEYPAD_PORT, Keys, keys};
use rsemu::dev::medium::{self, MediaPort};
use rsemu::dev::sd::slots::Slot;
use rsemu::host::display::panel::{PanelScanout, capture};
use rsemu::host::display::{PixelFormat, Scanout, Surface};
use rsemu::machine::{BuildOptions, Machine, catalog};

mod qr;
mod sdmux;
mod se;

use super::usb::{FRAME_NS, UsbHost};
use super::{EntropyCount, Frame, InputEvent, KeyTiming, Wallet, expect_dfuse};
use crate::catalog::{Input, Model};
use crate::firmware::Image;
use crate::{Error, Result};

/// The Mk3's MCU: rsemu's STM32L496RG, firewall enforced.
const MK3_MCU: &str = "stm32l496";
/// The Mk3 wiring.
const MK3_BOARD: &str = include_str!("../../machines/coldcard-mk3.board");
/// What the Mk3 changes inside the MCU file: UART4 is not a character port
/// but the host end of SE1's single-wire link (half-duplex, 230.4 kBaud 7N1,
/// one frame per token). `timing = "brr"` because the part reads its tokens
/// from pulse widths; `kernel-hz` is PCLK1 as the bootloader sets the clock
/// tree before it first talks to SE1 (80 MHz, hw-reference platform.md).
/// The UART drives `se1-host` and the part listens on `se1`: wltemu's
/// [`se::Se1Tap`] joins the two and decodes what crosses.
///
/// The MCU file's touch sensing controller stays as it is, with no
/// electrodes: the Mk3's numpad is a membrane matrix. v3.0.6 also carries a
/// TSC driver, for the Mk1's touch pad, and takes it only when its board
/// strap MARK2 (PA10) reads high, which it does not on a Mk3
/// (machines/coldcard-mk3.board).
const MK3_EDITS: &[crate::board::Edit] = &[crate::board::Edit {
    find: "object uart4   \"st.usart\" { clock = uartclk, variant = \"f7\", port = \"uart4\" }",
    replace: "object uart4   \"st.usart\" { clock = pclk1, variant = \"f7\", swi = \"se1-host\", timing = \"brr\", kernel-hz = 80000000 }",
    why: "SE1 is on UART4, single-wire",
}];
/// How a person presses the Mk3's numpad ([`Wallet::key_timing`]): held
/// 100 ms, 200 ms apart, and the next key only once the screen has stayed
/// still for 800 ms. Both of the Mk3's numpad drivers wake on a column edge
/// and only then scan; what they need, from the images' code:
///
/// * v3.0.6 (`mempad.py`) samples the matrix ten times at 200 Hz (TIM7)
///   and takes a key only when all ten saw it, then judges the scan from an
///   asyncio callback 60 ms after it began, and scans again for as long as
///   anything is down. The column interrupt is re-armed only by a scan that
///   finds the pad empty, so a key pressed before then raises no interrupt
///   and is lost. So a press must cover a whole scan (45 ms), and the next
///   press must wait out the scan that sees the release: two 60 ms rounds
///   of the asyncio loop, and the loop is late by however long the UI takes
///   to act on the key. 80 ms down and 120 ms apart loses the third key of
///   the self-test's numpad step; 80/200, 100/200 and 120/200 take every
///   key. Its PIN entry redraws in two steps about 650 ms apart (most of it
///   MicroPython's garbage collector), and a key pressed before the second
///   is lost, at any spacing below a second; hence the wait for the screen
///   (black-box, 2026-12-08).
/// * v3.2.1 and later scan at 60 Hz and debounce over three samples
///   (hw-reference input.md), which 80/120 already satisfies; the rest
///   costs them only time.
const MK3_KEY_TIMING: KeyTiming = KeyTiming {
    down_ns: 100_000_000,
    gap_ns: 200_000_000,
    settle_ns: 800_000_000,
};
/// The link the MCU's UART drives; the tap forwards it to the part's (`se1`).
const SE1_HOST_LINK: &str = "se1-host";
/// How long a unit that has just provisioned SE1 is left on its "Replug"
/// screen before wltemu power-cycles it, in ns of virtual time.
const REPLUG_AFTER_NS: u64 = 300_000_000;
/// How often, in virtual time, a unit that may yet ask for its replug is
/// looked at.
const REPLUG_POLL_NS: u64 = 10_000_000;
/// The device paths of the Mk3's TRNGs, in [`Model::entropy_sources`] order.
const MK3_ENTROPY: &[&str] = &["rng", "se1"];
/// The USB bus the MCU file's OTG FS core (`otgfs`, `usb.dwc2`) plugs its
/// device half into; wltemu's host sits on the other end of the cable.
const USB_BUS: &str = "usb";
/// The interface class the host moves packets on: HID (USB HID 1.11 §4.1,
/// class code 3). Stock firmware's ckcc transport and CatCard's own are both
/// a HID interface with a 64-byte interrupt IN and OUT endpoint (hw-reference
/// usb-ckcc-protocol.md §1.1, CatCard docs/USB.md), and either may sit beside
/// another interface (mass storage, a CCID reader).
const USB_CLASS_HID: u8 = 0x03;
/// The card slot the MCU file's SDMMC1 looks in (its `sd-slot` parameter's
/// default), and the bay of the board's `sd.card` socket.
const SD_SLOT: &str = "sd0";
const SD_BAY: &str = "card";
/// The Q's two sockets' own card slots, A and B, which its SD_MUX switches
/// onto SDMMC1's (machines/coldcard-q1.board, sdmux.rs).
const Q1_SD_SLOTS: [&str; 2] = ["sd-a", "sd-b"];

/// Flash: where the array starts, and how big it is on the Mk3 (1 MiB).
const FLASH_BASE: u32 = 0x0800_0000;
const MK3_FLASH: usize = 1 << 20;
/// The Mk3's SPI NOR (MX25L8006E, 8 Mbit).
const MK3_NOR: usize = 1 << 20;

/// The Mk4's and Mk5's MCU: rsemu's STM32L4S5VI (rsemu#63).
const MK4_MCU: &str = "stm32l4s5";
/// The Mk4/Mk5 wiring.
const MK4_BOARD: &str = include_str!("../../machines/coldcard-mk4.board");
/// The Mk4's UART4 edit, as the Mk3's: SE1's single-wire link. The kernel
/// clock is PCLK1 at the 120 MHz the Mk4 bootloader sets (HSE 8 MHz, M=2,
/// N=60, R=2, APB1 /1; hw-reference platform.md §1).
const MK4_EDITS: &[crate::board::Edit] = &[crate::board::Edit {
    find: "object uart4   \"st.usart\" { clock = uartclk, variant = \"u5\", port = \"uart4\" }",
    replace: "object uart4   \"st.usart\" { clock = pclk1, variant = \"u5\", swi = \"se1-host\", timing = \"brr\", kernel-hz = 120000000 }",
    why: "SE1 is on UART4, single-wire",
}];
/// The Mk5 is the Mk4 board with its panel mounted the other way round,
/// STRAP_MK5 (PE0) tied low (hw-reference gpio.md, display.md), and an
/// SSD1309-style controller (machines/coldcard-mk4.board).
const MK5_PARAMS: &[(&str, &str)] = &[
    ("oled-mount", "normal"),
    ("strap-mk5", "down"),
    ("oled-variant", "ssd1309"),
];
/// The device paths of the Mk4/Mk5 TRNGs, in [`Model::entropy_sources`]
/// order: the STM32 RNG, SE1, SE2.
const MK4_ENTROPY: &[&str] = &["rng", "se1", "se2"];
/// The Q wiring, on the same MCU and with the same UART4 edit.
const Q1_BOARD: &str = include_str!("../../machines/coldcard-q1.board");
/// The Mk4's edits, and the Q's battery on the ADC (hw-reference power.md):
/// VIN_SENSE is PA1 behind a /2 divider, ADC1 channel 6 on the L4S5
/// (DS12024's pin table: PA1 = ADC1_IN6), and VDDA/VREF+ is the 3.3 V rail
/// (no separate reference). The cells are 3.3 V [?], so 1650 mV at the pin:
/// the reference supply the factory self-test's battery test asks for
/// ("Connect 3.3v reference cells"; it shows "VIN Sense reads: 4.5 volts"
/// and waits at 4.5 V, the level of a fresh 3xAAA pack). Fixed: no charge
/// or discharge. The stock firmware converts channel 6 for it (`SQR1.SQ1` =
/// 6 during the test, read black-box). rsemu's `st.adc` converts entry n of
/// `adc1-mv` for channel n; the others keep the model's mid-scale default.
const Q1_EDITS: &[crate::board::Edit] = &[
    MK4_EDITS[0],
    // USART2 to the QR scanner's link (qr.md §3.1), clocked as UART4 is:
    // characters take the time BRR gives them at the 120 MHz PCLK1.
    crate::board::Edit {
        find: "object usart2  \"st.usart\" { clock = uartclk, variant = \"u5\", port = console }",
        replace: "object usart2  \"st.usart\" { clock = pclk1, variant = \"u5\", link = \"qr\", timing = \"brr\" }",
        why: "USART2 wired to the QR scanner",
    },
    crate::board::Edit {
        find: "object adc \"st.adc\" { adcs = 1 }",
        replace: "object adc \"st.adc\" { adcs = 1, vdda-mv = 3300, adc1-mv = [0, 1650, 1650, 1650, 1650, 1650, 1650] }",
        why: "the Q's battery on VIN_SENSE (PA1, ADC1_IN6)",
    },
];
/// How a board instantiates the Q's GPU co-processor (machines/coldcard-q1.board).
const GPU_INSTANCE: &str = "instance gpu = stm32c011(";
/// The scheduler quantum on a board with the Q's GPU, in ns of virtual
/// time (rsemu's default is 1 ms). The two chips run in turns, a quantum
/// each, and the C011 serves its I2C by polling, holding SCL low (a clock
/// stretch) until it gets round to it. With 1 ms turns the main firmware's
/// bit-banged transactions to it were lost: after the first, every `v`
/// (version) read back `FF`, as if the GPU never saw the command, and the
/// self-test died in `get_version` (docs/wallets/coldcard.md, "The Q's
/// GPU"). With 20 us turns each command is answered on the first read, as
/// gpu.md describes the bench, at no cost in host time worth measuring.
const GPU_QUANTUM_NS: u64 = 20_000;
/// The file the board includes for the C011: rsemu's `stm32c011` chip
/// template, which it ships behind `machine-stm32c011` (rsemu#186) and
/// serves through `catalog::ShippedIncludes`.
const GPU_CHIP_FILE: &str = "stm32c011-chip.machine";
/// The instance name the Q board gives the C011, which a `map`'s bridge
/// inside the template has to be written with ([`gpu_template`]).
const GPU_NAME: &str = "gpu";
/// The `cycles` of the C011's APB bridge ([`gpu_template`]): 4, where the
/// AMBA minimum is 2, because rsemu 0.0.29's `amba.apb-bridge` posts every
/// write, as a Cortex-M3/M4 write buffer does, and a Cortex-M0+ has no
/// write buffer: its store to `SPI_DR` holds the core for the whole
/// transfer. Measured on the Q (2026-12-08): a 2-cycle bridge with writes
/// held (a local rsemu change) and this 4-cycle posted one both leave every
/// GPU byte whole; a 2- or 3-cycle posted one still cuts some.
const GPU_APB_CYCLES: u32 = 4;

/// rsemu's C011 chip template with its APB peripherals behind an AHB-to-APB
/// bridge (rsemu's `amba.apb-bridge`).
///
/// STOP-GAP (rsemu#217): the shipped template maps every peripheral straight
/// into the core's space, so a Cortex-M0+ load of an APB register costs
/// what a load from SRAM does. On the C011 the APB is behind a bridge
/// (RM0490 §2.1, Figure 1), and an APB transfer is two PCLK cycles at the
/// least (AMBA APB, ARM IHI 0024 §3). The Q's GPU firmware depends on that
/// cost: it releases the panel's CS as soon as its SPI Tx FIFO reads empty
/// (`FTLVL` = 00, from the GPU image's code, not `BSY`), while the last
/// byte is still shifting out, and the ST7789 drops a byte CS cuts short
/// (ST7789VW §8.5). Without the bridge the CS edge lands five to seven bits
/// into the byte and the GPU's CASET, RASET and RAMWR are lost, so its
/// cursor and bar pixels go into whatever window the main MCU set last
/// (docs/wallets/coldcard.md, "The Q's GPU"). Goes when rsemu's template
/// has its bridge and the bridge holds an M0+'s writes.
fn gpu_template() -> Result<String> {
    let text = catalog::template(GPU_CHIP_FILE).ok_or(Error::Unimplemented(
        "rsemu's stm32c011 chip template is not compiled in",
    ))?;
    let mut out = String::with_capacity(text.len() + 2048);
    let mut bridge = false;
    for line in text.lines() {
        let words: Vec<&str> = line.split_whitespace().collect();
        if let ["map", "mem", addr, ..] = words.as_slice() {
            if !bridge {
                out += &alloc::format!(
                    "  object apb \"amba.apb-bridge\" {{ clock = pclk, cycles = {GPU_APB_CYCLES} }}\n"
                );
                bridge = true;
            }
            let apb = addr
                .strip_prefix("0x")
                .and_then(|h| u64::from_str_radix(h, 16).ok())
                .is_some_and(|a| (0x4000_0000..0x4002_0000).contains(&a));
            out += line;
            if apb && !line.contains('{') {
                out += &alloc::format!(" {{ bridge = \"{GPU_NAME}.apb\" }}");
            }
            out.push('\n');
            continue;
        }
        out += line;
        out.push('\n');
    }
    if !bridge {
        return Err(Error::Unimplemented(
            "rsemu's stm32c011 chip template has no memory map to bridge",
        ));
    }
    Ok(out)
}

/// The host port of the Q's power-path switch (machines/coldcard-q1.board).
const POWER_PATH: &str = "power-path";
/// The L4S5VI's flash: 2 MiB.
const MK4_FLASH: usize = 2 << 20;

/// Where the application element of a release must sit, per generation.
fn app_base(model: &Model) -> u32 {
    match model.internal {
        "mk3" => 0x0800_8000,
        _ => 0x0802_0000,
    }
}

/// The elements of `boot` (another release's DfuSe file) that cover no byte
/// of `image`'s: on a Coldcard, its bootloader element. This is how a
/// firmware that ships without a bootloader, such as CatCard, runs on the
/// stock bootloader of a release (docs/wallets/coldcard.md, CatCard).
fn boot_elements(
    image: &crate::firmware::dfuse::DfuSe,
    boot: &[u8],
) -> Result<Vec<crate::firmware::dfuse::Element>> {
    let boot = crate::firmware::dfuse::parse(boot)?;
    let covered: Vec<(u64, u64)> = image
        .elements()
        .map(|e| {
            (
                u64::from(e.address),
                u64::from(e.address) + e.data.len() as u64,
            )
        })
        .collect();
    Ok(boot
        .elements()
        .filter(|e| {
            let (lo, hi) = (
                u64::from(e.address),
                u64::from(e.address) + e.data.len() as u64,
            );
            !covered.iter().any(|&(a, b)| lo < b && a < hi)
        })
        .cloned()
        .collect())
}

pub(crate) fn open(
    model: &'static Model,
    image: Image,
    boot: Option<&[u8]>,
    engine: super::Engine,
) -> Result<Box<dyn Wallet>> {
    let dfu = expect_dfuse(image)?;
    if !dfu.elements().any(|e| e.address == app_base(model)) {
        return Err(Error::WrongModel);
    }
    match model.internal {
        "mk3" => {
            let extra = match boot {
                Some(b) => boot_elements(&dfu, b)?,
                None => Vec::new(),
            };
            // Erased flash reads 0xFF; each element lands at its own address.
            let mut flash = vec![0xFFu8; MK3_FLASH];
            for e in dfu.elements().chain(extra.iter()) {
                let off = e.address.checked_sub(FLASH_BASE).map(|o| o as usize);
                let range = off.and_then(|o| Some(o..o.checked_add(e.data.len())?));
                let range = range
                    .filter(|r| r.end <= MK3_FLASH)
                    .ok_or(Error::BadImage("element outside the Mk3 flash"))?;
                flash[range].copy_from_slice(&e.data);
            }
            let board = Board {
                mcu: MK3_MCU,
                edits: MK3_EDITS,
                wiring: MK3_BOARD,
                params: &[],
                entropy: MK3_ENTROPY,
            };
            let mut cc =
                Coldcard::build_with(model, board, flash, Some(vec![0xFFu8; MK3_NOR]), engine)?;
            cc.auto_replug = true;
            Ok(Box::new(cc))
        }
        "mk4" | "mk5" => {
            let flash = program(&dfu, MK4_FLASH)?;
            // A plain Mk4+ release is the application alone; the bootloader
            // ships in the `-factory` image of the same line (docs/firmware.md).
            if flash[..8].iter().all(|&b| b == 0xFF) {
                return Err(Error::BadImage(
                    "no bootloader at 0x08000000: a plain Mk4/Mk5 release carries the application only; open the -factory image of the same release",
                ));
            }
            let params = if model.internal == "mk5" {
                MK5_PARAMS
            } else {
                &[]
            };
            let mut cc = Coldcard::build_with(
                model,
                Board {
                    mcu: MK4_MCU,
                    edits: MK4_EDITS,
                    wiring: MK4_BOARD,
                    params,
                    entropy: MK4_ENTROPY,
                },
                flash,
                None,
                engine,
            )?;
            cc.auto_replug = true;
            Ok(Box::new(cc))
        }
        "q1" => {
            let flash = program(&dfu, MK4_FLASH)?;
            if flash[..8].iter().all(|&b| b == 0xFF) {
                return Err(Error::BadImage(
                    "no bootloader at 0x08000000: a plain Q release carries the application only; open the -factory image of the same release",
                ));
            }
            let mut cc = Coldcard::build_with(
                model,
                Board {
                    mcu: MK4_MCU,
                    edits: Q1_EDITS,
                    wiring: Q1_BOARD,
                    params: &[],
                    entropy: MK4_ENTROPY,
                },
                flash,
                None,
                engine,
            )?;
            cc.auto_replug = true;
            Ok(Box::new(cc))
        }
        _ => Err(Error::WrongModel),
    }
}

/// The Q's keyboard key for an [`InputEvent::Key`] code, as a name in the
/// `layout` of `machines/coldcard-q1.board`. Printable keys come as the
/// Unicode scalar of their main legend (lower-case letters, digits, `'`, `,`,
/// `.`, `/`, and space); the rest as the [`super::keys`] codes. Each code is
/// one physical key. The board applies no SHIFT or SYMBOL logic: the firmware
/// reads the modifiers from the matrix itself (hw-reference input.md). POWER
/// is not a matrix key. It is PWR_BTN on PB12, which the board leaves
/// unpressed.
fn q1_key(code: u32) -> Option<&'static str> {
    use super::keys;
    const LETTERS: [&str; 26] = [
        "a", "b", "c", "d", "e", "f", "g", "h", "i", "j", "k", "l", "m", "n", "o", "p", "q", "r",
        "s", "t", "u", "v", "w", "x", "y", "z",
    ];
    const DIGITS: [&str; 10] = ["0", "1", "2", "3", "4", "5", "6", "7", "8", "9"];
    let special = match code {
        keys::UP => Some("up"),
        keys::DOWN => Some("down"),
        keys::LEFT => Some("left"),
        keys::RIGHT => Some("right"),
        keys::ENTER => Some("enter"),
        keys::CANCEL => Some("cancel"),
        keys::BACKSPACE => Some("delete"),
        keys::TAB => Some("tab"),
        keys::SHIFT => Some("shift"),
        keys::SYM => Some("symbol"),
        keys::QR => Some("qr"),
        keys::NFC => Some("nfc"),
        keys::LAMP => Some("lamp"),
        _ => None,
    };
    if special.is_some() || code >= keys::BASE {
        return special;
    }
    let c = char::from_u32(code)?;
    Some(match c {
        'a'..='z' => LETTERS[usize::from(c as u8 - b'a')],
        '0'..='9' => DIGITS[usize::from(c as u8 - b'0')],
        '\'' => "quote",
        ',' => "comma",
        '.' => "period",
        '/' => "slash",
        ' ' => "space",
        _ => return None,
    })
}

/// Program every element of a release into an erased flash array of `size`
/// bytes: erased flash reads 0xFF, and each element lands at its own address.
fn program(dfu: &crate::firmware::dfuse::DfuSe, size: usize) -> Result<Vec<u8>> {
    let mut flash = vec![0xFFu8; size];
    for e in dfu.elements() {
        let off = e.address.checked_sub(FLASH_BASE).map(|o| o as usize);
        let range = off.and_then(|o| Some(o..o.checked_add(e.data.len())?));
        let range = range
            .filter(|r| r.end <= size)
            .ok_or(Error::BadImage("element outside the flash array"))?;
        flash[range].copy_from_slice(&e.data);
    }
    Ok(flash)
}

/// What one board generation is made of.
struct Board<'a> {
    /// rsemu's MCU machine.
    mcu: &'a str,
    /// The board's edits inside the MCU's statements.
    edits: &'a [crate::board::Edit],
    /// The board fragment (`machines/*.board`).
    wiring: &'a str,
    /// `param` overrides, for a model that is a strap of another's board.
    params: &'static [(&'static str, &'static str)],
    /// Device paths of the TRNGs, in [`Model::entropy_sources`] order.
    entropy: &'a [&'a str],
}

/// A running Coldcard.
pub struct Coldcard {
    model: &'static Model,
    machine: Machine,
    cpu: Arc<ArmV7m>,
    panel: PanelScanout,
    keys: Arc<Keys>,
    /// The Q's power-path switch: its one key held is external power off
    /// (NOT_BATTERY low). Unwired on the other boards.
    power_path: Arc<Keys>,
    surface: Surface,
    seen: u64,
    generation: u64,
    /// One rsemu entropy meter per catalog entropy source (None where the
    /// device has none).
    meters: Vec<Option<Arc<EntropyMeter>>>,
    /// Key labels, by the index [`InputEvent::Button`] carries.
    labels: &'static [&'static str],
    /// The Q's GPU co-processor's core (machines/coldcard-q1.board), for
    /// the diagnostics.
    gpu: Option<Arc<ArmV7m>>,
    /// The listener on SE1's wire.
    tap: Arc<se::Se1Tap>,
    /// SE1 itself.
    se1: Option<Arc<Atecc>>,
    /// Power-cycle the unit when its bootloader has provisioned it and asks
    /// for a replug ([`Coldcard::replug_if_asked`]).
    auto_replug: bool,
    /// The secrets page's state when last looked at.
    secrets_seen: Option<&'static str>,
    /// Virtual time spent on "Replug" so far, while the unit waits for one.
    replug_wait: Option<u64>,
    /// Power cycles wltemu has done for the unit by itself.
    replugs: u32,
    /// The PC on the other end of the USB cable.
    usb: UsbHost,
    /// The microSD socket's door (rsemu's removable-media port), and the
    /// slot SDMMC1 reads the card from. On the Q, slot A's socket and slot.
    sd_door: Option<MediaPort>,
    sd_slot: Arc<Slot>,
    /// The Q's slot B (door and slot), and the mux (SD_MUX) that puts one
    /// of its two sockets on SDMMC1 (sdmux.rs).
    sd_b: Option<(MediaPort, Arc<Slot>)>,
    sd_mux: Option<Arc<sdmux::Switch>>,
    /// The RF side of the ST25DV (rsemu's `st25dv-rf` door), on the boards
    /// with NFC.
    nfc: Option<Arc<rsemu::dev::st25dv::rf::Reader>>,
    /// The Q's QR scanner, the side of it the camera is (qr.rs).
    camera: Option<Arc<qr::Camera>>,
    /// Virtual time run since the secrets page was last looked at.
    since_replug_poll: u64,
}

impl core::fmt::Debug for Coldcard {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Coldcard")
            .field("model", &self.model.id)
            .field("generation", &self.generation)
            .finish()
    }
}

fn rs(e: rsemu::Error) -> Error {
    Error::Emulator(alloc::format!("{e}"))
}

impl Coldcard {
    /// Build `board` with `flash` as the MCU's flash array and `nor`, if the
    /// board has one, as the SPI NOR's contents.
    fn build_with(
        model: &'static Model,
        board: Board<'_>,
        flash: Vec<u8>,
        nor: Option<Vec<u8>>,
        engine: super::Engine,
    ) -> Result<Coldcard> {
        let Board {
            mcu,
            edits,
            wiring,
            params,
            entropy,
        } = board;
        let entry = catalog::machine(mcu).ok_or(Error::Unimplemented(
            "the MCU machine is not compiled into rsemu",
        ))?;
        let mut source = crate::board::compose_with(entry.source, edits, model.id, wiring)?;
        // A board with a second chip (the Q's GPU) instantiates rsemu's
        // `stm32c011` template, with its APB bridge ([`gpu_template`]).
        if wiring.contains(GPU_INSTANCE) {
            source = alloc::format!("{}\n{source}", gpu_template()?);
        }

        // Keep the core, for the diagnostics a bring-up lives on.
        let cores: Arc<Captured<ArmV7m>> = Arc::new(Captured::new());
        let kept = Arc::clone(&cores);
        let gpus: Arc<Captured<ArmV7m>> = Arc::new(Captured::new());
        let kept_gpu = Arc::clone(&gpus);
        let mut bindings = catalog::bindings().map_err(rs)?;
        let mut registry = catalog::registry().map_err(rs)?;
        let mut classes = catalog::classes();
        // The Q's scanner module, a wltemu part (qr.rs); the class is
        // there on every board, and only the Q's wiring has one.
        #[cfg(feature = "std")]
        let trace_qr = std::env::var_os("WLTEMU_QR").is_some();
        #[cfg(not(feature = "std"))]
        let trace_qr = false;
        let camera = Arc::new(qr::Camera::new(trace_qr));
        qr::install(
            &mut registry,
            &mut classes,
            &mut bindings,
            Arc::clone(&camera),
        )
        .map_err(rs)?;
        // The Q's microSD slot mux, a wltemu part (sdmux.rs), as the scanner.
        let muxes: Arc<Captured<sdmux::Switch>> = Arc::new(Captured::new());
        sdmux::install(
            &mut registry,
            &mut classes,
            &mut bindings,
            Arc::clone(&muxes),
        )
        .map_err(rs)?;
        bindings.replace("cpu.arm.v7m", move |props| {
            let cpu = Arc::new(crate::board::cortex_m(props, engine)?);
            // The main MCU's core, not the Q's GPU (a Cortex-M0+).
            let part = props.get("part").and_then(|v| v.as_str());
            if part == Some("cortex-m0plus") {
                kept_gpu.push(&cpu);
            } else {
                kept.push(&cpu);
            }
            Ok(cpu)
        });
        // SE1: keep the part, and splice the tap in between it and the UART.
        let parts: Arc<Captured<Atecc>> = Arc::new(Captured::new());
        let wire: Arc<Captured<dyn SwiSlave>> = Arc::new(Captured::new());
        let (kept_part, kept_wire) = (Arc::clone(&parts), Arc::clone(&wire));
        bindings.replace("atmel.atecc", move |props| {
            let part = Arc::new(Atecc::new(props)?);
            kept_part.push(&part);
            kept_wire.push(&part.swi());
            Ok(part)
        });
        #[cfg(feature = "std")]
        let print = std::env::var_os("WLTEMU_SE1").is_some();
        #[cfg(not(feature = "std"))]
        let print = false;
        let tap = Arc::new(se::Se1Tap::new(wire, print));
        let mut options = BuildOptions::new()
            .with_classes(classes)
            .with_bindings(bindings);
        for (name, value) in params {
            options = options.with_param(*name, *value);
        }
        options.realize.media.insert("firmware", flash);
        if wiring.contains(GPU_INSTANCE) {
            // The GPU ships blank; the main firmware installs its firmware.
            options.realize.media.insert("gpu-firmware", Vec::new());
            options.realize.scheduler.quantum = GlobalTime::from_nanos(GPU_QUANTUM_NS);
        }
        if let Some(nor) = nor {
            options.realize.media.insert("spiflash", nor);
        }
        capture::install(&mut options).map_err(rs)?;
        links::open(&options.realize.hosts, SE1_HOST_LINK)
            .and_then(|link| link.attach(Arc::clone(&tap) as Arc<dyn SwiSlave>))
            .map_err(rs)?;
        let keys = keys::open(&options.realize.hosts, DEFAULT_KEYPAD_PORT).map_err(rs)?;
        let power_path = keys::open(&options.realize.hosts, POWER_PATH).map_err(rs)?;
        // Both ends of the USB cable and of the card slot meet on these
        // names; open them first so they are ours too.
        let usb = UsbHost::with_class(
            rsemu::bus::usb::buses::open(&options.realize.hosts, USB_BUS, 1).map_err(rs)?,
            USB_CLASS_HID,
        );
        let q1_slots = wiring.contains(sdmux::CLASS_NAME);
        let sd_slot = rsemu::dev::sd::slots::open(
            &options.realize.hosts,
            if q1_slots { Q1_SD_SLOTS[0] } else { SD_SLOT },
        )
        .map_err(rs)?;
        let sd_slot_b = if q1_slots {
            Some(rsemu::dev::sd::slots::open(&options.realize.hosts, Q1_SD_SLOTS[1]).map_err(rs)?)
        } else {
            None
        };
        let nfc = rsemu::dev::st25dv::rf::open(
            &options.realize.hosts,
            rsemu::dev::st25dv::rf::DEFAULT_READER,
        )
        .map_err(rs)?;

        // WLTEMU_GPU_I2C=1: every address the main MCU puts on the GPU's
        // I2C bus, printed (a listener that acknowledges nothing).
        #[cfg(feature = "std")]
        if wiring.contains(GPU_INSTANCE) && std::env::var_os("WLTEMU_GPU_I2C").is_some() {
            source = source.replacen("i2c1-bus = \"gpu-i2c\"", "i2c1-bus = \"gpu-i2c-chip\"", 1);
            let chip =
                rsemu::bus::i2c::buses::open(&options.realize.hosts, "gpu-i2c-chip").map_err(rs)?;
            rsemu::bus::i2c::buses::open(&options.realize.hosts, "gpu-i2c")
                .and_then(|bus| bus.attach(Arc::new(GpuI2cWatch(chip, Arc::clone(&gpus)))))
                .map_err(rs)?;
        }
        let machine = rsemu::machine::build(model.id, &source, &registry, &options).map_err(rs)?;
        // The board's socket is built holding a blank card of the board's
        // capacity (`size` in machines/coldcard-*.board), so that later
        // insertions have a card of that size to load into (rsemu's
        // `sd.card` door copies an image into the card it has). Take it out
        // before the first instruction: a unit starts with an empty socket.
        // The Q has two sockets, A then B in the board's order.
        let mut sd_doors = medium::attached(&machine)
            .into_iter()
            .map(|a| a.port)
            .filter(|p| p.bay(SD_BAY).is_some());
        let sd_door = sd_doors.next();
        let sd_door_b = sd_doors.next();
        for door in sd_door.iter().chain(sd_door_b.iter()) {
            door.eject(SD_BAY).map_err(rs)?;
        }
        let sd_mux = muxes.last();
        if let Some(mux) = &sd_mux {
            mux.sync();
        }
        let cpu = cores
            .last()
            .ok_or(Error::Unimplemented("the board has no Cortex-M core"))?;
        let panel = capture::take(&options.realize.hosts)
            .ok_or(Error::Unimplemented("the board has no panel"))?;
        let info = panel.info();
        let surface = Surface::new(PixelFormat::RGBA8888, info.width, info.height);
        let labels = model
            .input
            .iter()
            .find_map(|i| match i {
                Input::Keypad(l) | Input::Buttons(l) => Some(*l),
                _ => None,
            })
            .unwrap_or(&[]);
        let meters = entropy
            .iter()
            .map(|path| machine.entropy_meter(path))
            .collect();
        let mut cc = Coldcard {
            meters,
            model,
            machine,
            cpu,
            gpu: gpus.last(),
            panel,
            keys,
            power_path,
            surface,
            seen: u64::MAX,
            generation: 0,
            labels,
            tap,
            se1: parts.last(),
            auto_replug: false,
            secrets_seen: None,
            replug_wait: None,
            replugs: 0,
            usb,
            sd_door,
            sd_slot,
            sd_b: sd_door_b.zip(sd_slot_b),
            sd_mux,
            nfc: nfc.is_bound().then_some(nfc),
            camera: wiring.contains(qr::CLASS_NAME).then_some(camera),
            since_replug_poll: 0,
        };
        cc.secrets_seen = cc.secrets();
        cc.refresh();
        Ok(cc)
    }

    /// Where the bootloader's per-device secrets page is, on the generations
    /// wltemu knows it for (hw-reference platform.md, `rom_secrets_t`).
    fn secrets_page(&self) -> Option<u32> {
        match self.model.internal {
            "mk3" => Some(0x0800_7800),
            "mk4" | "mk5" | "q1" => Some(0x0801_c000),
            _ => None,
        }
    }

    /// A factory-fresh unit's first boot ends with the bootloader asking for
    /// a power cycle ("Replug") once it has provisioned SE1 and committed the
    /// pairing secret: the secrets page turns `ok` during the run. Play the
    /// person at the bench: leave the screen up for a moment, then cut and
    /// restore power ([`Wallet::power_cycle`]).
    fn replug_if_asked(&mut self, ns: u64) {
        if !self.auto_replug {
            return;
        }
        let now = self.secrets();
        if now == Some("ok") && self.secrets_seen != Some("ok") {
            self.replug_wait = Some(0);
        }
        self.secrets_seen = now;
        if let Some(waited) = self.replug_wait {
            let waited = waited.saturating_add(ns);
            if waited >= REPLUG_AFTER_NS {
                self.replug_wait = None;
                self.replugs += 1;
                let _ = self.power_cycle();
            } else {
                self.replug_wait = Some(waited);
            }
        }
    }

    /// The state of the pairing secret, by the acceptance rules the
    /// bootloader applies at boot (platform.md): `blank` (all ones: it will
    /// self-provision), `zero` (bricked), `pending` (a secret without its
    /// complement: SE programming did not commit), `ok` (secret XOR complement
    /// is all ones), `corrupt`, or `no-se1-serial` (a secret, but SE1's
    /// serial number still erased). Read black-box from the flash array.
    fn secrets(&self) -> Option<&'static str> {
        let base = self.secrets_page()?;
        let mem = self.machine.space("mem")?;
        let mut b = [0u8; 80];
        mem.read_bytes(
            u64::from(base),
            &mut b,
            rsemu::core::space::MemAttrs::default(),
        )
        .ok()?;
        let (secret, check) = (&b[..32], &b[32..64]);
        // The SE1 serial number (offset 64): all ones means SE1 is not
        // configured yet, and the bootloader will configure and lock it.
        let serial = b[64..73].iter().all(|&x| x == 0xFF);
        Some(if secret.iter().all(|&x| x == 0xFF) {
            "blank"
        } else if serial {
            "no-se1-serial"
        } else if secret.iter().all(|&x| x == 0) {
            "zero"
        } else if check.iter().all(|&x| x == 0xFF) {
            "pending"
        } else if secret.iter().zip(check).all(|(a, c)| a ^ c == 0xFF) {
            "ok"
        } else {
            "corrupt"
        })
    }

    /// A microSD socket's door and card slot: slot 0 (the Q's A), or the
    /// Q's slot B as 1.
    fn door(&self, slot: usize) -> Result<(MediaPort, &Arc<Slot>)> {
        match (&self.sd_door, &self.sd_b, slot) {
            (Some(d), _, 0) => Ok((d.clone(), &self.sd_slot)),
            (_, Some((d, s)), 1) => Ok((d.clone(), s)),
            _ => Err(Error::Unimplemented("no such card slot on this board")),
        }
    }

    /// After a socket's card changed: the Q's mux puts the selected one on
    /// SDMMC1 again (sdmux.rs).
    fn sync_mux(&self) {
        if let Some(mux) = &self.sd_mux {
            mux.sync();
        }
    }

    /// Re-capture the panel if its content changed since the last capture.
    fn refresh(&mut self) {
        let now = self.panel.frame_counter();
        if now != self.seen {
            self.seen = now;
            self.panel.capture(&mut self.surface);
            self.generation += 1;
        }
    }
}

/// A go-between on the Q's GPU bus that prints every address, byte and
/// acknowledge (`WLTEMU_GPU_I2C`, for bring-up). The bridge's bus is this
/// device's; it forwards each call, as the bus's master, to the C011's bus.
/// Each address is stamped with the C011 core's cycle count (not the main
/// core's: that one is mid-instruction, holding its own lock, when it
/// drives the bus).
#[cfg(feature = "std")]
struct GpuI2cWatch(Arc<rsemu::bus::i2c::I2cBus>, Arc<Captured<ArmV7m>>);

#[cfg(feature = "std")]
impl core::fmt::Debug for GpuI2cWatch {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("GpuI2cWatch")
    }
}

#[cfg(feature = "std")]
impl rsemu::bus::i2c::I2cSlave for GpuI2cWatch {
    fn address(
        &self,
        address: rsemu::bus::i2c::Address,
        dir: rsemu::bus::i2c::Direction,
    ) -> rsemu::bus::i2c::Ack {
        let a = self.0.start(address, dir);
        let cycles = self.1.last().map_or(0, |c| c.cycles());
        std::eprintln!("gpu-i2c: {address:?} {dir:?} {a:?} @{cycles}");
        a
    }
    fn write(&self, byte: u8) -> rsemu::bus::i2c::Ack {
        let a = self.0.write(byte);
        std::eprintln!("gpu-i2c:   w {byte:02x} {a:?}");
        a
    }
    fn read(&self) -> u8 {
        let b = self.0.read_byte();
        std::eprintln!("gpu-i2c:   r {b:02x}");
        b
    }
    fn read_ack(&self, ack: rsemu::bus::i2c::Ack) {
        self.0.read_ack(ack);
    }
    fn stop(&self) {
        std::eprintln!("gpu-i2c: stop");
        self.0.stop();
    }
    fn stretching(&self) -> bool {
        self.0.stretching()
    }
    fn peek(&self) -> u8 {
        self.0.peek()
    }
}

/// What [`Coldcard::secrets`] answers, by index for a save state.
const SECRETS: [&str; 6] = ["blank", "no-se1-serial", "zero", "pending", "ok", "corrupt"];

impl Wallet for Coldcard {
    fn model(&self) -> &'static Model {
        self.model
    }

    fn run_for(&mut self, ns: u64) -> Result<()> {
        // A guest fault or a halted core is the firmware's business and shows
        // on its screen; only a framework error ends the run.
        //
        // The USB host looks at the bus once a full-speed frame (1 ms), as a
        // PC's does, so the machine runs in frames. While a factory-fresh
        // unit may still ask for its replug, the secrets page is looked at
        // every 10 ms of virtual time, so the replug comes when it would at
        // the bench, whatever slices the caller runs in.
        let mut left = ns;
        while left > 0 {
            let step = left.min(FRAME_NS);
            self.machine
                .run_for(GlobalTime::from_nanos(step))
                .map_err(rs)?;
            self.usb.frame();
            self.since_replug_poll += step;
            if self.since_replug_poll >= REPLUG_POLL_NS {
                let waited = core::mem::take(&mut self.since_replug_poll);
                self.replug_if_asked(waited);
            }
            left -= step;
        }
        self.refresh();
        Ok(())
    }

    fn frame(&self) -> Frame<'_> {
        Frame {
            width: self.surface.width() as u16,
            height: self.surface.height() as u16,
            rgba: self.surface.pixels(),
            generation: self.generation,
        }
    }

    fn input(&mut self, ev: InputEvent) {
        match ev {
            InputEvent::Button { index, down } => {
                if let Some(name) = self.labels.get(usize::from(index)) {
                    self.keys.press(name, down);
                }
            }
            InputEvent::Key { code, down } if self.model.internal == "q1" => {
                if let Some(name) = q1_key(code) {
                    self.keys.press(name, down);
                }
            }
            _ => {}
        }
    }

    fn entropy(&self) -> Vec<EntropyCount> {
        self.meters
            .iter()
            .map(|m| {
                m.as_ref()
                    .map_or_else(EntropyCount::default, |m| EntropyCount {
                        draws: m.draws(),
                        delivered: m.delivered(),
                        internal: m.internal(),
                    })
            })
            .collect()
    }

    fn key_timing(&self) -> KeyTiming {
        match self.model.internal {
            "mk3" => MK3_KEY_TIMING,
            _ => KeyTiming::DEFAULT,
        }
    }

    fn diag(&self) -> alloc::string::String {
        let (faults, addr) = self.cpu.bus_faults();
        let mut s = alloc::format!(
            "pc={:#010x} xpsr={:#010x} sp={:#010x} lr={:#010x} bus-faults={faults} cycles={}",
            self.cpu.pc(),
            self.cpu.xpsr(),
            self.cpu.reg(13),
            self.cpu.reg(14),
            self.cpu.cycles()
        );
        if faults > 0 {
            s += &alloc::format!(" (last at {addr:#010x})");
        }
        if let Some(state) = self.secrets() {
            s += " secrets=";
            s += state;
        }
        s += &alloc::format!(
            " se1-commands={} se1-last=[{}]",
            self.tap.commands(),
            self.tap.last().trim()
        );
        if let Some(se1) = &self.se1 {
            s += " se1-serial=";
            for b in se1.serial() {
                s += &alloc::format!("{b:02x}");
            }
        }
        #[cfg(feature = "std")]
        if std::env::var_os("WLTEMU_EXC").is_some() {
            use rsemu::core::device::Device as _;
            rsemu::core::trace::enable(rsemu::core::trace::Channel::EXC);
            let (cfsr, hfsr, bfar, mmfar) = self
                .cpu
                .with_sys(|sys| (sys.cfsr, sys.hfsr, sys.bfar, sys.mmfar));
            let r = self.cpu.regs();
            s += &alloc::format!(
                " cfsr={cfsr:#x} hfsr={hfsr:#x} bfar={bfar:#x} mmfar={mmfar:#x} primask={} basepri={} asleep={} r0-r4={:x?}",
                r.primask,
                r.basepri,
                self.cpu.is_asleep(),
                &r.r[..5]
            );
            s += &alloc::format!(" vtor={:#x} exc=", self.cpu.vtor());
            for e in self.cpu.exceptions().unwrap_or_default() {
                s += &alloc::format!("{}:{} ", e.name, e.count);
            }
        }
        // WLTEMU_PEEK=<hex>,<hex>,...: the 32-bit words at those addresses,
        // read as a debugger reads them (no FIFO pops, no protection trips).
        #[cfg(feature = "std")]
        if let Ok(list) = std::env::var("WLTEMU_PEEK")
            && let Some(mem) = self.machine.space("mem")
        {
            for a in list.split(',') {
                let Ok(addr) = u64::from_str_radix(a.trim_start_matches("0x"), 16) else {
                    continue;
                };
                let mut b = [0u8; 4];
                let attrs = rsemu::core::space::MemAttrs::DEFAULT.with_debug(true);
                let _ = mem.read_bytes(addr, &mut b, attrs);
                s += &alloc::format!(" [{addr:x}]={:08x}", u32::from_le_bytes(b));
            }
        }
        if let Some(gpu) = &self.gpu {
            // What the C011 runs: blank flash (ST's ROM bootloader), the ROM
            // bootloader over installed flash, or the GPU firmware.
            let mut first = [0u8; 4];
            if let Some(mem) = self.machine.space("gpu.mem") {
                let attrs = rsemu::core::space::MemAttrs::DEFAULT.with_debug(true);
                let _ = mem.read_bytes(0x0800_0000, &mut first, attrs);
            }
            let pc = gpu.pc();
            let state = if u32::from_le_bytes(first) == u32::MAX {
                "blank"
            } else if (0x1fff_0000..0x2000_0000).contains(&pc) {
                "rom"
            } else {
                "app"
            };
            s += &alloc::format!(" gpu={state} gpu-pc={pc:#010x}");
            // WLTEMU_GPU_PEEK=<hex>,...: words of the C011's address space.
            #[cfg(feature = "std")]
            if let (Ok(list), Some(mem)) = (
                std::env::var("WLTEMU_GPU_PEEK"),
                self.machine.space("gpu.mem"),
            ) {
                let attrs = rsemu::core::space::MemAttrs::DEFAULT.with_debug(true);
                for a in list.split(',') {
                    let Ok(addr) = u64::from_str_radix(a.trim_start_matches("0x"), 16) else {
                        continue;
                    };
                    let mut b = [0u8; 4];
                    let _ = mem.read_bytes(addr, &mut b, attrs);
                    s += &alloc::format!(" gpu[{addr:x}]={:08x}", u32::from_le_bytes(b));
                }
            }
        }
        if self.replugs > 0 {
            s += &alloc::format!(" replugs={}", self.replugs);
        }
        s += if self.sd_slot.is_occupied() {
            " sd=card"
        } else {
            " sd=empty"
        };
        if let Some((_, b)) = &self.sd_b {
            s += if b.is_occupied() {
                " sd-b=card"
            } else {
                " sd-b=empty"
            };
        }
        if let Some(mux) = &self.sd_mux {
            s += if mux.selected() == 1 {
                " sd-mux=b"
            } else {
                " sd-mux=a"
            };
        }
        s += &self.usb.describe();
        if let Some(camera) = &self.camera {
            s += &camera.describe();
        }
        s += &crate::board::jit_diag(&self.cpu);
        s
    }

    fn usb_take(&mut self) -> Box<[u8]> {
        core::mem::take(&mut self.usb.received).into_boxed_slice()
    }

    /// Queued for the HID OUT endpoint in 64-byte reports, one per frame.
    fn usb_send(&mut self, data: &[u8]) {
        for chunk in data.chunks(64) {
            self.usb.outgoing.push(chunk.to_vec());
        }
    }

    fn usb_ready(&self) -> bool {
        self.usb.ready()
    }

    /// The microSD sockets: one, or on the Q two (slot A is 0, B is 1).
    fn card_slots(&self) -> usize {
        usize::from(self.sd_door.is_some()) + usize::from(self.sd_b.is_some())
    }

    fn insert_card(&mut self, slot: usize, image: &[u8]) -> Result<()> {
        let (door, _) = self.door(slot)?;
        // rsemu's door copies the image into the socket's card and power-
        // cycles it, and the socket drives its card-detect switch.
        let medium = crate::wallet::card_medium(image)?;
        door.insert(SD_BAY, medium, false).map_err(rs)?;
        self.sync_mux();
        Ok(())
    }

    fn card(&self, slot: usize) -> Option<Vec<u8>> {
        let (_, s) = self.door(slot).ok()?;
        s.card().map(|c| c.contents())
    }

    fn eject_card(&mut self, slot: usize) -> Result<Vec<u8>> {
        let (door, s) = self.door(slot)?;
        let bytes = s
            .card()
            .map(|c| c.contents())
            .ok_or_else(|| Error::Emulator("the card slot is empty".into()))?;
        door.eject(SD_BAY).map_err(rs)?;
        self.sync_mux();
        Ok(bytes)
    }

    /// The machine (the card in the socket included: rsemu's `sd.card`
    /// saves whether it is in and its bytes), the USB host, SE1's tap, and
    /// the replug bookkeeping (`wallet::state`).
    fn save_board(&self) -> Result<Vec<u8>> {
        crate::wallet::state::board_section("coldcard/1", &self.machine, |w| {
            self.usb.save(w)?;
            self.tap.save(w);
            w.bool(self.auto_replug);
            w.u8(self
                .secrets_seen
                .and_then(|s| SECRETS.iter().position(|&k| k == s))
                .map_or(0xFF, |i| i as u8));
            w.bool(self.replug_wait.is_some());
            w.u64(self.replug_wait.unwrap_or(0));
            w.u32(self.replugs);
            w.u64(self.since_replug_poll);
            Ok(())
        })
    }

    fn load_board(&mut self, bytes: &[u8]) -> Result<()> {
        let mut extra = (false, None, None, 0, 0);
        let (usb, tap) = (&mut self.usb, &self.tap);
        crate::wallet::state::load_board_section("coldcard/1", bytes, &mut self.machine, |r| {
            usb.load(r)?;
            tap.load(r)?;
            extra.0 = r.bool()?;
            extra.1 = SECRETS.get(usize::from(r.u8()?)).copied();
            let (waiting, waited) = (r.bool()?, r.u64()?);
            extra.2 = waiting.then_some(waited);
            extra.3 = r.u32()?;
            extra.4 = r.u64()?;
            Ok(())
        })?;
        (
            self.auto_replug,
            self.secrets_seen,
            self.replug_wait,
            self.replugs,
            self.since_replug_poll,
        ) = extra;
        self.sync_mux();
        self.seen = u64::MAX;
        self.refresh();
        Ok(())
    }

    fn nfc_tap(&mut self) -> Result<Vec<u8>> {
        use rsemu::dev::st25dv::rf::{self, Command};
        let reader = self
            .nfc
            .as_ref()
            .ok_or(Error::Unimplemented("NFC on this board"))?;
        // A phone's NDEF read: field, Inventory, Read Multiple Blocks over
        // the first 256 bytes of user memory (where the firmware puts the
        // capability container and the message it shares), field off.
        // DS10925 §7.6; the tag raises RF activity and the field changes in
        // IT_STS_Dyn and pulses GPO as the firmware configured it.
        reader.clear();
        let session = Command::encode_all(&[
            Command::Field(true),
            Command::Inventory,
            Command::ReadBlocks {
                block: 0,
                count: 64,
            },
            Command::Field(false),
        ]);
        rf::sink(reader).deliver(&session);
        let mut data = Vec::new();
        let answers = reader.drain();
        // The read's answer: flags 00h, then the blocks (the Inventory's is
        // nine bytes after its flags).
        if let Some(read) = answers
            .iter()
            .find(|a| a.first() == Some(&0) && a.len() > 10)
        {
            data.extend_from_slice(&read[1..]);
        }
        Ok(data)
    }

    /// The Q's scanner reads the code's text as its decoder would hand it
    /// over (qr.rs): no picture is made.
    fn show_code(&mut self, code: &[u8]) -> Result<()> {
        let camera = self
            .camera
            .as_ref()
            .ok_or(Error::Unimplemented("a QR scanner on this board"))?;
        camera.show(code);
        Ok(())
    }

    fn external_power(&mut self, on: bool) -> Result<()> {
        if self.model.internal != "q1" {
            return Err(Error::Unimplemented("a battery on this board"));
        }
        self.power_path.press("on-battery", !on);
        Ok(())
    }

    fn power_cycle(&mut self) -> Result<()> {
        // rsemu's cold reset is a power-on: every register to its reset
        // value, RAM lost, and the non-volatile state of each part (the flash
        // array, the ATECC's zones, the DS28C36's pages) kept.
        self.machine.reset(rsemu::core::device::ResetKind::Cold);
        self.refresh();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_gpus_apb_peripherals_are_behind_its_bridge() {
        let t = gpu_template().unwrap();
        assert!(t.contains("object apb \"amba.apb-bridge\""));
        let line = |name: &str| {
            t.lines()
                .find(|l| l.trim_start().starts_with("map mem") && l.trim_end().ends_with(name))
                .or_else(|| {
                    t.lines().find(|l| {
                        l.trim_start().starts_with("map mem")
                            && l.contains(&*alloc::format!("= {name} "))
                    })
                })
                .unwrap_or_else(|| panic!("no map line for {name}"))
        };
        // SPI1 and I2C1 are on the APB; RCC and the GPIO ports are not.
        assert!(line("spi1").contains("bridge = \"gpu.apb\""));
        assert!(line("i2c1").contains("bridge = \"gpu.apb\""));
        assert!(!line("rcc").contains("bridge"));
        assert!(!line("gpioa").contains("bridge"));
    }

    #[test]
    fn q1_keys_are_physical_positions() {
        assert_eq!(q1_key(u32::from('q')), Some("q"));
        assert_eq!(q1_key(u32::from('7')), Some("7"));
        assert_eq!(q1_key(u32::from(' ')), Some("space"));
        assert_eq!(q1_key(u32::from('\'')), Some("quote"));
        assert_eq!(q1_key(super::super::keys::ENTER), Some("enter"));
        assert_eq!(q1_key(super::super::keys::BACKSPACE), Some("delete"));
        assert_eq!(q1_key(super::super::keys::LAMP), Some("lamp"));
        // No modifier logic: an upper-case letter is not a key, nor is POWER
        // (off the matrix) or a code past the table.
        assert_eq!(q1_key(u32::from('Q')), None);
        assert_eq!(q1_key(super::super::keys::POWER), None);
        assert_eq!(q1_key(super::super::keys::BASE + 15), None);
    }
}
