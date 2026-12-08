//! BitBox02 and BitBox02 Nova (docs/wallets/bitbox02.md): rsemu's `bitbox02`
//! machine (the ATSAMD51J20A with the board's ATECC608A, SH1107 OLED and the
//! touch sliders on the PTC) with the wiring in `machines/bitbox02.board`.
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
//! The flash also carries what BitBox's factory set-up leaves (rsemu's
//! `machines/bitbox02.machine`, "The image"; offsets from BitBox's
//! Apache-2.0 `src/flags.h` and `src/memory/`): the MCU's halves of the
//! secure chip's three keys, chunk 0 marked factory-installed with the other
//! halves, and chunk 1's noise static key and salt root ([`factory`]). The
//! keys are the ones rsemu's board puts in the ATECC's slots 0-2, fixed and
//! public: an emulated BitBox02 is not a wallet. Without them the firmware
//! finds the unit not set up and stops.
//!
//! # Boot
//!
//! With a bootloader (`bootloader_*.bin`, published for 1.0.0 and 1.0.1), it
//! goes at `0x0` and runs, and a `.signed.bin`'s header goes into its boot
//! data ([`bootdata`]), where its own USB upgrade would have put it: it
//! verifies the signatures and starts the application, as a device does
//! (bootloader 1.0.1 and firmware 4.1.0 seen so). Without one, **direct boot (lower fidelity)**: the
//! application's own vector table is copied to `0x0`, so the core starts in
//! the application with every handler where the application put it. What
//! the bootloader would have done first (verify the signatures, set up the
//! clocks and the MPU, hand over state) is not done.
//!
//! # The sliders
//!
//! [`InputEvent::Touch`] on the 128 x 64 picture stands for a finger on a
//! slider: the upper half of the picture for the slider above the glass, the
//! lower half for the one below, `x` the place along it ([`slider_lines`]).
//! The finger is 2 pF on the PTC's Y lines either side of that place,
//! shared between them as the place lies between their electrodes. Each
//! slider has its own finger, so both can be held at once (the firmware's
//! confirm gesture); lifting one leaves the other.

use alloc::boxed::Box;
use alloc::vec;
use alloc::vec::Vec;

use crate::catalog::Model;
use crate::wallet::{EntropyCount, Frame, InputEvent, Wallet};
use crate::{Error, Result};

use super::specter_board::{Board, Spec};

pub mod da14531;

/// The Nova's SPI NOR: 2 MiB (`machines/bitbox02-nova.board`).
const NOR_SIZE: usize = 2 << 20;

/// rsemu's board: the MCU with the secure chip, the OLED, the sliders and
/// the microSD socket's detect switch. The ATECC608 unit is this machine as
/// rsemu ships it, our fragment added ([`board_source`]).
const BOARD: &str = "bitbox02";
/// The MCU file it extends, which the OPTIGA boards are composed on.
const MCU: &str = "samd51j20a";
/// The wiring.
const FRAGMENT: &str = include_str!("../../machines/bitbox02.board");
/// The OPTIGA Trust M in the ATECC608's place (the Nova, a later BitBox02).
const OPTIGA_FRAGMENT: &str = include_str!("../../machines/bitbox02-optiga.board");
/// The Nova's own parts: the SPI NOR and the DA14531.
const NOVA_FRAGMENT: &str = include_str!("../../machines/bitbox02-nova.board");
/// The TRNG's and the secure chip's device paths, in the catalog's order.
const ENTROPY: &[&str] = &["trng", "atecc"];
/// The same with the OPTIGA.
const NOVA_ENTROPY: &[&str] = &["trng", "optiga"];
/// rsemu's `bitbox02` body from its ATECC608 to the wire that wakes it,
/// which the OPTIGA boards do not have ([`board_source`]).
const ATECC_FROM: &str = "  object atecc \"atmel.atecc\" {";
const ATECC_TO: &str = "  wire port.pa23 -> atecc.sda\n";
/// ADC0's PTC touch port (rsemu's `samd51j20a.machine`).
const PTC: &str = "ptc";
/// SDHC0's card socket (rsemu's `samd51j20a.machine`).
const SD_SLOT: &str = "sdhc0";

