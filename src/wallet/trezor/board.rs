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
use crate::wallet::usb::{FRAME_NS, UsbHost};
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
    /// The USB bus the fragment's OTG controller names, if a host should sit
    /// on its other end ([`super::usb`]).
    pub usb: Option<&'a str>,
    /// The machine seed (rsemu's `seed` parameter of the MCU file: the
    /// TRNG's stream and the UID derive from it); `None` keeps the default.
    pub seed: Option<u64>,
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
    usb: Option<UsbHost>,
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
        let registry = rsemu::machine::catalog::registry().map_err(rs)?;
        let mut bindings = rsemu::machine::catalog::bindings().map_err(rs)?;
        let classes = rsemu::machine::catalog::classes();
        bindings.replace("cpu.arm.v7m", move |props| {
            let cpu = Arc::new(ArmV7m::from_props(props)?);
            kept.push(&cpu);
            Ok(cpu)
        });
        let mut options = BuildOptions::new()
            .with_classes(classes)
            .with_bindings(bindings);
        if let Some(s) = spec.seed {
            options
                .resolve
                .params
                .push((alloc::string::String::from("seed"), alloc::format!("{s}")));
        }
        for (name, bytes) in spec.media {
            options.realize.media.insert(name, bytes);
        }
        capture::install(&mut options).map_err(rs)?;
        let usb = match spec.usb {
            Some(name) => Some(UsbHost::new(
                rsemu::bus::usb::buses::open(&options.realize.hosts, name, 1).map_err(rs)?,
            )),
            None => None,
        };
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
            usb,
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
        // on its screen; only a framework error ends the run. With a USB host,
        // in frames, so it looks at the bus once a millisecond.
        let mut left = ns;
        let mut r = Ok(());
        while left > 0 && r.is_ok() {
            let step = if self.usb.is_some() {
                left.min(FRAME_NS)
            } else {
                left
            };
            r = self
                .machine
                .run_for(GlobalTime::from_nanos(step))
                .map_err(rs);
            if let Some(u) = self.usb.as_mut() {
                u.frame();
            }
            left -= step;
        }
        self.refresh();
        r
    }

    /// Bytes the device sent on its IN endpoint since the last call.
    pub fn usb_take(&mut self) -> alloc::boxed::Box<[u8]> {
        self.usb.as_mut().map_or_else(
            || alloc::boxed::Box::from([]),
            |u| core::mem::take(&mut u.received).into_boxed_slice(),
        )
    }

    /// Queue bytes for the device's OUT endpoint, in 64-byte packets.
    pub fn usb_ready(&self) -> bool {
        self.usb.as_ref().is_some_and(UsbHost::ready)
    }

    pub fn usb_send(&mut self, data: &[u8]) {
        if let Some(u) = self.usb.as_mut() {
            for chunk in data.chunks(64) {
                u.outgoing.push(chunk.to_vec());
            }
        }
    }

    /// The board's save-state section (`wallet::state`): the machine and
    /// the USB host. `tag` names the board's layout.
    pub fn save(&self, tag: &str) -> Result<Vec<u8>> {
        crate::wallet::state::board_section(tag, &self.machine, |w| {
            w.bool(self.usb.is_some());
            if let Some(u) = &self.usb {
                u.save(w)?;
            }
            Ok(())
        })
    }

    /// Load what [`Board::save`] wrote.
    pub fn load(&mut self, tag: &str, bytes: &[u8]) -> Result<()> {
        let usb = &mut self.usb;
        crate::wallet::state::load_board_section(tag, bytes, &mut self.machine, |r| {
            if r.bool()? != usb.is_some() {
                return Err(Error::State(
                    "the save state's board has another USB".into(),
                ));
            }
            if let Some(u) = usb.as_mut() {
                u.load(r)?;
            }
            Ok(())
        })?;
        self.seen = u64::MAX;
        self.refresh();
        Ok(())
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
        if let Some(u) = &self.usb {
            s += &u.describe();
        }
        s
    }
}
