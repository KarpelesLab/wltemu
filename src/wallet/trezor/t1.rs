//! Trezor Model One (T1B1): rsemu's STM32F205 with 1 MiB of flash, the OLED
//! on SPI1, two buttons, and USB OTG FS (docs/wallets/trezor.md).
//!
//! # How it boots
//!
//! A real Model One runs its bootloader from the first 32 KiB of flash, which
//! checks the firmware's signatures and starts it. The update images on
//! `data.trezor.io` carry only the firmware, but **every published firmware
//! from 1.6.1 on carries the bootloader it ships with**, verbatim, and the
//! bootloaders of 1.8.0 and later are also published on their own
//! (docs/firmware.md, which records how each was verified). So, in order:
//!
//! 1. a bootloader the caller supplies (a 32 KiB bootloader file, or another
//!    firmware image that carries one), or
//! 2. the bootloader the firmware image itself carries,
//!
//! is programmed at `0x0800_0000` and runs from reset: the stock boot chain.
//! Only when neither exists (firmware 1.3.6 to 1.6.0 on their own) does the
//! board fall back to **direct boot** (3): a stub of ours sets the clocks,
//! pins and SPI to the state the stock bootloaders were observed to hand over
//! in, and jumps into the firmware. That is lower fidelity -- no signature
//! check, no bootloader screens, option bytes left at factory -- and
//! [`Wallet::diag`] says so on every line.
//!
//! # Flash layout (observed)
//!
//! | firmware | where the bootloader expects it |
//! |---|---|
//! | `TRZF` (1.12 on) | the whole image at `0x0801_0000`; vectors at `0x0801_0400` |
//! | `TRZR` wrapping `TRZF` (1.8.0 to 1.11.x) | the inner `TRZF` image at `0x0801_0000` |
//! | `TRZR` (up to 1.7.3) | the 256-byte header at `0x0800_8000`, the code at `0x0801_0000` |
//!
//! Each was established by booting a stock bootloader with the image placed
//! one way or another and watching which placement it starts (the others
//! leave it on its "no firmware" screen).

use alloc::boxed::Box;
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec;
use alloc::vec::Vec;

use rsemu::bus::usb::host::{self as usbhost, ControlTransfer, Progress};
use rsemu::bus::usb::{DeviceAddress, Status, UsbBus};
use rsemu::core::Captured;
use rsemu::core::clock::GlobalTime;
use rsemu::core::entropy::EntropyMeter;
use rsemu::cpu::arm::v7m::ArmV7m;
use rsemu::dev::keypad::{DEFAULT_KEYPAD_PORT, Keys, keys};
use rsemu::host::display::panel::{PanelScanout, capture};
use rsemu::host::display::{PixelFormat, Scanout, Surface};
use rsemu::machine::{BuildOptions, Machine, catalog};

use super::boot::{self, BootShape, Step};
use crate::board::Edit;
use crate::catalog::{Input, Model};
use crate::firmware::trezor::{Shape, TrezorImage};
use crate::wallet::{EntropyCount, Frame, InputEvent, Wallet};
use crate::{Error, Result};

/// The MCU: rsemu's STM32F205.
const MCU: &str = "stm32f205";
/// The wiring.
const BOARD: &str = include_str!("../../../machines/trezor-t1b1.board");
/// The Model One's flash is 1 MiB, not the F205RE's 512 KiB: firmware 1.12.1
/// is 763 676 bytes and is placed at `0x0801_0000`, so it ends at
/// `0x080C_A71C`, past a 512 KiB array (and it boots, on a 1 MiB one). That
/// is the "G" size of the part (DS6329 Table 2 lists F205RG with 1 Mbyte).
const EDITS: &[Edit] = &[
    Edit {
        find: "param flash   = 512K",
        replace: "param flash   = 1M",
        why: "the Model One has 1 MiB of flash",
    },
    Edit {
        find: "flash-kb = 512",
        replace: "flash-kb = 1024",
        why: "F_SIZE reads 1024 on a 1 MiB part",
    },
    // Stopgap for rsemu#107: the F2 stalls a flash access while a program is
    // running, rsemu does not, and firmware 1.6.2 to 1.9.3 read back / store
    // again inside that window (PGSERR, "Storage failure"). A one-tick
    // program time closes the window; it is not the part's 16 us. Remove
    // with rsemu#107.
    Edit {
        find: "image   = \"firmware\"",
        replace: "image   = \"firmware\"\n    program-time = 1",
        why: "flash program time (rsemu#107 stopgap)",
    },
];
/// The TRNG's device path, in [`Model::entropy_sources`] order (the MCU's).
const ENTROPY: &[&str] = &["rng"];

