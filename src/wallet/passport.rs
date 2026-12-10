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
//! bootloader's 128 KiB at `0x08000000` stay erased but for the secrets page
//! a bootloader leaves at their end, and the secure element comes up
//! configured and locked, as a bootloader leaves it on first boot: both
//! minted here ([`provision`], a declared stand-in). What a real boot does
//! and this does not: verify the signatures, show the bootloader's screens,
//! and anything else the bootloader leaves for the firmware (open question:
//! docs/wallets/passport.md).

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
use rsemu::dev::medium::{self, MediaPort};
use rsemu::dev::sd::slots::{self, Slot};
use rsemu::host::chardev::{CharPort, ports};
use rsemu::host::display::panel::{PanelScanout, capture};
use rsemu::host::display::{PixelFormat, Scanout, Surface};
use rsemu::machine::{BuildOptions, Machine, catalog};

use super::{CameraImage, Engine, EntropyCount, Frame, InputEvent, Wallet};
use crate::board::Edit;
use crate::catalog::{Input, Model};
use crate::firmware::Image;
use crate::firmware::passport::{self as fw, PassportImage};
use crate::{Error, Result};

pub mod provision;
use provision::Provision;

/// rsemu's MCU.
const MCU: &str = "stm32h753";
/// Our wiring.
const FRAGMENT: &str = include_str!("../../machines/passport-founders.board");
/// The flash array: 2 MiB from `0x08000000`.
const FLASH_BASE: u32 = 0x0800_0000;
const FLASH_SIZE: usize = 2 << 20;
/// The scene the camera looks at (the fragment's `scene`).
const CAMERA: &str = "camera";
/// The microSD socket: the MCU file's `sd-slot`, and the bay of rsemu's
/// `sd.card`.
const SD_SLOT: &str = "sd0";
const SD_BAY: &str = "card";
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
        find: "object uart4   \"st.usart\" { clock = usart234578clk, timing = \"brr\", variant = \"u5\", port = \"uart4\" }",
        replace: "object uart4   \"st.usart\" { clock = usart234578clk, timing = \"brr\", variant = \"u5\", swi = \"se\", kernel-hz = 120000000 }",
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
    // The analog side (schematic SCH_FD-JL-PCB-MB_E1, and the ODB++ data
    // for which resistor is where): VREF+ is the MCP1501-25's 2.5 V (U20,
    // "2.5V VREF+"); PWRMON_V on PC4 (ADC12_INP4) is the supply through
    // R6 22k over R34 47.5k, so 2 x AAA at 3.0 V reads 2050 mV; PWRMON_I on
    // PC5 (ADC12_INP8) is 5 ohm x the load current (R28 50 mohm, U14 at
    // R39/R36 = 100), here 50 mA [?]; BDREV_ADC on PC3_C (ADC3_INP1) is the
    // revision ladder's 1.4 V for D1/E1. The rest read mid-scale. With the
    // supply at mid-scale the firmware takes the battery for flat and
    // powers itself off (PWR_SHDN) a couple of seconds in.
    Edit {
        find: "object adc12 \"st.adc\" { variant = \"h7\", adcs = 2 }",
        replace: "object adc12 \"st.adc\" { variant = \"h7\", adcs = 2, vdda-mv = 2500, adc1-mv = [0, 0, 0, 0, 2050, 0, 0, 0, 250], adc2-mv = [0, 0, 0, 0, 2050, 0, 0, 0, 250] }",
        why: "the supply monitor on PC4/PC5 against the 2.5 V reference",
    },
    Edit {
        find: "object adc3  \"st.adc\" { variant = \"h7\", first = 3 }",
        replace: "object adc3  \"st.adc\" { variant = \"h7\", first = 3, vdda-mv = 2500, adc3-mv = [1250, 1400] }",
        why: "the board revision ladder on PC3_C against the 2.5 V reference",
    },
];

pub(crate) fn open(
    model: &'static Model,
    image: Image,
    bytes: &[u8],
    engine: Engine,
) -> Result<Box<dyn Wallet>> {
    let Image::Passport(img) = image else {
        return Err(Error::WrongModel);
    };
    Ok(Box::new(Passport::build(model, &img, bytes, engine)?))
}

