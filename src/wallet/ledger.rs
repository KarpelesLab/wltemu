//! Ledger Nano S: an STM32F042K6 "MCU" (USB, the screen, the two buttons)
//! and an ST31H320 secure element talking ISO 7816 to each other, a 128x32
//! SSD1306 OLED and two buttons (docs/wallets/ledger.md).
//!
//! wltemu provides no Ledger or ST image. The board runs the images its user
//! loads; the parts of the ST31 nobody can read (its hidden boot ROM, its
//! system-flash services) are rsemu's behavioural stand-ins, which hold no
//! vendor code (`b .` at the entry points, the work done in Rust; rsemu's
//! docs/platforms/st31h320.md).
//!
//! # What the user loads
//!
//! One image per memory, each recognised by its shape, in any order, in the
//! image and the boot code together ([`Parts::split`]); a front end that
//! takes several files concatenates them:
//!
//! | memory | size | needed | recognised by |
//! |---|---|---|---|
//! | the MCU's flash, `0x0800_0000` | 32 KiB | yes | a Cortex-M vector table into its own flash |
//! | the SE's user flash, `0x0010_0000` | up to 320 KiB | yes | what is left |
//! | the ST31's readable boot ROM, `0x0000_0000` | 14 KiB | no: a stand-in vector table | its reset vector, `0x0004_2081` (measured on silicon) |
//! | the ST31's system area, `0x0080_0000` | 28 KiB | no: stand-in traceability data and services | the product ID `00 DE` at offset 7 |
//!
//! Each image is programmed as given.

use alloc::boxed::Box;
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;

use rsemu::core::Captured;
use rsemu::core::clock::GlobalTime;
use rsemu::core::entropy::EntropyMeter;
use rsemu::cpu::arm::v7m::ArmV7m;
use rsemu::dev::keypad::{DEFAULT_KEYPAD_PORT, Keys, keys};
use rsemu::dev::st31::core::Core as St31Core;
use rsemu::host::display::panel::{PanelScanout, capture};
use rsemu::host::display::{PixelFormat, Scanout, Surface};
use rsemu::machine::catalog::{self, ShippedIncludes};
use rsemu::machine::{BuildOptions, Machine};

use crate::catalog::{Input, Model};
use crate::wallet::usb::{FRAME_NS, UsbHost};
use crate::wallet::{EntropyCount, Frame, InputEvent, Wallet};
use crate::{Error, Result};

/// The board: rsemu's STM32F042 and ST31H320 chip templates, and the wiring.
const BOARD: &str = include_str!("../../machines/ledger-nanos.machine");
/// The TRNG's device path, in [`Model::entropy_sources`] order (the SE's;
/// the F042 has none).
const ENTROPY: &[&str] = &["se.sec"];

/// The MCU's flash: the STM32F042K6's 32 KiB (DS10152 Table 2).
pub const MCU_FLASH_LEN: usize = 32 * 1024;
const MCU_FLASH_BASE: u32 = 0x0800_0000;
/// The SE's user flash: the ST31H320's 320 KiB.
pub const SE_FLASH_LEN: usize = 320 * 1024;
/// The ST31's readable boot ROM, `0x0000_0000`–`0x0000_37FF`.
pub const ROM_LEN: usize = 0x3800;
/// The ST31's system area, `0x0080_0000`–`0x0080_6FFF`.
pub const SYS_LEN: usize = 0x7000;
/// Where the ST31's ROM vector table sends reset (measured on silicon): the
/// hidden part of the boot ROM.
const ROM_RESET_VECTOR: u32 = 0x0004_2081;
/// The ST31H320's product ID in the traceability block (system area
/// offset 7, measured on silicon).
const SYS_PRODUCT_ID: [u8; 2] = [0x00, 0xde];

/// The memories of one unit, as [`Parts::split`] found them.
#[derive(Debug, Default, Clone, Copy)]
pub struct Parts<'a> {
    /// The MCU's flash.
    pub mcu: Option<&'a [u8]>,
    /// The SE's user flash.
    pub se_flash: Option<&'a [u8]>,
    /// The ST31's readable boot ROM.
    pub rom: Option<&'a [u8]>,
    /// The ST31's system area.
    pub sys: Option<&'a [u8]>,
}

