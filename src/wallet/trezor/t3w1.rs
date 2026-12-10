//! The Trezor Safe 7 (T3W1): rsemu's STM32U5G9 with TrustZone enabled
//! (`stm32u5g9-tz`), with the board wiring in `machines/trezor-t3w1.board`.
//!
//! Learned black-box from the published images (bootloader 2.1.16, firmware
//! 2.11.1 and 2.13.1, read as data and run here; docs/wallets/trezor.md,
//! *Safe 7*). The Trezor source is GPL-3.0 and is not read (CLAUDE.md).
//!
//! # Flash layout (4 MiB, at the Secure alias)
//!
//! * `0x0C000000`: the secret area, left erased as on the other U5 boards.
//! * `0x0C004000`: our boardloader stand-in ([`direct`]); the core resets
//!   there (SECBOOTADD0). The board-capabilities block at `0x0C00BF00`, the
//!   address bootloader 2.1.16 and firmware 2.11.1 hold as a literal (nine
//!   and eleven times) [?]; the U585 boards keep it just before their
//!   bootloader.
//! * `0x0C01E000`: the bootloader, a `TRZQ` image: header `0x4000` bytes
//!   (its length at +0x1C), vectors after it. 187 pointers of 2.1.16 land
//!   on string starts with that base, at most 4 with any other 8 KiB page.
//! * `0x0C05E000`: the firmware (`TRZV` + `TRZF` + a `TSEC` secure monitor
//!   with its vectors at +0xC00); 211 pointers (Secure alias) and 10 357
//!   (Non-secure alias, `0x0805E000`) of 2.11.1 land on string starts with
//!   that base.
//!
//! # How far it gets (rsemu 0.0.32)
//!
//! rsemu 0.0.32 has the U5's LPTIMs, the 4 MiB part's flash registers and
//! RAMCFG (rsemu#236), so bootloader 2.1.16 runs on: it clears its SRAM,
//! starts its drivers (the RTC, which needs the clock [`HANDOFF`] leaves,
//! and its power manager, whose PMIC, an nPM1300 at 0x6B on I2C1, is not
//! modelled: rsemu#239), and with the power manager down takes a cold
//! start for "no power": it blinks, and 3 s later restarts with a boot
//! command into its off path, which waits 5 s for the BLE part's status
//! and restarts again, for good. No screen, no USB. The power button
//! (PE5) is wired; holding it changes the path but not the outcome.
//!
//! Direct boot enters the firmware's secure monitor (its vectors past the
//! `TSEC` header); with SYSCFG and GPIOJ stood in for (rsemu#240, board
//! file) 2.11.1's monitor runs, talks on I2C4 and restarts every ~150 ms.
//!
//! Bring-up knob (native builds): `WLTEMU_T3W1_BOARD=<file>` reads the
//! board file from there instead of the built-in one, so wiring can be
//! tried without a rebuild.
//!
//! # What is not modelled
//!
//! The boardloader (not published: the stand-in leaves only what is listed
//! in [`HANDOFF`]), the nPM1300 PMIC (rsemu#239), the display path past
//! the LTDC, the touch controller, the OPTIGA and TROPIC01 (their buses are
//! not known), the BLE co-processor, haptics, NFC and the STWLC32 wireless
//! charging receiver: see docs/wallets/trezor.md, *Safe 7*.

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

/// The MCU: rsemu's STM32U5G9 with TZEN = 1 (rsemu#229).
const MCU: &str = "stm32u5g9-tz";
/// The TRNGs' device paths, in the catalog's order (the MCU's RNG, the
/// OPTIGA, the TROPIC01, the BLE part); only the RNG exists on the board yet.
const ENTROPY: &[&str] = &["rng", "optiga", "tropic01", "ble"];
/// The wiring.
const FRAGMENT: &str = include_str!("../../../machines/trezor-t3w1.board");
/// The model tag in every header.
const TAG: &[u8; 4] = b"T3W1";

