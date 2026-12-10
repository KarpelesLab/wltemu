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
//! * the first two 8 KiB sectors (`0x0C000000`–`0x0C003FFF`) are the
//!   **secret area**, and stay erased, as a factory leaves them: the
//!   bootloaders' flash-area table names it (sectors 0–1) and keep their
//!   monotonic counters in it, a 16-byte block written per step at +0x30
//!   (the bootloader's) and +0x430 (the firmware's), counted up to the first
//!   erased block, anything written past that a failure (the
//!   "version_check.c:29" screen when our stub sat there). A `TRZS` header
//!   at +0 and a 32-byte key at +0x10, which the bootloader copies into
//!   TAMP's backup registers (SAES's boot hardware key) when present, are
//!   left to the bootloader to create;
//! * the boardloader is not published, so the sectors from `0x0C004000` up to
//!   the bootloader hold our stub ([`direct`]), with SECBOOTADD0 pointing at
//!   it (an edit of the MCU file's `boot`). It enters the bootloader (or,
//!   with none given, the firmware: direct boot, lower fidelity). Its
//!   hand-off table is short: the RNG running ([`HANDOFF`]) and, on the Safe
//!   3, the clock tree at 160 MHz ([`CLOCK_T3B1`]), the SRAM unprivileged
//!   ([`sram_unprivileged`]) and the OLED up on SPI1 ([`HANDOFF_T3B1`]),
//!   which the older releases (bootloader 2.1.10, firmware 2.8.3–2.10.0)
//!   expect; the later ones set up their clocks, the GTZC, pins, the FSMC
//!   or SPI and the panel themselves.
//!
//! What a real boot chain does and this does not: verify signatures, set the
//! option bytes, the watermarks and write protection, and whatever else the
//! boardloader leaves in the TrustZone controllers.
//!
//! # How far it gets (rsemu 0.0.28)
//!
//! Both reach their lock screens on their stock bootloaders, with USB
//! enumerated (docs/wallets/trezor.md has the account). rsemu 0.0.28 fixed
//! the OPTIGA's HMAC authorization (rsemu#155), the CRS (rsemu#156) and the
//! IPS glass's polarity (rsemu#151, `glass` in the Safe 5's board file). One
//! stop-gap is back: the OPTIGA's reset pin (`super::board::ResetPin`): the
//! model has the pin since 0.0.30, but its sink is built on the fly and a
//! wire keeps only a weak reference to it, so it never moves (rsemu#232,
//! still so in 0.0.31).

use alloc::boxed::Box;
use alloc::vec;
use alloc::vec::Vec;

use super::board::{Board, ResetPin, Spec};
use super::boot;
use super::direct;
use crate::catalog::{Input, Model};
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
/// The secret area: the first two 8 KiB sectors. The bootloaders keep their
/// monotonic counters in it (16-byte blocks at +0x30 and +0x430, a block
/// written per increment), so it must stay erased as the factory leaves it.
const SECRET_SIZE: u32 = 0x4000;
/// Where our boardloader stand-in goes, and where the core resets to
/// (SECBOOTADD0): the sector after the secret area.
const STUB_BASE: u32 = FLASH_BASE + SECRET_SIZE;
/// The board-capabilities block ([`boot::capabilities`]): the last 256
/// bytes before the bootloader, where firmware 2.5.2 and later read it.
const CAPABILITIES: u32 = BOOTLOADER_BASE - 0x100;

/// What our boardloader stand-in leaves running: the RNG, clocked
/// (`RCC_AHB2ENR1.RNGEN`, bit 18, RM0456) and enabled (`RNG_CR.RNGEN`, bit
/// 2). Bootloader 2.1.10 (the Safe 3's for firmware 2.8.10–2.10.0) reads
/// the RNG first thing without setting it up, spinning on `RNG_SR.DRDY`, so
/// the boardloader must leave it so [?]; 2.1.16 and later set it up
/// themselves, and this changes nothing for them. And the FPU on (`CPACR`
/// CP10/CP11 full access, ARMv8-M B3.2): the Safe 3's firmware 2.8.3 and
/// 2.8.7 execute FP instructions without enabling it (a NOCP UsageFault, then
/// a lockup, on bootloader 2.1.10, which leaves `CPACR` as it finds it), as
/// the Model T's stand-in leaves it on ([`super::t2::HANDOFF`]) [?].
const HANDOFF: &[direct::Step] = &[
    direct::Step::Word(0x4602_0c8c, 1 << 18),
    direct::Step::Word(0x420c_0800, 1 << 2),
    direct::Step::Word(0xe000_ed88, 0x00f0_0000),
];

