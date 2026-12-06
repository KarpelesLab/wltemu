//! OneKey boards (docs/wallets/onekey.md).
//!
//! Until the firmware licence is established its source is not read
//! (CLAUDE.md): every fact below was learned black-box, from the published
//! images' headers and vector tables, the peripheral addresses they hold as
//! constants, and what the firmware does when it runs here.
//!
//! | model | MCU (from the images) | machine |
//! |---|---|---|
//! | Classic 1S | STM32F42x/F43x: 91 IRQ vectors, 192 KiB SRAM, code past 1 MiB | rsemu `stm32f427` + `machines/onekey-classic1s.board` |
//! | Classic | STM32F205-class: 81 IRQ vectors, 128 KiB SRAM, image > 512 KiB | rsemu `stm32f205` (1 MiB) + `machines/onekey-classic.board` |
//! | Touch, Pro | STM32H7: 150 IRQ vectors, 128 KiB DTCM stack | rsemu `stm32h743` + `machines/onekey-h7.board` |
//!
//! **Boot**, per model, as close to the device's chain as the published
//! files allow:
//!
//! * **Classic 1S**: the application carries the bootloader it installs at
//!   0x08000000 (64 KiB, found by its vector table's shape); that bootloader
//!   is programmed and the real chain runs from reset.
//! * **Classic**: the bootloader is published only inside the `classic-boot`
//!   updater; [`OneKey::open_with_bootloader`] takes it from there and the
//!   real chain runs. Without it (the [`Wallet`] path, one image) the
//!   application is **direct-booted**: reset `VTOR` at its vector table, plus
//!   a declared stand-in for what the bootloader leaves enabled (the RNG).
//! * **Touch, Pro**: the bootloader is published, the boardloader below it is
//!   not. A declared stand-in of ours runs in its place (`H7_BOARDLOADER`:
//!   what the later stages were seen to rely on) and jumps to the bootloader
//!   given to [`OneKey::open_with_bootloader`], or straight to the
//!   application. The image's tail goes to the QUADSPI NOR.
//!
//! Nothing else is synthesised in flash: what is not programmed stays erased.
//!
//! **Parts modelled here** (protocol-level: their firmware is not run): the
//! THD89 secure element on I2C1 ([`thd89`]) and the Bluetooth / power
//! co-processor on USART2 ([`ble`]), on the Classic and the Classic 1S.

pub mod ble;
pub mod thd89;

// The boardloader stand-in's stub: the Trezor boards' direct-boot stub (MIT,
// ours), compiled here too when a build has no Trezor boards.
#[cfg(not(feature = "trezor"))]
#[allow(dead_code)]
#[path = "trezor/direct.rs"]
mod direct;
#[cfg(feature = "trezor")]
use super::trezor::direct;

use alloc::boxed::Box;
use alloc::sync::Arc;
use alloc::vec;
use alloc::vec::Vec;

use rsemu::core::Captured;
use rsemu::core::clock::GlobalTime;
use rsemu::core::entropy::EntropyMeter;
use rsemu::cpu::arm::v7m::ArmV7m;
use rsemu::dev::keypad::{DEFAULT_KEYPAD_PORT, Keys, keys};
use rsemu::host::display::panel::{PanelScanout, capture};
use rsemu::host::display::{PixelFormat, Scanout, Surface};
use rsemu::machine::{BuildOptions, Machine, catalog};

use super::{EntropyCount, Frame, InputEvent, Wallet};
use crate::board::Edit;
use crate::catalog::{Input, Model};
use crate::firmware::Image;
use crate::firmware::trezor::TrezorImage;
use crate::wallet::usb::{FRAME_NS, UsbHost};
use crate::{Error, Result};

const FLASH_BASE: u32 = 0x0800_0000;

/// The character-port names rsemu's STM32 machines give their USARTs.
const PORTS: &[&str] = &[
    "console", "usart1", "usart2", "usart3", "uart4", "uart5", "usart6", "uart7", "uart8",
    "lpuart1",
];

/// One board: the MCU machine, the changes it needs inside it, the wiring,
/// and where the image goes.
struct Board {
    mcu: &'static str,
    edits: &'static [Edit],
    wiring: &'static str,
    /// The part's flash size.
    flash: usize,
    /// Where the release file (headers included) is programmed.
    image_base: u32,
    /// The size of the bootloader the application carries for itself to
    /// install (0: none).
    embedded_boot: usize,
    /// Where a separately published bootloader goes (its 1 KiB header
    /// first), 0 when the model has none published (the Classic's comes in
    /// an updater: `boot_from_updater`).
    boot_base: u32,
    /// The bootloader is published only inside a bootloader-updater
    /// application (`classic-boot.*`), which carries it to write over
    /// 0x08000000: take it from there, and run the real first stage.
    boot_from_updater: bool,
    /// What the unpublished earlier boot stage is observed to leave set up,
    /// and the code that runs first cannot do without: `(address, bits)`
    /// OR-ed in by a bus write before the first instruction. A declared
    /// stand-in for that stage (docs/wallets/onekey.md), empty when the real
    /// boot chain runs.
    stand_in: &'static [(u32, u32)],
    /// A declared stand-in for an unpublished first stage that has to run as
    /// code: the hand-off table a stub of ours at 0x08000000 replays before
    /// it jumps on ([`direct`]; docs/wallets/onekey.md, *Boardloader
    /// stand-in*). Replaces `stand_in` and any `VTOR` edit.
    boardloader: Option<&'static [direct::Step]>,
    /// The application's vector table, where the stub jumps without a
    /// bootloader.
    app_vectors: u32,
    /// Where the image stops being programmed into the MCU's flash and the
    /// rest goes to the external NOR flash on QUADSPI, at its offset 0 (0:
    /// all of it in the MCU's flash).
    qspi_split: usize,
    /// Device paths of the TRNGs, in [`Model::entropy_sources`] order; `None`
    /// for a chip with no model (yet).
    entropy: &'static [Option<&'static str>],
    /// The USB bus the MCU's OTG controller wired to the host connector
    /// plugs into (rsemu's `bus` property), where the host end is opened.
    usb_bus: &'static str,
}