/// The Nova's edit to the MCU file: SERCOM0's USART on the port the
/// DA14531 model is the far end of ([`da14531`],
/// `machines/bitbox02-nova.board`) rather than the console. STOP-GAP
/// (rsemu#204): rsemu 0.0.29's SERCOM has no `link` to another device on
/// the board; the fix is on rsemu's master, not in a release.
const NOVA_EDITS: &[crate::board::Edit] = &[crate::board::Edit {
    find: "object sercom0 \"samd51.sercom\" { clock = gclk_s0, port = console,",
    replace: "object sercom0 \"samd51.sercom\" { clock = gclk_s0, port = \"ble\",",
    why: "SERCOM0's USART runs to the DA14531 (bitbox.da14531), not a host port",
}];

/// What the board is composed on, and the fragment spliced into it.
///
/// The ATECC608 unit is rsemu's `bitbox02` machine itself, which `extends`
/// the MCU file, with our fragment after its body. The OPTIGA boards (the
/// Nova, a later BitBox02) cannot extend it, as a board cannot take an
/// object out of its base: they are composed on the MCU file, with
/// rsemu's `bitbox02` body taken from its catalog at run time less its
/// ATECC608, then our fragments.
fn board_source(optiga: bool, nova: bool) -> Result<(&'static str, alloc::string::String)> {
    if !optiga {
        return Ok((BOARD, alloc::string::String::from(FRAGMENT)));
    }
    let board = rsemu::machine::catalog::machine(BOARD)
        .ok_or(Error::Unimplemented(
            "rsemu's bitbox02 machine is not compiled in",
        ))?
        .source;
    let head = alloc::format!("machine \"{BOARD}\" extends \"{MCU}\" {{");
    let body = board
        .find(&head)
        .map(|at| at + head.len())
        .zip(board.rfind('}'))
        .and_then(|(open, close)| board.get(open..close))
        .ok_or(Error::Emulator(alloc::format!(
            "rsemu's {BOARD} machine is no longer `{head} ... }}`"
        )))?;
    let body = cut(body, ATECC_FROM, ATECC_TO).ok_or(Error::Emulator(alloc::format!(
        "rsemu's {BOARD} machine no longer has its ATECC608 as the OPTIGA board expects"
    )))?;
    Ok((
        MCU,
        alloc::format!(
            "  # ---- rsemu's machines/{BOARD}.machine, less its ATECC608 ----\n{body}\n{FRAGMENT}\n{OPTIGA_FRAGMENT}\n{}",
            if nova { NOVA_FRAGMENT } else { "" }
        ),
    ))
}

/// `text` less the first span from `from` to the end of the first `to`
/// after it.
fn cut(text: &str, from: &str, to: &str) -> Option<alloc::string::String> {
    let start = text.find(from)?;
    let end = start + text[start..].find(to)? + to.len();
    Some(alloc::format!("{}{}", &text[..start], &text[end..]))
}

/// A firm touch, in femtofarads (rsemu's `samd51.adc`, "The PTC": about
/// 2 pF on a line).
pub const FINGER_FF: u32 = 2_000;

/// The two sliders' PTC Y lines, left to right as the glass is bonded. The
/// firmware's scroller 1 is nodes 0-3 (Y26-Y29) and scroller 0 nodes 4-7
/// (Y30, Y31, Y20, Y21), each position counted from its first node
/// (BitBox02 firmware `src/qtouch/qtouch.h`, Apache-2.0).
///
/// Which one is above the glass, and which way each runs, is observed:
/// rsemu's board has Y26 at the glass's top, and on firmware 9.29 a finger
/// at the right of the upper slider takes the top-right action, one at the
/// left of the lower slider the bottom-left (docs/wallets/bitbox02.md).
pub const UPPER: [u8; 4] = [26, 27, 28, 29];
/// The slider below the glass, left to right.
pub const LOWER: [u8; 4] = [21, 20, 31, 30];

/// The PTC lines and femtofarads a finger at `x` (0..=127, the picture's
/// width) on a slider puts there: the electrodes sit at 0, 1/3, 2/3 and 1 of
/// the length, and a finger between two is shared between them.
pub fn slider_lines(lines: [u8; 4], x: u16) -> [(u8, u32); 2] {
    // Place along the slider, in thousandths, 0..=3000 over three gaps.
    let at = u32::from(x.min(127)) * 3000 / 127;
    let i = (at / 1000).min(2) as usize;
    let frac = at - 1000 * i as u32;
    [
        (lines[i], FINGER_FF * (1000 - frac) / 1000),
        (lines[i + 1], FINGER_FF * frac / 1000),
    ]
}