/// What the Safe 3 rev. B's boardloader stand-in leaves on top of
/// [`HANDOFF`]: the OLED up and running on SPI1. Firmware 2.8.10–2.10.0
/// never set up the display: they leave SPI1 unclocked, port G's pins and
/// PC8 at their reset values, and send the panel nothing but `00 10 40` and
/// the 1024 bytes of a frame, so the boardloader must leave all of it so
/// [?]. Black-box (`WLTEMU_SPI=spi1`, `WLTEMU_PEEK`): what 2.12.5 and 2.13.1
/// set up themselves, the same way:
///
/// * PWR clocked (`RCC_AHB3ENR.PWREN`) and VDDIO2 declared valid
///   (`PWR_SVMCR.IO2SV`, bit 29): port G is on VDDIO2 (RM0456 §10);
/// * GPIOA–G clocked (`RCC_AHB2ENR1` bits 0–6, with the RNG's), SPI1
///   clocked (`RCC_APB2ENR.SPI1EN`, bit 12);
/// * PG5 and PG8 driven high and made outputs, PG2 (SCK) and PG4 (MOSI) on
///   AF5, PC8 (D/C) an output;
/// * SPI1's `CFG1` = `0x30070007` (PCLK/16, 8-bit) and `CFG2` = `0x20420000`
///   (SSOE, master, simplex transmit), as 2.13.1 leaves them;
/// * [`OLED_INIT`] sent with D/C low, one transfer of up to 8 bytes at a
///   time (RM0456 §68.4: `TSIZE`, `CSTART`, then `EOT`).
///
/// 2.12 and later send all of this themselves, so it changes nothing for
/// them.
const HANDOFF_T3B1: &[direct::Step] = &[
    direct::Step::Word(0x4602_0c94, 1 << 2),
    direct::Step::Word(0x4602_0810, 1 << 29),
    direct::Step::Word(0x4602_0c8c, (1 << 18) | 0x7f),
    direct::Step::Word(0x4602_0ca4, 1 << 12),
    direct::Step::Word(GPIOG + 0x14, (1 << 5) | (1 << 8)),
    direct::Step::Word(GPIOG + 0x20, 0x0005_0500),
    direct::Step::Word(GPIOG, 0xfffd_f6ef),
    direct::Step::Word(GPIOC, 0xfffd_ffff),
    direct::Step::Word(SPI1 + 0x08, 0x3007_0007),
    direct::Step::Word(SPI1 + 0x0c, 0x2042_0000),
];

/// The Safe 3 rev. B's clock tree as its boardloader leaves it [?]: SYSCLK
/// from PLL1 at 160 MHz. Bootloader 2.1.10 and firmware 2.8.3 and 2.8.7
/// never set up a clock (they run on the 4 MHz MSIS the part resets to, so
/// slowly that 2.8.7's OPTIGA start-up times out mid-frame and it stops on
/// "Cannot initialize optiga."), yet 2.8.7 starts with `SystemCoreClock` =
/// 160 000 000 in its initialised data (from the image's code): the stage
/// before them must have left the PLL running. What it leaves is taken from
/// firmware 2.8.9's own clock set-up (from the image's code, the function
/// before `0x0C0613F4`), step for step, which bootloaders 2.1.16 and 2.1.18
/// leave identical (`WLTEMU_PEEK`), RM0456 Rev 7 §10, §11:
///
/// * PWR clocked (`RCC_AHB3ENR.PWREN`), voltage range 1 (`PWR_VOSR.VOS` =
///   11), waiting on `VOSRDY` and `PWR_SVMSR.ACTVOSRDY`;
/// * HSI16 on (`RCC_CR.HSION`), waiting on `HSIRDY`;
/// * PLL1 from HSI16, M = 1 (`PLL1CFGR` = `0x0004000E`: `PLL1SRC` = 10,
///   `PLL1RGE` = 11, `PLL1REN`), N = 10, P = 5, Q = R = 1 (`PLL1DIVR` =
///   `0x00000809`): 160 MHz on R; on, waiting on `PLL1RDY`;
/// * HSI48 on (`HSI48ON`), waiting on `HSI48RDY`;
/// * four flash wait states (`FLASH_ACR.LATENCY` = 4), then SYSCLK from
///   PLL1 (`RCC_CFGR1.SW` = 11, waiting on `SWS`), then the prefetch on
///   (`PRFTEN`).
///
/// Firmware that sets its clocks itself (2.8.9 and later) writes the same
/// values over them.
const CLOCK_T3B1: &[direct::Step] = &[
    direct::Step::Word(RCC + 0x94, 1 << 2),
    direct::Step::Word(PWR + 0x0c, 3 << 16),
    direct::Step::Wait(PWR + 0x0c, 1 << 15),
    direct::Step::Wait(PWR + 0x3c, 1 << 15),
    direct::Step::Word(RCC, 0x0000_0135),
    direct::Step::Wait(RCC, 1 << 10),
    direct::Step::Word(RCC + 0x34, 0x0000_0809),
    direct::Step::Word(RCC + 0x28, 0x0004_000e),
    direct::Step::Word(RCC, 0x0100_0135),
    direct::Step::Wait(RCC, 1 << 25),
    direct::Step::Word(RCC, 0x0100_1135),
    direct::Step::Wait(RCC, 1 << 13),
    direct::Step::Word(FLASH, 4),
    direct::Step::Wait(FLASH, 4),
    direct::Step::Word(RCC + 0x1c, 3),
    direct::Step::Wait(RCC + 0x1c, 0xc),
    direct::Step::Word(FLASH, 0x104),
];

