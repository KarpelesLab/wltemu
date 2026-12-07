//! Foundation Passport, Founder's Edition (docs/wallets/passport.md):
//! rsemu's STM32H753VIT6 with the board wiring in
//! `machines/passport-founders.board`.
//!
//! The firmware derives from Coldcard's and is partly GPL: its source is never
//! read (CLAUDE.md). Everything here is the hardware repository's, the parts'
//! data sheets', or observed black-box from the published images.
//!
//! # Direct boot (lower fidelity)
//!
//! Foundation publishes the firmware (`v<version>-founders-passport.bin`,
//! [`crate::firmware::passport`]) but no bootloader image. So the image is
//! programmed where it is linked — its 2 KiB header at `0x08020000`, the
//! vector table at `0x08020800` — and the core comes out of reset with VTOR
//! there, as if a bootloader had checked the image and jumped to it. The
//! bootloader's 128 KiB at `0x08000000` stay erased. What a real boot does
//! and this does not: verify the signatures, show the bootloader's screens,
//! provision the secure element, and anything else the bootloader leaves for
//! the firmware (open question: docs/wallets/passport.md).

use alloc::boxed::Box;
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec;
use alloc::vec::Vec;

use rsemu::core::Captured;
use rsemu::core::clock::GlobalTime;
use rsemu::core::entropy::EntropyMeter;
use rsemu::cpu::arm::v7m::ArmV7m;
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
use crate::firmware::passport::{self as fw, PassportImage};
use crate::{Error, Result};

/// rsemu's MCU.
const MCU: &str = "stm32h753";
/// Our wiring.
const FRAGMENT: &str = include_str!("../../machines/passport-founders.board");
/// The flash array: 2 MiB from `0x08000000`.
const FLASH_BASE: u32 = 0x0800_0000;
const FLASH_SIZE: usize = 2 << 20;
/// The scene the camera looks at (the fragment's `scene`).
const CAMERA: &str = "camera";
/// The TRNGs: the MCU's RNG and the secure element.
const ENTROPY: &[&str] = &["rng", "se"];

/// The MCU file's UART ports (UART4 is the secure element's wire instead).
const UART_PORTS: &[&str] = &[
    "usart1", "usart2", "console", "uart5", "usart6", "uart7", "uart8", "lpuart1",
];
/// UART output kept for [`Passport::uart_log`], at most.
const LOG_KEEP: usize = 64 << 10;

/// What the board changes inside the MCU file.
const EDITS: &[Edit] = &[
    // Direct boot: the core starts from the firmware's vector table.
    Edit {
        find: "    vtor          = flash-base\n",
        replace: "    vtor          = 0x08020800\n",
        why: "direct boot into the firmware's vector table",
    },
    // The secure element's single wire on PA0: UART4's TX (AF8), in
    // half-duplex, as the host end of an SWI link (rsemu's `st.usart` swi
    // mode; the ATECC's data sheet DS40002249B §8 for the wire). The kernel
    // clock is D2's APB1 [?] at the rate the firmware sets it.
    Edit {
        find: "object uart4   \"st.usart\" { clock = uartclk, variant = \"u5\", port = \"uart4\" }",
        replace: "object uart4   \"st.usart\" { clock = pclk1, variant = \"u5\", swi = \"se\", timing = \"brr\", kernel-hz = 120000000 }",
        why: "the secure element's single-wire line on UART4",
    },
    // I2C1 (the camera's SCCB) and I2C2 (the keypad controller) carry
    // parts that sit on a transactional bus.
    Edit {
        find: "object i2c1 \"st.i2c-v2\" { clock = pclk1, link = \"wired\" }",
        replace: "object i2c1 \"st.i2c-v2\" { clock = pclk1, link = \"transactional\", bus = \"i2c1\" }",
        why: "the camera's SCCB on I2C1",
    },
    Edit {
        find: "object i2c2 \"st.i2c-v2\" { clock = pclk1, link = \"wired\" }",
        replace: "object i2c2 \"st.i2c-v2\" { clock = pclk1, link = \"transactional\", bus = \"i2c2\" }",
        why: "the keypad controller on I2C2",
    },
    // The NOR's select is a GPIO (PE11), so SPI4 drives real wires.
    Edit {
        find: "object spi4 \"stm32.spi-h7\" { clock = pclk2, link = \"transactional\", bus = spi4-bus, fifo = 8 }",
        replace: "object spi4 \"stm32.spi-h7\" { clock = pclk2, link = \"wired\", fifo = 8 }",
        why: "the SPI NOR on SPI4 with a GPIO chip select",
    },
];

pub(crate) fn open(model: &'static Model, image: Image, bytes: &[u8]) -> Result<Box<dyn Wallet>> {
    let Image::Passport(img) = image else {
        return Err(Error::WrongModel);
    };
    Ok(Box::new(Passport::build(model, &img, bytes)?))
}

/// [`crate::wallet::open`] for the Passport, keeping the concrete type (for
/// [`Passport::peek32`]).
pub fn open_board(bytes: &[u8]) -> Result<Passport> {
    let model = crate::catalog::model("passport-founders").ok_or(Error::UnknownModel)?;
    let Image::Passport(img) = crate::firmware::identify(bytes)? else {
        return Err(Error::WrongModel);
    };
    Passport::build(model, &img, bytes)
}

/// The save state's board section (`Wallet::save_board`).
const STATE_TAG: &str = "passport-founders/1";

fn rs(e: rsemu::Error) -> Error {
    Error::Emulator(alloc::format!("{e}"))
}

