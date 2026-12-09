//! Krux on Kendryte K210 boards (docs/wallets/krux.md).
//!
//! Krux (`selfcustody/krux`, MIT/Apache-2.0) is MicroPython on the K210: a
//! MaixPy build with the wallet frozen in. A board here is rsemu's machine
//! for it (`m5stickv`: the K210's `k210-soc` base, both RV64 harts, the boot
//! ROM, SPI3's 16 MiB NOR, plus the board's panel, PMU, camera and buttons
//! from its schematic). wltemu adds nothing to the wiring.
//!
//! **The real boot chain.** The release's `kboot.kfpkg` for the board is
//! programmed into the NOR as `ktool` would program it
//! ([`crate::firmware::krux::flash`]): Kboot at address 0, its
//! configuration, MaixPy at `0x80000`. rsemu's boot ROM checks and loads
//! Kboot from the NOR, and Kboot reads its configuration and starts MaixPy,
//! as on the device.
//!
//! Boards: the M5StickV (`krux-m5stickv`) and the Sipeed Maix Amigo
//! (`krux-amigo`: rsemu's `maix-amigo`, the ILI9486 on SPI0's 8-bit MCU
//! bus, the FT6x36 touch panel, three buttons).

use alloc::boxed::Box;
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;

use rsemu::core::Captured;
use rsemu::core::clock::GlobalTime;
use rsemu::core::entropy::EntropyMeter;
use rsemu::cpu::riscv::Hart;
use rsemu::dev::axp192::{Pmic, pek};
use rsemu::dev::camera::scene::{self, Scene};
use rsemu::dev::ft6x06::{Panel, touch};
use rsemu::dev::keypad::{DEFAULT_KEYPAD_PORT, Keys, keys};
use rsemu::host::chardev::{CharPort, ports};
use rsemu::host::display::panel::{PanelScanout, capture};
use rsemu::host::display::{PixelFormat, Scanout, Surface};
use rsemu::machine::{BuildOptions, Machine, catalog};

use super::{CameraImage, EntropyCount, Frame, InputEvent, Wallet};
use crate::catalog::{Input, Model};
use crate::firmware::Image;
use crate::firmware::krux::{self as fw, KruxImage};
use crate::{Error, Result};

/// The NOR on SPI3.
const FLASH_SIZE: usize = 16 << 20;
/// The scene the board's camera looks at (rsemu's `camera.sensor` default).
const CAMERA: &str = "camera";
/// The AXP192's power key (rsemu's `xpowers.axp192` default port).
const PEK: &str = "pek";
/// Console output kept for [`Wallet::diag`], at most.
const CONSOLE_KEEP: usize = 4096;

/// One K210 board.
struct BoardSpec {
    /// The release zip's directory suffix (`maixpy_<dir>`).
    dir: &'static str,
    /// rsemu's machine for the board: it carries the whole board (panel,
    /// PMU, camera, buttons), from the board's schematic.
    machine: &'static str,
    /// The catalog's button labels and the names rsemu's keypad gives them.
    keys: &'static [(&'static str, &'static str)],
    /// The FT6x06-class touch panel's host port, on a board that has one.
    touch: Option<&'static str>,
}

/// rsemu's `m5stickv`: M5Stack's schematic (`k210_CAMv2.pdf`) for every pad,
/// the OV7740 on I2C2 answering 0x7742, the AXP192's PEK on the host port
/// `pek`. Buttons A (front, IO36) and B (side, IO37).
const M5STICKV: BoardSpec = BoardSpec {
    dir: "m5stickv",
    machine: "m5stickv",
    keys: &[("a", "A"), ("b", "B")],
    touch: None,
};

/// rsemu's `maix-amigo`: the ILI9486 (320 x 480, portrait as Krux draws it)
/// on SPI0's 8-bit MCU bus, the AXP173 and the FT6x36 on I2C0, the OV7740,
/// buttons A (enter, IO16), B (next, IO20) and C (back, IO23). Krux's
/// `maixpy_amigo` board files for the pads; Sipeed's schematic was not to
/// hand (rsemu's machine file marks what is the firmware's word).
const AMIGO: BoardSpec = BoardSpec {
    dir: "amigo",
    machine: "maix-amigo",
    keys: &[("a", "A"), ("b", "B"), ("c", "C")],
    touch: Some(rsemu::dev::ft6x06::DEFAULT_TOUCH_PORT),
};