/// Classic 1S: the STM32F42x. The image is linked at 0x08010000 (its string
/// pointers resolve there), its vector table follows the 1 KiB `TRZF`
/// header, and its code runs past 0x08100000, so the part has 2 MiB.
const CLASSIC1S: Board = Board {
    mcu: "stm32f427",
    edits: &[
        Edit {
            find: "  param i2clink = \"wired\"",
            replace: "  param i2clink = \"transactional\"",
            why: "the SE model is a byte-level I2C target",
        },
        Edit {
            find: "  object usart2 \"st.usart\" {\n    clock   = uartclk / 160\n    port    = console\n",
            replace: "  object usart2 \"st.usart\" {\n    clock   = uartclk / 160\n    link    = \"ble\"\n",
            why: "USART2 runs to the co-processor (onekey.ble), not a host port",
        },
        // STOP-GAP (rsemu#153): the bootloader bounds its wait for `ADDR` to
        // ~1000 `SR1` reads. On the part (core 120 MHz, APB1 30 MHz, 100 kHz
        // bus, an APB read costing at least 8 core cycles) that outlasts the
        // address phase; here the core runs at 168 MHz whatever RCC says and
        // an APB read costs one cycle, so it does not, and the SE is never
        // reached. Clocking I2C1 at twice the machine's APB1 rate restores
        // the margin. Remove when rsemu#153 is fixed.
        Edit {
            find: "  object i2c1 \"st.i2c\" {\n    clock = hse * 21 / 4",
            replace: "  object i2c1 \"st.i2c\" {\n    clock = hse * 21 / 2",
            why: "rsemu#153 stop-gap: the bootloader's bounded ADDR poll",
        },
        Edit {
            find: "  object lcd \"sitronix.st77xx\" {\n    variant   = \"st7789v\"\n    interface = lcd-interface\n    dcx-bit   = lcd-dcx-bit\n    width     = 240\n    height    = 240\n  }\n  map fmcbus 0 size 64M = mirror(lcd.i8080)   # NE1\n",
            replace: "  # (no TFT on the FMC: the Classic 1S has an OLED, see the board file)\n",
            why: "the Classic 1S has no FMC panel",
        },
    ],
    wiring: include_str!("../../machines/onekey-classic1s.board"),
    flash: 2 << 20,
    image_base: 0x0801_0000,
    embedded_boot: 0x1_0000,
    boot_base: 0,
    boot_from_updater: false,
    stand_in: &[],
    boardloader: None,
    app_vectors: 0x0801_0400,
    qspi_split: 0,
    entropy: &[Some("rng"), None],
    // OTG FS on PA11/PA12 (docs/wallets/onekey.md, *Board wiring*).
    usb_bus: "usb",
};

/// Classic: an STM32F205-class part. Its image is linked at 0x08010000 and
/// is larger than an F205RE's 512 KiB, so the part has (at least) 1 MiB: the
/// F205RG. No bootloader is published for it beyond the `classic-boot`
/// updater, so the application is direct-booted.
const CLASSIC: Board = Board {
    mcu: "stm32f205",
    edits: &[
        Edit {
            find: "  param flash   = 512K",
            replace: "  param flash   = 1M",
            why: "the Classic's image needs 1 MiB (an F205RG)",
        },
        Edit {
            find: "flash-kb = 512,",
            replace: "flash-kb = 1024,",
            why: "the flash-size word of a 1 MiB part",
        },
        Edit {
            find: "  object i2c1 \"st.i2c\"    { clock = pclk1, link = \"wired\" }",
            replace: "  object i2c1 \"st.i2c\"    { clock = pclk1, link = \"transactional\", bus = \"i2c1\" }",
            why: "the SE model is a byte-level I2C target",
        },
        Edit {
            find: "  object usart2 \"st.usart\" { clock = uartclk, variant = \"f4\", port = console }",
            replace: "  object usart2 \"st.usart\" { clock = uartclk, variant = \"f4\", link = \"ble\" }",
            why: "USART2 runs to the co-processor (onekey.ble), not a host port",
        },
        Edit {
            find: "    part          = \"cortex-m3\"",
            replace: "    part          = \"cortex-m3\"\n    vtor          = 0x08010400",
            why: "direct boot: reset through the application's vector table",
        },
    ],
    wiring: include_str!("../../machines/onekey-classic.board"),
    flash: 1 << 20,
    image_base: 0x0801_0000,
    embedded_boot: 0,
    boot_base: 0,
    boot_from_updater: true,
    // The application reads the RNG without enabling it: RCC_AHB2ENR.RNGEN
    // (RM0033 §5.3.12) and RNG_CR.RNGEN (§20.4.1).
    stand_in: &[(0x4002_3834, 1 << 6), (0x5006_0800, 1 << 2)],
    boardloader: None,
    app_vectors: 0x0801_0400,
    qspi_split: 0,
    entropy: &[Some("rng"), None],
    // OTG FS on PA11/PA12 (docs/wallets/onekey.md, *Board wiring*).
    usb_bus: "usb",
};