/// The factory's flash (rsemu's `machines/bitbox02.machine`, "The image"):
/// the shared chunk at `0xe000`, chunk 0 at `0xe8000`, chunk 1 at `0xea000`.
pub mod factory {
    /// The shared chunk: four flag bytes, then the MCU's three key halves.
    pub const SHARED: usize = 0xe000;
    /// Chunk 0: `factory_setup_done` (0x55), then the other halves.
    pub const CHUNK_0: usize = 0xe8000;
    /// Chunk 1: the noise static key at +4, the salt root at +196.
    pub const CHUNK_1: usize = 0xea000;

    /// Write them into `flash`. The secure chip's keys are rsemu's
    /// (0x00..0x5f, its ATECC slots 0-2), the MCU's halves zero; the noise
    /// key and salt root are the ones rsemu's board uses (0x80.., 0x60..).
    pub fn write(flash: &mut [u8]) {
        flash[SHARED + 4..SHARED + 100].fill(0);
        flash[CHUNK_0] = 0x55;
        for (i, b) in flash[CHUNK_0 + 4..CHUNK_0 + 100].iter_mut().enumerate() {
            *b = i as u8;
        }
        for i in 0..32 {
            flash[CHUNK_1 + 4 + i] = 0x80 + i as u8;
            flash[CHUNK_1 + 196 + i] = 0x60 + i as u8;
        }
    }

    /// The shared chunk's `securechip_type` byte (BitBox02 firmware
    /// `src/memory/memory_shared.h`: `0x01` OPTIGA, erased ATECC).
    pub const SECURECHIP_TYPE: usize = SHARED + 3;
    /// Its `platform` byte, after the flags and the three key halves
    /// (`0x01` BitBox02 Plus, the Nova; erased BitBox02).
    pub const PLATFORM: usize = SHARED + 100;
    /// Its `ble_active_index` byte: after `platform`, `ble_enabled`, the
    /// bond database's length (2) and the database (1024), the identity
    /// resolving key (16), the identity address (6), two reserved bytes and
    /// the allowed BLE firmware's hash (32). `0`: the first of the two BLE
    /// firmware slots in the SPI NOR; erased, none, and the firmware then
    /// fails every request that reports the BLE firmware's version
    /// (`device_info`: "memory").
    pub const BLE_ACTIVE_INDEX: usize = PLATFORM + 2 + 2 + 1024 + 16 + 6 + 2 + 32;
    /// The identity resolving key (16 bytes) and identity address (6),
    /// after `platform`, `ble_enabled` and the bond database.
    pub const BLE_IRK: usize = PLATFORM + 2 + 2 + 1024;
    /// The identity address.
    pub const BLE_ADDRESS: usize = BLE_IRK + 16;
    /// The hash of the BLE firmware the MCU may load (32 bytes).
    pub const BLE_ALLOWED_HASH: usize = BLE_ACTIVE_INDEX - 32;
    /// The two slots' XOR checksums, after the active index.
    pub const BLE_CHECKSUMS: usize = BLE_ACTIVE_INDEX + 1;
    /// The two slots' sizes (little-endian u16 each), after one reserved
    /// byte.
    pub const BLE_SIZES: usize = BLE_ACTIVE_INDEX + 4;

    /// What BitBox's factory leaves for the BLE chip (`src/factorysetup.c`,
    /// `_setup_ble`; `memory_reset_hww` for the identity): the image in the
    /// SPI NOR's first slot, its hash allowed, its size and XOR checksum,
    /// slot 0 active; an identity resolving key and identity address (the
    /// address's top bits set, as `memory_reset_hww` sets them). The key and
    /// address are minted, fixed for every emulated unit, as the other
    /// factory keys here are.
    pub fn write_ble(flash: &mut [u8], image: &[u8]) {
        let hash = purecrypto::hash::sha256(image);
        flash[BLE_ALLOWED_HASH..BLE_ALLOWED_HASH + 32].copy_from_slice(&hash);
        flash[BLE_ACTIVE_INDEX] = 0;
        flash[BLE_CHECKSUMS] = image.iter().fold(0, |a, b| a ^ b);
        flash[BLE_SIZES..BLE_SIZES + 2].copy_from_slice(&(image.len() as u16).to_le_bytes());
        let id = purecrypto::hash::sha256(b"wltemu bitbox02 nova ble identity");
        flash[BLE_IRK..BLE_IRK + 22].copy_from_slice(&id[..22]);
        flash[BLE_ADDRESS] |= 0x0c;
    }

    /// The shared chunk's `screen_type` byte (`src/memory/memory_shared.h`:
    /// erased the SH1107, `0x01` the SSD1312 a Nova carries). It stays
    /// erased on the Nova while the SH1107 stands in for its glass: rsemu
    /// 0.0.29 has the SSD1312 (rsemu#202) but no way to describe how the
    /// Nova's glass is bonded (rsemu#208, on rsemu's master, not in a
    /// release), and its frames would draw flipped (docs/wallets/bitbox02.md).
    pub const SCREEN_TYPE: usize = SHARED + 2;
}

