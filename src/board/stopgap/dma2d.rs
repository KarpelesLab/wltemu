//! `wltemu.dma2d`: the Chrom-ART accelerator (DMA2D) of the STM32F427/F429/
//! F437/F439, as a stop-gap until rsemu models it (see the module above).
//!
//! # Source
//!
//! ST **RM0090** (rev. 19+) §11 "Chrom-ART Accelerator controller (DMA2D)":
//! the four modes (§11.3.4: register-to-memory, memory-to-memory,
//! memory-to-memory with pixel-format conversion, and with blending), the
//! input colour modes (§11.3.5, Table 63: ARGB8888, RGB888, RGB565, ARGB1555,
//! ARGB4444, L8, AL44, AL88, L4, A8, A4), the alpha modes of `FGPFCCR.AM`, the
//! output colour modes (§11.3.7), the blender's equations (§11.3.6), the
//! CLUT load triggered by `xGPFCCR.START` (§11.3.5), and the register map
//! (§11.5, at `0x4002B000`). No driver or emulator source was consulted.
//!
//! # What it does
//!
//! It is a bus master on the space its object names (`space = dmabus`, as
//! rsemu's `st.dma` is) and moves **one pixel per tick** of its clock, so a
//! transfer takes virtual time; `CR.START` clears and `ISR.TCIF` sets when
//! the last line is written, and `irq` follows `ISR & CR`'s enables.
//!
//! # What it leaves out
//!
//! * The real per-pixel timing (the dead time `AMTCR` asks for, AHB
//!   arbitration): one pixel per tick is this model's choice.
//! * The CLUT-access-error (`CAEIF`) and configuration-error (`CEIF`) checks:
//!   a transfer the hardware would refuse runs anyway.
//! * The 4-bit formats' nibble order is taken as the low nibble first.
//! * The RCC clock gate and reset (`AHB1ENR.DMA2DEN`): always clocked.

use alloc::boxed::Box;
use alloc::sync::Arc;
use alloc::sync::Weak;
use core::fmt;

use rsemu::Result;
use rsemu::core::device::{Device, DeviceClass, RealizeCtx, ResetKind};
use rsemu::core::error::BusError;
use rsemu::core::sched::{Budget, Consumed};
use rsemu::core::space::{
    AccessConstraints, AddressSpace, MemAttrs, MemOps, MemResult, Region, RegionRef, RequesterId,
};
use rsemu::core::state::{ChunkReader, ChunkWriter, Sink, Source};
use rsemu::core::sync::{AtomicBool, LockRank, Mutex, Ordering};
use rsemu::core::value::{Endian, Width};
use rsemu::core::wire::{Level, WireSource};
use rsemu::machine::Bindings;
use rsemu::machine::realize::{BindCtx, Instance};
use rsemu::machine::validate::{ClassSchema, ClassTable, PortDir};

const NAME: &str = "wltemu.dma2d";
/// The register block, CLUTs included (RM0090 §11.5.22).
const BYTES: u64 = 0xc00;
/// The most pixels one `run` call moves.
const MAX_PER_RUN: u64 = 4096;

// CR bits.
const CR_START: u32 = 1 << 0;
const CR_SUSP: u32 = 1 << 1;
const CR_ABORT: u32 = 1 << 2;
const CR_MASK: u32 = 0x0003_3f07;
// ISR flags (and their enables in CR at +8).
const TEIF: u32 = 1 << 0;
const TCIF: u32 = 1 << 1;
const TWIF: u32 = 1 << 2;
const CTCIF: u32 = 1 << 4;
// xGPFCCR.
const PFC_START: u32 = 1 << 5;

#[derive(Debug, Clone)]
struct State {
    cr: u32,
    isr: u32,
    fgmar: u32,
    fgor: u32,
    bgmar: u32,
    bgor: u32,
    fgpfccr: u32,
    fgcolr: u32,
    bgpfccr: u32,
    bgcolr: u32,
    fgcmar: u32,
    bgcmar: u32,
    opfccr: u32,
    ocolr: u32,
    omar: u32,
    oor: u32,
    nlr: u32,
    lwr: u32,
    amtcr: u32,
    fgclut: [u32; 256],
    bgclut: [u32; 256],
    /// The transfer's position: line and pixel.
    line: u32,
    x: u32,
}