/// The Safe 3 rev. B's SRAM as its boardloader leaves it [?]: every 512-byte
/// block of SRAM1–3 unprivileged (`GTZC1_MPCBBz_PRIVCFGRx` = 0), still
/// Secure. With TZEN = 1 the part resets them all Secure **and privileged**
/// (RM0456 Rev 7 §5.4.6), and an unprivileged data access to a privileged
/// block fails silently: reads zero, writes ignored, no bus error (§5.4.2).
/// Firmware 2.8.3 and the bootloader it carries (2.1.8) never touch the
/// GTZC (none of its addresses in the image), yet 2.8.3 drops its thread
/// mode to unprivileged (`MSR CONTROL, #1` at `0x0C0A0E42`, from the image's
/// code) and keeps running on its stack in SRAM2 and its data in SRAM1: on
/// the reset value its next `PUSH` is lost, the `POP` after it loads zero
/// into the PC, and it stops on "INTERNAL ERROR (UF)" (`CFSR.INVSTATE`). So
/// the stage before them must leave the SRAM unprivileged. Bootloader 2.1.10
/// does not touch the GTZC either; 2.1.16 and firmware 2.8.7 and later
/// program all of it themselves (all of SRAM1–3 unprivileged but SRAM1's
/// last block and the start of SRAM2, `WLTEMU_PEEK`), over these values.
/// The registers at their Secure alias: MPCBB1 (SRAM1, 12 super-blocks),
/// MPCBB2 (SRAM2, 4), MPCBB3 (SRAM3, 512 KiB: 32), `PRIVCFGR` at +0x200 (§5.8, Table 33).
/// (Until 2026-12-10 only 16 of SRAM3's 32 were cleared, so its upper
/// half stayed privileged: the Safe 5 2.7.2 – 2.8.3 heap there read zero.)
fn sram_unprivileged() -> Vec<direct::Step> {
    [(MPCBB1, 12), (MPCBB2, 4), (MPCBB3, 32)]
        .iter()
        .flat_map(|&(base, n)| (0..n).map(move |i| direct::Step::Word(base + 0x200 + 4 * i, 0)))
        .collect()
}