const FLASH_BASE: u32 = 0x0800_0000;
const FLASH_SIZE: usize = 1 << 20;
/// Sectors 0-1: the bootloader.
const BOOT_LEN: usize = 32 * 1024;
/// Where a `TRZR` image's header goes (sector 2).
const LEGACY_META: u32 = 0x0800_8000;
/// Where the firmware goes (sector 4).
const APP: u32 = 0x0801_0000;
/// `TRZF` header length: the vectors follow it.
const TRZF_HEADER: u32 = 1024;

/// What a Model One bootloader's vector table looks like (seen in every
/// published one: SP `0x2001_FFF8` from 1.8.0, `0x2002_0000` before).
const BOOT_SHAPE: BootShape = BootShape {
    sp: &[0x2001_FFF8, 0x2002_0000],
    code: (FLASH_BASE, FLASH_BASE + BOOT_LEN as u32),
    len: BOOT_LEN,
};

/// What the stock bootloaders leave programmed when they start the firmware,
/// as a direct-boot programme. Snapshot of the registers at the hand-off
/// (the first instruction fetched from `0x0801_xxxx`), taken black-box from
/// bootloader 1.6.1 starting 1.3.6 and from 1.12.1 starting 1.14.3: the two
/// are identical.
///
/// * RCC (RM0033 §5.3): HSE on, PLL from HSE with M = 8, N = 240, P = 2,
///   Q = 5 (`PLLCFGR = 0x0540_3C08`: 120 MHz SYSCLK, 48 MHz for USB and the
///   RNG), SYSCLK from the PLL, APB1 /4, APB2 /2 (`CFGR = 0x940A`), CSS on.
///   Clocks on: GPIOA-C, OTG FS, RNG, SPI1. Flash: 3 wait states, I- and
///   D-cache on (`ACR = 0x603`).
/// * GPIO (RM0033 §6.4): PA4 output high (OLED CS), PA5/PA7 AF5 (SPI1),
///   PA10-12 AF10 (OTG FS ID, DM, DP) with a pull-up on PA10; PB0/PB1
///   outputs, PB1 high (OLED D/C, RESET); pull-ups on PC2/PC5 (buttons).
/// * SPI1: master, mode 0, PCLK/8, SSOE (`CR1 = 0x54`, `CR2 = 0x04`).
/// * RNG: enabled (`CR = 0x04`); firmware 1.3.6 draws on it without
///   enabling it (it spins on `SR.DRDY` otherwise).
///
/// The bootloaders also leave the OLED initialised and switched on, and the
/// early firmware relies on it (1.3.6 never sends "display on"): see
/// [`OLED_INIT`].
const HANDOFF: &[Step] = &[
    Step::Write(0x4002_3C00, 0x0000_0603), // FLASH_ACR
    Step::Write(0x4002_3800, 0x0001_0083), // RCC_CR: HSEON
    Step::Wait(0x4002_3800, 1 << 17),      // HSERDY
    Step::Write(0x4002_3804, 0x0540_3C08), // RCC_PLLCFGR
    Step::Write(0x4002_3800, 0x0109_0083), // RCC_CR: PLLON, CSSON
    Step::Wait(0x4002_3800, 1 << 25),      // PLLRDY
    Step::Write(0x4002_3808, 0x0000_9402), // RCC_CFGR: SW = PLL
    Step::Wait(0x4002_3808, 1 << 3),       // SWS = PLL
    Step::Write(0x4002_3830, 0x0000_0007), // AHB1ENR: GPIOA-C
    Step::Write(0x4002_3834, 0x0000_00C0), // AHB2ENR: RNG, OTG FS
    Step::Write(0x4002_3844, 0x0000_1000), // APB2ENR: SPI1
    Step::Write(0x4002_0014, 0x0000_0010), // GPIOA_ODR
    Step::Write(0x4002_000C, 0x6410_0000), // GPIOA_PUPDR
    Step::Write(0x4002_0020, 0x5050_0000), // GPIOA_AFRL
    Step::Write(0x4002_0024, 0x000A_AA00), // GPIOA_AFRH
    Step::Write(0x4002_0000, 0xAAA0_8900), // GPIOA_MODER
    Step::Write(0x4002_0414, 0x0000_0002), // GPIOB_ODR
    Step::Write(0x4002_040C, 0x0000_0100), // GPIOB_PUPDR
    Step::Write(0x4002_0400, 0x0000_0285), // GPIOB_MODER
    Step::Write(0x4002_080C, 0x0000_0410), // GPIOC_PUPDR
    Step::Write(0x4001_3004, 0x0000_0004), // SPI1_CR2
    Step::Write(0x4001_3000, 0x0000_0054), // SPI1_CR1
    Step::Write(0x5006_0800, 0x0000_0004), // RNG_CR: RNGEN
];

