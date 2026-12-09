//! KeepKey (k1-14): rsemu's STM32F205 with 1 MiB of flash, a 256x64 SSD1322
//! OLED on an 8080 bus bit-banged from GPIO, one button, and USB OTG FS
//! (docs/wallets/keepkey.md).
//!
//! # How it boots
//!
//! A KeepKey's flash holds four things (KeepKey DIY guide, *Software*):
//!
//! | address | what | from |
//! |---|---|---|
//! | `0x0800_0000` | the bootstrap: reset lands here, it starts the bootloader | `bootstrap.bin` |
//! | `0x0801_0000` | the "variant": the boot logo and the device name (`KKWL`) | `variant.<name>.bin` |
//! | `0x0802_0000` | the bootloader, 256 KiB | `bootloader.bin`, or the one a `blupdater.bin` carries |
//! | `0x0806_0000` | the firmware, its 256-byte `KPKY` header first | `firmware.keepkey.bin` |
//!
//! The firmware releases carry none of the first three. The boot code comes
//! from [`crate::wallet::open_with`]'s `boot` argument: one or more of those
//! files, concatenated in any order ([`BootParts::split`]); `wltemu fw`
//! fetches KeepKey's own (`bootloader auto`, docs/firmware.md). What is
//! missing is handled so:
//!
//! - no bootstrap: a **bootstrap stand-in** of ours (the Trezor direct-boot
//!   stub with an empty programme) enters the bootloader's vector table, as
//!   the stock bootstrap was observed to do; the bootloader then sets up the
//!   clocks and pins itself. Recorded in [`Wallet::diag`].
//! - no variant: the sector stays erased.
//! - no bootloader: refused. There is no direct boot into the firmware yet.
//!
//! The firmware's signatures are checked by the real bootloader, against
//! the keys it carries, so an image that has been altered is shown as
//! "Unofficial Firmware", as on the device.

use alloc::boxed::Box;
use alloc::string::String;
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

use crate::board::Edit;
use crate::catalog::{Input, Model};
use crate::firmware::Image;
use crate::firmware::keepkey::{
    self as kk, BOOTLOADER_BASE, BOOTLOADER_LEN, BOOTSTRAP_BASE, FIRMWARE_BASE, VARIANT_BASE,
    VARIANT_MAGIC,
};
use crate::wallet::usb::{FRAME_NS, UsbHost};
use crate::wallet::{EntropyCount, Frame, InputEvent, Wallet};
use crate::{Error, Result};

/// The MCU: rsemu's STM32F205.
const MCU: &str = "stm32f205";
/// The wiring.
const BOARD: &str = include_str!("../../machines/keepkey-k1-14.board");
/// A KeepKey's flash is 1 MiB: the firmware goes at `0x0806_0000` and the
/// 7.x releases run to 600 KiB past it. That is the F205RG (DS6329 Table 2,
/// "1 Mbyte"), the part a published teardown names.
const EDITS: &[Edit] = &[
    Edit {
        find: "param flash   = 512K",
        replace: "param flash   = 1M",
        why: "a KeepKey has 1 MiB of flash",
    },
    Edit {
        find: "flash-kb = 512",
        replace: "flash-kb = 1024",
        why: "F_SIZE reads 1024 on a 1 MiB part",
    },
];
/// The TRNG's device path, in [`Model::entropy_sources`] order (the MCU's).
const ENTROPY: &[&str] = &["rng"];

const FLASH_BASE: u32 = 0x0800_0000;
const FLASH_SIZE: usize = 1 << 20;

/// The boot code, as [`BootParts::split`] found it in the caller's bytes.
#[derive(Debug, Default, Clone, Copy)]
pub struct BootParts<'a> {
    /// The bootstrap (sector 0).
    pub bootstrap: Option<&'a [u8]>,
    /// The variant (`KKWL`).
    pub variant: Option<&'a [u8]>,
    /// The 256 KiB bootloader.
    pub bootloader: Option<&'a [u8]>,
}

