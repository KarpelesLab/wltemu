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
//! | Touch, Pro | STM32H747: 150 IRQ vectors, 128 KiB DTCM stack, a DSI host | rsemu `stm32h747` + `machines/onekey-touch.board` / `onekey-pro.board` |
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
//!   application. The image's tail goes to the QUADSPI NOR (Touch) or to a
//!   file on the eMMC's FAT volume (Pro) ([`Tail`]).
//!
//! Nothing else is synthesised in flash: what is not programmed stays erased.
//!
//! **Parts modelled here** (protocol-level: their firmware is not run): the
//! THD89 secure element on I2C1 ([`thd89`]) and the Bluetooth / power
//! co-processor on USART2 ([`ble`]), on the Classic and the Classic 1S.

pub mod ble;
pub mod blepro;
pub mod emmc;
pub mod se1s;
pub mod se1s_app;
pub mod se1s_keys;
pub mod sepro;
pub mod thd89;
pub mod ulpi;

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
    /// Where the image's tail goes, past the part the MCU's flash holds.
    tail: Tail,
    /// Device paths of the TRNGs, in [`Model::entropy_sources`] order; `None`
    /// for a chip with no model (yet).
    entropy: &'static [Option<&'static str>],
    /// The USB bus the MCU's OTG controller wired to the host connector
    /// plugs into (rsemu's `bus` property), where the host end is opened.
    usb_bus: &'static str,
    /// The eMMC's user area as it leaves the factory.
    emmc: EmmcKind,
    /// The touch controller the panel's fingers go to, if the board has one.
    touch: Option<TouchCtl>,
    /// Flash-"OTP" blocks (32 bytes each, in the sector at [`OTP_BASE`])
    /// the factory has written on a device that leaves it, where the
    /// emulator cannot pass the factory's own step: a declared stand-in
    /// (docs/wallets/onekey.md, *Pro: the factory's tests*).
    factory_otp: &'static [(u32, &'static [u8])],
    /// Files the factory leaves on the eMMC's first FAT volume
    /// (`EmmcKind::Factory`), by path, likewise stood in.
    factory_files: &'static [(&'static str, &'static [u8])],
    /// Resource-package files (by suffix) the board leaves off the eMMC: a
    /// declared stop-gap for a part the emulator lacks (the Pro's JPEGs,
    /// rsemu#216).
    omit_resources: &'static [&'static str],
}

/// The H7 boards' flash "OTP": 32-byte blocks in the sector at 0x081E0000,
/// block `n` at `OTP_BASE + 32 x (n + 1)` (*from the image's code*: the Pro
/// application's `flash_otp_read` at 0x08112B7C, the Touch bootloader's at
/// 0x08038EB8).
const OTP_BASE: u32 = 0x081E_0000;

/// A touch controller, by the class rsemu models it with; each takes its
/// fingers from the host touch port `touch` (the record/replay seam).
#[derive(Clone, Copy)]
enum TouchCtl {
    /// `goodix.gt911` (the Pro's).
    Gt911,
    /// `hynitron.cst3xx` (the Touch's).
    Cst3xx,
}

/// The host end of a board's touch controller.
enum TouchPort {
    Gt911(Arc<rsemu::dev::gt911::Panel>),
    Cst3xx(Arc<rsemu::dev::cst3xx::Panel>),
}

/// What a board's eMMC holds as it leaves the factory.
#[derive(Debug, Clone, Copy)]
enum EmmcKind {
    /// None fitted, or the MCU file's own left blank.
    Blank,
    /// The Touch's and the Pro's two FAT volumes and their resource
    /// package ([`emmc`]), with the image's tail where the board keeps it
    /// there ([`Tail::EmmcFile`]) and its factory files.
    Factory,
}