/// The layout of the board's save-state section.
const STATE_TAG: &str = "bitbox02/3";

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

/// The signing header of a `.signed.bin`, if `bytes` is one.
pub fn signing_header(bytes: &[u8]) -> Option<&[u8]> {
    match bytes.get(SIGNED_HEADER..) {
        Some(app) if !app_vectors(bytes) && app_vectors(app) => Some(&bytes[..SIGNED_HEADER]),
        _ => None,
    }
}

/// The bootloader's boot data: an 8 KiB chunk at `0xf8000` (BitBox02
/// firmware `src/flags.h` `FLASH_BOOTDATA_START`, the same in bootloader
/// 1.0.1's), `boot_data_t` in `src/memory/memory_shared.h` (in
/// `src/bootloader/bootloader.c` for 1.0.1, the same layout): the
/// hardware version (2 bytes), `is_initialized` (`0x55 0x55`), the
/// signing keys' version, the three signing keys, the root keys'
/// signatures over them, the firmware version, the signing keys'
/// signatures over the firmware, `show_firmware_hash`.
///
/// A `.signed.bin`'s 588-byte header is a 4-byte magic (the product) and
/// then those fields from the signing keys' version to the firmware's
/// signatures, byte for byte (black-box: 4 + 4 + 3 x 64 + 3 x 64 + 4 + 3 x
/// 64 = 588; the bootloader's USB upgrade copies them so,
/// `OP_WRITE_SIG_DATA`).
pub mod bootdata {
    /// Where the chunk is.
    pub const START: usize = 0xf8000;
    /// Its length.
    pub const LEN: usize = 0x2000;

    /// The chunk as a bootloader leaves it with `header`'s keys and
    /// signatures.
    pub fn write(flash: &mut [u8], header: &[u8]) {
        let chunk = &mut flash[START..START + LEN];
        chunk.fill(0);
        chunk[2] = 0x55;
        chunk[3] = 0x55;
        chunk[4..4 + header.len() - 4].copy_from_slice(&header[4..]);
    }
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
    if app.len() > factory::CHUNK_0 - APP_BASE {
        return Err(Error::BadImage("the application does not fit in flash"));
    }
    let mut flash = vec![0xFFu8; FLASH_SIZE];
    flash[APP_BASE..APP_BASE + app.len()].copy_from_slice(app);
    let how = match bootloader {
        Some(bl) if !bl.is_empty() => {
            if bl.len() > APP_BASE {
                return Err(Error::BadImage("the bootloader is larger than 64 KiB"));
            }
            if bl.len() > factory::SHARED {
                return Err(Error::BadImage(
                    "the bootloader runs into the shared chunk at 0xe000",
                ));
            }
            flash[..bl.len()].copy_from_slice(bl);
            // What the bootloader leaves after it has written a signed
            // image over USB: the header's signing keys and signatures in
            // its boot data. An unsigned image leaves the boot data erased,
            // and the bootloader waits for an upgrade.
            if let Some(header) = signing_header(bytes) {
                bootdata::write(&mut flash, header);
            }
            Boot::Bootloader
        }
        _ => {
            // The vector table: the SAMD51's 137 vectors (DS60001507
            // Table 10-1) fit in the 0x400 bytes rsemu's board copies.
            let n = 0x400.min(app.len());
            flash[..n].copy_from_slice(&app[..n]);
            Boot::Direct
        }
    };
    factory::write(&mut flash);
    Ok((flash, how))
}