/// Touch and Pro: an STM32H7 with 150 IRQ vectors. The images are linked at
/// 0x08060000 (`OKTV` vendor header there, the firmware header at +0x600,
/// code at +0xA00, the full vector table at +0xC00). Their first 1.5 MiB is
/// programmed into the MCU's flash and the rest into the QUADSPI NOR
/// (`qspi_split`, docs/wallets/onekey.md, *Image format*). The boardloader
/// at 0x08000000 is not published: a declared stand-in ([`H7_BOARDLOADER`])
/// runs there and jumps to the bootloader, or straight to the application
/// without one.
const H7: Board = Board {
    mcu: "stm32h743",
    edits: &[
        // The LTDC's panel: the catalog's 480 x 800 portrait glass, not the
        // MCU file's 480 x 272 default.
        Edit {
            find: "  param lcd-height = 272",
            replace: "  param lcd-height = 800",
            why: "the Touch and Pro panels are 480 x 800",
        },
        // The application and bootloader keep frame buffers at 0xD0000000
        // (SDNE1): an SDRAM on bank 2. Its size is not known [?].
        Edit {
            find: "  param sdram2 = 0",
            replace: "  param sdram2 = 32M",
            why: "SDRAM on SDNE1 (0xD0000000) [?]",
        },
        // The Touch bootloader's touch controller (7-bit 0x1A) is on I2C1;
        // the parts there are byte-level models (none is fitted yet).
        Edit {
            find: "  object i2c1 \"st.i2c-v2\" { clock = pclk1, link = \"wired\" }",
            replace: "  object i2c1 \"st.i2c-v2\" { clock = pclk1, link = \"transactional\", bus = \"i2c1\" }",
            why: "I2C1's parts are byte-level models",
        },
    ],
    wiring: include_str!("../../machines/onekey-h7.board"),
    flash: 2 << 20,
    image_base: 0x0806_0000,
    embedded_boot: 0,
    // The published bootloader: a 1 KiB `TC2B`/`OKTB` header, then its
    // vector table, linked at 0x08020000 (its string pointers resolve there).
    boot_base: 0x0802_0000,
    boot_from_updater: false,
    stand_in: &[],
    boardloader: Some(H7_BOARDLOADER),
    app_vectors: 0x0806_0C00,
    qspi_split: 0x18_0000,
    entropy: &[Some("rng"), None, None],
    // Which of the two OTG controllers reaches the connector is open [?].
    usb_bus: "usb1",
};