impl Default for State {
    fn default() -> State {
        State {
            cr: 0,
            isr: 0,
            fgmar: 0,
            fgor: 0,
            bgmar: 0,
            bgor: 0,
            fgpfccr: 0,
            fgcolr: 0,
            bgpfccr: 0,
            bgcolr: 0,
            fgcmar: 0,
            bgcmar: 0,
            opfccr: 0,
            ocolr: 0,
            omar: 0,
            oor: 0,
            nlr: 0,
            lwr: 0,
            amtcr: 0,
            fgclut: [0; 256],
            bgclut: [0; 256],
            line: 0,
            x: 0,
        }
    }
}

impl State {
    fn busy(&self) -> bool {
        (self.cr & CR_START != 0 && self.cr & CR_SUSP == 0)
            || self.fgpfccr & PFC_START != 0
            || self.bgpfccr & PFC_START != 0
    }
    fn irq(&self) -> bool {
        self.isr & (self.cr >> 8) & 0x3f != 0
    }
    fn mode(&self) -> u32 {
        (self.cr >> 16) & 3
    }
    fn pl(&self) -> u32 {
        (self.nlr >> 16) & 0x3fff
    }
    fn nl(&self) -> u32 {
        self.nlr & 0xffff
    }
}

/// Bits per pixel of input colour mode `cm` (RM0090 Table 63).
fn in_bits(cm: u32) -> u32 {
    match cm {
        0 => 32,
        1 => 24,
        2..=4 => 16,
        5 | 6 | 9 => 8,
        7 => 16,
        _ => 4,
    }
}

/// Bits per pixel of output colour mode `cm`.
fn out_bits(cm: u32) -> u32 {
    match cm & 7 {
        0 => 32,
        1 => 24,
        _ => 16,
    }
}

fn expand(v: u32, bits: u32) -> u32 {
    match bits {
        1 => {
            if v != 0 {
                0xff
            } else {
                0
            }
        }
        4 => (v << 4) | v,
        5 => (v << 3) | (v >> 2),
        6 => (v << 2) | (v >> 4),
        _ => v,
    }
}

/// A raw pixel of colour mode `cm` as ARGB8888.
fn to_argb(cm: u32, raw: u32, clut: &[u32; 256], color: u32) -> u32 {
    let argb = |a: u32, r: u32, g: u32, b: u32| (a << 24) | (r << 16) | (g << 8) | b;
    match cm {
        0 => raw,
        1 => 0xff00_0000 | (raw & 0x00ff_ffff),
        2 => argb(
            0xff,
            expand((raw >> 11) & 0x1f, 5),
            expand((raw >> 5) & 0x3f, 6),
            expand(raw & 0x1f, 5),
        ),
        3 => argb(
            expand((raw >> 15) & 1, 1),
            expand((raw >> 10) & 0x1f, 5),
            expand((raw >> 5) & 0x1f, 5),
            expand(raw & 0x1f, 5),
        ),
        4 => argb(
            expand((raw >> 12) & 0xf, 4),
            expand((raw >> 8) & 0xf, 4),
            expand((raw >> 4) & 0xf, 4),
            expand(raw & 0xf, 4),
        ),
        5 | 8 => clut[(raw & 0xff) as usize],
        6 => (expand((raw >> 4) & 0xf, 4) << 24) | (clut[(raw & 0xf) as usize] & 0x00ff_ffff),
        7 => ((raw >> 8) & 0xff) << 24 | (clut[(raw & 0xff) as usize] & 0x00ff_ffff),
        9 => ((raw & 0xff) << 24) | (color & 0x00ff_ffff),
        _ => (expand(raw & 0xf, 4) << 24) | (color & 0x00ff_ffff),
    }
}

/// `xGPFCCR.AM` and `ALPHA` applied to an ARGB8888 pixel.
fn alpha_mode(pfccr: u32, argb: u32) -> u32 {
    let alpha = pfccr >> 24;
    let a = argb >> 24;
    let a = match (pfccr >> 16) & 3 {
        1 => alpha,
        2 => a * alpha / 255,
        _ => a,
    };
    (a << 24) | (argb & 0x00ff_ffff)
}