impl<'a> BootParts<'a> {
    /// Take apart a concatenation of boot files. Each is recognised by its
    /// shape, so the order does not matter:
    ///
    /// - a bootloader: 256 KiB whose vector table points into
    ///   `0x0802_0000..0x0806_0000`, at the start of a file or carried
    ///   inside a `blupdater.bin` ([`kk::bootloader_in`], which knows the
    ///   1.1.0 updater's shorter blob); or a shorter bootloader file (1.0.x),
    ///   which must come last: it runs to the end;
    /// - a variant: starts `KKWL` (every `variant.*.bin` of the DIY
    ///   repository), up to the next recognised part;
    /// - a bootstrap: a vector table pointing into the first 16 KiB, up to
    ///   the next recognised part.
    pub fn split(mut b: &'a [u8]) -> Result<BootParts<'a>> {
        // Where the next part starts, on a word boundary past the first.
        let next = |b: &[u8]| {
            (4..b.len())
                .step_by(4)
                .find(|&o| {
                    let r = &b[o..];
                    r.starts_with(VARIANT_MAGIC)
                        || r.starts_with(b"KPKY")
                        || kk::is_bootloader(r)
                        || (o >= 256 && kk::is_bootstrap(&r[..r.len().min(1024)]))
                })
                .unwrap_or(b.len())
        };
        let mut parts = BootParts::default();
        while !b.is_empty() {
            if b.starts_with(VARIANT_MAGIC) {
                let n = next(b);
                parts.variant = Some(&b[..n]);
                b = &b[n..];
            } else if b.starts_with(b"KPKY") {
                // An updater: the bootloader it carries.
                let n = crate::firmware::le32(b, 4)
                    .map_or(b.len(), |n| n as usize + 256)
                    .min(b.len());
                parts.bootloader = Some(kk::bootloader_in(&b[..n]).ok_or(Error::BadImage(
                    "a KeepKey image in the boot code that carries no bootloader",
                ))?);
                b = &b[n..];
            } else if b.len() >= BOOTLOADER_LEN && kk::bootloader_in(&b[..BOOTLOADER_LEN]).is_some()
            {
                parts.bootloader = Some(&b[..BOOTLOADER_LEN]);
                b = &b[BOOTLOADER_LEN..];
            } else if b.len() < BOOTLOADER_LEN && kk::is_bootloader(b) {
                // A shorter bootloader file (1.0.x): the rest, so it comes
                // last (a bootloader's code may hold anything a boundary
                // search would take for the next part).
                parts.bootloader = Some(b);
                b = &[];
            } else if kk::is_bootstrap(&b[..b.len().min(16 * 1024)]) {
                let n = next(b);
                parts.bootstrap = Some(&b[..n]);
                b = &b[n..];
            } else {
                return Err(Error::BadImage(
                    "boot code: not a KeepKey bootstrap, variant, bootloader or updater",
                ));
            }
        }
        Ok(parts)
    }
}

/// How the board was started.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Boot {
    /// The bootloader's version, as it names itself.
    pub bootloader: Option<String>,
    /// The stock bootstrap ran (`false`: our stand-in).
    pub stock_bootstrap: bool,
    /// A variant was programmed.
    pub variant: bool,
}

/// The STM32F205's OTP area (RM0033 §2.3.3, Table 2: "0x1FFF 7800 -
/// 0x1FFF 7A0F", sixteen 32-byte blocks, then one lock byte a block).
const OTP_BASE: u32 = 0x1FFF_7800;
/// The lock bytes: `0x00` locks the block they stand for.
const OTP_LOCK: u32 = 0x1FFF_7A00;
/// What a KeepKey's factory leaves in OTP block 0: the word every firmware
/// from 6.x on compares, and the bootloader updaters write when it is
/// missing (observed in the images: the literal sits beside `0x1FFF7800` in
/// `bl_v1.1.0` and `bl_v2.0.0`'s `blupdater.bin` and in every 6.x/7.x
/// firmware). Without it the firmware takes the board for one still on the
/// line: it fills the panel white inside a one-pixel border (a display
/// test) instead of its home screen, and treats `Ping` with a model name as
/// the factory's order to write this flag and the model.
const OTP_MANUFACTURED: u32 = 0x0801_2015;
/// The model name block 1 holds (32 bytes, zero-padded): the retail
/// KeepKey's, first of the six names 7.14.2's `Ping` accepts for it
/// (`K1-14AM`, then the white-label `K1-14WL-*`).
const OTP_MODEL: &[u8] = b"K1-14AM";