/// The STM32H7 boards' **boardloader stand-in**: what the published
/// bootloaders (and the applications, direct-booted) were seen to use
/// without setting it up, so what the unpublished boardloader leaves behind
/// on the device. Each item, and how it was found, is in
/// docs/wallets/onekey.md (*Boardloader stand-in*); the values only the
/// boardloader knows (the SDRAM's geometry, the panel's timings) are ours
/// [?]. Not done: the clock tree (the core stays on the 64 MHz HSI, and the
/// firmware derives its clocks from what it reads in RCC), the DSI host and
/// its panel (the H743 has none: rsemu#174).
const H7_BOARDLOADER: &[direct::Step] = &[
    // The RNG, its clock and the block (RM0433 §8.7.41 RCC_AHB2ENR.RNGEN,
    // §34.7.1 RNG_CR.RNGEN): both stages read it without enabling it.
    direct::Step::Word(0x5802_44DC, 1 << 6),
    direct::Step::Word(0x4802_1800, 1 << 2),
    // FMC SDRAM on SDNE1 (RM0433 §22.9.3): the bootloaders draw into
    // 0xD0000000 without touching the FMC. RCC_AHB3ENR.FMCEN; SDCR1 holds
    // the shared SDCLK = HCLK/2 and RBURST, SDCR2 the device: 9 column and
    // 13 row bits, 16 bits wide, four internal banks, CAS 3 (32 MiB) [?].
    direct::Step::Word(0x5802_44D4, (1 << 12) | (1 << 4)),
    direct::Step::Word(0x5200_4140, 0x0000_19D9),
    direct::Step::Word(0x5200_4144, 0x0000_01D9),
    // SDCMR to bank 2 (CTB2): clock enable, precharge all, eight
    // auto-refreshes, load mode register (burst 1, CAS 3); the refresh rate
    // (SDRTR); the FMC on (BCR1.FMCEN, the rest its reset value).
    direct::Step::Word(0x5200_4150, 0x0000_0009),
    direct::Step::Word(0x5200_4150, 0x0000_000A),
    direct::Step::Word(0x5200_4150, 0x0000_00EB),
    direct::Step::Word(0x5200_4150, 0x0004_600C),
    direct::Step::Word(0x5200_4154, 0x0000_0C06),
    direct::Step::Word(0x5200_4000, 0x8000_30DB),
    // The LTDC (RM0433 §32): the Pro bootloader polls `LTDC_CDSR` before it
    // programs anything, and the Touch bootloader draws a 480 x 800 RGB565
    // picture at 0xD0000000 and never writes the LTDC. RCC_APB3ENR.LTDCEN;
    // sync 2/2, back porch 40/20, front porch 40/20 [?]; layer 1 over the
    // whole panel from 0xD0000000, RGB565; reloaded (SRCR.IMR), enabled.
    direct::Step::Word(0x5802_44E4, 1 << 3),
    direct::Step::Word(0x5000_1008, 0x0001_0001),
    direct::Step::Word(0x5000_100C, 0x0029_0015),
    direct::Step::Word(0x5000_1010, 0x0209_0335),
    direct::Step::Word(0x5000_1014, 0x0231_0349),
    direct::Step::Word(0x5000_1088, 0x0209_002A),
    direct::Step::Word(0x5000_108C, 0x0335_0016),
    direct::Step::Word(0x5000_1094, 2),
    direct::Step::Word(0x5000_10AC, 0xD000_0000),
    direct::Step::Word(0x5000_10B0, (960 << 16) | (960 + 7)),
    direct::Step::Word(0x5000_10B4, 800),
    direct::Step::Word(0x5000_1084, 1),
    direct::Step::Word(0x5000_1024, 1),
    direct::Step::Word(0x5000_1018, 1),
    // I2C1's clock (RCC_APB1LENR.I2C1EN): the Touch bootloader programs I2C1
    // and talks to its touch controller without enabling it.
    direct::Step::Word(0x5802_44E8, 1 << 21),
    // SysTick, last: the Touch bootloader's millisecond delay counts SysTick
    // interrupts and it never programs SysTick (without this it waits for
    // ever in its first delay). 1 ms of the 64 MHz core clock.
    direct::Step::Word(0xE000_E014, 63_999),
    direct::Step::Word(0xE000_E018, 0),
    direct::Step::Word(0xE000_E010, 0b111),
];

/// `boot`: a published bootloader (Touch, Pro) or the `classic-boot` updater
/// that carries one (Classic), as [`OneKey::open_with_bootloader`] takes it;
/// `None` or empty: the board's default (the 1S's own, otherwise direct boot).
pub(crate) fn open(
    model: &'static Model,
    image: Image,
    raw: &[u8],
    boot: Option<&[u8]>,
    seed: Option<u64>,
) -> Result<Box<dyn Wallet>> {
    let Image::Trezor(img) = image else {
        return Err(Error::WrongModel);
    };
    let board = board_for(model, &img)?;
    let boot = match boot.filter(|b| !b.is_empty()) {
        Some(b) => Some(bootloader_for(board, b)?),
        None => None,
    };
    Ok(Box::new(OneKey::build(
        model, board, &img, raw, boot, seed,
    )?))
}

/// The bootloader to program from a file the caller supplies for `board`.
fn bootloader_for<'a>(board: &Board, file: &'a [u8]) -> Result<&'a [u8]> {
    match file.get(..4) {
        Some(b"TC2B" | b"OKTB") if !board.boot_from_updater => Ok(file),
        Some(b"TRZF") if board.boot_from_updater => {
            updater_payload(file).ok_or(Error::BadImage("no bootloader inside the updater"))
        }
        _ => Err(Error::BadImage("not a bootloader for this model")),
    }
}

/// The board a model's image runs on, once the image is checked to be that
/// model's.
fn board_for(model: &Model, img: &TrezorImage) -> Result<&'static Board> {
    match model.internal {
        "classic1s" if img.magic == *b"TRZF" && img.model == Some(*b"C2B2") => Ok(&CLASSIC1S),
        "classic1s" => Err(Error::WrongModel),
        // The Classic shares the Trezor One's `T1B1` tag.
        "classic" if img.magic == *b"TRZF" && img.model == Some(*b"T1B1") => Ok(&CLASSIC),
        "touch" if img.magic == *b"OKTF" => Ok(&H7),
        "pro" if img.magic == *b"TC2F" => Ok(&H7),
        _ => Err(Error::Unimplemented("OneKey board")),
    }
}

/// A running OneKey.
pub struct OneKey {
    model: &'static Model,
    machine: Machine,
    cpu: Arc<ArmV7m>,
    panel: Option<PanelScanout>,
    keys: Arc<Keys>,
    surface: Surface,
    seen: u64,
    generation: u64,
    /// One rsemu entropy meter per catalog entropy source (None where the
    /// chip has no model).
    meters: Vec<Option<Arc<EntropyMeter>>>,
    /// The MCU's character ports by name (USARTs not wired to a part).
    ports: Vec<(&'static str, Arc<rsemu::host::chardev::CharPort>)>,
    /// The secure elements, in board order.
    ses: Vec<Arc<thd89::Thd89>>,
    /// The co-processor on USART2, where the board has one.
    bles: Vec<Arc<ble::Ble>>,
    /// Button labels, by the index [`InputEvent::Button`] carries.
    labels: &'static [&'static str],
    /// The host end of the board's USB connector.
    usb: UsbHost,
    /// The SysTick reload this board last scaled (rsemu#163 stop-gap,
    /// [`OneKey::systick_ref`]).
    systick_scaled: Option<u32>,
}