fn spec(model: &Model) -> Result<&'static BoardSpec> {
    match model.internal {
        "m5stickv" => Ok(&M5STICKV),
        "amigo" => Ok(&AMIGO),
        _ => Err(Error::Unimplemented("this Krux board")),
    }
}

pub(crate) fn open(model: &'static Model, image: Image, bytes: &[u8]) -> Result<Box<dyn Wallet>> {
    let Image::Krux(img) = image else {
        return Err(Error::WrongModel);
    };
    Ok(Box::new(Krux::build(model, &img, bytes)?))
}

/// [`crate::wallet::open`] for a Krux board, keeping the concrete type (for
/// [`Krux::console`]).
pub fn open_board(id: &str, bytes: &[u8]) -> Result<Krux> {
    let model = crate::catalog::model(id).ok_or(Error::UnknownModel)?;
    let Image::Krux(img) = crate::firmware::identify(bytes)? else {
        return Err(Error::WrongModel);
    };
    Krux::build(model, &img, bytes)
}

/// The save state's board section (`Wallet::save_board`).
const STATE_TAG: &str = "krux/1";

fn rs(e: rsemu::Error) -> Error {
    Error::Emulator(alloc::format!("{e}"))
}

/// A running Krux board.
pub struct Krux {
    model: &'static Model,
    board: &'static BoardSpec,
    machine: Machine,
    harts: Vec<Arc<Hart>>,
    panel: PanelScanout,
    surface: Surface,
    seen: u64,
    generation: u64,
    keys: Arc<Keys>,
    pek: Arc<Pmic>,
    touch: Option<Arc<Panel>>,
    scene: Arc<Scene>,
    console: Arc<CharPort>,
    log: Vec<u8>,
    meters: Vec<Option<Arc<EntropyMeter>>>,
}

impl core::fmt::Debug for Krux {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Krux")
            .field("model", &self.model.id)
            .field("generation", &self.generation)
            .finish_non_exhaustive()
    }
}

impl Krux {
    fn build(model: &'static Model, img: &KruxImage, bytes: &[u8]) -> Result<Krux> {
        let board = spec(model)?;
        let pkg = fw::kfpkg(img, bytes, board.dir)?;
        let flash = fw::flash(&pkg, FLASH_SIZE)?;

        let entry = catalog::machine(board.machine).ok_or(Error::Unimplemented(
            "rsemu was built without the K210 boards",
        ))?;

        let cores: Arc<Captured<Hart>> = Arc::new(Captured::new());
        let kept = Arc::clone(&cores);
        let registry = catalog::registry().map_err(rs)?;
        let mut bindings = catalog::bindings().map_err(rs)?;
        bindings.replace("cpu.riscv", move |props| {
            let hart = Arc::new(Hart::from_props(props)?);
            kept.push(&hart);
            Ok(hart)
        });
        let mut options = BuildOptions::new()
            .with_classes(catalog::classes())
            .with_bindings(bindings)
            .with_includes(rsemu::machine::catalog::includes());
        // The description includes the `k210-soc` base it extends, so the
        // text declares two machines: build the board.
        options.resolve.machine = Some(String::from(board.machine));
        // The whole NOR as the flasher leaves it: the boot ROM model checks
        // and loads Kboot from address 0, and Kboot starts MaixPy.
        options.realize.media.insert("flash", flash);
        // The ROM's `firmware` slot (an application loaded directly) bound
        // empty: "empty, the flash is read" (rsemu's `k210.boot`). Left unbound
        // the build fails (rsemu#191).
        options.realize.media.insert("firmware", Vec::new());
        capture::install(&mut options).map_err(rs)?;
        let keys = keys::open(&options.realize.hosts, DEFAULT_KEYPAD_PORT).map_err(rs)?;
        let pek = pek::open(&options.realize.hosts, PEK).map_err(rs)?;
        let scene = scene::open(&options.realize.hosts, CAMERA).map_err(rs)?;
        let touch = match board.touch {
            Some(port) => Some(touch::open(&options.realize.hosts, port).map_err(rs)?),
            None => None,
        };
        let console = ports::open(&options.realize.hosts, "console").map_err(rs)?;

        let machine =
            rsemu::machine::build(model.id, entry.source, &registry, &options).map_err(rs)?;
        let harts = cores.all();
        let panel = capture::take(&options.realize.hosts)
            .ok_or(Error::Unimplemented("the board has no panel"))?;
        let info = panel.info();
        let surface = Surface::new(PixelFormat::RGBA8888, info.width, info.height);
        // The K210 has no TRNG block the firmware reads; MaixPy's `os.urandom`
        // is a software generator [?]. Nothing to meter yet.
        let meters = model.entropy_sources().map(|_| None).collect();
        let mut k = Krux {
            model,
            board,
            machine,
            harts,
            panel,
            surface,
            seen: u64::MAX,
            generation: 0,
            keys,
            pek,
            touch,
            scene,
            console,
            log: Vec::new(),
            meters,
        };
        k.refresh();
        Ok(k)
    }