pub(crate) fn open(
    model: &'static Model,
    image: &[u8],
    bootloader: Option<&[u8]>,
    engine: crate::wallet::Engine,
) -> Result<Box<dyn Wallet>> {
    let nova = model.id == "bitbox02-nova";
    let optiga = nova || model.id == "bitbox02-optiga";
    let (mut flash, how) = flash_image(image, bootloader)?;
    if optiga {
        flash[factory::SECURECHIP_TYPE] = 0x01;
    }
    let mut media = Vec::new();
    if nova {
        flash[factory::PLATFORM] = 0x01;
        // The SPI NOR as the factory leaves it: the BLE image in its first
        // slot (a stand-in, `da14531::stand_in_image`), the rest erased;
        // the shared chunk says which image may be loaded.
        let ble = da14531::stand_in_image();
        factory::write_ble(&mut flash, &ble);
        let mut nor = vec![0xFFu8; NOR_SIZE];
        nor[..ble.len()].copy_from_slice(&ble);
        media.push(("spimem", nor));
    }
    media.insert(0, ("firmware", flash));
    let (base, fragment) = board_source(optiga, nova)?;
    let board = Board::build(Spec {
        name: model.id,
        mcu: base,
        edits: if nova { NOVA_EDITS } else { &[] },
        fragment: &fragment,
        media,
        entropy: if optiga { NOVA_ENTROPY } else { ENTROPY },
        touch: None,
        scanner: None,
        ptc: Some(PTC),
        usb: Some(("usb", None)),
        sd_slot: Some(SD_SLOT),
        install: nova.then_some(da14531::install as super::specter_board::Install),
        panel: true,
        engine,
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
        let InputEvent::Touch { x, y, down } = ev else {
            return;
        };
        // A finger per slider (the confirm gesture holds both at once): the
        // slider's own lines lifted, then the finger put down where it is.
        let slider = if y < 32 { UPPER } else { LOWER };
        for line in slider {
            self.board.ptc_set(usize::from(line), 0);
        }
        if down {
            for (line, ff) in slider_lines(slider, x) {
                if ff > 0 {
                    self.board.ptc_set(usize::from(line), ff);
                }
            }
        }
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
        let ble = self
            .board
            .device_debug("ble")
            .map(|d| alloc::format!(" {d}"))
            .unwrap_or_default();
        alloc::format!("{} {how}{ble}", self.board.diag())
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

    fn usb_configuration(&self) -> Vec<u8> {
        self.board.usb_configuration()
    }

    /// Interface 0 is the HWW protocol's, 1 the U2F one (multi edition).
    fn usb_select_interface(&mut self, n: u8) -> Result<()> {
        self.board.usb_select_interface(n)
    }

    /// One: the microSD socket on SDHC0, its detect switch on PA01.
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
    fn a_bootloader_finds_the_headers_signatures_in_its_boot_data() {
        let mut signed = vec![0u8; SIGNED_HEADER];
        signed[..4].copy_from_slice(&[0x11, 0x23, 0x3b, 0x0b]);
        signed[4] = 7; // signing keys' version
        signed[SIGNED_HEADER - 1] = 0xAB; // the last signature's last byte
        signed.extend_from_slice(&app());
        let (f, how) = flash_image(&signed, Some(&[0x20u8; 0x100])).unwrap();
        assert_eq!(how, Boot::Bootloader);
        let b = &f[bootdata::START..];
        assert_eq!(&b[..5], &[0, 0, 0x55, 0x55, 7]);
        assert_eq!(b[SIGNED_HEADER - 1], 0xAB);
        assert_eq!(b[SIGNED_HEADER], 0, "show_firmware_hash off");
        // Unsigned: the boot data stays erased.
        let (f, _) = flash_image(&app(), Some(&[0x20u8; 0x100])).unwrap();
        assert!(
            f[bootdata::START..bootdata::START + bootdata::LEN]
                .iter()
                .all(|&x| x == 0xFF)
        );
    }

    #[test]
    fn rejects_what_is_not_an_application() {
        assert!(flash_image(&[0u8; 2048], None).is_err());
    }

    #[test]
    fn the_unit_comes_factory_installed() {
        let (f, _) = flash_image(&app(), None).unwrap();
        assert_eq!(f[factory::CHUNK_0], 0x55);
        assert_eq!(
            &f[factory::CHUNK_0 + 4..factory::CHUNK_0 + 8],
            &[0, 1, 2, 3]
        );
        assert!(
            f[factory::SHARED + 4..factory::SHARED + 100]
                .iter()
                .all(|&b| b == 0)
        );
        assert_eq!(f[factory::CHUNK_1 + 4], 0x80);
        assert_eq!(f[factory::CHUNK_1 + 196], 0x60);
    }

    #[test]
    fn a_finger_is_shared_between_the_electrodes_either_side() {
        // At an end: all on the end line.
        assert_eq!(slider_lines(UPPER, 0), [(26, FINGER_FF), (27, 0)]);
        assert_eq!(slider_lines(LOWER, 127), [(31, 0), (30, FINGER_FF)]);
        // Half-way: the two middle lines, about evenly.
        let [(a, fa), (b, fb)] = slider_lines(UPPER, 64);
        assert_eq!((a, b), (27, 28));
        assert!(fa.abs_diff(fb) < FINGER_FF / 20, "{fa} {fb}");
    }
}
