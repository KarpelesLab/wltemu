//! Krux on Kendryte K210 boards (docs/wallets/krux.md).
//!
//! Krux (`selfcustody/krux`, MIT/Apache-2.0) is MicroPython on the K210: a
//! MaixPy build with the wallet frozen in. A board here is rsemu's `k210`
//! machine (both RV64 harts, the boot ROM, SPI3's 16 MiB NOR, the ST7789 on
//! SPI0, the DVP) composed with the board's wiring from
//! `machines/krux-<board>.board`.
//!
//! **Flash is the real one; boot is direct (lower fidelity).** The release's
//! `kboot.kfpkg` for the board is programmed into the NOR as `ktool` would
//! program it ([`crate::firmware::krux::flash`]): Kboot at address 0, its
//! configuration, MaixPy at `0x80000`. On the device the K210 boot ROM loads
//! Kboot, which starts MaixPy. Here that chain cannot run yet
//! ([rsemu#166](https://github.com/KarpelesLab/rsemu/issues/166): Kboot
//! calls the mask ROM's `printf`, expects both harts released at once, and
//! reads its second stage through SPI3's XIP window, none of which rsemu's
//! behavioural ROM and SPI3 have). So, as a stop-gap, the boot ROM model
//! loads the MaixPy application itself (its `firmware` slot), as Kboot would
//! have, and MaixPy finds the NOR as `ktool` left it. Kboot's own screen (it
//! shows none unless a key is held) and its checks are skipped.
//!
//! Boards: the M5StickV (`krux-m5stickv`). The Maix Amigo and the others
//! need their panels (ILI9486-class on the Amigo [?]) and touch.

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
use rsemu::dev::keypad::{DEFAULT_KEYPAD_PORT, Keys, keys};
use rsemu::host::chardev::{CharPort, ports};
use rsemu::host::display::panel::{PanelScanout, capture};
use rsemu::host::display::{PixelFormat, Scanout, Surface};
use rsemu::machine::{BuildOptions, Machine, catalog};

use super::{CameraImage, EntropyCount, Frame, InputEvent, Wallet};
use crate::board::Edit;
use crate::catalog::{Input, Model};
use crate::firmware::Image;
use crate::firmware::krux::{self as fw, KruxImage};
use crate::{Error, Result};

/// rsemu's K210 machine.
const MCU: &str = "k210";
/// The NOR on SPI3.
const FLASH_SIZE: usize = 16 << 20;
/// The scene the board's camera looks at (the fragment's `scene`).
const CAMERA: &str = "camera";
/// The AXP192's power key (the fragment's `key`).
const PEK: &str = "pek";
/// Console output kept for [`Wallet::diag`], at most.
const CONSOLE_KEEP: usize = 4096;

/// One K210 board.
struct BoardSpec {
    /// The release zip's directory suffix (`maixpy_<dir>`).
    dir: &'static str,
    /// Our wiring.
    fragment: &'static str,
    /// Changes inside the MCU file.
    edits: &'static [Edit],
    /// Parameters of the MCU file.
    params: &'static [(&'static str, &'static str)],
}

const M5STICKV: BoardSpec = BoardSpec {
    dir: "m5stickv",
    fragment: include_str!("../../machines/krux-m5stickv.board"),
    // The M5StickV routes the panel's D/CX and RESX to IO20 and IO21
    // (MaixPy's `py_lcd.c`, M5Stick case), not the Maix Dock's IO38/IO37.
    edits: &[
        Edit {
            find: "wire fpioa.io38 -> lcd.dc",
            replace: "wire fpioa.io20 -> lcd.dc",
            why: "the M5StickV's panel D/CX pad",
        },
        Edit {
            find: "wire fpioa.io37 -> lcd.res",
            replace: "wire fpioa.io21 -> lcd.res",
            why: "the M5StickV's panel RESX pad",
        },
    ],
    // 135 x 240 glass in the ST7789's 240 x 320 RAM at column 52, row 40
    // (the machine file's own note; MaixPy's M5Stick offsets).
    params: &[
        ("lcd-width", "135"),
        ("lcd-height", "240"),
        ("lcd-col", "52"),
        ("lcd-row", "40"),
    ],
};

fn spec(model: &Model) -> Result<&'static BoardSpec> {
    match model.internal {
        "m5stickv" => Ok(&M5STICKV),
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

fn rs(e: rsemu::Error) -> Error {
    Error::Emulator(alloc::format!("{e}"))
}

/// A running Krux board.
pub struct Krux {
    model: &'static Model,
    machine: Machine,
    harts: Vec<Arc<Hart>>,
    panel: PanelScanout,
    surface: Surface,
    seen: u64,
    generation: u64,
    keys: Arc<Keys>,
    pek: Arc<Pmic>,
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

        let entry = catalog::machine(MCU)
            .ok_or(Error::Unimplemented("rsemu was built without the K210"))?;
        let source =
            crate::board::compose_with(entry.source, board.edits, model.id, board.fragment)?;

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
            .with_bindings(bindings);
        // rsemu 0.0.28's k210 description includes the `k210-soc` base it
        // extends, so the composed text declares two machines: build ours.
        options.resolve.machine = Some(String::from(model.id));
        for (k, v) in board.params {
            options
                .resolve
                .params
                .push((String::from(*k), String::from(*v)));
        }
        options.realize.media.insert("flash", flash);
        // STOP-GAP (direct boot, see the module docs): the boot ROM model
        // loads MaixPy itself instead of Kboot from the NOR.
        options
            .realize
            .media
            .insert("firmware", fw::application(&pkg)?);
        capture::install(&mut options).map_err(rs)?;
        let keys = keys::open(&options.realize.hosts, DEFAULT_KEYPAD_PORT).map_err(rs)?;
        let pek = pek::open(&options.realize.hosts, PEK).map_err(rs)?;
        let scene = scene::open(&options.realize.hosts, CAMERA).map_err(rs)?;
        let console = ports::open(&options.realize.hosts, "console").map_err(rs)?;

        let machine = rsemu::machine::build(model.id, &source, &registry, &options).map_err(rs)?;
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
            machine,
            harts,
            panel,
            surface,
            seen: u64::MAX,
            generation: 0,
            keys,
            pek,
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
        let InputEvent::Button { index, down } = ev else {
            return;
        };
        let labels = match self.model.input.first() {
            Some(Input::Buttons(l)) => *l,
            _ => return,
        };
        match labels.get(usize::from(index)).copied() {
            // The AXP192's power key.
            Some("power") => self.pek.set_key(down),
            Some(name) => {
                self.keys.press(name, down);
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
}
