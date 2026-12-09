//! The board builder the Specter DIY and BitBox02 boards share: an rsemu MCU
//! machine composed with our wiring (`crate::board`), its Cortex-M core kept
//! for diagnostics, the panel captured into an RGBA surface, the touch port,
//! the QR scanner's code port and the USB host. The shape follows the Trezor
//! boards' (`wallet::trezor::board`), which are behind another feature.

use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;

use rsemu::core::Captured;
use rsemu::core::clock::GlobalTime;
use rsemu::core::entropy::EntropyMeter;
use rsemu::cpu::arm::v7m::ArmV7m;
use rsemu::dev::ft6x06::{Panel, touch};
use rsemu::dev::gm65::{Scanner, codes};
#[cfg(any(feature = "specter", feature = "bitbox"))]
use rsemu::dev::medium::{self, MediaPort};
#[cfg(feature = "bitbox")]
use rsemu::dev::samd51::adc::{Electrodes, ptc};
#[cfg(any(feature = "specter", feature = "bitbox"))]
use rsemu::dev::sd::slots::{self, Slot};
use rsemu::host::display::panel::{PanelScanout, capture};
use rsemu::host::display::{PixelFormat, Scanout, Surface};
use rsemu::machine::{BuildOptions, Machine, catalog};

use rsemu::bus::usb::host::{ControlTransfer, Progress, get_descriptor};
use rsemu::bus::usb::{DeviceAddress, SetupPacket, UsbBus};

use crate::board::Edit;
use crate::wallet::usb::{FRAME_NS, UsbHost};
use crate::wallet::{EntropyCount, Frame};
use crate::{Error, Result};

/// The bay of rsemu's `sd.card` socket.
#[cfg(any(feature = "specter", feature = "bitbox"))]
const SD_BAY: &str = "card";

/// USB CDC data class (USB CDC 1.2 §4.5).
const CDC_DATA: u8 = 0x0a;
/// The address the shared host gives the device (`wallet::usb`).
const USB_ADDRESS: DeviceAddress = DeviceAddress(1);

/// What a PC's serial driver does when a program opens a CDC ACM port: the
/// host asserts DTR and RTS with `SET_CONTROL_LINE_STATE` (USB PSTN 1.2
/// §6.3.12: `bmRequestType` 21h, `bRequest` 22h, `wValue` bit 0 DTR, bit 1
/// RTS, `wIndex` the communication interface). A device that sends only to
/// an open port (MicroPython's VCP with CTS flow control, which Specter's
/// firmware asks for) answers nothing until then. Done once per
/// enumeration, after the shared host has configured the device: the
/// configuration descriptor read again for the interface number, then the
/// request.
#[derive(Debug, Default)]
struct LineState {
    /// 0: waiting for the device to be configured; 1: reading the
    /// configuration; 2: setting the line state; 3: done; 4: refused.
    phase: u8,
    xfer: Option<ControlTransfer>,
}

impl LineState {
    fn frame(&mut self, bus: &UsbBus, configured: bool) {
        if !configured {
            *self = LineState::default();
            return;
        }
        if self.phase == 0 {
            self.phase = 1;
            self.xfer = Some(ControlTransfer::device_to_host(get_descriptor(2, 0, 255)));
        }
        let Some(x) = self.xfer.as_mut() else {
            return;
        };
        let mut progress = Progress::Nak;
        for _ in 0..16 {
            progress = x.step(bus, USB_ADDRESS, 64);
            if progress != Progress::Moved {
                break;
            }
        }
        match progress {
            Progress::Done if self.phase == 1 => {
                let cfg = x.take_data();
                // The communication interface: the first of class 02h.
                let iface = descriptors(&cfg)
                    .find(|d| d.len() >= 6 && d[1] == 4 && d[5] == 0x02)
                    .map(|d| d[2]);
                self.xfer = iface.map(|i| {
                    ControlTransfer::host_to_device(
                        SetupPacket {
                            request_type: 0x21,
                            request: 0x22,
                            value: 0x0003,
                            index: u16::from(i),
                            length: 0,
                        },
                        &[],
                    )
                });
                self.phase = if iface.is_some() { 2 } else { 4 };
            }
            Progress::Done => {
                self.xfer = None;
                self.phase = 3;
            }
            Progress::Failed(_) => {
                self.xfer = None;
                self.phase = 4;
            }
            _ => {}
        }
    }
}