/// [`crate::wallet::open`] for the Passport, keeping the concrete type (for
/// [`Passport::peek32`]).
pub fn open_board(bytes: &[u8]) -> Result<Passport> {
    let model = crate::catalog::model("passport-founders").ok_or(Error::UnknownModel)?;
    let Image::Passport(img) = crate::firmware::identify(bytes)? else {
        return Err(Error::WrongModel);
    };
    Passport::build(model, &img, bytes, Engine::Interp)
}

/// The save state's board section (`Wallet::save_board`).
const STATE_TAG: &str = "passport-founders/1";

fn rs(e: rsemu::Error) -> Error {
    Error::Emulator(alloc::format!("{e}"))
}

/// The flash a Founder's Edition starts from with `bytes` installed and
/// direct boot: the image at [`fw::BASE`], the secrets page of `unit` at
/// [`provision::PAGE`], the rest erased.
pub fn flash_image(bytes: &[u8], unit: &Provision) -> Result<Vec<u8>> {
    let mut flash = vec![0xFFu8; FLASH_SIZE];
    let at = (fw::BASE - FLASH_BASE) as usize;
    flash
        .get_mut(at..at + bytes.len())
        .ok_or(Error::BadImage("Passport image does not fit the flash"))?
        .copy_from_slice(bytes);
    unit.write_page(&mut flash, FLASH_BASE);
    Ok(flash)
}

/// What the bootloader leaves set up that the firmware does not set itself,
/// as `(address, clear, set)` read-modify-writes by bus before the first
/// instruction (a declared stand-in, like the secrets page):
///
/// The LCD's `DISP` on PE15. The firmware never configures that pin (from
/// a run: `GPIOE_MODER` still has PE15 at its reset mode, analog, once the
/// UI is up), and the net has nothing else on it but a 560 pF capacitor to
/// ground (schematic and ODB++ data: C21, the LCD connector J2), so with
/// the bootloader's output high gone the panel shows white whatever the
/// firmware writes into it (LS018B7DH02 spec: `DISP` low shows white and
/// keeps the memory). RM0433 for the registers: `RCC_AHB4ENR.GPIOEEN`,
/// `GPIOE_BSRR`, `GPIOE_MODER`.
const BOOT_LEFTOVERS: &[(u32, u32, u32)] = &[
    (0x5802_44E0, 0, 1 << 4),        // RCC_AHB4ENR: GPIOE's clock
    (0x5802_1018, 0, 1 << 15),       // GPIOE_BSRR: PE15 high
    (0x5802_1000, 3 << 30, 1 << 30), // GPIOE_MODER: PE15 an output
];

/// The STM32H753's SRAMs, `(base, size)` (RM0433 §2.3, memory map): ITCM,
/// DTCM, AXI SRAM, SRAM1-3, SRAM4. Silicon gives them no defined content
/// at power-on (RM0433 describes no reset value for them; its RAMECC
/// chapter has software initialise a RAM before reading it), rsemu
/// zero-fills them.
///
/// STOP-GAP for [rsemu#243](https://github.com/rsemu/rsemu/issues/243)
/// (no power-on pattern for a RAM): the board fills them with
/// [`SRAM_SEED`]'s SplitMix64 stream by debugger writes before the first
/// instruction, one fixed pattern, so runs stay deterministic. v2.4.0
/// depends on it: its UR fountain decoder is a static in DTCM
/// (0x20006800) that the firmware never initialises (from the image's
/// code: the reset handler copies `.data` and zeroes `.bss` in AXI SRAM
/// only, and the decoder is only ever cleared, which leaves its
/// configuration words alone), so zero-filled its message, sequence and
/// queue limits read 0 and no animated QR code is taken
/// (docs/wallets/passport.md, *Signing over QR*). Not modelled: RAMECC's
/// error flags on reads of never-written ECC RAM.
const SRAMS: &[(u32, u32)] = &[
    (0x0000_0000, 64 << 10),
    (0x2000_0000, 128 << 10),
    (0x2400_0000, 512 << 10),
    (0x3000_0000, 288 << 10),
    (0x3800_0000, 64 << 10),
];
/// The seed of the SRAMs' power-on pattern ([`SRAMS`]).
const SRAM_SEED: u64 = 0x5041_5353_504F_5254;

