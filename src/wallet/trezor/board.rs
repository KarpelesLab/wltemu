//! What every Trezor board shares: an rsemu MCU machine composed with our
//! wiring (`crate::board`), its Cortex-M core kept for diagnostics, the panel
//! captured into an RGBA surface, the touch port opened when the board has
//! one, and the entropy meters read by device path.
//!
//! The model-specific parts (which MCU, which wiring, what goes into flash,
//! how the firmware is entered) stay in the per-model modules.

use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;

use rsemu::core::Captured;
use rsemu::core::clock::GlobalTime;
use rsemu::core::entropy::EntropyMeter;
use rsemu::cpu::arm::v7m::ArmV7m;
use rsemu::dev::ft6x06::{Panel, touch};
use rsemu::host::display::panel::{PanelScanout, capture};
use rsemu::host::display::{PixelFormat, Scanout, Surface};
use rsemu::machine::{BuildOptions, Machine, catalog};

use crate::board::Edit;
use crate::wallet::{EntropyCount, Frame};
use crate::{Error, Result};

/// How to build one board.
pub(crate) struct Spec<'a> {
    /// The board's name (the catalog id).
    pub name: &'a str,
    /// rsemu's MCU machine, by catalog name.
    pub mcu: &'a str,
    /// Changes inside the MCU's own statements.
    pub edits: &'a [Edit],
    /// Our wiring, `machines/<board>.board`.
    pub fragment: &'a str,
    /// Media the machine file names (`firmware`, ...), with their bytes.
    pub media: Vec<(&'a str, Vec<u8>)>,
    /// Device paths of the TRNGs, in [`crate::catalog::Model::entropy_sources`] order.
    pub entropy: &'a [&'a str],
    /// The FT6x06 touch port the fragment names, if the board has one.
    pub touch: Option<&'a str>,
}

/// A built board.
pub(crate) struct Board {
    pub machine: Machine,
    pub cpu: Arc<ArmV7m>,
    panel: PanelScanout,
    surface: Surface,
    seen: u64,
    generation: u64,
    meters: Vec<Option<Arc<EntropyMeter>>>,
    touch: Option<Arc<Panel>>,
}

impl core::fmt::Debug for Board {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Board")
            .field("generation", &self.generation)
            .finish_non_exhaustive()
    }
}

pub(crate) fn rs(e: rsemu::Error) -> Error {
    Error::Emulator(alloc::format!("{e}"))
}

impl Board {
    pub fn build(spec: Spec<'_>) -> Result<Board> {
        let entry = catalog::machine(spec.mcu).ok_or(Error::Unimplemented(
            "the MCU machine is not compiled into rsemu",
        ))?;
        let source =
            crate::board::compose_with(entry.source, spec.edits, spec.name, spec.fragment)?;

        let cores: Arc<Captured<ArmV7m>> = Arc::new(Captured::new());
        let kept = Arc::clone(&cores);
        // rsemu's catalog plus the stop-gap classes (crate::board::stopgap).
        let (registry, mut bindings, classes) = crate::board::stopgap::catalog().map_err(rs)?;
        bindings.replace("cpu.arm.v7m", move |props| {
            let cpu = Arc::new(ArmV7m::from_props(props)?);
            kept.push(&cpu);
            Ok(cpu)
        });
        let mut options = BuildOptions::new()
            .with_classes(classes)
            .with_bindings(bindings);
        for (name, bytes) in spec.media {
            options.realize.media.insert(name, bytes);
        }
        capture::install(&mut options).map_err(rs)?;
        let touch = match spec.touch {
            Some(port) => Some(touch::open(&options.realize.hosts, port).map_err(rs)?),
            None => None,
        };

        let machine = rsemu::machine::build(spec.name, &source, &registry, &options).map_err(rs)?;
        let cpu = cores
            .last()
            .ok_or(Error::Unimplemented("the board has no Cortex-M core"))?;
        let panel = capture::take(&options.realize.hosts)
            .ok_or(Error::Unimplemented("the board has no panel"))?;
        let info = panel.info();
        let surface = Surface::new(PixelFormat::RGBA8888, info.width, info.height);
        let meters = spec
            .entropy
            .iter()
            .map(|path| machine.entropy_meter(path))
            .collect();
        let mut b = Board {
            machine,
            cpu,
            panel,
            surface,
            seen: u64::MAX,
            generation: 0,
            meters,
            touch,
        };
        b.refresh();
        Ok(b)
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

    pub fn run_for(&mut self, ns: u64) -> Result<()> {
        // A guest fault or a halted core is the firmware's business and shows
        // on its screen; only a framework error ends the run.
        let r = self.machine.run_for(GlobalTime::from_nanos(ns)).map_err(rs);
        self.refresh();
        r
    }

    pub fn frame(&self) -> Frame<'_> {
        Frame {
            width: self.surface.width() as u16,
            height: self.surface.height() as u16,
            rgba: self.surface.pixels(),
            generation: self.generation,
        }
    }

    /// Put finger 0 at display position `(x, y)`, or lift it there.
    pub fn touch(&self, x: u16, y: u16, down: bool) {
        if let Some(p) = &self.touch {
            p.set(0, down, x, y);
        }
    }

    pub fn entropy(&self) -> Vec<EntropyCount> {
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

    pub fn diag(&self) -> String {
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
        let (cfsr, hfsr, bfar, vtor) = self
            .cpu
            .with_sys(|sys| (sys.cfsr, sys.hfsr, sys.bfar, sys.vtor));
        if cfsr | hfsr != 0 {
            s += &alloc::format!(" cfsr={cfsr:#010x} hfsr={hfsr:#010x} bfar={bfar:#010x}");
        }
        s += &alloc::format!(" vtor={vtor:#010x}");
        s
    }
}