fn word(b: &[u8], at: usize) -> Option<u32> {
    b.get(at..at + 4)
        .map(|w| u32::from_le_bytes([w[0], w[1], w[2], w[3]]))
}

/// An image of the MCU's flash: an initial SP in SRAM and a Thumb reset
/// vector into the 32 KiB of flash.
fn is_mcu_flash(b: &[u8]) -> bool {
    let (Some(sp), Some(reset)) = (word(b, 0), word(b, 4)) else {
        return false;
    };
    sp & 0xfff0_0000 == 0x2000_0000
        && reset & 1 == 1
        && (MCU_FLASH_BASE..MCU_FLASH_BASE + MCU_FLASH_LEN as u32).contains(&reset)
}

/// The ST31's readable boot ROM: its reset vector points into the hidden part.
fn is_rom(b: &[u8]) -> bool {
    word(b, 4) == Some(ROM_RESET_VECTOR)
}

/// The ST31's system area: the traceability block's product ID.
fn is_sys(b: &[u8]) -> bool {
    b.get(7..9) == Some(&SYS_PRODUCT_ID[..])
}

impl<'a> Parts<'a> {
    /// Take apart a concatenation of images (the table in the module
    /// documentation). Each part is a whole image; the SE's user flash may be
    /// shorter than 320 KiB (the rest reads erased) only when it comes last.
    /// A part given twice is refused.
    pub fn split(mut b: &'a [u8]) -> Result<Parts<'a>> {
        let mut parts = Parts::default();
        while !b.is_empty() {
            // (slot, whole size, "too short", "given twice")
            let (slot, len, short, twice) = if is_rom(b) {
                (
                    &mut parts.rom,
                    ROM_LEN,
                    "the ST31 boot ROM image is shorter than its 14 KiB",
                    "the ST31 boot ROM is given twice",
                )
            } else if is_mcu_flash(b) {
                (
                    &mut parts.mcu,
                    MCU_FLASH_LEN,
                    "the Nano S MCU flash image is shorter than its 32 KiB",
                    "the Nano S MCU flash is given twice",
                )
            } else if is_sys(b) {
                (
                    &mut parts.sys,
                    SYS_LEN,
                    "the ST31 system area image is shorter than its 28 KiB",
                    "the ST31 system area is given twice",
                )
            } else {
                (
                    &mut parts.se_flash,
                    b.len().min(SE_FLASH_LEN),
                    "",
                    "the SE user flash is given twice (or a file is not a Nano S image)",
                )
            };
            if b.len() < len {
                return Err(Error::BadImage(short));
            }
            if slot.is_some() {
                return Err(Error::BadImage(twice));
            }
            *slot = Some(&b[..len]);
            b = &b[len..];
        }
        Ok(parts)
    }

    /// [`Parts::split`] of the image and the boot code, together.
    pub fn gather(image: &'a [u8], boot: Option<&'a [u8]>) -> Result<Parts<'a>> {
        let a = Parts::split(image)?;
        let b = Parts::split(boot.unwrap_or(&[]))?;
        fn one<'a>(
            x: Option<&'a [u8]>,
            y: Option<&'a [u8]>,
            what: &'static str,
        ) -> Result<Option<&'a [u8]>> {
            match (x, y) {
                (Some(_), Some(_)) => Err(Error::BadImage(what)),
                (x, y) => Ok(x.or(y)),
            }
        }
        Ok(Parts {
            mcu: one(a.mcu, b.mcu, "the Nano S MCU flash is given twice")?,
            se_flash: one(a.se_flash, b.se_flash, "the SE user flash is given twice")?,
            rom: one(a.rom, b.rom, "the ST31 boot ROM is given twice")?,
            sys: one(a.sys, b.sys, "the ST31 system area is given twice")?,
        })
    }
}

/// Whether `bytes` holds any Nano S image [`Parts::split`] recognises by
/// its shape (the user flash, recognised only by elimination, does not
/// count): for `wltemu inspect` and the page's image report.
pub fn recognise(bytes: &[u8]) -> Option<Parts<'_>> {
    let p = Parts::split(bytes).ok()?;
    (p.mcu.is_some() || p.rom.is_some() || p.sys.is_some()).then_some(p)
}

