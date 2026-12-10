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
//! # How far it gets (rsemu 0.0.31)
//!
//! Bootloader 2.1.16 runs its first 80 ms, then programs LPTIM1 and LPTIM3,
//! which rsemu does not model (rsemu#236), and waits on them for good. No
//! screen, no USB. The board file maps plain RAM over the blocks the
//! machine lacks (stop-gaps naming the issue) so the wait shows; nothing of
//! the board outside the MCU is wired yet.
//!
//! Bring-up knob (native builds): `WLTEMU_T3W1_BOARD=<file>` reads the
//! board file from there instead of the built-in one, so wiring can be
//! tried without a rebuild.
//!
//! # What is not modelled
//!
//! The boardloader (not published: the stand-in leaves only what is listed
//! in [`HANDOFF`]), the low-power timers, the display path past the LTDC,
//! the touch controller, the OPTIGA and TROPIC01 (their buses are not
//! known), the BLE co-processor, the fuel gauge, haptics, NFC and wireless
//! charging: see docs/wallets/trezor.md, *Safe 7*.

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
/// FPU on, as on the Safe 5 (`super::t3`) [?].
const HANDOFF: &[direct::Step] = &[
    direct::Step::Word(0x4602_0c8c, 1 << 18),
    direct::Step::Word(0x420c_0800, 1 << 2),
    direct::Step::Word(0xe000_ed88, 0x00f0_0000),
];

/// SECBOOTADD0 at the stub.
const EDITS: &[crate::board::Edit] = &[crate::board::Edit {
    find: "  param boot         = 0x0C000000",
    replace: "  param boot         = 0x0C004000",
    why: "SECBOOTADD0 at the boardloader, past the secret area",
}];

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

fn flash_image(bytes: &[u8], bootloader_image: Option<&[u8]>, vectors: u32) -> Result<Vec<u8>> {
    let mut flash = vec![0xFFu8; FLASH_SIZE];
    boot::place(&mut flash, FLASH_BASE, FIRMWARE_BASE, bytes)?;
    if let Some(bl) = bootloader_image {
        boot::place(&mut flash, FLASH_BASE, BOOTLOADER_BASE, bl)?;
    }
    let stub = direct::image(STUB_BASE, vectors, HANDOFF);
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
            flash_image(bytes, None, FIRMWARE_BASE + img.code_offset)?,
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
        buttons: false,
        optiga_reset: None,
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