/// Program the OTP as the factory leaves it: block 0 the manufactured flag,
/// block 1 the model name, both locked. What 7.14.2's `Ping` handler
/// writes on an unprovisioned board given `K1-14AM` (its flash calls, block
/// for block, observed), done here through the debug port before the core
/// runs, as a production programmer would. Nothing in it is a secret or
/// per-device.
fn provision_otp(cpu: &ArmV7m) -> Result<()> {
    use rsemu::core::space::MemAttrs;
    let space = cpu
        .space()
        .ok_or(Error::Unimplemented("the core has no address space"))?;
    let mut model = [0u8; 32];
    model[..OTP_MODEL.len()].copy_from_slice(OTP_MODEL);
    // A byte at a time: the area's write side is the controller's, which
    // takes no bulk transfer.
    let write = |at: u32, b: &[u8]| {
        b.iter().zip(at..).try_for_each(|(v, a)| {
            space
                .write_bytes(u64::from(a), &[*v], MemAttrs::DEBUG)
                .map_err(|e| Error::Emulator(alloc::format!("OTP at {a:#x}: {e:?}")))
        })
    };
    write(OTP_BASE, &OTP_MANUFACTURED.to_le_bytes())?;
    write(OTP_BASE + 32, &model)?;
    write(OTP_LOCK, &[0, 0])
}

fn place(flash: &mut [u8], at: u32, bytes: &[u8]) -> Result<()> {
    let off = (at - FLASH_BASE) as usize;
    flash
        .get_mut(off..off + bytes.len())
        .ok_or(Error::BadImage("image does not fit the flash"))?
        .copy_from_slice(bytes);
    Ok(())
}

/// The bootstrap stand-in: a vector table whose reset handler loads the
/// bootloader's SP and reset vector and branches there (ARMv7-M ARM
/// DDI 0403E §A7.7 for each encoding; the same instructions as the Trezor
/// direct-boot stub's `enter`).
///
/// ```text
///   0x00  vectors: SP = 0x2002_0000, reset = 0x0800_0041, faults = 0x0800_004F
///   0x40  ldr r0, =BOOTLOADER_BASE  ; 4803
///   0x42  ldr r1, =VTOR             ; 4904
///   0x44  str r0, [r1]              ; 6008
///   0x46  ldr r1, [r0]              ; 6801
///   0x48  mov sp, r1                ; 468D
///   0x4a  ldr r1, [r0, #4]          ; 6841
///   0x4c  bx  r1                    ; 4708
///   0x4e  b   .                     ; E7FE
///   0x50  .word BOOTLOADER_BASE, 0xE000ED08
/// ```
fn bootstrap_stand_in() -> Vec<u8> {
    const CODE: [u16; 8] = [
        0x4803, 0x4904, 0x6008, 0x6801, 0x468D, 0x6841, 0x4708, 0xE7FE,
    ];
    let mut out = vec![0xFFu8; 0x58];
    let mut put = |at: usize, v: u32| out[at..at + 4].copy_from_slice(&v.to_le_bytes());
    put(0, 0x2002_0000);
    put(4, BOOTSTRAP_BASE + 0x41);
    for v in 2..16 {
        put(4 * v, BOOTSTRAP_BASE + 0x4F);
    }
    put(0x50, BOOTLOADER_BASE);
    put(0x54, 0xE000_ED08);
    for (i, h) in CODE.iter().enumerate() {
        out[0x40 + 2 * i..0x42 + 2 * i].copy_from_slice(&h.to_le_bytes());
    }
    out
}