pub(crate) fn open(
    model: &'static Model,
    image: &[u8],
    boot: Option<&[u8]>,
    seed: Option<u64>,
) -> Result<Box<dyn Wallet>> {
    let parts = Parts::gather(image, boot)?;
    let mcu = parts.mcu.ok_or(Error::BadImage(
        "a Ledger Nano S needs the MCU's flash (a 32 KiB image from 0x0800_0000) beside the SE's user flash",
    ))?;
    let se_flash = parts.se_flash.ok_or(Error::BadImage(
        "a Ledger Nano S needs the SE's user flash (the image from 0x0010_0000)",
    ))?;
    Ok(Box::new(NanoS::build(
        model, mcu, se_flash, parts.rom, parts.sys, seed,
    )?))
}

/// What the board was built from, for [`Wallet::diag`].
#[derive(Debug, Clone, Copy)]
struct Built {
    rom: bool,
    sys: bool,
}

/// A running Nano S.
pub struct NanoS {
    model: &'static Model,
    machine: Machine,
    mcu: Arc<ArmV7m>,
    se: Arc<St31Core>,
    panel: PanelScanout,
    keys: Arc<Keys>,
    surface: Surface,
    seen: u64,
    generation: u64,
    meters: Vec<Option<Arc<EntropyMeter>>>,
    labels: &'static [&'static str],
    built: Built,
    usb: UsbHost,
}

impl core::fmt::Debug for NanoS {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("NanoS")
            .field("model", &self.model.id)
            .field("built", &self.built)
            .field("generation", &self.generation)
            .finish()
    }
}

fn rs(e: rsemu::Error) -> Error {
    Error::Emulator(alloc::format!("{e}"))
}