/// The blender, RM0090 §11.3.6.
fn blend(fg: u32, bg: u32) -> u32 {
    let (af, ab) = (fg >> 24, bg >> 24);
    let am = af * ab / 255;
    let ao = af + ab - am;
    if ao == 0 {
        return 0;
    }
    let ch = |s: u32| {
        let cf = (fg >> s) & 0xff;
        let cb = (bg >> s) & 0xff;
        ((cf * af + cb * ab - cb * am) / ao).min(255)
    };
    (ao << 24) | (ch(16) << 16) | (ch(8) << 8) | ch(0)
}

/// An ARGB8888 pixel in output colour mode `cm`.
fn from_argb(cm: u32, argb: u32) -> u32 {
    let (a, r, g, b) = (
        argb >> 24,
        (argb >> 16) & 0xff,
        (argb >> 8) & 0xff,
        argb & 0xff,
    );
    match cm & 7 {
        0 => argb,
        1 => argb & 0x00ff_ffff,
        2 => ((r >> 3) << 11) | ((g >> 2) << 5) | (b >> 3),
        3 => ((a >> 7) << 15) | ((r >> 3) << 10) | ((g >> 3) << 5) | (b >> 3),
        _ => ((a >> 4) << 12) | ((r >> 4) << 8) | ((g >> 4) << 4) | (b >> 4),
    }
}

struct Shared {
    state: Mutex<State>,
    /// `State::busy`, published for the scheduler, which asks from under its
    /// own locks.
    busy: AtomicBool,
    irq: Mutex<Option<WireSource>>,
    bus: Mutex<Option<(Weak<AddressSpace>, RequesterId)>>,
}

impl fmt::Debug for Shared {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Dma2d").finish_non_exhaustive()
    }
}

impl Shared {
    fn refresh_irq(&self) {
        let (level, busy) = {
            let s = self.state.lock();
            (s.irq(), s.busy())
        };
        self.busy.store(busy, Ordering::Relaxed);
        let out = self.irq.lock().clone();
        if let Some(out) = out {
            out.set(Level::from_bool(level));
        }
    }

    fn read_reg(&self, offset: u64) -> u32 {
        let s = self.state.lock();
        match offset {
            0x00 => s.cr,
            0x04 => s.isr,
            0x08 => 0,
            0x0c => s.fgmar,
            0x10 => s.fgor,
            0x14 => s.bgmar,
            0x18 => s.bgor,
            0x1c => s.fgpfccr,
            0x20 => s.fgcolr,
            0x24 => s.bgpfccr,
            0x28 => s.bgcolr,
            0x2c => s.fgcmar,
            0x30 => s.bgcmar,
            0x34 => s.opfccr,
            0x38 => s.ocolr,
            0x3c => s.omar,
            0x40 => s.oor,
            0x44 => s.nlr,
            0x48 => s.lwr,
            0x4c => s.amtcr,
            0x400..0x800 => s.fgclut[((offset - 0x400) / 4) as usize],
            0x800..0xc00 => s.bgclut[((offset - 0x800) / 4) as usize],
            _ => 0,
        }
    }

    fn write_reg(&self, offset: u64, v: u32) {
        {
            let mut s = self.state.lock();
            match offset {
                0x00 => {
                    let starting = v & CR_START != 0 && s.cr & CR_START == 0;
                    s.cr = v & CR_MASK;
                    if v & CR_ABORT != 0 {
                        s.cr &= !(CR_START | CR_ABORT);
                        s.fgpfccr &= !PFC_START;
                        s.bgpfccr &= !PFC_START;
                    } else if starting {
                        s.line = 0;
                        s.x = 0;
                    }
                }
                0x08 => s.isr &= !(v & 0x3f),
                0x0c => s.fgmar = v,
                0x10 => s.fgor = v & 0x3fff,
                0x14 => s.bgmar = v,
                0x18 => s.bgor = v & 0x3fff,
                0x1c => s.fgpfccr = v & 0xff03_ff3f,
                0x20 => s.fgcolr = v & 0x00ff_ffff,
                0x24 => s.bgpfccr = v & 0xff03_ff3f,
                0x28 => s.bgcolr = v & 0x00ff_ffff,
                0x2c => s.fgcmar = v,
                0x30 => s.bgcmar = v,
                0x34 => s.opfccr = v & 7,
                0x38 => s.ocolr = v,
                0x3c => s.omar = v,
                0x40 => s.oor = v & 0x3fff,
                0x44 => s.nlr = v & 0x3fff_ffff,
                0x48 => s.lwr = v & 0xffff,
                0x4c => s.amtcr = v & 0xff01,
                0x400..0x800 => s.fgclut[((offset - 0x400) / 4) as usize] = v,
                0x800..0xc00 => s.bgclut[((offset - 0x800) / 4) as usize] = v,
                _ => {}
            }
        }
        self.refresh_irq();
    }