/// What the Safe 5's boardloader stand-in leaves on top of [`HANDOFF`]: the
/// panel's FSMC pins set up and the panel awake with its TE on. Bootloader 2.1.10 (installed by firmware 2.8.9
/// – 2.10.0 at their first start) programs the FSMC itself (`BCR1` =
/// `0x80001081`, `BTR1` = `0x00100615`) but never clocks GPIOD or configures
/// a pin of it (`RCC_AHB2ENR1` = `0x00060032`, `GPIOD_MODER` = 0 at 1 s:
/// `WLTEMU_PEEK`), and then waits for good on a black screen polling a GPIO:
/// so the boardloader must leave the pins so [?]. Taken from what
/// bootloader 2.1.16 leaves (`WLTEMU_PEEK` once it has started 2.11.0), the
/// Model T's FSMC wiring (RM0456 Rev 7 §13 for the registers):
///
/// * GPIOA–E clocked (`RCC_AHB2ENR1` bits 0–4, with the RNG's bit 18);
/// * D0–D7 on PD14, PD15, PD0, PD1, PE7–PE10, NOE PD4, NWE PD5, NE1 PD7,
///   A16 (the panel's D/CX) PD11, all AF12; PD12, the panel's TE, an input:
///   `GPIOD_MODER` = `0xACBFBAFA`, `AFRL`/`AFRH` = `0xC0CC00CC`/`0xCC00C000`,
///   PE7–PE10 alternate (`GPIOE_MODER` = `0xFFEABFFF`), `AFRH` = `0x00000CCC`;
/// * the FSMC clocked (`RCC_AHB2ENR2.FSMCEN`) and NE1 as 2.1.10 and 2.1.16
///   program it (`BCR1` = `0x80001081`, `BTR1` = `0x00100615`);
/// * the panel awake, 16-bit colour, TE on in V-blank mode (ST7789VW:
///   SLPOUT 11h, COLMOD 3Ah = 55h, TEON 35h with TEM = 0, DISPON 29h), as the
///   Model T's stand-in leaves it (`super::t2::HANDOFF`): with the pins
///   alone, 2.1.10 still waits on a black screen.
///
/// With these and [`CLOCK_T3B1`] and the SRAM unprivileged, 2.1.10 starts
/// firmware 2.8.9 (docs/wallets/trezor.md, *Firmware that installs its own
/// bootloader*). Bootloader 2.1.16 and the firmware it starts set the same
/// values themselves.
const HANDOFF_T3T1: &[direct::Step] = &[
    direct::Step::Word(RCC + 0x8c, (1 << 18) | 0x1f),
    direct::Step::Word(GPIOD + 0x20, 0xc0cc_00cc),
    direct::Step::Word(GPIOD + 0x24, 0xcc00_c000),
    direct::Step::Word(GPIOD, 0xacbf_bafa),
    direct::Step::Word(GPIOE + 0x24, 0x0000_0ccc),
    direct::Step::Word(GPIOE, 0xffea_bfff),
    direct::Step::Word(RCC + 0x90, 1),
    direct::Step::Word(FMC, 0x8000_1081),
    direct::Step::Word(FMC + 4, 0x0010_0615),
    direct::Step::Byte(LCD_CMD, 0x11),
    direct::Step::Byte(LCD_CMD, 0x3a),
    direct::Step::Byte(LCD_DATA, 0x55),
    direct::Step::Byte(LCD_CMD, 0x35),
    direct::Step::Byte(LCD_DATA, 0x00),
    direct::Step::Byte(LCD_CMD, 0x29),
];
/// The FSMC's control registers at their Secure alias, and the panel's
/// command and data addresses (NE1, A16 low or high).
const FMC: u32 = 0x520d_0400;
const LCD_CMD: u32 = 0x6000_0000;
const LCD_DATA: u32 = 0x6001_0000;

/// GTZC1's MPCBB1–3 at their Secure alias (RM0456 Rev 7 §5.3, Table 29).
const MPCBB1: u32 = 0x5003_2c00;
const MPCBB2: u32 = 0x5003_3000;
const MPCBB3: u32 = 0x5003_3400;

/// RCC, PWR and the flash interface's registers at their Secure aliases, as
/// the firmware addresses them.
const RCC: u32 = 0x5602_0c00;
const PWR: u32 = 0x5602_0800;
const FLASH: u32 = 0x5002_2000;

/// GPIOC–E, GPIOG and SPI1 at their Secure aliases (TZEN = 1).
const GPIOC: u32 = 0x5202_0800;
const GPIOD: u32 = 0x5202_0c00;
const GPIOE: u32 = 0x5202_1000;
const GPIOG: u32 = 0x5202_1800;
const SPI1: u32 = 0x5001_3000;

/// The OLED's initialisation as firmware 2.12.5 and 2.13.1 send it, byte for
/// byte, before their first frame (SSD1306 rev 1.1 §9, §10): display off;
/// clock D5 80; multiplex A8 3F (64 rows); offset D3 00; start line 40;
/// charge pump 8D 14 (on); horizontal addressing 20 00; segment remap A1
/// and COM scan C8 (the glass mounted turned); COM pins DA 12; contrast 81
/// CF; pre-charge D9 F1; VCOMH DB 40; A4, A6; display on.
pub const OLED_INIT: &[u8] = &[
    0xae, 0xd5, 0x80, 0xa8, 0x3f, 0xd3, 0x00, 0x40, 0x8d, 0x14, 0x20, 0x00, 0xa1, 0xc8, 0xda, 0x12,
    0x81, 0xcf, 0xd9, 0xf1, 0xdb, 0x40, 0xa4, 0xa6, 0xaf,
];