pub(crate) fn open(
    model: &'static Model,
    image: Image,
    bytes: &[u8],
    boot: Option<&[u8]>,
    seed: Option<u64>,
    engine: crate::wallet::Engine,
) -> Result<Box<dyn Wallet>> {
    let Image::KeepKey(img) = image else {
        return Err(Error::WrongModel);
    };
    let parts = BootParts::split(boot.unwrap_or(&[]))?;
    // An updater given as the image installs its bootloader: what it does
    // on the device, done at programming time.
    let carried = if img.updater {
        kk::bootloader_in(bytes)
    } else {
        None
    };
    let bootloader = parts.bootloader.or(carried).ok_or(Error::Unimplemented(
        "a KeepKey without its bootloader: give one (`bootloader auto`, or a bootloader.bin / blupdater.bin)",
    ))?;
    let mut flash = vec![0xFFu8; FLASH_SIZE];
    match parts.bootstrap {
        Some(b) => place(&mut flash, BOOTSTRAP_BASE, b)?,
        None => place(&mut flash, BOOTSTRAP_BASE, &bootstrap_stand_in())?,
    }
    if let Some(v) = parts.variant {
        place(&mut flash, VARIANT_BASE, v)?;
    }
    place(&mut flash, BOOTLOADER_BASE, bootloader)?;
    if !img.updater || parts.bootloader.is_some() {
        place(&mut flash, FIRMWARE_BASE, bytes)?;
    }
    let how = Boot {
        bootloader: kk::bootloader_version(bootloader),
        stock_bootstrap: parts.bootstrap.is_some(),
        variant: parts.variant.is_some(),
    };
    Ok(Box::new(KeepKey::build(model, flash, how, seed, engine)?))
}

/// A running KeepKey.
pub struct KeepKey {
    model: &'static Model,
    machine: Machine,
    cpu: Arc<ArmV7m>,
    panel: PanelScanout,
    keys: Arc<Keys>,
    surface: Surface,
    seen: u64,
    generation: u64,
    meters: Vec<Option<Arc<EntropyMeter>>>,
    labels: &'static [&'static str],
    boot: Boot,
    usb: UsbHost,
}

impl core::fmt::Debug for KeepKey {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("KeepKey")
            .field("model", &self.model.id)
            .field("boot", &self.boot)
            .field("generation", &self.generation)
            .finish()
    }
}

fn rs(e: rsemu::Error) -> Error {
    Error::Emulator(alloc::format!("{e}"))
}

impl KeepKey {
    fn build(
        model: &'static Model,
        flash: Vec<u8>,
        boot: Boot,
        seed: Option<u64>,
        engine: crate::wallet::Engine,
    ) -> Result<KeepKey> {
        let entry = catalog::machine(MCU).ok_or(Error::Unimplemented(
            "the MCU machine is not compiled into rsemu",
        ))?;
        let source = crate::board::compose_with(entry.source, EDITS, model.id, BOARD)?;
        let cores: Arc<Captured<ArmV7m>> = Arc::new(Captured::new());
        let kept = Arc::clone(&cores);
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
        // The machine seed (rsemu's `seed` parameter of the MCU file): the
        // TRNG's stream and the UID derive from it.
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
        let machine = rsemu::machine::build(model.id, &source, &registry, &options).map_err(rs)?;
        let cpu = cores
            .last()
            .ok_or(Error::Unimplemented("the board has no Cortex-M core"))?;
        provision_otp(&cpu)?;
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
        let mut k = KeepKey {
            model,
            machine,
            cpu,
            panel,
            keys,
            surface,
            seen: u64::MAX,
            generation: 0,
            meters,
            labels,
            boot,
            usb: UsbHost::new(bus),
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
    }
}

impl Wallet for KeepKey {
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
        s += &alloc::format!(
            " boot=bootloader {}",
            self.boot.bootloader.as_deref().unwrap_or("?")
        );
        if !self.boot.stock_bootstrap {
            s += " (bootstrap STAND-IN: lower fidelity)";
        }
        if !self.boot.variant {
            s += " (no variant)";
        }
        s += &self.usb.describe();
        s += &crate::board::jit_diag(&self.cpu);
        // WLTEMU_PEEK=<hex>,<hex>,...: the 32-bit words at those addresses,
        // read as a debugger reads them (a bring-up aid, as on the Trezor).
        #[cfg(feature = "std")]
        if let Ok(list) = std::env::var("WLTEMU_PEEK") {
            use rsemu::core::space::MemAttrs;
            use rsemu::core::value::Width;
            for a in list.split(',') {
                let Ok(addr) = u32::from_str_radix(a.trim().trim_start_matches("0x"), 16) else {
                    continue;
                };
                let v = self
                    .machine
                    .space("mem")
                    .and_then(|mem| mem.read(u64::from(addr), Width::U32, MemAttrs::DEBUG).ok());
                match v {
                    Some(v) => s += &alloc::format!(" [{addr:x}]={:08x}", v as u32),
                    None => s += &alloc::format!(" [{addr:x}]=-"),
                }
            }
        }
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