    /// Move up to `cap` pixels (a CLUT entry counts as one); how many moved.
    fn pump(&self, cap: u64) -> u64 {
        let Some((bus, requester)) = self.bus.lock().clone() else {
            return 0;
        };
        let Some(bus) = bus.upgrade() else { return 0 };
        let attrs = MemAttrs::DEFAULT.with_requester(requester);
        let rd = |addr: u32, w: Width| bus.read(u64::from(addr), w, attrs).map(|v| v as u32);
        let wr = |addr: u32, w: Width, v: u32| bus.write(u64::from(addr), w, u64::from(v), attrs);
        let mut done = 0;
        let mut s = self.state.lock();
        // CLUT loads first (§11.3.5): CS + 1 entries, ARGB8888 or RGB888.
        for fg in [true, false] {
            let (pfccr, cmar) = if fg {
                (s.fgpfccr, s.fgcmar)
            } else {
                (s.bgpfccr, s.bgcmar)
            };
            if pfccr & PFC_START == 0 {
                continue;
            }
            let n = ((pfccr >> 8) & 0xff) as usize + 1;
            let rgb888 = pfccr & (1 << 4) != 0;
            for i in 0..n {
                let v = if rgb888 {
                    let a = cmar + 3 * i as u32;
                    let b = [rd(a, Width::U8), rd(a + 1, Width::U8), rd(a + 2, Width::U8)];
                    match b {
                        [Ok(b0), Ok(g), Ok(r)] => Ok(0xff00_0000 | (r << 16) | (g << 8) | b0),
                        _ => Err(BusError::BadAccess),
                    }
                } else {
                    rd(cmar + 4 * i as u32, Width::U32)
                };
                let Ok(v) = v else {
                    s.isr |= 1 << 3; // CAEIF
                    break;
                };
                if fg {
                    s.fgclut[i] = v;
                } else {
                    s.bgclut[i] = v;
                }
            }
            if fg {
                s.fgpfccr &= !PFC_START;
                s.isr |= CTCIF;
            } else {
                s.bgpfccr &= !PFC_START;
                s.isr |= CTCIF;
            }
            done += n as u64;
        }
        if s.cr & CR_START == 0 || s.cr & CR_SUSP != 0 {
            drop(s);
            self.refresh_irq();
            return done;
        }
        let (pl, nl) = (s.pl(), s.nl());
        let mode = s.mode();
        let ocm = s.opfccr & 7;
        let fcm = s.fgpfccr & 0xf;
        let bcm = s.bgpfccr & 0xf;
        let obytes = out_bits(ocm) / 8;
        while done < cap {
            if pl == 0 || s.line >= nl {
                s.cr &= !CR_START;
                s.isr |= TCIF;
                break;
            }
            let (line, x) = (s.line, s.x);
            let fetch = |base: u32, off: u32, cm: u32| -> core::result::Result<u32, BusError> {
                let idx = line * (pl + off) + x;
                let bits = in_bits(cm);
                match bits {
                    32 => rd(base + 4 * idx, Width::U32),
                    16 => rd(base + 2 * idx, Width::U16),
                    8 => rd(base + idx, Width::U8),
                    24 => {
                        let a = base + 3 * idx;
                        Ok(rd(a, Width::U8)?
                            | rd(a + 1, Width::U8)? << 8
                            | rd(a + 2, Width::U8)? << 16)
                    }
                    _ => {
                        let b = rd(base + idx / 2, Width::U8)?;
                        Ok(if idx.is_multiple_of(2) {
                            b & 0xf
                        } else {
                            b >> 4
                        })
                    }
                }
            };
            let pixel = match mode {
                3 => Ok(s.ocolr),
                0 => fetch(s.fgmar, s.fgor, fcm),
                1 => fetch(s.fgmar, s.fgor, fcm).map(|raw| {
                    let p = alpha_mode(s.fgpfccr, to_argb(fcm, raw, &s.fgclut, s.fgcolr));
                    from_argb(ocm, p)
                }),
                _ => fetch(s.fgmar, s.fgor, fcm).and_then(|f| {
                    let b = fetch(s.bgmar, s.bgor, bcm)?;
                    let f = alpha_mode(s.fgpfccr, to_argb(fcm, f, &s.fgclut, s.fgcolr));
                    let b = alpha_mode(s.bgpfccr, to_argb(bcm, b, &s.bgclut, s.bgcolr));
                    Ok(from_argb(ocm, blend(f, b)))
                }),
            };
            // Memory-to-memory without conversion copies the FG pixel size.
            let bytes = if mode == 0 {
                in_bits(fcm).max(8) / 8
            } else {
                obytes
            };
            let at = s.omar + (line * (pl + s.oor) + x) * bytes;
            let r = pixel.and_then(|p| match bytes {
                4 => wr(at, Width::U32, p),
                2 => wr(at, Width::U16, p & 0xffff),
                1 => wr(at, Width::U8, p & 0xff),
                _ => {
                    wr(at, Width::U8, p & 0xff)?;
                    wr(at + 1, Width::U8, (p >> 8) & 0xff)?;
                    wr(at + 2, Width::U8, (p >> 16) & 0xff)
                }
            });
            done += 1;
            if r.is_err() {
                s.cr &= !CR_START;
                s.isr |= TEIF;
                break;
            }
            s.x += 1;
            if s.x >= pl {
                s.x = 0;
                s.line += 1;
                if s.line == s.lwr && s.lwr != 0 {
                    s.isr |= TWIF;
                }
            }
        }
        drop(s);
        self.refresh_irq();
        done
    }
}