/// The SSD1306 bring-up the direct-boot stub sends, from the datasheet
/// (Solomon Systech SSD1306 rev 1.1, §10 command table and the "software
/// initialization" flow of its application note): display off, clock
/// divide 0x80, multiplex 64, offset 0, start line 0, charge pump on,
/// horizontal addressing, segment remap and COM scan reversed, COM pins
/// alternative, contrast 0xCF, pre-charge 0xF1, VCOMH 0x40, follow RAM,
/// normal, on. Addressing mode and orientation were checked black-box:
/// firmware 1.3.6 then draws the same picture, pixel for pixel, as it does
/// behind stock bootloader 1.4.0 (it streams the whole frame in one burst,
/// so it relies on horizontal addressing being set).
const OLED_INIT: &[u8] = &[
    0xAE, 0xD5, 0x80, 0xA8, 0x3F, 0xD3, 0x00, 0x40, 0x8D, 0x14, 0x20, 0x00, 0xA1, 0xC8, 0xDA, 0x12,
    0x81, 0xCF, 0xD9, 0xF1, 0xDB, 0x40, 0xA4, 0xA6, 0xAF,
];

/// [`HANDOFF`], then [`OLED_INIT`] over SPI1: CS (PA4) and D/C (PB0) low,
/// each byte written to `SPI1_DR` and drained once `RXNE` says it went out,
/// CS high again.
fn handoff() -> Vec<Step> {
    const GPIOA_BSRR: u32 = 0x4002_0018;
    const GPIOB_BSRR: u32 = 0x4002_0418;
    const SPI1_SR: u32 = 0x4001_3008;
    const SPI1_DR: u32 = 0x4001_300C;
    let mut v = HANDOFF.to_vec();
    v.push(Step::Write(GPIOB_BSRR, 1 << 16)); // D/C low: commands
    v.push(Step::Write(GPIOA_BSRR, 1 << 20)); // CS low
    for &b in OLED_INIT {
        v.push(Step::Write(SPI1_DR, u32::from(b)));
        v.push(Step::Wait(SPI1_SR, 1)); // RXNE
        v.push(Step::Read(SPI1_DR));
    }
    v.push(Step::Write(GPIOA_BSRR, 1 << 4)); // CS high
    v
}

/// The option bytes' factory values in the RM0033 §2.5 Table 6 layout, for
/// the stand-in ROM (rsemu#94): `RDP` 0xAA, `USER` 0xEC; `nWRP` 0xFFF.
fn option_bytes() -> Vec<u8> {
    let mut ob = vec![0u8; 16];
    ob[0..4].copy_from_slice(&0x0000_AAECu32.to_le_bytes());
    ob[8..12].copy_from_slice(&0x0000_0FFFu32.to_le_bytes());
    ob
}

/// How the board was started.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Boot {
    /// A stock bootloader runs from reset.
    Stock {
        /// The version it draws, if it names one.
        version: Option<String>,
        /// Where it came from: "supplied" or "carried by the image".
        from: &'static str,
    },
    /// Direct boot: no bootloader, our stub enters the firmware.
    Direct,
}

/// The bootloader inside `bytes`: the bytes themselves when they are a
/// bootloader file, or the blob a firmware image carries.
pub fn bootloader_in(bytes: &[u8]) -> Option<&[u8]> {
    let at = boot::find_embedded(bytes, &BOOT_SHAPE)?;
    Some(&bytes[at..at + BOOT_LEN])
}

/// Pieces of an image and the flash address each goes to.
type Placement<'a> = Vec<(u32, &'a [u8])>;

/// Where the firmware goes, and its vector table.
fn layout<'a>(image: &'a [u8], img: &TrezorImage) -> Result<(Placement<'a>, u32)> {
    let code = &image[img.code_offset as usize..];
    Ok(match img.shape {
        Shape::Firmware => (vec![(APP, image)], APP + TRZF_HEADER),
        Shape::Legacy if code.starts_with(b"TRZF") => (vec![(APP, code)], APP + TRZF_HEADER),
        Shape::Legacy => (
            vec![
                (LEGACY_META, &image[..img.code_offset as usize]),
                (APP, code),
            ],
            APP,
        ),
        Shape::Vendor => return Err(Error::WrongModel),
    })
}

