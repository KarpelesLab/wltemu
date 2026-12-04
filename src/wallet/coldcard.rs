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
//! **Mk4 and Mk5** are built, one board with two straps: rsemu's STM32L4S5VI,
//! the SSD1306 on SPI1, the numpad on its Mk4 pins, the ATECC608B on UART4's
//! single-wire link, the DS28C36B on I2C2, the ST25DV64K on the bit-banged
//! I2C1, the PSRAM on OCTOSPI1 and the microSD slot. Plain Mk4+ releases carry
//! no bootloader, so these boot from a `-factory` image. Its bootloader
//! provisions the secure elements, writes the pairing secret and asks for a
//! replug; SE1's half of that does not complete yet (rsemu#76).
//!
//! The Q waits on its STM32C011 GPU path (docs/wallets/coldcard.md).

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

/// The Mk4's and Mk5's MCU: rsemu's STM32L4S5VI (rsemu#63).
const MK4_MCU: &str = "stm32l4s5";
/// The Mk4/Mk5 wiring.
const MK4_BOARD: &str = include_str!("../../machines/coldcard-mk4.board");
/// The Mk4's UART4 edit, as the Mk3's: SE1's single-wire link. The kernel
/// clock is PCLK1 at the 120 MHz the Mk4 bootloader sets (HSE 8 MHz, M=2,
/// N=60, R=2, APB1 /1; hw-reference platform.md §1).
const MK4_EDITS: &[crate::board::Edit] = &[crate::board::Edit {
    find: "object uart4   \"st.usart\" { clock = uartclk, variant = \"u5\", port = \"uart4\" }",
    replace: "object uart4   \"st.usart\" { clock = pclk1, variant = \"u5\", swi = \"se1\", timing = \"brr\", kernel-hz = 120000000 }",
    why: "SE1 is on UART4, single-wire",
}];
/// The Mk5 is the Mk4 board with its panel mounted the other way round and
/// STRAP_MK5 (PE0) tied low (hw-reference gpio.md, display.md).
const MK5_PARAMS: &[(&str, &str)] = &[("oled-mount", "normal"), ("strap-mk5", "down")];
/// The device paths of the Mk4/Mk5 TRNGs, in [`Model::entropy_sources`]
/// order: the STM32 RNG, SE1, SE2.
const MK4_ENTROPY: &[&str] = &["rng", "se1", "se2"];
/// The L4S5VI's flash: 2 MiB.
const MK4_FLASH: usize = 2 << 20;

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
            Ok(Box::new(Coldcard::build_with(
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
            )?))
        }
        _ => Err(Error::Unimplemented(
            "Coldcard Q board (the STM32C011 GPU path; docs/wallets/coldcard.md)",
        )),
    }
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
        let board = Board {
            mcu,
            edits,
            wiring: board,
            params: &[],
            entropy,
        };
        Coldcard::build_with(model, board, flash, Some(nor))
    }

    /// Build `board` with `flash` as the MCU's flash array and `nor`, if the
    /// board has one, as the SPI NOR's contents.
    fn build_with(
        model: &'static Model,
        board: Board<'_>,
        flash: Vec<u8>,
        nor: Option<Vec<u8>>,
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
        let source = crate::board::compose_with(entry.source, edits, model.id, wiring)?;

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
        for (name, value) in params {
            options = options.with_param(*name, *value);
        }
        options.realize.media.insert("firmware", flash);
        if let Some(nor) = nor {
            options.realize.media.insert("spiflash", nor);
        }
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

    /// Where the bootloader's per-device secrets page is, on the generations
    /// wltemu knows it for (hw-reference platform.md, `rom_secrets_t`).
    fn secrets_page(&self) -> Option<u32> {
        match self.model.internal {
            "mk4" | "mk5" | "q1" => Some(0x0801_c000),
            _ => None,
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
        if let Some(state) = self.secrets() {
            s += " secrets=";
            s += state;
        }
        s
    }

    fn usb_take(&mut self) -> Box<[u8]> {
        Box::new([])
    }

    fn usb_send(&mut self, _data: &[u8]) {}

    fn power_cycle(&mut self) -> Result<()> {
        // rsemu's cold reset is a power-on: every register to its reset
        // value, RAM lost, and the non-volatile state of each part (the flash
        // array, the ATECC's zones, the DS28C36's pages) kept.
        self.machine.reset(rsemu::core::device::ResetKind::Cold);
        self.refresh();
        Ok(())
    }
}