impl MemOps for Shared {
    fn read(&self, offset: u64, dst: &mut [u8], _attrs: MemAttrs) -> MemResult {
        if offset >= BYTES || dst.len() != 4 {
            return Err(BusError::BadAccess);
        }
        dst.copy_from_slice(&self.read_reg(offset).to_le_bytes());
        Ok(())
    }

    fn write(&self, offset: u64, src: &[u8], attrs: MemAttrs) -> MemResult {
        if offset >= BYTES || src.len() != 4 || attrs.debug {
            return Err(BusError::BadAccess);
        }
        let mut w = [0u8; 4];
        w.copy_from_slice(src);
        self.write_reg(offset, u32::from_le_bytes(w));
        Ok(())
    }

    fn constraints(&self) -> AccessConstraints {
        AccessConstraints::word(Width::U32, Endian::Little)
    }
}

/// The DMA2D.
#[derive(Debug)]
struct Dma2d {
    shared: Arc<Shared>,
    region: RegionRef,
}

impl Dma2d {
    fn new(props: &rsemu::core::props::Props) -> Result<Dma2d> {
        props.reader().finish()?;
        let shared = Arc::new(Shared {
            state: Mutex::with_rank(LockRank::DEVICE, State::default()),
            busy: AtomicBool::new(false),
            irq: Mutex::with_rank(LockRank::WIRE, None),
            bus: Mutex::with_rank(LockRank::DEVICE, None),
        });
        let region = Arc::new(Region::io(
            "dma2d",
            BYTES,
            Arc::clone(&shared) as Arc<dyn MemOps>,
        ));
        Ok(Dma2d { shared, region })
    }
}