/// The flash array, at its Secure alias: 4 MiB.
const FLASH_BASE: u32 = 0x0c00_0000;
const FLASH_SIZE: usize = 4 << 20;
/// Where a firmware image's vendor header goes.
pub const FIRMWARE_BASE: u32 = 0x0c05_e000;
/// Where a bootloader image's `TRZQ` header goes.
pub const BOOTLOADER_BASE: u32 = 0x0c01_e000;
/// The bootloader's room: up to the firmware.
const BOOTLOADER_MAX: usize = (FIRMWARE_BASE - BOOTLOADER_BASE) as usize;
/// Where our boardloader stand-in goes, past the two-sector secret area.
const STUB_BASE: u32 = FLASH_BASE + 0x4000;
/// The board-capabilities block ([`boot::capabilities`]).
const CAPABILITIES: u32 = 0x0c00_bf00;

/// What our boardloader stand-in leaves: the RNG clocked and running, the
/// FPU on, as on the Safe 5 (`super::t3`) [?]; and the RTC running on the
/// LSE.
///
/// The RTC: bootloader 2.1.16 initialises it (`RTC_ICSR.INIT`, then waits
/// on `INITF` for 1000 ticks) without selecting its clock first, so an
/// earlier stage, or the backup domain kept from an earlier boot, has left
/// `RCC_BDCR` with the LSE on, `RTCSEL` = LSE and `RTCEN` (RM0456 Rev 7
/// §11.8.39); with no RTC clock it fails `INITF`, shows nothing and resets
/// after 3 s, for good. That it is the LSE is the bootloader's own choice:
/// its routine that sets up the RTC clock (run later, from its code)
/// writes `RTCSEL` = 01 [?]. `BDCR` takes writes only with
/// `PWR_DBPR.DBP` (§10.10.12), which needs the PWR clock (`RCC_AHB3ENR`
/// bit 2). The RTC's register clock, `RCC_APB3ENR.RTCAPBEN` (§11.8.30),
/// is left on too: the bootloader sets only its Sleep-mode twin
/// (`APB3SMENR`) before using the RTC, and with it off the RTC reads zero.
const HANDOFF: &[direct::Step] = &[
    direct::Step::Word(0x4602_0c8c, 1 << 18),
    direct::Step::Word(0x420c_0800, 1 << 2),
    direct::Step::Word(0xe000_ed88, 0x00f0_0000),
    direct::Step::Word(0x4602_0c94, 1 << 2),
    direct::Step::Word(0x4602_0828, 1),
    direct::Step::Word(0x4602_0cf0, 1),
    direct::Step::Wait(0x4602_0cf0, 1 << 1),
    direct::Step::Word(0x4602_0cf0, (1 << 15) | (1 << 8) | 1),
    direct::Step::Word(0x4602_0ca8, 1 << 21),
];