pub(crate) fn open(
    model: &'static Model,
    image: &[u8],
    img: &TrezorImage,
    bootloader: Option<&[u8]>,
) -> Result<Box<dyn Wallet>> {
    let (parts, vectors) = layout(image, img)?;
    let mut flash = vec![0xFFu8; FLASH_SIZE];
    for (at, bytes) in parts {
        boot::place(&mut flash, FLASH_BASE, at, bytes)?;
    }
    // An empty bootloader asks for direct boot even when the image carries
    // one (to compare the two, or to skip the bootloader's screens).
    let direct = bootloader.is_some_and(<[u8]>::is_empty);
    let supplied = match bootloader {
        Some(b) if !b.is_empty() => Some(bootloader_in(b).ok_or(Error::BadImage(
            "no Model One bootloader in the bootloader image",
        ))?),
        _ => None,
    };
    let carried = if direct { None } else { bootloader_in(image) };
    let how = match (supplied, carried) {
        (Some(bl), _) => {
            boot::place(&mut flash, FLASH_BASE, FLASH_BASE, bl)?;
            Boot::Stock {
                version: boot::version_text(bl),
                from: "supplied",
            }
        }
        (None, Some(bl)) => {
            boot::place(&mut flash, FLASH_BASE, FLASH_BASE, bl)?;
            Boot::Stock {
                version: boot::version_text(bl),
                from: "carried by the image",
            }
        }
        (None, None) => {
            let stub = boot::direct_boot_stub(FLASH_BASE, 0x2002_0000, vectors, &handoff());
            boot::place(&mut flash, FLASH_BASE, FLASH_BASE, &stub)?;
            Boot::Direct
        }
    };
    Ok(Box::new(TrezorOne::build(model, flash, how)?))
}

/// A running Model One.
pub struct TrezorOne {
    model: &'static Model,
    machine: Machine,
    cpu: Arc<ArmV7m>,
    panel: PanelScanout,
    keys: Arc<Keys>,
    surface: Surface,
    seen: u64,
    generation: u64,
    meters: Vec<Option<Arc<EntropyMeter>>>,
    labels: &'static [&'static str],
    boot: Boot,
    usb: UsbHost,
}

impl core::fmt::Debug for TrezorOne {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("TrezorOne")
            .field("model", &self.model.id)
            .field("boot", &self.boot)
            .field("generation", &self.generation)
            .finish()
    }
}

fn rs(e: rsemu::Error) -> Error {
    Error::Emulator(alloc::format!("{e}"))
}

impl TrezorOne {
    fn build(model: &'static Model, flash: Vec<u8>, boot: Boot) -> Result<TrezorOne> {
        let entry = catalog::machine(MCU).ok_or(Error::Unimplemented(
            "the MCU machine is not compiled into rsemu",
        ))?;
        let source = crate::board::compose_with(entry.source, EDITS, model.id, BOARD)?;
        let cores: Arc<Captured<ArmV7m>> = Arc::new(Captured::new());
        let kept = Arc::clone(&cores);
        let mut bindings = catalog::bindings().map_err(rs)?;
        bindings.replace("cpu.arm.v7m", move |props| {
            let cpu = Arc::new(ArmV7m::from_props(props)?);
            kept.push(&cpu);
            Ok(cpu)
        });
        let mut options = BuildOptions::new()
            .with_classes(catalog::classes())
            .with_bindings(bindings);
        options.realize.media.insert("firmware", flash);
        options.realize.media.insert("optbytes", option_bytes());
        capture::install(&mut options).map_err(rs)?;
        let keys = keys::open(&options.realize.hosts, DEFAULT_KEYPAD_PORT).map_err(rs)?;
        // The host end of the OTG FS link: the bus the controller's `bus =
        // "usb"` names, opened first so both ends meet on it.
        let bus = rsemu::bus::usb::buses::open(&options.realize.hosts, "usb", 1).map_err(rs)?;

        let registry = catalog::registry().map_err(rs)?;
        let machine = rsemu::machine::build(model.id, &source, &registry, &options).map_err(rs)?;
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
                Input::Buttons(l) => Some(*l),
                _ => None,
            })
            .unwrap_or(&[]);
        let meters = ENTROPY
            .iter()
            .map(|path| machine.entropy_meter(path))
            .collect();
        let mut t = TrezorOne {
            model,
            machine,
            cpu,
            panel,
            keys,
            surface,
            seen: u64::MAX,
            generation: 0,
            meters,
            labels,
            boot,
            usb: UsbHost::new(bus),
        };
        t.refresh();
        Ok(t)
    }

    fn refresh(&mut self) {
        let now = self.panel.frame_counter();
        if now != self.seen {
            self.seen = now;
            self.panel.capture(&mut self.surface);
            self.generation += 1;
        }
    }
}

