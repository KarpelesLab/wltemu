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
//! What it cannot do yet: the ATECC model lacks parts of what a stock
//! bootloader needs from it (rsemu#76), and the per-device pairing secret is
//! not minted yet.
//!
//! Mk4, Mk5 and Q wait on the STM32L4S5 (rsemu#63) and the DS28C36B (#28).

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

use super::{EntropyCount, Frame, InputEvent, Wallet, expect_dfuse};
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
const MK3_EDITS: &[crate::board::Edit] = &[crate::board::Edit {
    find: "object uart4   \"st.usart\" { clock = uartclk, variant = \"f7\", port = \"uart4\" }",
    replace: "object uart4   \"st.usart\" { clock = pclk1, variant = \"f7\", swi = \"se1\", timing = \"brr\", kernel-hz = 80000000 }",
    why: "SE1 is on UART4, single-wire",
}];
/// The device paths of the Mk3's TRNGs, in [`Model::entropy_sources`] order.
const MK3_ENTROPY: &[&str] = &["rng", "se1"];

/// Flash: where the array starts, and how big it is on the Mk3 (1 MiB).
const FLASH_BASE: u32 = 0x0800_0000;
const MK3_FLASH: usize = 1 << 20;
/// The Mk3's SPI NOR (MX25L8006E, 8 Mbit).
const MK3_NOR: usize = 1 << 20;

/// Where the application element of a release must sit, per generation.
fn app_base(model: &Model) -> u32 {
    match model.internal {
        "mk3" => 0x0800_8000,
        _ => 0x0802_0000,
    }
}

pub(crate) fn open(model: &'static Model, image: Image) -> Result<Box<dyn Wallet>> {
    let dfu = expect_dfuse(image)?;
    if !dfu.elements().any(|e| e.address == app_base(model)) {
        return Err(Error::WrongModel);
    }
    match model.internal {
        "mk3" => {
            // Erased flash reads 0xFF; each element lands at its own address.
            let mut flash = vec![0xFFu8; MK3_FLASH];
            for e in dfu.elements() {
                let off = e.address.checked_sub(FLASH_BASE).map(|o| o as usize);
                let range = off.and_then(|o| Some(o..o.checked_add(e.data.len())?));
                let range = range
                    .filter(|r| r.end <= MK3_FLASH)
                    .ok_or(Error::BadImage("element outside the Mk3 flash"))?;
                flash[range].copy_from_slice(&e.data);
            }
            Ok(Box::new(Coldcard::build(
                model,
                MK3_MCU,
                MK3_EDITS,
                MK3_BOARD,
                MK3_ENTROPY,
                flash,
                vec![0xFFu8; MK3_NOR],
            )?))
        }
        _ => Err(Error::Unimplemented(
            "Coldcard Mk4/Mk5/Q board (rsemu#63, #28)",
        )),
    }
}

/// A running Coldcard.
pub struct Coldcard {
    model: &'static Model,
    machine: Machine,
    cpu: Arc<ArmV7m>,
    panel: PanelScanout,
    keys: Arc<Keys>,
    surface: Surface,
    seen: u64,
    generation: u64,
    /// One rsemu entropy meter per catalog entropy source (None where the
    /// device has none).
    meters: Vec<Option<Arc<EntropyMeter>>>,
    /// Key labels, by the index [`InputEvent::Button`] carries.
    labels: &'static [&'static str],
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
    fn build(
        model: &'static Model,
        mcu: &str,
        edits: &[crate::board::Edit],
        board: &str,
        entropy: &[&str],
        flash: Vec<u8>,
        nor: Vec<u8>,
    ) -> Result<Coldcard> {
        let entry = catalog::machine(mcu).ok_or(Error::Unimplemented(
            "the MCU machine is not compiled into rsemu",
        ))?;
        let source = crate::board::compose_with(entry.source, edits, model.id, board)?;

        // Keep the core, for the diagnostics a bring-up lives on.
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
        options.realize.media.insert("spiflash", nor);
        capture::install(&mut options).map_err(rs)?;
        let keys = keys::open(&options.realize.hosts, DEFAULT_KEYPAD_PORT).map_err(rs)?;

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
            panel,
            keys,
            surface,
            seen: u64::MAX,
            generation: 0,
            labels,
        };
        cc.refresh();
        Ok(cc)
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

impl Wallet for Coldcard {
    fn model(&self) -> &'static Model {
        self.model
    }

    fn run_for(&mut self, ns: u64) -> Result<()> {
        // A guest fault or a halted core is the firmware's business and shows
        // on its screen; only a framework error ends the run.
        let r = self.machine.run_for(GlobalTime::from_nanos(ns)).map_err(rs);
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
        s
    }

    fn usb_take(&mut self) -> Box<[u8]> {
        Box::new([])
    }

    fn usb_send(&mut self, _data: &[u8]) {}
}