impl core::fmt::Debug for OneKey {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("OneKey")
            .field("model", &self.model.id)
            .field("generation", &self.generation)
            .finish()
    }
}

fn rs(e: rsemu::Error) -> Error {
    Error::Emulator(alloc::format!("{e}"))
}

impl OneKey {
    fn build(
        model: &'static Model,
        board: &Board,
        img: &TrezorImage,
        raw: &[u8],
        bootloader: Option<&[u8]>,
        seed: Option<u64>,
    ) -> Result<OneKey> {
        let edits: Vec<Edit>;
        let edits = match bootloader {
            // A published bootloader replaces the direct boot: the core
            // resets through the first stage's vector table instead.
            Some(_) => {
                edits = board
                    .edits
                    .iter()
                    .filter(|e| !e.why.starts_with("direct boot"))
                    .copied()
                    .collect();
                &edits[..]
            }
            None => board.edits,
        };
        let entry = catalog::machine(board.mcu).ok_or(Error::Unimplemented(
            "the MCU machine is not compiled into rsemu",
        ))?;
        let source = crate::board::compose_with(entry.source, edits, model.id, board.wiring)?;

        // Erased flash reads 0xFF; the release file, headers and all, goes
        // where the device's bootloader would have written it: into the
        // MCU's flash, and past `qspi_split` into the external NOR.
        let mut flash = vec![0xFFu8; board.flash];
        let off = (board.image_base - FLASH_BASE) as usize;
        let len = (img.code_offset as usize + img.code_len as usize).min(raw.len());
        let (here, external) = match board.qspi_split {
            0 => (len, &[][..]),
            split => (len.min(split), raw.get(split..len).unwrap_or(&[])),
        };
        if here > board.flash.saturating_sub(off) {
            return Err(Error::BadImage("the image does not fit this board's flash"));
        }
        flash[off..off + here].copy_from_slice(&raw[..here]);
        if board.embedded_boot > 0 {
            let boot = embedded_bootloader(&raw[..len], board.embedded_boot)
                .ok_or(Error::BadImage("no embedded bootloader in the image"))?;
            flash[..boot.len()].copy_from_slice(boot);
        }
        if let Some(boot) = bootloader {
            let base = match (board.boot_from_updater, board.boot_base) {
                (true, _) => FLASH_BASE,
                (false, 0) => {
                    return Err(Error::Unimplemented(
                        "this board takes no separate bootloader",
                    ));
                }
                (false, base) => base,
            };
            let at = (base - FLASH_BASE) as usize;
            let room = (board.image_base - base) as usize;
            if boot.len() > room {
                return Err(Error::BadImage(
                    "the bootloader does not fit below the image",
                ));
            }
            flash[at..at + boot.len()].copy_from_slice(boot);
        }
        // The boardloader stand-in, where the boardloader would be; it ends
        // by jumping to the bootloader's vector table (after its 1 KiB
        // header) or, without one, to the application's.
        if let Some(steps) = board.boardloader {
            let to = match bootloader {
                Some(_) => board.boot_base + 0x400,
                None => board.app_vectors,
            };
            let stub = direct::image(FLASH_BASE, to, steps);
            flash[..stub.len()].copy_from_slice(&stub);
        }

        let cores: Arc<Captured<ArmV7m>> = Arc::new(Captured::new());
        let kept = Arc::clone(&cores);
        let mut bindings = catalog::bindings().map_err(rs)?;
        bindings.replace("cpu.arm.v7m", move |props| {
            let cpu = Arc::new(ArmV7m::from_props(props)?);
            kept.push(&cpu);
            Ok(cpu)
        });
        let mut registry = catalog::registry().map_err(rs)?;
        let mut classes = catalog::classes();
        let ses: Arc<rsemu::core::sync::Mutex<Vec<Arc<thd89::Thd89>>>> =
            Arc::new(rsemu::core::sync::Mutex::new(Vec::new()));
        let kept_se = Arc::clone(&ses);
        thd89::install(&mut registry, &mut classes, &mut bindings, move |d| {
            kept_se.lock().push(Arc::clone(d));
        })
        .map_err(rs)?;
        let bles: Arc<rsemu::core::sync::Mutex<Vec<Arc<ble::Ble>>>> =
            Arc::new(rsemu::core::sync::Mutex::new(Vec::new()));
        let kept_ble = Arc::clone(&bles);
        ble::install(&mut registry, &mut classes, &mut bindings, move |d| {
            kept_ble.lock().push(Arc::clone(d));
        })
        .map_err(rs)?;
        let mut options = BuildOptions::new()
            .with_classes(classes)
            .with_bindings(bindings);
        options.realize.media.insert("firmware", flash);
        if !external.is_empty() {
            options.realize.media.insert("qspi", external.to_vec());
        }
        // The machine seed (rsemu's `seed` parameter of the MCU file): the
        // TRNG's stream and the UID derive from it.
        if let Some(s) = seed {
            options
                .resolve
                .params
                .push((alloc::string::String::from("seed"), alloc::format!("{s}")));
        }
        capture::install(&mut options).map_err(rs)?;
        let keys = keys::open(&options.realize.hosts, DEFAULT_KEYPAD_PORT).map_err(rs)?;
        let ports = PORTS
            .iter()
            .map(|&n| rsemu::host::chardev::ports::open(&options.realize.hosts, n).map(|p| (n, p)))
            .collect::<rsemu::Result<Vec<_>>>()
            .map_err(rs)?;

        // The host end of the OTG link: the bus the controller's `bus`
        // names, opened first so both ends meet on it.
        let bus =
            rsemu::bus::usb::buses::open(&options.realize.hosts, board.usb_bus, 1).map_err(rs)?;

        let machine = rsemu::machine::build(model.id, &source, &registry, &options).map_err(rs)?;
        let cpu = cores
            .last()
            .ok_or(Error::Unimplemented("the board has no Cortex-M core"))?;
        let panel = capture::take(&options.realize.hosts);
        let (w, h) = match &panel {
            Some(p) => (p.info().width, p.info().height),
            None => (
                u32::from(model.display.width),
                u32::from(model.display.height),
            ),
        };
        let surface = Surface::new(PixelFormat::RGBA8888, w, h);
        let labels = model
            .input
            .iter()
            .find_map(|i| match i {
                Input::Keypad(l) | Input::Buttons(l) => Some(*l),
                _ => None,
            })
            .unwrap_or(&[]);
        let meters = board
            .entropy
            .iter()
            .map(|p| p.and_then(|path| machine.entropy_meter(path)))
            .collect();
        if let Some(mem) = machine.space("mem") {
            use rsemu::core::space::MemAttrs;
            use rsemu::core::value::Width;
            let first_stage_runs = bootloader.is_some() && board.boot_from_updater;
            let stand_in = if first_stage_runs {
                &[][..]
            } else {
                board.stand_in
            };
            for &(addr, bits) in stand_in {
                let a = u64::from(addr);
                let v = mem.read(a, Width::U32, MemAttrs::DEBUG).unwrap_or(0);
                mem.write(a, Width::U32, v | u64::from(bits), MemAttrs::DEFAULT)
                    .map_err(|_| Error::Emulator(alloc::format!("stand-in write at {addr:#x}")))?;
            }
        }
        // One at a time: both locks are leaf-ranked.
        let ses = core::mem::take(&mut *ses.lock());
        let bles = core::mem::take(&mut *bles.lock());
        let mut ok = OneKey {
            model,
            machine,
            cpu,
            panel,
            keys,
            surface,
            seen: u64::MAX,
            generation: 0,
            meters,
            ses,
            bles,
            ports,
            labels,
            systick_scaled: None,
            usb: UsbHost::new(bus),
        };
        ok.refresh();
        Ok(ok)
    }