/// [`CLOCK_T3B1`], the SRAM unprivileged ([`sram_unprivileged`]),
/// [`HANDOFF`], then [`HANDOFF_T3B1`], then [`OLED_INIT`] over SPI1.
fn t3b1_handoff() -> Vec<direct::Step> {
    use direct::Step::{Byte, Wait, Word};
    let mut v = CLOCK_T3B1.to_vec();
    v.extend(sram_unprivileged());
    v.extend_from_slice(HANDOFF);
    v.extend_from_slice(HANDOFF_T3B1);
    for chunk in OLED_INIT.chunks(8) {
        // D/C low (BSRR reset bit), TSIZE, SPE, CSTART, the bytes, wait for
        // EOT, clear EOT and TXTF, SPE off.
        v.push(Word(GPIOC + 0x18, 1 << (8 + 16)));
        v.push(Word(SPI1 + 0x04, chunk.len() as u32));
        v.push(Word(SPI1, 1));
        v.push(Word(SPI1, (1 << 9) | 1));
        for &b in chunk {
            v.push(Byte(SPI1 + 0x20, b));
        }
        v.push(Wait(SPI1 + 0x14, 1 << 3));
        v.push(Word(SPI1 + 0x18, (1 << 3) | (1 << 4)));
        v.push(Word(SPI1, 0));
    }
    v
}

/// The Safe 5's: [`CLOCK_T3B1`], the SRAM unprivileged
/// ([`sram_unprivileged`]), [`HANDOFF`], then [`HANDOFF_T3T1`].
fn t3t1_handoff() -> Vec<direct::Step> {
    let mut v = CLOCK_T3B1.to_vec();
    v.extend(sram_unprivileged());
    v.extend_from_slice(HANDOFF);
    v.extend_from_slice(HANDOFF_T3T1);
    v.extend_from_slice(TZSC_SECURE);
    v
}

/// The Safe 5's peripherals and bus masters as its boardloader leaves them
/// [?]: every securable one Secure (`GTZC1_TZSC_SECCFGR1`–`3` =
/// `0x000FFFFF`, `0x000001FF`, `0x007FFFFF`), the values bootloader 2.1.16
/// and firmware 2.8.7 – 2.13.1 program (`WLTEMU_PEEK` at 4 s), RM0456 Rev 7
/// §5.8. Firmware 2.7.2 – 2.8.3 and the 2.1.10 they run on never program the
/// TZSC (all six words read zero there), yet draw through the DMA2D into
/// their frame buffer in Secure SRAM: with `SECCFGR3.DMA2DSEC` clear the
/// accelerator is a Non-secure master (§5.4, Table 4), the MPCBBs drop its
/// writes, and the screen showed only the strokes the CPU drew while the UI
/// never moved on. The privilege words (`PRIVCFGRx`) are left at zero, as the
/// SRAM's are ([`sram_unprivileged`]): 2.8.3 runs its thread mode
/// unprivileged. Later stages write their own values over these.
const TZSC_SECURE: &[direct::Step] = &[
    direct::Step::Word(TZSC + 0x10, 0x000f_ffff),
    direct::Step::Word(TZSC + 0x14, 0x0000_01ff),
    direct::Step::Word(TZSC + 0x18, 0x007f_ffff),
];
/// GTZC1's TZSC at its Secure alias (RM0456 Rev 7 §5.3).
const TZSC: u32 = 0x5003_2400;

/// SECBOOTADD0 at the stub, as the option bytes of a provisioned device
/// point it at the boardloader.
const EDITS: &[crate::board::Edit] = &[crate::board::Edit {
    find: "  param boot         = 0x0C000000",
    replace: "  param boot         = 0x0C004000",
    why: "SECBOOTADD0 at the boardloader, past the secret area",
}];

/// One of the two U5 models.
struct Variant {
    tag: &'static [u8; 4],
    fragment: &'static str,
    touch: Option<&'static str>,
    /// The I2C bus the OPTIGA sits on.
    optiga: &'static str,
    /// What our boardloader stand-in leaves.
    handoff: fn() -> Vec<direct::Step>,
    /// The pin the firmware pulses low to reset the OPTIGA (from the image's
    /// code: 2.13.1's OPTIGA start-up drives it low for 10 ms, then high,
    /// and waits 20 ms; whether it is the part's reset or its supply is not
    /// known [?]).
    optiga_reset: ResetPin,
}