impl Device for Dma2d {
    fn class(&self) -> &'static DeviceClass {
        &CLASS
    }

    fn realize(&self, _ctx: &mut RealizeCtx<'_>) -> Result<()> {
        Ok(())
    }

    fn reset(&self, _kind: ResetKind) {
        *self.shared.state.lock() = State::default();
        self.shared.refresh_irq();
    }

    fn save(&self, w: &mut ChunkWriter<'_>) -> Result<()> {
        let s = self.shared.state.lock().clone();
        for v in [
            s.cr, s.isr, s.fgmar, s.fgor, s.bgmar, s.bgor, s.fgpfccr, s.fgcolr, s.bgpfccr,
            s.bgcolr, s.fgcmar, s.bgcmar, s.opfccr, s.ocolr, s.omar, s.oor, s.nlr, s.lwr, s.amtcr,
            s.line, s.x,
        ] {
            w.write_u32(v)?;
        }
        for v in s.fgclut.iter().chain(s.bgclut.iter()) {
            w.write_u32(*v)?;
        }
        Ok(())
    }

    fn load(&self, r: &mut ChunkReader<'_>) -> Result<()> {
        let mut s = State::default();
        for f in [
            &mut s.cr,
            &mut s.isr,
            &mut s.fgmar,
            &mut s.fgor,
            &mut s.bgmar,
            &mut s.bgor,
            &mut s.fgpfccr,
            &mut s.fgcolr,
            &mut s.bgpfccr,
            &mut s.bgcolr,
            &mut s.fgcmar,
            &mut s.bgcmar,
            &mut s.opfccr,
            &mut s.ocolr,
            &mut s.omar,
            &mut s.oor,
            &mut s.nlr,
            &mut s.lwr,
            &mut s.amtcr,
            &mut s.line,
            &mut s.x,
        ] {
            *f = r.read_u32()?;
        }
        for v in s.fgclut.iter_mut().chain(s.bgclut.iter_mut()) {
            *v = r.read_u32()?;
        }
        *self.shared.state.lock() = s;
        self.shared.refresh_irq();
        Ok(())
    }

    fn region(&self, name: &str) -> Option<RegionRef> {
        matches!(name, "" | "regs").then(|| Arc::clone(&self.region))
    }

    fn connect(&self, port: &str, source: WireSource) -> Result<()> {
        if port != "irq" {
            return Err(rsemu::Error::Property(alloc::format!(
                "`{NAME}` has one output, `irq`, not `{port}`"
            )));
        }
        *self.shared.irq.lock() = Some(source);
        Ok(())
    }

    fn announce(&self, _port: &str) {
        self.shared.refresh_irq();
    }

    fn is_runnable(&self) -> bool {
        true
    }

    fn run_idle(&self) -> bool {
        // START, or a CLUT load, is set only by a guest write here.
        !self.shared.busy.load(Ordering::Relaxed)
    }

    fn run(&self, budget: Budget) -> Consumed {
        let cap = budget.ticks.min(MAX_PER_RUN);
        let moved = self.shared.pump(cap);
        Consumed::new(if moved < cap { budget.ticks } else { cap })
    }
}

impl Instance for Dma2d {
    fn bind(&self, ctx: &BindCtx<'_>) -> Result<()> {
        let space = ctx.space().ok_or_else(|| {
            rsemu::Error::Property(alloc::string::String::from(
                "`wltemu.dma2d` masters a bus: give it `space = dmabus`",
            ))
        })?;
        *self.shared.bus.lock() = Some((Arc::downgrade(space), ctx.requester()));
        Ok(())
    }
}

static CLASS: DeviceClass = DeviceClass {
    name: NAME,
    version: 1,
    summary: "wltemu stop-gap: the STM32F42x Chrom-ART accelerator (DMA2D), RM0090 §11",
    properties: &[],
    construct: |props| Ok(Box::new(Dma2d::new(props)?)),
};

pub(super) fn install(
    registry: &mut rsemu::core::Registry,
    bindings: &mut Bindings,
    classes: &mut ClassTable,
) -> Result<()> {
    registry.add(&CLASS)?;
    bindings.bind(NAME, |props| Ok(Arc::new(Dma2d::new(props)?)))?;
    classes.insert(
        ClassSchema::new(NAME)
            .region("")
            .region("regs")
            .port("irq", PortDir::Out),
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colour_conversions() {
        assert_eq!(to_argb(2, 0xf800, &[0; 256], 0), 0xffff_0000);
        assert_eq!(from_argb(2, 0xff00_ff00), 0x07e0);
        assert_eq!(to_argb(9, 0x80, &[0; 256], 0x123456), 0x8012_3456);
        assert_eq!(to_argb(10, 0xf, &[0; 256], 0xffffff), 0xffff_ffff);
    }

    #[test]
    fn blending_opaque_and_clear() {
        assert_eq!(blend(0xff11_2233, 0xff44_5566), 0xff11_2233);
        assert_eq!(blend(0x0011_2233, 0xff44_5566), 0xff44_5566);
    }
}