/// The flash a Founder's Edition starts from with `bytes` installed and
/// direct boot: the image at [`fw::BASE`], the rest erased.
pub fn flash_image(bytes: &[u8]) -> Result<Vec<u8>> {
    let mut flash = vec![0xFFu8; FLASH_SIZE];
    let at = (fw::BASE - FLASH_BASE) as usize;
    flash
        .get_mut(at..at + bytes.len())
        .ok_or(Error::BadImage("Passport image does not fit the flash"))?
        .copy_from_slice(bytes);
    Ok(flash)
}

/// A running Passport.
pub struct Passport {
    model: &'static Model,
    image: PassportImage,
    machine: Machine,
    cpu: Arc<ArmV7m>,
    panel: PanelScanout,
    surface: Surface,
    seen: u64,
    generation: u64,
    /// The two `keypad.matrix` ports (`keypad`, `keypad2`).
    keys: [Arc<Keys>; 2],
    scene: Arc<Scene>,
    uarts: Vec<(&'static str, Arc<CharPort>)>,
    log: Vec<u8>,
    meters: Vec<Option<Arc<EntropyMeter>>>,
}

impl core::fmt::Debug for Passport {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Passport")
            .field("version", &self.image.version)
            .field("generation", &self.generation)
            .finish_non_exhaustive()
    }
}

impl Passport {
    fn build(model: &'static Model, img: &PassportImage, bytes: &[u8]) -> Result<Passport> {
        let flash = flash_image(bytes)?;
        let entry = catalog::machine(MCU).ok_or(Error::Unimplemented(
            "rsemu was built without the STM32H753",
        ))?;
        let source = crate::board::compose_with(entry.source, EDITS, model.id, FRAGMENT)?;

        let cores: Arc<Captured<ArmV7m>> = Arc::new(Captured::new());
        let kept = Arc::clone(&cores);
        let registry = catalog::registry().map_err(rs)?;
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
        capture::install(&mut options).map_err(rs)?;
        let keys = [
            keys::open(&options.realize.hosts, DEFAULT_KEYPAD_PORT).map_err(rs)?,
            keys::open(&options.realize.hosts, "keypad2").map_err(rs)?,
        ];
        let scene = scene::open(&options.realize.hosts, CAMERA).map_err(rs)?;
        let mut uarts = Vec::new();
        for name in UART_PORTS {
            uarts.push((
                *name,
                ports::open(&options.realize.hosts, name).map_err(rs)?,
            ));
        }

        let machine = rsemu::machine::build(model.id, &source, &registry, &options).map_err(rs)?;
        let cpu = cores
            .last()
            .ok_or(Error::Unimplemented("the board has no Cortex-M core"))?;
        let panel = capture::take(&options.realize.hosts)
            .ok_or(Error::Unimplemented("the board has no panel"))?;
        let info = panel.info();
        let surface = Surface::new(PixelFormat::RGBA8888, info.width, info.height);
        let meters = ENTROPY
            .iter()
            .map(|path| machine.entropy_meter(path))
            .collect();
        let mut p = Passport {
            model,
            image: img.clone(),
            machine,
            cpu,
            panel,
            surface,
            seen: u64::MAX,
            generation: 0,
            keys,
            scene,
            uarts,
            log: Vec::new(),
            meters,
        };
        p.refresh();
        Ok(p)
    }

    fn refresh(&mut self) {
        let now = self.panel.frame_counter();
        if now != self.seen {
            self.seen = now;
            self.panel.capture(&mut self.surface);
            self.generation += 1;
        }
        for (name, port) in &self.uarts {
            let out = port.drain();
            if !out.is_empty() {
                self.log
                    .extend_from_slice(alloc::format!("[{name}] ").as_bytes());
                self.log.extend_from_slice(&out);
                if self.log.len() > LOG_KEEP {
                    let cut = self.log.len() - LOG_KEEP;
                    self.log.drain(..cut);
                }
            }
        }
    }

    /// What the firmware sent on any UART lately (the last few KiB), each
    /// burst tagged with its port. None is wired to anything on the board;
    /// this is the debug pads' view.
    pub fn uart_log(&self) -> &[u8] {
        &self.log
    }

    /// A debugger's read of a word of the MCU's address space.
    pub fn peek32(&self, addr: u32) -> Option<u32> {
        use rsemu::core::space::MemAttrs;
        use rsemu::core::value::Width;
        let mem = self.machine.space("mem")?;
        mem.read(u64::from(addr), Width::U32, MemAttrs::DEBUG)
            .ok()
            .map(|v| v as u32)
    }
}

impl Wallet for Passport {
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
        if let Some(Input::Keypad(labels)) = self.model.input.first()
            && let Some(name) = labels.get(usize::from(index))
        {
            // Each port knows only its own labels.
            for k in &self.keys {
                k.press(name, down);
            }
        }
    }

    fn camera(&mut self, image: Option<CameraImage>) -> Result<()> {
        self.scene.show(image.map(CameraImage::into_rsemu));
        Ok(())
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
        let (cfsr, hfsr, bfar) = self.cpu.with_sys(|sys| (sys.cfsr, sys.hfsr, sys.bfar));
        if cfsr | hfsr != 0 {
            s += &alloc::format!(" cfsr={cfsr:#010x} hfsr={hfsr:#010x} bfar={bfar:#010x}");
        }
        s += &alloc::format!(" fw={} boot=DIRECT (no bootloader)", self.image.version);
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