    /// Build a OneKey board by model id, as [`crate::wallet::open`] does, but
    /// keep the concrete type: tests and bring-up tools read the MCU's
    /// registers through [`OneKey::peek32`].
    pub fn open(id: &str, image: &[u8]) -> Result<OneKey> {
        let model = crate::catalog::model(id).ok_or(Error::UnknownModel)?;
        if model.vendor != crate::catalog::Vendor::OneKey {
            return Err(Error::WrongModel);
        }
        let Image::Trezor(img) = crate::firmware::identify(image)? else {
            return Err(Error::WrongModel);
        };
        OneKey::build(model, board_for(model, &img)?, &img, image, None, None)
    }

    /// [`OneKey::open`] with a published bootloader image (`TC2B`/`OKTB`,
    /// Touch and Pro) programmed below the application and booted instead of
    /// the application itself (by the boardloader stand-in, the real one
    /// being unpublished), or the `classic-boot` updater carrying the
    /// Classic's.
    pub fn open_with_bootloader(id: &str, image: &[u8], bootloader: &[u8]) -> Result<OneKey> {
        let model = crate::catalog::model(id).ok_or(Error::UnknownModel)?;
        if model.vendor != crate::catalog::Vendor::OneKey {
            return Err(Error::WrongModel);
        }
        let Image::Trezor(img) = crate::firmware::identify(image)? else {
            return Err(Error::WrongModel);
        };
        let board = board_for(model, &img)?;
        let boot = bootloader_for(board, bootloader)?;
        OneKey::build(model, board, &img, image, Some(boot), None)
    }

    /// A debugger's read of a 32-bit word of the MCU's address space: no
    /// side effects on a peripheral that models them. `None` where nothing
    /// answers.
    pub fn peek32(&self, addr: u32) -> Option<u32> {
        use rsemu::core::space::MemAttrs;
        use rsemu::core::value::Width;
        let mem = self.machine.space("mem")?;
        mem.read(u64::from(addr), Width::U32, MemAttrs::DEBUG)
            .ok()
            .map(|v| v as u32)
    }

    /// Bring-up: a privileged data write of a 32-bit word into the MCU's
    /// address space, as a debugger's would be (side effects included).
    /// `false` where nothing takes it.
    pub fn poke32(&self, addr: u32, value: u32) -> bool {
        use rsemu::core::space::MemAttrs;
        use rsemu::core::value::Width;
        let Some(mem) = self.machine.space("mem") else {
            return false;
        };
        let mut attrs = MemAttrs::DEFAULT;
        attrs.privileged = true;
        mem.write(u64::from(addr), Width::U32, u64::from(value), attrs)
            .is_ok()
    }