/// The descriptors of a configuration descriptor set, each with its
/// length and type bytes.
fn descriptors(cfg: &[u8]) -> impl Iterator<Item = &[u8]> {
    let mut at = 0;
    core::iter::from_fn(move || {
        let len = usize::from(*cfg.get(at)?);
        if len < 2 || at + len > cfg.len() {
            return None;
        }
        let d = &cfg[at..at + len];
        at += len;
        Some(d)
    })
}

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
    /// Media the machine file names, with their bytes.
    pub media: Vec<(&'a str, Vec<u8>)>,
    /// Device paths of the TRNGs, in `entropy_sources` order.
    pub entropy: &'a [&'a str],
    /// The FT6x06 touch port, if any.
    pub touch: Option<&'a str>,
    /// The GM65 code port, if any.
    pub scanner: Option<&'a str>,
    /// The SAMD51 PTC's touch port (ADC0's `ptc`), if any.
    pub ptc: Option<&'a str>,
    /// The USB bus, and the interface class the host talks to on it.
    pub usb: Option<(&'a str, Option<u8>)>,
    /// The microSD socket's slot name (the MCU file's `sd-slot`), if the
    /// board has one for the host to put cards in.
    pub sd_slot: Option<&'a str>,
    /// Board-specific device classes to add to the build.
    pub install: Option<Install>,
    /// The machine has a panel to capture (a board still being brought up
    /// may not know its display yet).
    pub panel: bool,
    /// Which engine the board's Cortex-M cores run on ([`crate::wallet::Engine`]).
    pub engine: crate::wallet::Engine,
}

/// Adds device classes to a build.
pub(crate) type Install = fn(
    &mut rsemu::core::Registry,
    &mut rsemu::machine::validate::ClassTable,
    &mut rsemu::machine::Bindings,
) -> rsemu::Result<()>;

/// A built board.
pub(crate) struct Board {
    pub machine: Machine,
    pub cpu: Arc<ArmV7m>,
    panel: Option<PanelScanout>,
    surface: Surface,
    seen: u64,
    generation: u64,
    meters: Vec<Option<Arc<EntropyMeter>>>,
    touch: Option<Arc<Panel>>,
    scanner: Option<Arc<Scanner>>,
    #[cfg(feature = "bitbox")]
    ptc: Option<Arc<Electrodes>>,
    usb: Option<UsbHost>,
    /// The USB bus, and the serial port's line state when the host talks to
    /// a CDC data interface.
    cdc: Option<(Arc<UsbBus>, LineState)>,
    /// The microSD socket (what rsemu's `sd.card` holds), and its door.
    #[cfg(any(feature = "specter", feature = "bitbox"))]
    sd: Option<(Arc<Slot>, MediaPort)>,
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

        let engine = spec.engine;
        let cores: Arc<Captured<ArmV7m>> = Arc::new(Captured::new());
        let kept = Arc::clone(&cores);
        let mut registry = catalog::registry().map_err(rs)?;
        let mut bindings = catalog::bindings().map_err(rs)?;
        let mut classes = catalog::classes();
        if let Some(install) = spec.install {
            install(&mut registry, &mut classes, &mut bindings).map_err(rs)?;
        }
        bindings.replace("cpu.arm.v7m", move |props| {
            let cpu = Arc::new(crate::board::cortex_m(props, engine)?);
            kept.push(&cpu);
            Ok(cpu)
        });
        let mut options = BuildOptions::new()
            .with_classes(classes)
            .with_bindings(bindings)
            .with_includes(rsemu::machine::catalog::includes());
        for (name, bytes) in spec.media {
            options.realize.media.insert(name, bytes);
        }
        capture::install(&mut options).map_err(rs)?;
        let mut cdc = None;
        let usb = match spec.usb {
            Some((name, class)) => {
                let bus =
                    rsemu::bus::usb::buses::open(&options.realize.hosts, name, 1).map_err(rs)?;
                if class == Some(CDC_DATA) {
                    cdc = Some((Arc::clone(&bus), LineState::default()));
                }
                Some(match class {
                    Some(c) => UsbHost::with_class(bus, c),
                    None => UsbHost::new(bus),
                })
            }
            None => None,
        };
        let touch = match spec.touch {
            Some(port) => Some(touch::open(&options.realize.hosts, port).map_err(rs)?),
            None => None,
        };
        let scanner = match spec.scanner {
            Some(port) => Some(codes::open(&options.realize.hosts, port).map_err(rs)?),
            None => None,
        };
        #[cfg(not(feature = "bitbox"))]
        if spec.ptc.is_some() {
            return Err(Error::Unimplemented("a SAMD51 PTC (the bitbox feature)"));
        }
        #[cfg(feature = "bitbox")]
        let ptc = match spec.ptc {
            Some(port) => Some(ptc::open(&options.realize.hosts, port).map_err(rs)?),
            None => None,
        };
        #[cfg(not(any(feature = "specter", feature = "bitbox")))]
        if spec.sd_slot.is_some() {
            return Err(Error::Unimplemented(
                "a microSD socket (the specter or bitbox feature)",
            ));
        }
        #[cfg(any(feature = "specter", feature = "bitbox"))]
        let sd_slot = match spec.sd_slot {
            Some(name) => Some(slots::open(&options.realize.hosts, name).map_err(rs)?),
            None => None,
        };