    /// The machine (flash with the storage the firmware wrote, the option
    /// bytes the bootloader locked, every device) and the USB host model.
    /// The rest of the board is derived (`boot` from the boot code the
    /// wallet was opened with, which the state's identity pins).
    fn save_board(&self) -> Result<Vec<u8>> {
        crate::wallet::state::board_section("keepkey-k1-14/1", &self.machine, |w| self.usb.save(w))
    }

    fn load_board(&mut self, bytes: &[u8]) -> Result<()> {
        let usb = &mut self.usb;
        crate::wallet::state::load_board_section(
            "keepkey-k1-14/1",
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

    #[test]
    fn stand_in_layout() {
        let s = bootstrap_stand_in();
        assert_eq!(&s[0..8], &[0, 0, 2, 0x20, 0x41, 0, 0, 8]);
        assert_eq!(&s[0x40..0x42], &[0x03, 0x48]);
        // `ldr r0, [pc, #12]` at 0x40 reads (0x44 & !3) + 12 = 0x50.
        assert_eq!(&s[0x50..0x54], &BOOTLOADER_BASE.to_le_bytes());
        // `ldr r1, [pc, #16]` at 0x42 reads 0x44 + 16 = 0x54.
        assert_eq!(&s[0x54..0x58], &0xE000_ED08u32.to_le_bytes());
    }

    #[test]
    fn splits_boot_files() {
        let mut bootstrap = vec![0u8; 816];
        bootstrap[..4].copy_from_slice(&0x2002_0000u32.to_le_bytes());
        for v in 1..7 {
            bootstrap[4 * v..4 * v + 4].copy_from_slice(&0x0800_01a9u32.to_le_bytes());
        }
        let mut variant = vec![0u8; 0x40];
        variant[..4].copy_from_slice(VARIANT_MAGIC);
        variant[4..8].copy_from_slice(&0x38u32.to_le_bytes());
        let mut bl = vec![0u8; BOOTLOADER_LEN];
        bl[..4].copy_from_slice(&0x2001_fee8u32.to_le_bytes());
        for v in 1..7 {
            bl[4 * v..4 * v + 4].copy_from_slice(&0x0802_0dd3u32.to_le_bytes());
        }
        let all = [bootstrap.clone(), bl.clone(), variant.clone()].concat();
        let p = BootParts::split(&all).unwrap();
        assert_eq!(p.bootstrap.map(<[u8]>::len), Some(816));
        assert_eq!(p.bootloader.map(<[u8]>::len), Some(BOOTLOADER_LEN));
        assert_eq!(p.variant.map(<[u8]>::len), Some(0x40));
        assert!(BootParts::split(b"nonsense").is_err());
        // A shorter (1.0.x) bootloader file, last.
        let short = &bl[..152_264];
        let all = [bootstrap.clone(), short.to_vec()].concat();
        let p = BootParts::split(&all).unwrap();
        assert_eq!(p.bootstrap.map(<[u8]>::len), Some(816));
        assert_eq!(p.bootloader.map(<[u8]>::len), Some(152_264));
    }
}