    /// What the firmware wrote to each USART character port since the last
    /// call, by port name (bring-up: a debug console, a co-processor link).
    pub fn serial_take(&self) -> Vec<(&'static str, Vec<u8>)> {
        self.ports
            .iter()
            .map(|(n, p)| (*n, p.drain()))
            .filter(|(_, b)| !b.is_empty())
            .collect()
    }

    /// Bring-up: bytes into a USART character port's receive side, as the
    /// part on the other end of the line would send them. `false` for a
    /// port the board does not have (or that is wired to a modelled part).
    pub fn serial_feed(&self, port: &str, bytes: &[u8]) -> bool {
        self.ports
            .iter()
            .find(|(n, _)| *n == port)
            .is_some_and(|(_, p)| p.feed(bytes) == bytes.len())
    }

    /// The core, for bring-up tools (registers, PC).
    pub fn cpu(&self) -> &Arc<ArmV7m> {
        &self.cpu
    }

    /// The whole machine, serialised (rsemu's `Machine::save`): a bring-up
    /// checkpoint, restored with [`OneKey::load_state`] on a board built from
    /// the same images. The SE and co-processor models are in it.
    pub fn save_state(&self) -> Result<Vec<u8>> {
        self.machine.save().map_err(rs)
    }

    /// Restore what [`OneKey::save_state`] wrote.
    pub fn load_state(&mut self, bytes: &[u8]) -> Result<()> {
        self.machine.load(bytes).map_err(rs)?;
        // A checkpoint is taken between slices, after the stop-gap scaled
        // whatever reload was live.
        self.systick_scaled = self.cpu.with_sys(|s| {
            (s.syst_csr & (SYST_ENABLE | SYST_CLKSOURCE) == SYST_ENABLE).then_some(s.syst_rvr)
        });
        self.seen = u64::MAX;
        self.refresh();
        Ok(())
    }

    /// Bring-up: hold or release any line of the board's input keypad by its
    /// layout name (a button, or one of the pulled-up inputs whose function
    /// is still open), to find out which is which.
    pub fn press_line(&self, name: &str, down: bool) {
        self.keys.press(name, down);
    }

    /// The secure elements (bring-up).
    pub fn ses(&self) -> &[Arc<thd89::Thd89>] {
        &self.ses
    }

    /// The Bluetooth / power co-processors (bring-up).
    pub fn bles(&self) -> &[Arc<ble::Ble>] {
        &self.bles
    }

    /// What the firmware sent the co-processor since the last call, one line
    /// per frame (bring-up).
    pub fn ble_log(&self) -> Vec<alloc::string::String> {
        self.bles
            .iter()
            .flat_map(|b| b.take_log())
            .map(|f| ble::describe(&f))
            .collect()
    }

    /// What the firmware said to the secure elements since the last call,
    /// one line per I2C transfer (bring-up).
    pub fn se_log(&self) -> Vec<alloc::string::String> {
        self.ses
            .iter()
            .flat_map(|se| se.take_log())
            .map(|t| thd89::describe(&t))
            .collect()
    }

    /// Re-capture the panel if its content changed since the last capture.
    fn refresh(&mut self) {
        let Some(panel) = &self.panel else { return };
        let now = panel.frame_counter();
        if now != self.seen {
            self.seen = now;
            panel.capture(&mut self.surface);
            self.generation += 1;
        }
    }
}