const T3B1: Variant = Variant {
    tag: b"T3B1",
    fragment: include_str!("../../../machines/trezor-t3b1.board"),
    touch: None,
    optiga: "i2c1",
    handoff: t3b1_handoff,
    // PE13; PF13, an open-drain output, is held low through it [?].
    optiga_reset: ResetPin {
        port: 0x5202_1000,
        pin: 13,
    },
};

const T3T1: Variant = Variant {
    tag: b"T3T1",
    fragment: include_str!("../../../machines/trezor-t3t1.board"),
    touch: Some("touch"),
    optiga: "i2c3",
    handoff: t3t1_handoff,
    // PB1; PF13, an open-drain output, is held low through it [?].
    optiga_reset: ResetPin {
        port: 0x5202_0400,
        pin: 1,
    },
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
fn flash_image(
    bytes: &[u8],
    bootloader_image: Option<&[u8]>,
    vectors: u32,
    v: &Variant,
) -> Result<Vec<u8>> {
    let handoff = (v.handoff)();
    let mut flash = vec![0xFFu8; FLASH_SIZE];
    boot::place(&mut flash, FLASH_BASE, FIRMWARE_BASE, bytes)?;
    if let Some(bl) = bootloader_image {
        boot::place(&mut flash, FLASH_BASE, BOOTLOADER_BASE, bl)?;
    }
    let stub = direct::image(STUB_BASE, vectors, &handoff);
    debug_assert!(stub.len() <= (CAPABILITIES - STUB_BASE) as usize);
    boot::place(&mut flash, FLASH_BASE, STUB_BASE, &stub)?;
    boot::place(
        &mut flash,
        FLASH_BASE,
        CAPABILITIES,
        &boot::capabilities(v.tag),
    )?;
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
) -> Result<SafeU5> {
    let v = variant(model)?;
    let (flash, how) = match bootloader_image {
        Some(bl) if !bl.is_empty() => {
            let (hdr, version) = bootloader(bl, v.tag)
                .ok_or(Error::BadImage("not a bootloader for this model (TRZB)"))?;
            let flash = flash_image(bytes, Some(bl), BOOTLOADER_BASE + hdr, v)?;
            (flash, Boot::Stock { version })
        }
        _ => (
            flash_image(bytes, None, FIRMWARE_BASE + img.code_offset, v)?,
            Boot::Direct,
        ),
    };
    let board = Board::build(Spec {
        name: model.id,
        mcu: MCU,
        edits: EDITS,
        fragment: v.fragment,
        media: vec![("firmware", flash)],
        entropy: ENTROPY,
        touch: v.touch,
        usb: Some("usb"),
        seed,
        engine,
        optiga: Some(v.optiga),
        buttons: v.touch.is_none(),
        optiga_reset: Some(v.optiga_reset),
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
        build(
            model,
            image,
            &img,
            bootloader,
            None,
            crate::wallet::Engine::Interp,
        )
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
        match ev {
            InputEvent::Touch { x, y, down } => self.board.touch(x, y, down),
            InputEvent::Button { index, down } => {
                let labels = self.model.input.iter().find_map(|i| match i {
                    Input::Buttons(l) => Some(*l),
                    _ => None,
                });
                if let Some(name) = labels.and_then(|l| l.get(usize::from(index))) {
                    self.board.press(name, down);
                }
            }
            _ => {}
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
        let flash = flash_image(&[0u8; 0x900], None, FIRMWARE_BASE + 0x800, &T3T1).unwrap();
        let stub = (STUB_BASE - FLASH_BASE) as usize;
        assert_eq!(&flash[stub + 4..stub + 8], &0x0c00_4009u32.to_le_bytes());
        assert_eq!(
            &flash[stub + 0x54..stub + 0x58],
            &0x0c05_0800u32.to_le_bytes()
        );
        assert_eq!(flash[0x5_0000], 0);
        // The secret area is left erased, as the factory leaves it.
        assert!(flash[..SECRET_SIZE as usize].iter().all(|&b| b == 0xff));
        // The board capabilities name the model, before the bootloader.
        let caps = (CAPABILITIES - FLASH_BASE) as usize;
        assert_eq!(&flash[caps..caps + 10], b"TRZC\x02\x04T3T1");
    }
}
