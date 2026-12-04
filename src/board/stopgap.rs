//! Stop-gap device classes: parts of an MCU or a panel that rsemu does not
//! model yet, written here so a board can run until rsemu does.
//!
//! These are **not** where such models belong (CLAUDE.md, *Where code goes*):
//! each one names the rsemu issue that replaces it, is registered under a
//! `wltemu.` class name so no board mistakes it for rsemu's, and is deleted
//! when that issue lands. Each lists what it leaves out.
//!
//! * `wltemu.square` — a free-running square wave on one output pin. Stands in
//!   for an ST7789V's tearing-effect output, which `sitronix.st77xx` does not
//!   drive (rsemu: see docs/wallets/trezor.md, *rsemu issues*).
//! * `wltemu.dma2d` — the STM32F42x/F43x Chrom-ART accelerator, see
//!   [`dma2d`].
//! * `wltemu.otp` — an STM32 OTP area that programs (bits to zero), see
//!   [`otp`].

pub mod dma2d;
pub mod otp;

use alloc::boxed::Box;
use alloc::sync::Arc;
use core::fmt;

use rsemu::Result;
use rsemu::core::device::{Device, DeviceClass, PropertySpec, RealizeCtx, ResetKind};
use rsemu::core::props::{Props, ValueKind};
use rsemu::core::sched::LazyHandle;
use rsemu::core::state::{ChunkReader, ChunkWriter, Sink, Source};
use rsemu::core::sync::{AtomicU64, LockRank, Mutex, Ordering};
use rsemu::core::wire::{Level, WireSource};
use rsemu::machine::realize::Instance;
use rsemu::machine::validate::{ClassSchema, ClassTable, PortDir, PropSchema};
use rsemu::machine::{Bindings, catalog};

/// Add every stop-gap class to a build's registry, bindings and class table.
///
/// # Errors
///
/// If a name is already taken.
pub fn install(
    registry: &mut rsemu::core::Registry,
    bindings: &mut Bindings,
    classes: &mut ClassTable,
) -> Result<()> {
    registry.add(&SQUARE)?;
    bindings.bind(SQUARE_NAME, |props| Ok(Arc::new(Square::new(props)?)))?;
    classes.insert(
        ClassSchema::new(SQUARE_NAME)
            .prop(PropSchema::new("period", ValueKind::Uint).range(2, u64::from(u32::MAX)))
            .prop(PropSchema::new("high", ValueKind::Uint).range(1, u64::from(u32::MAX)))
            .port("out", PortDir::Out),
    );
    dma2d::install(registry, bindings, classes)?;
    otp::install(registry, bindings, classes)
}

/// The registry, bindings and class table of rsemu's catalog with the
/// stop-gap classes added.
///
/// # Errors
///
/// As [`install`].
pub fn catalog() -> Result<(rsemu::core::Registry, Bindings, ClassTable)> {
    let mut registry = catalog::registry()?;
    let mut bindings = catalog::bindings()?;
    let mut classes = catalog::classes();
    install(&mut registry, &mut bindings, &mut classes)?;
    Ok((registry, bindings, classes))
}

// ---------------------------------------------------------------------------
// wltemu.square
// ---------------------------------------------------------------------------

const SQUARE_NAME: &str = "wltemu.square";

/// A pin that is high for `high` ticks of its clock in every `period`, from
/// tick 0. Lazily advanced: the scheduler walks it to each edge.
struct Square {
    period: u64,
    high: u64,
    /// Ticks simulated. An atomic, not a lock: the scheduler reads it from
    /// under its own locks.
    ticks: AtomicU64,
    out: Mutex<Option<WireSource>>,
    lazy: Mutex<Option<LazyHandle>>,
}

impl fmt::Debug for Square {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Square")
            .field("period", &self.period)
            .field("high", &self.high)
            .finish_non_exhaustive()
    }
}

impl Square {
    fn new(props: &Props) -> Result<Square> {
        let mut r = props.reader();
        let period = r.or_range("period", 2, 2..=u64::from(u32::MAX))?;
        let high = r.or_range("high", 1, 1..=u64::from(u32::MAX))?;
        r.finish()?;
        if high >= period {
            return Err(rsemu::Error::Property(alloc::format!(
                "`high` ({high}) must be shorter than `period` ({period})"
            )));
        }
        Ok(Square {
            period,
            high,
            ticks: AtomicU64::new(0),
            out: Mutex::with_rank(LockRank::WIRE, None),
            lazy: Mutex::with_rank(LockRank::DEVICE, None),
        })
    }

    fn level_at(&self, tick: u64) -> bool {
        tick % self.period < self.high
    }

    fn next_edge(&self, tick: u64) -> u64 {
        let phase = tick % self.period;
        let base = tick - phase;
        if phase < self.high {
            base + self.high
        } else {
            base + self.period
        }
    }

    fn drive(&self, high: bool) {
        let out = self.out.lock().clone();
        if let Some(out) = out {
            out.set(Level::from_bool(high));
        }
    }
}

impl Device for Square {
    fn class(&self) -> &'static DeviceClass {
        &SQUARE
    }

    fn realize(&self, _ctx: &mut RealizeCtx<'_>) -> Result<()> {
        Ok(())
    }

    fn reset(&self, _kind: ResetKind) {
        // Free-running: a reset of the MCU does not stop the panel.
    }

    fn save(&self, w: &mut ChunkWriter<'_>) -> Result<()> {
        w.write_u64(self.ticks.load(Ordering::Relaxed))
    }

    fn load(&self, r: &mut ChunkReader<'_>) -> Result<()> {
        self.ticks.store(r.read_u64()?, Ordering::Relaxed);
        Ok(())
    }

    fn connect(&self, port: &str, source: WireSource) -> Result<()> {
        if port != "out" {
            return Err(rsemu::Error::Property(alloc::format!(
                "`{SQUARE_NAME}` has one pin, `out`, not `{port}`"
            )));
        }
        *self.out.lock() = Some(source);
        Ok(())
    }

    fn announce(&self, _port: &str) {
        let t = self.ticks.load(Ordering::Relaxed);
        self.drive(self.level_at(t));
    }

    fn is_lazy(&self) -> bool {
        true
    }

    fn current_tick(&self) -> u64 {
        self.ticks.load(Ordering::Relaxed)
    }

    fn advance_to(&self, target: u64) {
        loop {
            let now = self.ticks.load(Ordering::Relaxed);
            if target <= now {
                return;
            }
            let next = self.next_edge(now);
            if next > target {
                self.ticks.store(target, Ordering::Relaxed);
                return;
            }
            self.ticks.store(next, Ordering::Relaxed);
            self.drive(self.level_at(next));
        }
    }

    fn next_event_tick(&self) -> Option<u64> {
        Some(self.next_edge(self.ticks.load(Ordering::Relaxed)))
    }

    fn attach_lazy(&self, handle: LazyHandle) {
        *self.lazy.lock() = Some(handle);
    }
}

impl Instance for Square {}

static SQUARE: DeviceClass = DeviceClass {
    name: SQUARE_NAME,
    version: 1,
    summary: "wltemu stop-gap: a free-running square wave on `out`",
    properties: &[
        PropertySpec {
            name: "period",
            kind: ValueKind::Uint,
            required: false,
            summary: "ticks of its clock per cycle",
        },
        PropertySpec {
            name: "high",
            kind: ValueKind::Uint,
            required: false,
            summary: "ticks high at the start of each cycle",
        },
    ],
    construct: |props| Ok(Box::new(Square::new(props)?)),
};