        let machine = rsemu::machine::build(spec.name, &source, &registry, &options).map_err(rs)?;
        let cpu = cores
            .last()
            .ok_or(Error::Unimplemented("the board has no Cortex-M core"))?;
        let panel = capture::take(&options.realize.hosts);
        if spec.panel && panel.is_none() {
            return Err(Error::Unimplemented("the board has no panel"));
        }
        let (w, h) = panel
            .as_ref()
            .map_or((1, 1), |p| (p.info().width, p.info().height));
        let surface = Surface::new(PixelFormat::RGBA8888, w, h);
        // The socket is built holding a blank card of the board's capacity
        // (`size` in the fragment), so that later insertions have a card of
        // that size to load into (rsemu's door copies an image into the card
        // it has). Take it out before the first instruction: a board starts
        // with an empty socket.
        #[cfg(any(feature = "specter", feature = "bitbox"))]
        let sd = match sd_slot {
            Some(slot) => match medium::attached(&machine)
                .into_iter()
                .map(|a| a.port)
                .find(|p| p.bay(SD_BAY).is_some())
            {
                Some(door) => {
                    door.eject(SD_BAY).map_err(rs)?;
                    Some((slot, door))
                }
                None => None,
            },
            None => None,
        };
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
            scanner,
            #[cfg(feature = "bitbox")]
            ptc,
            usb,
            cdc,
            #[cfg(any(feature = "specter", feature = "bitbox"))]
            sd,
        };
        b.refresh();
        Ok(b)
    }

    fn refresh(&mut self) {
        let Some(panel) = &self.panel else {
            return;
        };
        let now = panel.frame_counter();
        if now != self.seen {
            self.seen = now;
            panel.capture(&mut self.surface);
            self.generation += 1;
        }
    }

    pub fn run_for(&mut self, ns: u64) -> Result<()> {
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
                if let Some((bus, line)) = self.cdc.as_mut() {
                    line.frame(bus, u.ready());
                }
            }
            left -= step;
        }
        self.refresh();
        r
    }

    pub fn usb_take(&mut self) -> alloc::boxed::Box<[u8]> {
        self.usb.as_mut().map_or_else(
            || alloc::boxed::Box::from([]),
            |u| core::mem::take(&mut u.received).into_boxed_slice(),
        )
    }

    pub fn usb_configuration(&self) -> Vec<u8> {
        self.usb
            .as_ref()
            .map_or_else(Vec::new, |u| u.configuration().to_vec())
    }

    pub fn usb_ready(&self) -> bool {
        self.usb.as_ref().is_some_and(UsbHost::ready)
    }

    /// The `Debug` text of the device at `path` (a board model's own
    /// diagnostics), if there is one.
    #[cfg(feature = "bitbox")]
    pub fn device_debug(&self, path: &str) -> Option<String> {
        self.machine
            .device(path)
            .map(|d| alloc::format!("{:?}", d.device()))
    }

    /// Move packets on interface `n`'s endpoints (`Wallet::usb_select_interface`).
    #[cfg(feature = "bitbox")]
    pub fn usb_select_interface(&mut self, n: u8) -> Result<()> {
        let Some(u) = self.usb.as_mut().filter(|u| u.ready()) else {
            return Err(Error::Emulator(
                "the USB device is not configured yet".into(),
            ));
        };
        if u.select_interface(n) {
            Ok(())
        } else {
            Err(Error::Emulator(alloc::format!(
                "the configuration has no interface {n} with an IN and an OUT endpoint"
            )))
        }
    }

    pub fn usb_send(&mut self, data: &[u8]) {
        if let Some(u) = self.usb.as_mut() {
            for chunk in data.chunks(64) {
                u.outgoing.push(chunk.to_vec());
            }
        }
    }

    /// The board's save-state section (`wallet::state`): the machine (the
    /// touch panel's contacts and the scanner's queued codes are device
    /// state in it) and the USB host. `tag` names the board's layout.
    pub fn save(&self, tag: &str) -> Result<Vec<u8>> {
        crate::wallet::state::board_section(tag, &self.machine, |w| {
            w.bool(self.usb.is_some());
            if let Some(u) = &self.usb {
                u.save(w)?;
            }
            if let Some((_, line)) = &self.cdc {
                if line.xfer.is_some() {
                    return Err(Error::State(
                        "the USB host is opening the serial port; a state can be saved a few milliseconds on".into(),
                    ));
                }
                w.u8(line.phase);
            }
            Ok(())
        })
    }

    /// Load what [`Board::save`] wrote.
    pub fn load(&mut self, tag: &str, bytes: &[u8]) -> Result<()> {
        let usb = &mut self.usb;
        let cdc = &mut self.cdc;
        crate::wallet::state::load_board_section(tag, bytes, &mut self.machine, |r| {
            if r.bool()? != usb.is_some() {
                return Err(Error::State(
                    "the save state's board has another USB".into(),
                ));
            }
            if let Some(u) = usb.as_mut() {
                u.load(r)?;
            }
            if let Some((_, line)) = cdc.as_mut() {
                *line = LineState {
                    phase: r.u8()?,
                    xfer: None,
                };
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

    pub fn touch(&self, x: u16, y: u16, down: bool) {
        if let Some(p) = &self.touch {
            p.set(0, down, x, y);
        }
    }

    /// Put `femtofarads` of finger on the PTC's Y line `line` (0 lifts it).
    #[cfg(feature = "bitbox")]
    pub fn ptc_set(&self, line: usize, femtofarads: u32) {
        if let Some(p) = &self.ptc {
            p.set(line, femtofarads);
        }
    }

    /// A power-on reset: registers to their reset values, RAM lost, the
    /// non-volatile state (the flash array and its option bytes, the QSPI
    /// NOR, a card) kept.
    pub fn power_cycle(&mut self) {
        self.machine.reset(rsemu::core::device::ResetKind::Cold);
        self.refresh();
    }
}

#[cfg(any(feature = "specter", feature = "bitbox"))]
impl Board {
    /// Card slots: one with a microSD socket.
    pub fn card_slots(&self) -> usize {
        usize::from(self.sd.is_some())
    }

    fn door(&self, slot: usize) -> Result<&MediaPort> {
        match (&self.sd, slot) {
            (Some((_, door)), 0) => Ok(door),
            _ => Err(Error::Unimplemented("no such card slot on this board")),
        }
    }

    /// Push a card holding `image` in: rsemu's door copies the image into
    /// the socket's card and powers it up, and the socket's detect switch
    /// says so.
    pub fn insert_card(&mut self, slot: usize, image: &[u8]) -> Result<()> {
        let door = self.door(slot)?;
        door.insert(SD_BAY, crate::wallet::card_medium(image)?, false)
            .map_err(rs)
    }

    /// The card's bytes as they stand.
    pub fn card(&self, slot: usize) -> Option<Vec<u8>> {
        match (&self.sd, slot) {
            (Some((s, _)), 0) => s.card().map(|c| c.contents()),
            _ => None,
        }
    }

    /// Take the card out.
    pub fn eject_card(&mut self, slot: usize) -> Result<Vec<u8>> {
        let door = self.door(slot)?.clone();
        let bytes = self
            .card(slot)
            .ok_or_else(|| Error::Emulator("the card slot is empty".into()))?;
        door.eject(SD_BAY).map_err(rs)?;
        Ok(bytes)
    }
}

impl Board {
    /// Hold a code in front of the scanner's camera.
    pub fn show_code(&self, code: &[u8]) -> bool {
        self.scanner.as_ref().map(|s| s.show(code)).is_some()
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
        if let Some(sc) = &self.scanner {
            s += &alloc::format!(" qr-waiting={} qr-reads={}", sc.waiting(), sc.reads());
        }
        if let Some(u) = &self.usb {
            s += &u.describe();
        }
        if let Some((_, line)) = &self.cdc {
            s += match line.phase {
                3 => " cdc=open",
                4 => " cdc=refused",
                _ => "",
            };
        }
        s += &crate::board::jit_diag(&self.cpu);
        s
    }
}