/// The board's seed for the minted unit (one emulated unit).
const UNIT_SEED: u64 = 0;
/// Where the fragment takes the SE's minted serial number.
const SERIAL_SLOT: &str = "@SE_SERIAL@";

/// The OVM7690's scaler as v2.4.0 sets it up (from the image's code: its
/// sensor init table writes `0xC8:0xC9` = 576 and `0xCA:0xCB` = 480, the
/// scaler's input, and `0xCC:0xCD` = 396, `0xCE:0xCF` = 330, its output):
/// a 576 x 480 window of the array's 640 x 480 field of view, scaled by
/// 0.6875 both ways.
const ARRAY_WIDTH: u32 = 640;
const SCALER_IN_WIDTH: u32 = 576;

/// The part of `image` (the scene, filling the array's field of view) the
/// OVM7690's scaler takes in: its input window, the central 576 of the
/// field's 640 columns (centred `[?]`: the window registers `0x17`-`0x1A`
/// are not decoded), every row.
///
/// STOP-GAP for [rsemu#245](https://github.com/rsemu/rsemu/issues/245):
/// rsemu's `ovm7690` ignores the scaler's input size and stretches the
/// whole 4:3 scene into its 396 x 330 output (0.62 across, 0.69 down),
/// so the frame sees a wider field than the device's, squeezed. Handed
/// the window, the model's scaling is the part's (0.6875 both ways). Its
/// nearest-neighbour resampling stays (the issue's second half).
fn scaler_window(image: &CameraImage) -> CameraImage {
    let (w, h) = (image.width as usize, image.height as usize);
    let ch = if image.pixels.len() == w * h * 3 {
        3
    } else {
        1
    };
    let margin = ((ARRAY_WIDTH - SCALER_IN_WIDTH) / 2) as usize;
    let x0 = w * margin / ARRAY_WIDTH as usize;
    let x1 = (w * (ARRAY_WIDTH as usize - margin) / ARRAY_WIDTH as usize).max(x0 + 1);
    let mut pixels = Vec::with_capacity((x1 - x0) * h * ch);
    for row in image.pixels.chunks_exact(w * ch) {
        pixels.extend_from_slice(&row[x0 * ch..x1 * ch]);
    }
    CameraImage {
        width: (x1 - x0) as u32,
        height: image.height,
        pixels,
    }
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
    /// The microSD socket's card slot and its door.
    sd: (Arc<Slot>, MediaPort),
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
    fn build(
        model: &'static Model,
        img: &PassportImage,
        bytes: &[u8],
        engine: Engine,
    ) -> Result<Passport> {
        let unit = Provision::mint(UNIT_SEED);
        let flash = flash_image(bytes, &unit)?;
        let entry = catalog::machine(MCU).ok_or(Error::Unimplemented(
            "rsemu was built without the STM32H753",
        ))?;
        let fragment = FRAGMENT.replace(SERIAL_SLOT, &unit.serial_hex());
        let source = crate::board::compose_with(entry.source, EDITS, model.id, &fragment)?;

        let cores: Arc<Captured<ArmV7m>> = Arc::new(Captured::new());
        let kept = Arc::clone(&cores);
        let registry = catalog::registry().map_err(rs)?;
        let mut bindings = catalog::bindings().map_err(rs)?;
        bindings.replace("cpu.arm.v7m", move |props| {
            let cpu = Arc::new(crate::board::cortex_m(props, engine)?);
            kept.push(&cpu);
            Ok(cpu)
        });
        let mut options = BuildOptions::new()
            .with_classes(catalog::classes())
            .with_bindings(bindings)
            .with_includes(rsemu::machine::catalog::includes());
        options.realize.media.insert("firmware", flash);
        options.realize.media.insert("se-config", unit.config());
        options.realize.media.insert("se-data", unit.data());
        capture::install(&mut options).map_err(rs)?;
        let keys = [
            keys::open(&options.realize.hosts, DEFAULT_KEYPAD_PORT).map_err(rs)?,
            keys::open(&options.realize.hosts, "keypad2").map_err(rs)?,
        ];
        let scene = scene::open(&options.realize.hosts, CAMERA).map_err(rs)?;
        let sd_slot = slots::open(&options.realize.hosts, SD_SLOT).map_err(rs)?;
        let mut uarts = Vec::new();
        for name in UART_PORTS {
            uarts.push((
                *name,
                ports::open(&options.realize.hosts, name).map_err(rs)?,
            ));
        }

        let machine = rsemu::machine::build(model.id, &source, &registry, &options).map_err(rs)?;
        if let Some(mem) = machine.space("mem") {
            use rsemu::core::space::MemAttrs;
            use rsemu::core::value::Width;
            for &(addr, clear, set) in BOOT_LEFTOVERS {
                let a = u64::from(addr);
                let v = mem.read(a, Width::U32, MemAttrs::DEBUG).unwrap_or(0);
                let v = (v & !u64::from(clear)) | u64::from(set);
                mem.write(a, Width::U32, v, MemAttrs::DEFAULT)
                    .map_err(|_| Error::Emulator(alloc::format!("stand-in write at {addr:#x}")))?;
            }
            // STOP-GAP (rsemu#243): the SRAMs' power-on content, see SRAMS.
            let mut state = SRAM_SEED;
            for &(base, size) in SRAMS {
                for off in (0..size).step_by(8) {
                    state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
                    let mut z = state;
                    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
                    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
                    z ^= z >> 31;
                    for (i, word) in [z as u32, (z >> 32) as u32].into_iter().enumerate() {
                        let a = u64::from(base + off) + 4 * i as u64;
                        mem.write(a, Width::U32, u64::from(word), MemAttrs::DEBUG)
                            .map_err(|_| Error::Emulator(alloc::format!("SRAM fill at {a:#x}")))?;
                    }
                }
            }
        }
        // The socket is built holding a blank card of the fragment's `size`,
        // so that a card put in later has one to load into (rsemu's door
        // copies an image into the card it has). A unit starts with an empty
        // socket.
        let door = medium::attached(&machine)
            .into_iter()
            .map(|a| a.port)
            .find(|p| p.bay(SD_BAY).is_some())
            .ok_or(Error::Unimplemented("the board has no microSD socket"))?;
        door.eject(SD_BAY).map_err(rs)?;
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
            sd: (sd_slot, door),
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

    /// The core's interrupt state, a debugger's look: per exception number
    /// (16 + IRQ), enabled and pending, as words of 32; and SysTick's CSR.
    pub fn interrupts(&self) -> (Vec<u32>, Vec<u32>, u32) {
        self.cpu
            .with_sys(|sys| (sys.enable.to_vec(), sys.pending.to_vec(), sys.syst_csr))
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
        self.scene
            .show(image.map(|i| scaler_window(&i).into_rsemu()));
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
        s += &crate::board::jit_diag(&self.cpu);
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

    /// The microSD socket (SDMMC1, its card-detect switch on PE3).
    fn card_slots(&self) -> usize {
        1
    }

    fn insert_card(&mut self, slot: usize, image: &[u8]) -> Result<()> {
        if slot != 0 {
            return Err(Error::Unimplemented("no such card slot on this board"));
        }
        // rsemu's door copies the image into the socket's card and powers it
        // up, and the socket drives its card-detect switch.
        self.sd
            .1
            .insert(SD_BAY, crate::wallet::card_medium(image)?, false)
            .map_err(rs)
    }

    fn card(&self, slot: usize) -> Option<Vec<u8>> {
        if slot != 0 {
            return None;
        }
        self.sd.0.card().map(|c| c.contents())
    }

    fn eject_card(&mut self, slot: usize) -> Result<Vec<u8>> {
        let bytes = self
            .card(slot)
            .ok_or_else(|| Error::Emulator("the card slot is empty".into()))?;
        self.sd.1.eject(SD_BAY).map_err(rs)?;
        Ok(bytes)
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