impl NanoS {
    fn build(
        model: &'static Model,
        mcu_flash: &[u8],
        se_flash: &[u8],
        rom: Option<&[u8]>,
        sys: Option<&[u8]>,
        seed: Option<u64>,
    ) -> Result<NanoS> {
        let mcus: Arc<Captured<ArmV7m>> = Arc::new(Captured::new());
        let ses: Arc<Captured<St31Core>> = Arc::new(Captured::new());
        let (kept_mcu, kept_se) = (Arc::clone(&mcus), Arc::clone(&ses));
        let mut bindings = catalog::bindings().map_err(rs)?;
        bindings.replace("cpu.arm.v7m", move |props| {
            let cpu = Arc::new(ArmV7m::from_props(props)?);
            kept_mcu.push(&cpu);
            Ok(cpu)
        });
        bindings.replace("st31.core", move |props| {
            let core = Arc::new(St31Core::new(props)?);
            kept_se.push(&core);
            Ok(core)
        });
        let mut options = BuildOptions::new()
            .with_classes(catalog::classes())
            .with_bindings(bindings);
        let media = &mut options.realize.media;
        media.insert("mcu-flash", mcu_flash.to_vec());
        media.insert("st31-flash", se_flash.to_vec());
        // An empty image is no image: rsemu's stand-ins apply.
        media.insert("st31-rom", rom.map(<[u8]>::to_vec).unwrap_or_default());
        media.insert("st31-sys", sys.map(<[u8]>::to_vec).unwrap_or_default());
        if let Some(s) = seed {
            options
                .resolve
                .params
                .push((String::from("seed"), alloc::format!("{s}")));
        }
        capture::install(&mut options).map_err(rs)?;
        let keys = keys::open(&options.realize.hosts, DEFAULT_KEYPAD_PORT).map_err(rs)?;
        let bus = rsemu::bus::usb::buses::open(&options.realize.hosts, "usb", 1).map_err(rs)?;
        let registry = catalog::registry().map_err(rs)?;
        let machine = rsemu::machine::build_with_includes(
            "ledger-nanos.machine",
            BOARD,
            &mut ShippedIncludes,
            &registry,
            &options,
        )
        .map_err(rs)?;
        let mcu = mcus
            .last()
            .ok_or(Error::Unimplemented("the board has no Cortex-M0"))?;
        let se = ses
            .last()
            .ok_or(Error::Unimplemented("the board has no ST31 core"))?;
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
        let built = Built {
            rom: rom.is_some(),
            sys: sys.is_some(),
        };
        let mut n = NanoS {
            model,
            machine,
            mcu,
            se,
            panel,
            keys,
            surface,
            seen: u64::MAX,
            generation: 0,
            meters,
            labels,
            built,
            usb: UsbHost::new(bus),
        };
        n.refresh();
        Ok(n)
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

impl Wallet for NanoS {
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
        let se = self.se.inner();
        let mut s = alloc::format!(
            "mcu pc={:#010x} sp={:#010x} lr={:#010x} | se pc={:#010x} sp={:#010x} lr={:#010x}",
            self.mcu.pc(),
            self.mcu.reg(13),
            self.mcu.reg(14),
            se.pc(),
            se.reg(13),
            se.reg(14),
        );
        if !self.built.rom {
            s += " (ST31 ROM: stand-in)";
        }
        if !self.built.sys {
            s += " (ST31 system area: stand-in)";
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

    /// The machine (both chips, the SE's flash as the firmware rewrote it, the
    /// link between them) and the USB host model. `built` derives from the
    /// images, which the state's identity pins.
    fn save_board(&self) -> Result<Vec<u8>> {
        crate::wallet::state::board_section("ledger-nanos/1", &self.machine, |w| self.usb.save(w))
    }

    fn load_board(&mut self, bytes: &[u8]) -> Result<()> {
        let usb = &mut self.usb;
        crate::wallet::state::load_board_section(
            "ledger-nanos/1",
            bytes,
            &mut self.machine,
            |r| usb.load(r),
        )?;
        self.seen = u64::MAX;
        self.refresh();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mcu() -> Vec<u8> {
        let mut b = alloc::vec![0xffu8; MCU_FLASH_LEN];
        b[..4].copy_from_slice(&0x2000_1800u32.to_le_bytes());
        b[4..8].copy_from_slice(&0x0800_00c1u32.to_le_bytes());
        b
    }

    fn rom() -> Vec<u8> {
        let mut b = alloc::vec![0xffu8; ROM_LEN];
        b[..4].copy_from_slice(&0x2000_2800u32.to_le_bytes());
        b[4..8].copy_from_slice(&ROM_RESET_VECTOR.to_le_bytes());
        b
    }

    fn sys() -> Vec<u8> {
        let mut b = alloc::vec![0xffu8; SYS_LEN];
        b[7..9].copy_from_slice(&SYS_PRODUCT_ID);
        b
    }

    #[test]
    fn splits_in_any_order() {
        let se = alloc::vec![0xffu8; SE_FLASH_LEN];
        let all = [sys(), mcu(), rom(), se.clone()].concat();
        let p = Parts::split(&all).unwrap();
        assert_eq!(p.mcu.map(<[u8]>::len), Some(MCU_FLASH_LEN));
        assert_eq!(p.rom.map(<[u8]>::len), Some(ROM_LEN));
        assert_eq!(p.sys.map(<[u8]>::len), Some(SYS_LEN));
        assert_eq!(p.se_flash.map(<[u8]>::len), Some(SE_FLASH_LEN));
        // The user flash first, the rest after it.
        let all = [se.clone(), mcu()].concat();
        let p = Parts::split(&all).unwrap();
        assert!(p.mcu.is_some() && p.se_flash.is_some());
        // Image and boot code together.
        let boot = [mcu(), rom()].concat();
        let p = Parts::gather(&se, Some(&boot)).unwrap();
        assert!(p.mcu.is_some() && p.rom.is_some() && p.sys.is_none());
    }

    #[test]
    fn refuses_twice_and_short() {
        assert!(Parts::split(&[mcu(), mcu()].concat()).is_err());
        assert!(Parts::gather(&mcu(), Some(&mcu())).is_err());
        assert!(Parts::split(&mcu()[..0x4000]).is_err());
        // A short user flash is fine last, not followed by another part.
        let se = alloc::vec![0u8; 0x1000];
        assert!(Parts::split(&[mcu(), se.clone()].concat()).is_ok());
        assert!(recognise(&se).is_none());
        assert!(recognise(&rom()).is_some());
    }
}