/// Where a Touch or Pro image's tail lives (docs/wallets/onekey.md, *The
/// image's tail*): the release file's first `split` bytes go to the MCU's
/// flash at the image base, the rest elsewhere, from where the firmware
/// copies it to SDRAM at 0xD1C00000.
#[derive(Clone, Copy)]
enum Tail {
    /// The whole image is in the MCU's flash.
    None,
    /// The rest in the external NOR on QUADSPI, at its offset 0.
    Qspi { split: usize },
    /// The rest as a file on the eMMC's FAT volume.
    EmmcFile { split: usize, path: &'static str },
}

impl Tail {
    fn split(self) -> usize {
        match self {
            Tail::None => 0,
            Tail::Qspi { split } | Tail::EmmcFile { split, .. } => split,
        }
    }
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
        // The crystal: the firmware programs the PLL with M = 25, N = 240,
        // P = 2 from HSE (`RCC_PLLCFGR` = 0x05403C19), which RM0090 §7.3.2's
        // 1-2 MHz VCO input admits only for a 25 MHz HSE (an 8 MHz one gives
        // 0.32 MHz). So a 25 MHz crystal [?], and the core at 120 MHz; the
        // MCU file's 8 MHz Discovery crystal ran it at 38.4 MHz.
        Edit {
            find: "  osc hse = 8000000 Hz",
            replace: "  osc hse = 25000000 Hz",
            why: "the 1S's HSE crystal is 25 MHz",
        },
        Edit {
            find: "    clock-hz = 8000000\n    variant = \"f42x\"",
            replace: "    clock-hz = 25000000\n    variant = \"f42x\"",
            why: "the flash's timing clock is the 25 MHz crystal",
        },
        Edit {
            find: "    variant = \"f4\"\n    hse     = 8000000",
            replace: "    variant = \"f4\"\n    hse     = 25000000",
            why: "RCC runs PLLCFGR over the 25 MHz crystal",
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
    tail: Tail::None,
    entropy: &[Some("rng"), None],
    // OTG FS on PA11/PA12 (docs/wallets/onekey.md, *Board wiring*).
    usb_bus: "usb",
    emmc: EmmcKind::Blank,
    touch: None,
    factory_otp: &[],
    factory_files: &[],
    omit_resources: &[],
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
    tail: Tail::None,
    entropy: &[Some("rng"), None],
    // OTG FS on PA11/PA12 (docs/wallets/onekey.md, *Board wiring*).
    usb_bus: "usb",
    emmc: EmmcKind::Blank,
    touch: None,
    factory_otp: &[],
    factory_files: &[],
    omit_resources: &[],
};

/// Touch and Pro: an STM32H747 (the M7 side) with 150 IRQ vectors. The
/// images are linked at 0x08060000 (`OKTV` vendor header there, the firmware
/// header at +0x600, code at +0xA00, the full vector table at +0xC00). Their
/// first 1.5 MiB is programmed into the MCU's flash and the rest where each
/// model keeps it ([`Tail`], docs/wallets/onekey.md, *Image format*). The
/// boardloader at 0x08000000 is not published: a declared stand-in
/// ([`H7_BOARDLOADER`]) runs there and jumps to the bootloader, or straight
/// to the application without one. An H747 rather than an H757: the images
/// hold the DSI host's address and none of the H757's CRYP or HASH [?].
///
/// The application and bootloader keep frame buffers at 0xD0000000 (SDNE1):
/// an SDRAM on bank 2, whose size is not known [?].
const SDRAM2: Edit = Edit {
    find: "  param sdram2 = 0",
    replace: "  param sdram2 = 32M",
    why: "SDRAM on SDNE1 (0xD0000000) [?]",
};

/// Pro: rsemu's `stm32h747` board already carries the Pro's GT911 (I2C1,
/// 0x5D), its eMMC (SDMMC1) and its four THD89 stand-ins (I2C4, 0x10-0x13),
/// each placed there from what this bootloader does.
const PRO: Board = Board {
    mcu: "stm32h747",
    edits: &[
        SDRAM2,
        // A board-identity voltage on ADC1 channel 7 (PA7, `ADC_SQR1` = 0x1C0,
        // `PCSEL` = 0x80): the bootloader converts it to millivolts
        // (raw x 3300 / 65535) and maps bands of it to a code, from the
        // image's code (the routine at 0x0803A36A): 256-344 mV 300, 897-1212
        // 1055, 1264-1709 1487, 1710-2257 1964, anything else 0. A code up
        // to 1963 copies the image's tail from the QUADSPI window
        // (0x90000000), which this bootloader's own MPU forbids (region 0's
        // subregion 0x80000000-0x9FFFFFFF has no access): a MemManage fault
        // and its wipe. 1964 reads it from the eMMC instead, so that is the
        // band this board is in: 2000 mV [?].
        Edit {
            find: "  object adc12 \"st.adc\" { variant = \"h7\", adcs = 2 }",
            replace: "  object adc12 \"st.adc\" { variant = \"h7\", adcs = 2, adc1-mv = [0, 0, 0, 0, 0, 0, 0, 2000] }",
            why: "the Pro's board-identity divider on PA7 [?]",
        },
        // rsemu's `tmc.thd89` answers `GET DATA` only, with the boot state;
        // wltemu's protocol-level model answers the Pro's session, envelope
        // and wallet (src/wallet/onekey/sepro.rs), each SE's key minted from
        // the board's seed and its address.
        Edit {
            find: "  object se1 \"tmc.thd89\" { bus = \"i2c4\", address = 0x10, state = se-state }\n  object se2 \"tmc.thd89\" { bus = \"i2c4\", address = 0x11, state = se-state }\n  object se3 \"tmc.thd89\" { bus = \"i2c4\", address = 0x12, state = se-state }\n  object se4 \"tmc.thd89\" { bus = \"i2c4\", address = 0x13, state = se-state }\n",
            replace: "  object se1 \"onekey.thd89\" { bus = \"i2c4\", address = 0x10, variant = \"pro\", seed = seed }\n  object se2 \"onekey.thd89\" { bus = \"i2c4\", address = 0x11, variant = \"pro\", seed = seed }\n  object se3 \"onekey.thd89\" { bus = \"i2c4\", address = 0x12, variant = \"pro\", seed = seed }\n  object se4 \"onekey.thd89\" { bus = \"i2c4\", address = 0x13, variant = \"pro\", seed = seed }\n",
            why: "the Pro's SEs at their protocol (onekey.thd89, variant pro)",
        },
        // UART4 runs to the Bluetooth co-processor: the bootloader and the
        // application frame `5A A5 ..` requests there (version, key,
        // signature: src/wallet/onekey/blepro.rs). They receive by circular
        // DMA and take a frame on the receiver timeout (`CR2.RTOEN`, `RTOR`
        // 250 bit times, `CR1.RTOIE`), which rsemu counts under `timing =
        // "brr"` only.
        Edit {
            find: "  object uart4   \"st.usart\" { clock = usart234578clk, timing = \"brr\", variant = \"u5\", port = \"uart4\" }",
            replace: "  object uart4   \"st.usart\" { clock = usart234578clk, timing = \"brr\", variant = \"u5\", link = \"ble\" }",
            why: "UART4 runs to the co-processor (onekey.ble, variant pro), not a host port, with its bit time (answers are taken on the receiver timeout)",
        },
    ],
    wiring: include_str!("../../machines/onekey-pro.board"),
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
    // The bootloader reads `0:data/fw_p2.bin` from the eMMC's FAT volume
    // into 0xD1C00000 (the strings beside the copy: "Firmware file P2 size
    // mismatch!", "... (P2_EMMC_1)").
    tail: Tail::EmmcFile {
        split: 0x18_0000,
        path: "/data/fw_p2.bin",
    },
    entropy: &[Some("rng"), None, None],
    // Which of the two OTG controllers reaches the connector is open [?].
    usb_bus: "usb1",
    // The eMMC as the factory leaves it: the bootloader stops on
    // "emmc_fs_mount" over a blank one, and the application mounts two FAT
    // volumes ("0:Onekey Data", "1:User Data": `f_fdisk(0, plist, work)` and
    // the labels are in its strings, as in the Touch's) and reads its fonts
    // off the first, from OneKey's resource package. The bootloader reads
    // the image's tail from `0:data/fw_p2.bin` there.
    emmc: EmmcKind::Factory,
    touch: Some(TouchCtl::Gt911),
    // The application's factory tests (touch, SE, eMMC, motor, camera, NFC
    // with a OneKey Lite card, fingerprint, flash LED) end by writing "test
    // passed" into OTP block 13 (FLASH_OTP_FACTORY_TEST; *from the image's
    // code*, 0x0811F9F0), and are skipped while it is written (0x0811F614).
    // The emulator has no NFC reader, fingerprint sensor or LED to pass
    // them on: the record is the factory's, stood in.
    //
    // Then a burn-in (`device_burnin_test`, 0x0811FAE0: fingerprint, camera
    // and the rest, cycled) is skipped only when OTP block 7
    // (FLASH_OTP_BLOCK_BURNIN_TEST) holds "device burn-in test done" and the
    // file `test_res` on the eMMC holds its last state, 0x22222222 in its
    // first and third words (0x0811FBCC-0x0811FC12); stood in the same way.
    factory_otp: &[(7, b"device burn-in test done"), (13, b"test passed")],
    factory_files: &[(
        "/test_res",
        &[0x22, 0x22, 0x22, 0x22, 0, 0, 0, 0, 0x22, 0x22, 0x22, 0x22],
    )],
    // STOP-GAP (rsemu#216): the resource package's JPEGs (wallpapers, the
    // app drawer's icons) stay off the eMMC. rsemu's stm32h747 has no JPEG
    // codec or MDMA (the board maps both as RAM), and the application
    // decodes every JPEG it draws with them (HAL_JPEG_Decode_DMA from its
    // LVGL image decoder, *from the image's code*: 0x080AB952 ->
    // 0x08120F88), waiting 500 ms for a decode that never ends, on every
    // redraw: after the unlock its home screen never drew again and USB
    // requests timed out. A missing file fails at once (`f_open`,
    // 0x081209F0), and LVGL draws its "No data" placeholder, as it already
    // did for the lock screen's wallpaper. Remove when rsemu models them.
    omit_resources: &[".jpg", ".jpeg"],
};

/// Touch: the same MCU, with its own parts in place of the Pro's.
const TOUCH: Board = Board {
    mcu: "stm32h747",
    edits: &[
        SDRAM2,
        // The touch controller on I2C1 is a Hynitron CST3xx-class part at
        // 0x1A (docs/wallets/onekey.md, *Touch*), not the Pro's GT911: the
        // same wires, the other part.
        Edit {
            find: "  object touch \"goodix.gt911\" {\n    clock   = hse-osc * 1000000 / hse\n    address = touch-address\n",
            replace: "  object touch \"hynitron.cst3xx\" {\n    clock   = hse-osc * 1000000 / hse\n",
            why: "the Touch's touch controller is a CST3xx at 0x1A",
        },
        // No THD89 on the Touch: its images hold no I2C4 address, and its
        // secure element is the single-wire part on PD13 (the board file).
        Edit {
            find: "  object se1 \"tmc.thd89\" { bus = \"i2c4\", address = 0x10, state = se-state }\n  object se2 \"tmc.thd89\" { bus = \"i2c4\", address = 0x11, state = se-state }\n  object se3 \"tmc.thd89\" { bus = \"i2c4\", address = 0x12, state = se-state }\n  object se4 \"tmc.thd89\" { bus = \"i2c4\", address = 0x13, state = se-state }\n",
            replace: "",
            why: "the Touch has no THD89s on I2C4",
        },
    ],
    wiring: include_str!("../../machines/onekey-touch.board"),
    flash: 2 << 20,
    image_base: 0x0806_0000,
    embedded_boot: 0,
    boot_base: 0x0802_0000,
    boot_from_updater: false,
    stand_in: &[],
    boardloader: Some(H7_BOARDLOADER),
    app_vectors: 0x0806_0C00,
    tail: Tail::Qspi { split: 0x18_0000 },
    entropy: &[Some("rng"), None, None],
    // Which of the two OTG controllers reaches the connector is open [?].
    usb_bus: "usb1",
    // The Touch has an eMMC too: its bootloader runs an "EMMC test" in the
    // factory and, on a normal start, mounts its first FAT volume and stops
    // on "emmc_fs_mount(true, false)" over a blank one; the application
    // mounts both, and reads its fonts and pictures off the first
    // ([`emmc`], docs/wallets/onekey.md, *Touch: the eMMC*). The tail stays
    // in the NOR.
    emmc: EmmcKind::Factory,
    touch: Some(TouchCtl::Cst3xx),
    factory_otp: &[],
    factory_files: &[],
    omit_resources: &[],
};

/// The STM32H7 boards' **boardloader stand-in**: what the published
/// bootloaders (and the applications, direct-booted) were seen to use
/// without setting it up, so what the unpublished boardloader leaves behind
/// on the device. Each item, and how it was found, is in
/// docs/wallets/onekey.md (*Boardloader stand-in*); the values only the
/// boardloader knows (the SDRAM's geometry, the panel's timings) are ours
/// [?], and so is the core's rate.
const H7_BOARDLOADER: &[direct::Step] = &[
    // The clock tree, first. Neither bootloader programs PLL1, and both time
    // their short delays with DWT_CYCCNT, counting SystemCoreClock /
    // 100 000 000 cycles a unit (from the image's code: the Touch
    // bootloader's routine at 0x0803CA80): on the 64 MHz HSI that is zero,
    // every delay vanishes, and the Touch's bit-banged single wire is too
    // fast for its ATECC. So the boardloader leaves the core on PLL1, at
    // 400 MHz here [?] (the H747's VOS1 rating; the real rate is not known):
    // the LDO supply [?] (PWR_CR3.LDOEN, wait CSR1.ACTVOSRDY), VOS1
    // (D3CR.VOS, wait VOSRDY), the 25 MHz HSE (CR.HSEON, wait HSERDY),
    // PLL1 from it (M 5, N 160, P 2, Q 4, R 2; 4-8 MHz input range), two
    // flash wait states (ACR), AXI/AHB /2, every APB /2, then SYSCLK on PLL1
    // (CFGR.SW, wait SWS). RM0399 §7.4, §8.5, §9.
    direct::Step::Word(0x5802_480C, 1 << 1),
    direct::Step::Wait(0x5802_4804, 1 << 13),
    direct::Step::Word(0x5802_4818, 0b11 << 14),
    direct::Step::Wait(0x5802_4818, 1 << 13),
    direct::Step::Word(0x5802_4400, 1 | (1 << 16)),
    direct::Step::Wait(0x5802_4400, 1 << 17),
    direct::Step::Word(0x5802_4428, 0x0202_0000 | (5 << 4) | 2),
    direct::Step::Word(0x5802_442C, 0x01FF_0000 | (0b10 << 2)),
    direct::Step::Word(0x5802_4430, 159 | (1 << 9) | (3 << 16) | (1 << 24)),
    direct::Step::Word(0x5802_4400, 1 | (1 << 16) | (1 << 24)),
    direct::Step::Wait(0x5802_4400, 1 << 25),
    direct::Step::Word(0x5200_2000, 0x22),
    direct::Step::Word(0x5802_4418, 0x48),
    direct::Step::Word(0x5802_441C, 0x440),
    direct::Step::Word(0x5802_4420, 0x40),
    direct::Step::Word(0x5802_4410, 0b011),
    direct::Step::Wait(0x5802_4410, 0b011 << 3),
    // The FPU (CPACR CP10, CP11 full access): with SYSCLK on PLL1 the Touch
    // bootloader works its clock out in floating point and takes a NOCP
    // UsageFault without it; it never enables the FPU itself.
    direct::Step::Word(0xE000_ED88, 0xF << 20),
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
    // RCC_APB3ENR.DSIEN too, for the DSI host below.
    direct::Step::Word(0x5802_44E4, (1 << 3) | (1 << 4)),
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
    // The DSI host (RM0399 §34) carrying the LTDC to the panel: the Pro
    // bootloader stops it and starts it again (DSI_CR.EN 1, 0, 1), so it
    // finds it running; the Touch bootloader never touches it and still
    // shows a picture. The regulator (WRPCR.REGEN, then WISR.RRS), the
    // D-PHY PLL (NDIV 125, IDF 2, ODF 1 [?]; rsemu stores, not runs, them)
    // and its lock (WISR.PLLLS), the PHY's clock and data-lane enables
    // (PCTLR.CKE, DEN), two lanes (PCONFR.NL) [?], then the host and its
    // wrapper on (DSI_CR.EN, DSI_WCR.DSIEN).
    direct::Step::Word(0x5000_0430, 1 << 24),
    direct::Step::Wait(0x5000_040C, 1 << 12),
    direct::Step::Word(0x5000_0430, (1 << 24) | (125 << 2) | (2 << 11) | 1),
    direct::Step::Wait(0x5000_040C, 1 << 8),
    direct::Step::Word(0x5000_00A0, (1 << 1) | (1 << 2)),
    direct::Step::Word(0x5000_00A4, 1),
    direct::Step::Word(0x5000_0004, 1),
    direct::Step::Word(0x5000_0404, 1 << 3),
    // The panel out of sleep and on (DCS SLPOUT 11h, DISPON 29h, as short
    // writes through DSI_GHCR, each once the command FIFO has drained,
    // GPSR.CMDFE): neither bootloader sends the panel anything, and a
    // panel left asleep shows nothing. Which controller the glass has is
    // open [?]: rsemu's board fits an OTM8009A.
    direct::Step::Word(0x5000_006C, 0x05 | (0x11 << 8)),
    direct::Step::Wait(0x5000_0074, 1),
    direct::Step::Word(0x5000_006C, 0x05 | (0x29 << 8)),
    direct::Step::Wait(0x5000_0074, 1),
    // I2C1's clock (RCC_APB1LENR.I2C1EN): the Touch bootloader programs I2C1
    // and talks to its touch controller without enabling it.
    direct::Step::Word(0x5802_44E8, 1 << 21),
    // SysTick, last: the Touch bootloader's millisecond delay counts SysTick
    // interrupts and it never programs SysTick (without this it waits for
    // ever in its first delay). 1 ms of the 400 MHz core clock.
    direct::Step::Word(0xE000_E014, 399_999),
    direct::Step::Word(0xE000_E018, 0),
    direct::Step::Word(0xE000_E010, 0b111),
];

/// `boot`: a published bootloader (Touch, Pro) or the `classic-boot` updater
/// that carries one (Classic), as [`OneKey::open_with_bootloader`] takes it;
/// `None` or empty: the board's default (the 1S's own, otherwise direct boot).
/// `resources`: the Touch's resource package, installed on its eMMC
/// ([`emmc`]); refused on the other models.
pub(crate) fn open(
    model: &'static Model,
    image: Image,
    raw: &[u8],
    boot: Option<&[u8]>,
    seed: Option<u64>,
    resources: Option<&[u8]>,
    engine: crate::wallet::Engine,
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
        model, board, &img, raw, boot, seed, resources, engine,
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
        // The Classic shares the Trezor One's `T1B1` tag; its 2.x releases
        // carry none (on bootloader 2.0.0 they stop at "Unknown bootloader
        // detected", their own check: docs/wallets/onekey.md).
        "classic" if img.magic == *b"TRZF" && img.model.is_none_or(|m| m == *b"T1B1") => {
            Ok(&CLASSIC)
        }
        "touch" if img.magic == *b"OKTF" => Ok(&TOUCH),
        "pro" if img.magic == *b"TC2F" => Ok(&PRO),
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
    /// The host end of the touch controller, where the board has one.
    touch: Option<TouchPort>,
    /// The Touch's eMMC medium, whose writes the board's save state carries.
    emmc: Option<Arc<emmc::Emmc>>,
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
    #[allow(clippy::too_many_arguments)]
    fn build(
        model: &'static Model,
        board: &Board,
        img: &TrezorImage,
        raw: &[u8],
        bootloader: Option<&[u8]>,
        seed: Option<u64>,
        resources: Option<&[u8]>,
        engine: crate::wallet::Engine,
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
        // MCU's flash, and past the split where the model keeps its tail.
        let mut flash = vec![0xFFu8; board.flash];
        let off = (board.image_base - FLASH_BASE) as usize;
        let len = (img.code_offset as usize + img.code_len as usize).min(raw.len());
        let (here, external) = match board.tail.split() {
            0 => (len, &[][..]),
            split => (len.min(split), raw.get(split..len).unwrap_or(&[])),
        };
        for &(block, bytes) in board.factory_otp {
            let at = (OTP_BASE - FLASH_BASE + 32 * (block + 1)) as usize;
            let mut b = [0u8; 32];
            b[..bytes.len()].copy_from_slice(bytes);
            flash[at..at + 32].copy_from_slice(&b);
        }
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
            let cpu = Arc::new(crate::board::cortex_m(props, engine)?);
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
        ulpi::install(&mut registry, &mut classes, &mut bindings).map_err(rs)?;
        let mut options = BuildOptions::new()
            .with_classes(classes)
            .with_bindings(bindings)
            .with_includes(rsemu::machine::catalog::includes());
        options.realize.media.insert("firmware", flash);
        if let Tail::Qspi { .. } = board.tail
            && !external.is_empty()
        {
            options.realize.media.insert("qspi", external.to_vec());
        }
        let mut emmc_medium = None;
        if resources.is_some() && !matches!(board.emmc, EmmcKind::Factory) {
            return Err(Error::Unimplemented(
                "a resource package on this board (only the Touch and the Pro take one)",
            ));
        }
        if let EmmcKind::Factory = board.emmc {
            let origin = match resources {
                Some(r) => alloc::format!(
                    "resources {:032x}/{}",
                    crate::wallet::state::fnv128(r),
                    r.len()
                ),
                None => alloc::string::String::from("no resources"),
            };
            let mut files: Vec<(&str, &[u8])> = board.factory_files.to_vec();
            if let Tail::EmmcFile { path, .. } = board.tail {
                files.push((path, external));
            }
            let m = Arc::new(emmc::Emmc::new(
                emmc::build_with(resources, &files, board.omit_resources)?,
                origin,
            ));
            rsemu::dev::medium::install(&options.realize.hosts, "emmc", m.clone()).map_err(rs)?;
            emmc_medium = Some(m);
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
        let hosts = &options.realize.hosts;
        let touch = match board.touch {
            Some(TouchCtl::Gt911) => Some(TouchPort::Gt911(
                rsemu::dev::gt911::touch::open(hosts, "touch").map_err(rs)?,
            )),
            Some(TouchCtl::Cst3xx) => Some(TouchPort::Cst3xx(
                rsemu::dev::cst3xx::touch::open(hosts, "touch").map_err(rs)?,
            )),
            None => None,
        };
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
            usb: UsbHost::new(bus),
            touch,
            emmc: emmc_medium,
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
        OneKey::build(
            model,
            board_for(model, &img)?,
            &img,
            image,
            None,
            None,
            None,
            crate::wallet::Engine::Interp,
        )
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
        OneKey::build(
            model,
            board,
            &img,
            image,
            Some(boot),
            None,
            None,
            crate::wallet::Engine::Interp,
        )
    }

    /// [`OneKey::open_with_bootloader`], with the Touch's resource package
    /// (`res-<version>.zip`) on its eMMC as the factory leaves it
    /// ([`emmc`]).
    pub fn open_with_resources(
        id: &str,
        image: &[u8],
        bootloader: &[u8],
        resources: &[u8],
    ) -> Result<OneKey> {
        let model = crate::catalog::model(id).ok_or(Error::UnknownModel)?;
        if model.vendor != crate::catalog::Vendor::OneKey {
            return Err(Error::WrongModel);
        }
        let Image::Trezor(img) = crate::firmware::identify(image)? else {
            return Err(Error::WrongModel);
        };
        let board = board_for(model, &img)?;
        let boot = bootloader_for(board, bootloader)?;
        OneKey::build(
            model,
            board,
            &img,
            image,
            Some(boot),
            None,
            Some(resources),
            crate::wallet::Engine::Interp,
        )
    }

    /// The Touch's eMMC, where the board has that one.
    pub fn emmc(&self) -> Option<&Arc<emmc::Emmc>> {
        self.emmc.as_ref()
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
            let next = (now / USB_SLICE_NS + 1) * USB_SLICE_NS;
            let to = next.min(end);
            if let Err(e) = self.machine.run_for(GlobalTime::from_nanos(to - now)) {
                break Err(rs(e));
            }
            if self.machine.now().as_nanos() >= next {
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
        match ev {
            InputEvent::Button { index, down } => {
                if let Some(name) = self.labels.get(usize::from(index)) {
                    self.keys.press(name, down);
                }
            }
            InputEvent::Touch { x, y, down } => match &self.touch {
                Some(TouchPort::Gt911(p)) => p.set(0, down, x, y),
                Some(TouchPort::Cst3xx(p)) => p.set(0, down, x, y),
                None => {}
            },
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
        s += &crate::board::jit_diag(&self.cpu);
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
    /// devices and save with it) and the USB host (`wallet::state`). The bring-up logs
    /// ([`OneKey::se_log`], [`OneKey::ble_log`]) and the free USARTs' host
    /// buffers are not state.
    fn save_board(&self) -> Result<Vec<u8>> {
        crate::wallet::state::board_section("onekey/5", &self.machine, |w| {
            self.usb.save(w)?;
            w.bool(self.emmc.is_some());
            if let Some(e) = &self.emmc {
                e.save(w);
            }
            Ok(())
        })
    }

    fn load_board(&mut self, bytes: &[u8]) -> Result<()> {
        let usb = &mut self.usb;
        let emmc = &self.emmc;
        crate::wallet::state::load_board_section("onekey/5", bytes, &mut self.machine, |r| {
            usb.load(r)?;
            match (r.bool()?, emmc) {
                (true, Some(e)) => e.load(r),
                (false, None) => Ok(()),
                _ => Err(Error::State(alloc::string::String::from(
                    "the save state's eMMC is not this board's",
                ))),
            }
        })?;
        self.seen = u64::MAX;
        self.refresh();
        Ok(())
    }
}

/// How often (virtual time) the USB host is serviced between run slices.
const USB_SLICE_NS: u64 = FRAME_NS;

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