impl Wallet for OneKey {
    fn model(&self) -> &'static Model {
        self.model
    }

    fn run_for(&mut self, ns: u64) -> Result<()> {
        // A guest fault is the firmware's business; only a framework error
        // ends the run. The run is cut at whole milliseconds of virtual time
        // (not at the caller's slices, so any front end replays the same
        // run), the USB host's frame (`FRAME_NS`), for the host's frames
        // and the SysTick stop-gap.
        let end = self.machine.now().as_nanos().saturating_add(ns);
        let r = loop {
            let now = self.machine.now().as_nanos();
            if now >= end {
                break Ok(());
            }
            let next = (now / SYSTICK_CHECK_NS + 1) * SYSTICK_CHECK_NS;
            let to = next.min(end);
            if let Err(e) = self.machine.run_for(GlobalTime::from_nanos(to - now)) {
                break Err(rs(e));
            }
            if self.machine.now().as_nanos() >= next {
                self.systick_ref();
                self.usb.frame();
            }
        };
        self.refresh();
        r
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
        if let InputEvent::Button { index, down } = ev
            && let Some(name) = self.labels.get(usize::from(index))
        {
            self.keys.press(name, down);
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

    fn diag(&self) -> alloc::string::String {
        let (faults, addr) = self.cpu.bus_faults();
        let mut s = alloc::format!(
            "pc={:#010x} xpsr={:#010x} sp={:#010x} lr={:#010x} bus-faults={faults}",
            self.cpu.pc(),
            self.cpu.xpsr(),
            self.cpu.reg(13),
            self.cpu.reg(14)
        );
        if faults > 0 {
            s += &alloc::format!(" (last at {addr:#010x})");
        }
        s += &self.usb.describe();
        s
    }

    fn usb_take(&mut self) -> Box<[u8]> {
        core::mem::take(&mut self.usb.received).into_boxed_slice()
    }

    fn usb_send(&mut self, data: &[u8]) {
        for chunk in data.chunks(64) {
            self.usb.outgoing.push(chunk.to_vec());
        }
    }

    fn usb_ready(&self) -> bool {
        self.usb.ready()
    }

    /// The machine (the secure elements and the co-processor are machine
    /// devices and save with it), the USB host and the rsemu#163 stop-gap's
    /// scaled reload (`wallet::state`). The bring-up logs
    /// ([`OneKey::se_log`], [`OneKey::ble_log`]) and the free USARTs' host
    /// buffers are not state.
    fn save_board(&self) -> Result<Vec<u8>> {
        crate::wallet::state::board_section("onekey/2", &self.machine, |w| {
            self.usb.save(w)?;
            w.bool(self.systick_scaled.is_some());
            w.u32(self.systick_scaled.unwrap_or(0));
            Ok(())
        })
    }

    fn load_board(&mut self, bytes: &[u8]) -> Result<()> {
        let (usb, scaled) = (&mut self.usb, &mut self.systick_scaled);
        crate::wallet::state::load_board_section("onekey/2", bytes, &mut self.machine, |r| {
            usb.load(r)?;
            let some = r.bool()?;
            let v = r.u32()?;
            *scaled = some.then_some(v);
            Ok(())
        })?;
        self.seen = u64::MAX;
        self.refresh();
        Ok(())
    }
}

/// `SYST_CSR.ENABLE` and `SYST_CSR.CLKSOURCE` (ARMv7-M ARM B3.3.3).
const SYST_ENABLE: u32 = 1 << 0;
const SYST_CLKSOURCE: u32 = 1 << 2;
/// How often (virtual time) the SysTick stop-gap looks at the reload.
const SYSTICK_CHECK_NS: u64 = FRAME_NS;
/// The STM32's SysTick reference: HCLK / 8 (RM0033 §5.2, RM0090 §6.2,
/// RM0433 §8.5.6).
const SYSTICK_REF_DIV: u32 = 8;

impl OneKey {
    /// STOP-GAP (rsemu#163, fixed after 0.0.27, not released): rsemu's
    /// SysTick counts the core clock whatever `CLKSOURCE` says, so a reload
    /// programmed for the STM32's HCLK/8 reference (CLKSOURCE = 0, as every
    /// OneKey firmware seen does: `RVR` = 14999 for 1 ms at 120 MHz) runs 8x
    /// fast. Every timer of the firmware then does too: the Classic's
    /// long-press timer swallows an `up`/`down` press before it is
    /// released. While the reference is selected, the reload the firmware
    /// wrote is scaled by 8 (checked every millisecond of virtual time,
    /// again after the firmware reprograms it). A read of `SYST_RVR` sees
    /// the scaled value, and `SYST_CVR` counts the 8x range. Remove with
    /// rsemu's `systick-ref-div` once released.
    fn systick_ref(&mut self) {
        let scaled = self.systick_scaled;
        self.systick_scaled = self.cpu.with_sys(|s| {
            if s.syst_csr & (SYST_ENABLE | SYST_CLKSOURCE) != SYST_ENABLE {
                return None;
            }
            if scaled != Some(s.syst_rvr) {
                let v = (s.syst_rvr & 0x00FF_FFFF) + 1;
                s.syst_rvr = (v * SYSTICK_REF_DIV - 1).min(0x00FF_FFFF);
            }
            Some(s.syst_rvr)
        });
    }
}

/// The bootloader an application image carries to install over the one in
/// flash: a vector table for code linked at 0x08000000 (initial SP in SRAM,
/// reset and the first fault handlers below 0x08010000), `size` bytes long.
/// Found by its shape, not by decoding any code (docs/wallets/onekey.md).
fn embedded_bootloader(image: &[u8], size: usize) -> Option<&[u8]> {
    (0..=image.len().saturating_sub(size))
        .step_by(4)
        .find(|&at| boot_vectors_at(image, at))
        .map(|at| &image[at..at + size])
}

/// Whether a vector table for code linked at 0x08000000 starts at `at`.
fn boot_vectors_at(image: &[u8], at: usize) -> bool {
    let word = |i: usize| crate::firmware::le32(image, at + 4 * i);
    let code = |v: u32| v & 1 == 1 && (FLASH_BASE..FLASH_BASE + 0x1_0000).contains(&v);
    word(0).is_some_and(|sp| sp & 0xFFF0_0003 == 0x2000_0000)
        && (1..6).all(|i| word(i).is_some_and(code))
}

/// The bootloader inside a bootloader-updater application: its vector table
/// (found as [`embedded_bootloader`] finds one) to the end of the file, at
/// most 64 KiB. The updater appends it after its own code; where it ends is
/// not marked, so trailing bytes past the bootloader's code may come along,
/// into flash the bootloader does not execute.
fn updater_payload(updater: &[u8]) -> Option<&[u8]> {
    let at = (0..updater.len())
        .step_by(4)
        .find(|&at| boot_vectors_at(updater, at))?;
    let end = updater.len().min(at + 0x1_0000);
    Some(&updater[at..end])
}