/// How often the host side looks at the bus: the 1 ms of a full-speed frame
/// (USB 2.0 §8.4.3.1). Interrupt endpoints are polled at most this often.
const FRAME_NS: u64 = 1_000_000;

impl Wallet for TrezorOne {
    fn model(&self) -> &'static Model {
        self.model
    }

    fn run_for(&mut self, ns: u64) -> Result<()> {
        let mut left = ns;
        while left > 0 {
            let step = left.min(FRAME_NS);
            self.machine
                .run_for(GlobalTime::from_nanos(step))
                .map_err(rs)?;
            self.usb.frame();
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

    fn diag(&self) -> String {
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
        match &self.boot {
            Boot::Stock { version, from } => {
                s += &alloc::format!(
                    " boot=stock bootloader {} ({from})",
                    version.as_deref().unwrap_or("?")
                );
            }
            Boot::Direct => s += " boot=DIRECT (no bootloader: lower fidelity)",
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
}

/// The address the host gives the device.
const ADDRESS: DeviceAddress = DeviceAddress(1);

/// Where the host is in bringing the device up (USB 2.0 §9.1.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    /// Nothing on the port yet.
    Detached,
    /// Asking the default address for its device descriptor.
    Device,
    /// `SET_ADDRESS`.
    Address,
    /// Collecting `SET_ADDRESS`'s status stage at the new address (the
    /// rsemu#98 workaround, see [`UsbHost::control`]).
    AddressStatus,
    /// Reading the configuration descriptor (all of it).
    Config,
    /// `SET_CONFIGURATION 1`.
    Configure,
    /// Configured: the interrupt/bulk endpoints are live.
    Ready,
    /// The port was reset this many frames ago (USB 2.0 §7.1.7.3: the host
    /// gives a device 10 ms of reset recovery before addressing it).
    Reset(u8),
    /// A request failed, in this phase, with this handshake; the device
    /// stays where it is.
    Failed(&'static str, Status),
}

/// A small USB host on the board's bus: enumerates what the firmware
/// presents, then moves 64-byte packets on the first IN and OUT endpoints of
/// the configuration. It does what a PC's host stack does on plug-in; the
/// Trezor protocol framing on top is the caller's (rsemu's `bus::usb::host`
/// does the control-transfer state machine).
struct UsbHost {
    bus: Arc<UsbBus>,
    phase: Phase,
    xfer: Option<ControlTransfer>,
    max0: u16,
    device: Vec<u8>,
    config: Vec<u8>,
    ep_in: Option<u8>,
    ep_out: Option<u8>,
    outgoing: Vec<Vec<u8>>,
    received: Vec<u8>,
}

impl UsbHost {
    fn new(bus: Arc<UsbBus>) -> UsbHost {
        UsbHost {
            bus,
            phase: Phase::Detached,
            xfer: None,
            max0: 64,
            device: Vec::new(),
            config: Vec::new(),
            ep_in: None,
            ep_out: None,
            outgoing: Vec::new(),
            received: Vec::new(),
        }
    }

    fn describe(&self) -> String {
        match self.phase {
            Phase::Detached => String::from(" usb=detached"),
            Phase::Ready if self.device.len() >= 12 => {
                let vid = u16::from_le_bytes([self.device[8], self.device[9]]);
                let pid = u16::from_le_bytes([self.device[10], self.device[11]]);
                alloc::format!(" usb={vid:04x}:{pid:04x} configured")
            }
            p => alloc::format!(" usb={p:?}").to_lowercase(),
        }
    }

    /// One frame's worth of host activity.
    fn frame(&mut self) {
        if !self.bus.connected(0) {
            if self.phase != Phase::Detached {
                *self = UsbHost::new(Arc::clone(&self.bus));
            }
            return;
        }
        match self.phase {
            Phase::Detached => {
                self.bus.reset_port(0);
                self.bus.set_enabled(0, true);
                self.phase = Phase::Reset(0);
            }
            Phase::Reset(n) if n < 10 => self.phase = Phase::Reset(n + 1),
            Phase::Reset(_) => {
                self.start(Phase::Device, usbhost::get_descriptor(1, 0, 18), None);
            }
            Phase::Ready => self.traffic(),
            Phase::AddressStatus => {
                // The zero-length status `IN` the firmware queued, read where
                // the device now answers.
                if self.bus.read(ADDRESS, 0, &mut []).status == Status::Ack {
                    self.start(Phase::Config, usbhost::get_descriptor(2, 0, 255), None);
                }
            }
            Phase::Failed(..) => {}
            _ => self.control(),
        }
    }

    fn start(&mut self, phase: Phase, setup: rsemu::bus::usb::SetupPacket, out: Option<&[u8]>) {
        self.phase = phase;
        self.xfer = Some(match out {
            Some(d) => ControlTransfer::host_to_device(setup, d),
            None => ControlTransfer::device_to_host(setup),
        });
    }

    fn control(&mut self) {
        let addr = match self.phase {
            Phase::Device | Phase::Address => DeviceAddress::DEFAULT,
            _ => ADDRESS,
        };
        let Some(x) = self.xfer.as_mut() else {
            return;
        };
        // A handful of transactions per frame, as a host fits several in one.
        let mut progress = Progress::Nak;
        for _ in 0..16 {
            progress = x.step(&self.bus, addr, self.max0);
            if progress != Progress::Moved {
                break;
            }
        }
        match progress {
            Progress::Done => {}
            // rsemu's `dwc2` (variant "f4") starts answering at the new
            // address on the `DCFG.DAD` write, before the status stage, so
            // the status `IN` to address 0 finds nobody (rsemu#98). The
            // request did take effect when the device is at its new address:
            // go on. Remove with rsemu#98.
            Progress::Failed(Status::NoDevice)
                if self.phase == Phase::Address && self.bus.find(ADDRESS).is_some() =>
            {
                self.xfer = None;
                self.phase = Phase::AddressStatus;
                return;
            }
            Progress::Failed(status) => {
                let during = match self.phase {
                    Phase::Device => "device descriptor",
                    Phase::Address => "set address",
                    Phase::Config => "configuration descriptor",
                    _ => "set configuration",
                };
                self.phase = Phase::Failed(during, status);
                return;
            }
            _ => return,
        }
        let data = x.take_data();
        match self.phase {
            Phase::Device => {
                if let Some(&m) = data.get(7) {
                    self.max0 = u16::from(m).max(8);
                }
                self.device = data;
                self.start(Phase::Address, usbhost::set_address(ADDRESS), Some(&[]));
            }
            Phase::Address => {
                self.start(Phase::Config, usbhost::get_descriptor(2, 0, 255), None);
            }
            Phase::Config => {
                self.find_endpoints(&data);
                self.config = data;
                let value = self.config.get(5).copied().unwrap_or(1);
                self.start(
                    Phase::Configure,
                    usbhost::set_configuration(value),
                    Some(&[]),
                );
            }
            Phase::Configure => {
                self.xfer = None;
                self.phase = Phase::Ready;
            }
            _ => {}
        }
    }

    /// The first IN and first OUT endpoint of the configuration (USB 2.0
    /// §9.6.6: descriptor type 5, address at +2).
    fn find_endpoints(&mut self, cfg: &[u8]) {
        let mut at = 0;
        while at + 2 <= cfg.len() {
            let len = usize::from(cfg[at]);
            if len < 2 {
                break;
            }
            if cfg[at + 1] == 5 && at + 2 < cfg.len() {
                let ep = cfg[at + 2];
                if ep & 0x80 != 0 {
                    self.ep_in.get_or_insert(ep & 0x0F);
                } else {
                    self.ep_out.get_or_insert(ep & 0x0F);
                }
            }
            at += len;
        }
    }

    fn traffic(&mut self) {
        if let (Some(ep), false) = (self.ep_out, self.outgoing.is_empty()) {
            let c = self.bus.write(ADDRESS, ep, &self.outgoing[0]);
            if c.status == Status::Ack {
                self.outgoing.remove(0);
            }
        }
        if let Some(ep) = self.ep_in {
            let mut buf = [0u8; 64];
            let c = self.bus.read(ADDRESS, ep, &mut buf);
            if c.status == Status::Ack {
                self.received
                    .extend_from_slice(&buf[..(c.len as usize).min(64)]);
            }
        }
    }
}