/// SECBOOTADD0 at the stub, and the board's HSE crystal.
///
/// The HSE: bootloader 2.1.16 runs SYSCLK from PLL1 on the HSE with M = 2,
/// N = 10, R = 1 (`RCC_PLL1CFGR` = `0x0004010F`, `PLL1DIVR` = `0x809`,
/// RM0456 Rev 7 §11.8.6, §11.8.9), not bypassed (`RCC_CR.HSEBYP` clear),
/// and keeps 160 000 cycles a millisecond and 160 a microsecond for its
/// SysTick tick and delays: it expects 160 MHz, the part's maximum, so a
/// 32 MHz crystal [?] (read from the image's code). On the machine's
/// 16 MHz Discovery crystal the core ran at 80 MHz and every timeout took
/// twice as long. rsemu's RCC rates the clock tree against its `hse`
/// parameter, which must be the `osc hse` the tree hangs off, so both
/// move, and each fixed domain the machine derives from the crystal is
/// re-divided to keep its rate. **STOP-GAP** (rsemu#238): the machine has
/// no parameter for its crystal.
const EDITS: &[crate::board::Edit] = &[
    crate::board::Edit {
        find: "  param boot         = 0x0C000000",
        replace: "  param boot         = 0x0C004000",
        why: "SECBOOTADD0 at the boardloader, past the secret area",
    },
    // The 32 MHz crystal, and every fixed domain the machine derives
    // from it kept at its rate (rsemu#238).
    crate::board::Edit {
        find: "  osc hse = 16000000 Hz",
        replace: "  osc hse = 32000000 Hz",
        why: "the board's 32 MHz HSE [?]",
    },
    crate::board::Edit {
        find: "    clock   = hse\n    variant = \"u5\"\n    hse     = 16000000",
        replace: "    clock   = hse / 2\n    variant = \"u5\"\n    hse     = 32000000",
        why: "RCC runs PLL1 over the 32 MHz HSE",
    },
    crate::board::Edit {
        find: "  object sysclk  \"clock\" { clock = hse / 4 }",
        replace: "  object sysclk  \"clock\" { clock = hse / 8 }",
        why: "MSIS's 4 MHz",
    },
    crate::board::Edit {
        find: "  object pixclk  \"clock\" { clock = hse * 25 / 16 }",
        replace: "  object pixclk  \"clock\" { clock = hse * 25 / 32 }",
        why: "the LTDC's 25 MHz",
    },
    crate::board::Edit {
        find: "  object laneclk \"clock\" { clock = hse * 125 / 32 }",
        replace: "  object laneclk \"clock\" { clock = hse * 125 / 64 }",
        why: "the DSI's 62.5 MHz",
    },
    crate::board::Edit {
        find: "  object eflash \"st.flash\" {\n    clock   = hse\n",
        replace: "  object eflash \"st.flash\" {\n    clock   = hse / 2\n",
        why: "the flash's 16 MHz timing clock",
    },
    crate::board::Edit {
        find: "  object pwr \"st.pwr\" { clock = hse,",
        replace: "  object pwr \"st.pwr\" { clock = hse / 2,",
        why: "PWR's 16 MHz",
    },
    crate::board::Edit {
        find: "  object rng  \"st.rng\"  { clock = hse * 3,",
        replace: "  object rng  \"st.rng\"  { clock = hse * 3 / 2,",
        why: "the RNG's 48 MHz",
    },
    crate::board::Edit {
        find: "  object otgfs \"usb.dwc2\" { clock = hse * 3,",
        replace: "  object otgfs \"usb.dwc2\" { clock = hse * 3 / 2,",
        why: "USB's 48 MHz",
    },
    crate::board::Edit {
        find: "  object sdmmc1 \"stm32.sdmmc\" { clock = hse * 3,",
        replace: "  object sdmmc1 \"stm32.sdmmc\" { clock = hse * 3 / 2,",
        why: "SDMMC's 48 MHz",
    },
];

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

/// A Safe 7 bootloader image: `TRZQ`, the model tag at +4, its version at
/// +12, its header length at +0x1C (the files `data.trezor.io/bootloader/
/// t3w1/` serves, and the copy a firmware carries).
pub fn bootloader(bytes: &[u8]) -> Option<(u32, [u8; 3])> {
    if !bytes.starts_with(b"TRZQ") || bytes.len() > BOOTLOADER_MAX {
        return None;
    }
    if bytes.get(4..8)? != TAG {
        return None;
    }
    let hdr = u32::from_le_bytes(bytes.get(0x1c..0x20)?.try_into().ok()?);
    let v = bytes.get(12..15)?;
    ((hdr as usize) < bytes.len()).then_some((hdr, [v[0], v[1], v[2]]))
}

/// Where the first code of a firmware image starts, relative to its vendor
/// header: past the `TRZV`/`TRZF` headers, and past the secure monitor's
/// `TSEC` header (`0x400` bytes, its vectors after it) when there is one,
/// as in every Safe 7 image (docs/wallets/trezor.md, *Safe 7*).
fn secure_vectors(bytes: &[u8], img: &TrezorImage) -> u32 {
    let at = img.code_offset as usize;
    if bytes.get(at..at + 4) == Some(b"TSEC") {
        img.code_offset + 0x400
    } else {
        img.code_offset
    }
}