    fn refresh(&mut self) {
        let now = self.panel.frame_counter();
        if now != self.seen {
            self.seen = now;
            self.panel.capture(&mut self.surface);
            self.generation += 1;
        }
        let out = self.console.drain();
        if !out.is_empty() {
            self.log.extend_from_slice(&out);
            if self.log.len() > CONSOLE_KEEP {
                let cut = self.log.len() - CONSOLE_KEEP;
                self.log.drain(..cut);
            }
        }
    }

    /// A debugger's read of a 32-bit word of the K210's address space (no
    /// side effects on a peripheral that models them). `None` where nothing
    /// answers.
    pub fn peek32(&self, addr: u64) -> Option<u32> {
        use rsemu::core::space::MemAttrs;
        use rsemu::core::value::Width;
        let mem = self.machine.space("mem")?;
        mem.read(addr, Width::U32, MemAttrs::DEBUG)
            .ok()
            .map(|v| v as u32)
    }

    /// Everything the firmware printed on its console (UARTHS) lately, the
    /// last few KiB of it.
    pub fn console(&self) -> &[u8] {
        &self.log
    }
}

impl Wallet for Krux {
    fn model(&self) -> &'static Model {
        self.model
    }

    fn run_for(&mut self, ns: u64) -> Result<()> {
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
        let (index, down) = match ev {
            InputEvent::Button { index, down } => (index, down),
            // In the display's frame; the panel's own axes are the machine
            // file's (on the Amigo, X from the glass's left edge, as the
            // picture runs: rsemu 0.0.30).
            InputEvent::Touch { x, y, down } => {
                if let Some(p) = &self.touch {
                    p.set(0, down, x, y);
                }
                return;
            }
            InputEvent::Key { .. } => return,
        };
        let labels = match self.model.input.first() {
            Some(Input::Buttons(l)) => *l,
            _ => return,
        };
        match labels.get(usize::from(index)).copied() {
            // The AXP192's power key.
            Some("power") => self.pek.set_key(down),
            Some(name) => {
                if let Some((_, key)) = self.board.keys.iter().find(|(l, _)| *l == name) {
                    self.keys.press(key, down);
                }
            }
            None => {}
        }
    }

    fn camera(&mut self, image: Option<CameraImage>) -> Result<()> {
        self.scene.show(image.map(CameraImage::into_rsemu));
        Ok(())
    }

    fn diag(&self) -> String {
        let mut s = String::new();
        for (i, h) in self.harts.iter().enumerate() {
            let c = h.csrs();
            s += &alloc::format!(
                "hart{i} pc={:#x} ra={:#x} mcause={:#x} mepc={:#x} mtval={:#x} ",
                h.pc(),
                h.x(1),
                c.mcause,
                c.mepc,
                c.mtval
            );
        }
        let tail = self.log.rsplit(|&b| b == b'\n').find(|l| !l.is_empty());
        if let Some(line) = tail {
            s += &alloc::format!("console: {:?}", String::from_utf8_lossy(line));
        }
        s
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

    fn usb_take(&mut self) -> Box<[u8]> {
        Box::from([])
    }

    fn usb_send(&mut self, _data: &[u8]) {}

    /// The machine: every device (the core, RAM, the flash with what the
    /// firmware wrote, the panel, the camera, the keys). The console log is
    /// what the front end has seen, not state.
    fn save_board(&self) -> Result<Vec<u8>> {
        crate::wallet::state::board_section(STATE_TAG, &self.machine, |_| Ok(()))
    }

    fn load_board(&mut self, bytes: &[u8]) -> Result<()> {
        crate::wallet::state::load_board_section(STATE_TAG, bytes, &mut self.machine, |_| Ok(()))?;
        self.seen = u64::MAX;
        self.refresh();
        Ok(())
    }
}