fn flash_image(bytes: &[u8], bootloader_image: Option<&[u8]>, vectors: u32) -> Result<Vec<u8>> {
    let mut flash = vec![0xFFu8; FLASH_SIZE];
    boot::place(&mut flash, FLASH_BASE, FIRMWARE_BASE, bytes)?;
    if let Some(bl) = bootloader_image {
        boot::place(&mut flash, FLASH_BASE, BOOTLOADER_BASE, bl)?;
    }
    // FAULTMASK set at the jump, as the real chain hands over (from the
    // image's code: bootloader 2.1.16's jump at `0x0C024C68` runs `cpsid
    // f`, and its reset handler (`0x0C0331EE`) and the secure monitors'
    // of 2.11.1 (`0x0C0717D6`) and 2.13.1 (`0x0C07369E`) end their RAM
    // set-up with `cpsie f`).
    let stub = direct::image_masked(STUB_BASE, vectors, HANDOFF);
    debug_assert!(stub.len() <= (CAPABILITIES - STUB_BASE) as usize);
    boot::place(&mut flash, FLASH_BASE, STUB_BASE, &stub)?;
    boot::place(
        &mut flash,
        FLASH_BASE,
        CAPABILITIES,
        &boot::capabilities(TAG),
    )?;
    Ok(flash)
}

/// Build a Safe 7. `bootloader`: `None` or an empty slice boots directly;
/// otherwise a `TRZQ` bootloader file.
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
            let (hdr, version) =
                bootloader(bl).ok_or(Error::BadImage("not a Safe 7 bootloader (TRZQ, T3W1)"))?;
            let flash = flash_image(bytes, Some(bl), BOOTLOADER_BASE + hdr)?;
            (flash, Boot::Stock { version })
        }
        _ => (
            flash_image(bytes, None, FIRMWARE_BASE + secure_vectors(bytes, img))?,
            Boot::Direct,
        ),
    };
    #[cfg(feature = "std")]
    let bring_up = std::env::var("WLTEMU_T3W1_BOARD")
        .ok()
        .and_then(|p| std::fs::read_to_string(p).ok());
    #[cfg(feature = "std")]
    let fragment = bring_up.as_deref().unwrap_or(FRAGMENT);
    #[cfg(not(feature = "std"))]
    let fragment = FRAGMENT;
    let board = Board::build(Spec {
        name: model.id,
        mcu: MCU,
        edits: EDITS,
        fragment,
        media: vec![("firmware", flash)],
        entropy: ENTROPY,
        touch: None,
        usb: Some("usb"),
        seed,
        engine,
        optiga: None,
        buttons: true,
    })?;
    Ok(Box::new(Safe7 { model, board, how }))
}

/// A running Safe 7.
#[derive(Debug)]
pub struct Safe7 {
    model: &'static Model,
    board: Board,
    how: Boot,
}

impl Wallet for Safe7 {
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
            // The one button, the board file's keypad `power`.
            InputEvent::Button { index: 0, down } => self.board.press("power", down),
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

    #[test]
    fn a_bootloader_is_a_trzq_image_for_the_t3w1() {
        let mut bl = vec![0u8; 0x4100];
        bl[..4].copy_from_slice(b"TRZQ");
        bl[4..8].copy_from_slice(b"T3W1");
        bl[12..15].copy_from_slice(&[2, 1, 16]);
        bl[0x1c..0x20].copy_from_slice(&0x4000u32.to_le_bytes());
        assert_eq!(bootloader(&bl), Some((0x4000, [2, 1, 16])));
        bl[4..8].copy_from_slice(b"T3T1");
        assert_eq!(bootloader(&bl), None);
    }

    #[test]
    fn the_layout_leaves_the_secret_area_erased() {
        let flash = flash_image(&[0u8; 0x1000], None, FIRMWARE_BASE + 0x800).unwrap();
        assert_eq!(flash.len(), 4 << 20);
        assert!(flash[..0x4000].iter().all(|&b| b == 0xff));
        let stub = (STUB_BASE - FLASH_BASE) as usize;
        assert_eq!(&flash[stub + 4..stub + 8], &0x0c00_4009u32.to_le_bytes());
        let caps = (CAPABILITIES - FLASH_BASE) as usize;
        assert_eq!(&flash[caps..caps + 10], b"TRZC\x02\x04T3W1");
        assert_eq!(flash[(FIRMWARE_BASE - FLASH_BASE) as usize], 0);
    }
}
