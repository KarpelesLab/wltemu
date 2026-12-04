//! `wltemu.otp`: an STM32 one-time-programmable area, as a stop-gap until
//! rsemu's `st.flash` programs one (rsemu#101).
//!
//! # Source
//!
//! ST **RM0090** §3.8 "One-time programmable bytes": 512 bytes in sixteen
//! 32-byte blocks at `0x1FFF7800`, then sixteen lock bytes at `0x1FFF7A00`;
//! erased (`0xFF`) from the factory, programmed through the flash interface
//! like the main array, and a bit once programmed to zero cannot return to one.
//!
//! # What it does, and leaves out
//!
//! Reads return the contents, `0xFF` at power-on. A write **clears bits**
//! (`new = old & value`), at byte, half-word or word width, which is what
//! programming does. Left out: the flash interface's part — `FLASH_CR.PG`,
//! the lock, `PSIZE`, `BSY` and the programming time — so a write lands
//! whether or not the firmware unlocked and armed the controller; and the
//! lock bytes do not lock their blocks.
//!
//! The contents are machine state (in snapshots), not a host medium: every
//! board starts as a part fresh from the factory.

use alloc::boxed::Box;
use alloc::sync::Arc;
use alloc::vec;
use alloc::vec::Vec;
use core::fmt;

use rsemu::Result;
use rsemu::core::device::{Device, DeviceClass, PropertySpec, RealizeCtx, ResetKind};
use rsemu::core::error::BusError;
use rsemu::core::props::{Props, ValueKind};
use rsemu::core::space::{AccessConstraints, MemAttrs, MemOps, MemResult, Region, RegionRef};
use rsemu::core::state::{ChunkReader, ChunkWriter, Sink, Source};
use rsemu::core::sync::{LockRank, Mutex};
use rsemu::core::value::{Endian, Width};
use rsemu::machine::Bindings;
use rsemu::machine::realize::Instance;
use rsemu::machine::validate::{ClassSchema, ClassTable, PropSchema};

const NAME: &str = "wltemu.otp";

struct Cells {
    bytes: Mutex<Vec<u8>>,
}

impl fmt::Debug for Cells {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Otp").finish_non_exhaustive()
    }
}

impl MemOps for Cells {
    fn read(&self, offset: u64, dst: &mut [u8], _attrs: MemAttrs) -> MemResult {
        let b = self.bytes.lock();
        let at = offset as usize;
        let src = b.get(at..at + dst.len()).ok_or(BusError::BadAccess)?;
        dst.copy_from_slice(src);
        Ok(())
    }

    fn write(&self, offset: u64, src: &[u8], attrs: MemAttrs) -> MemResult {
        if attrs.debug {
            return Err(BusError::BadAccess);
        }
        let mut b = self.bytes.lock();
        let at = offset as usize;
        let dst = b.get_mut(at..at + src.len()).ok_or(BusError::BadAccess)?;
        for (d, s) in dst.iter_mut().zip(src) {
            *d &= *s;
        }
        Ok(())
    }

    fn constraints(&self) -> AccessConstraints {
        AccessConstraints::word(Width::U32, Endian::Little).with_widths(Width::U8, Width::U32)
    }
}

#[derive(Debug)]
struct Otp {
    cells: Arc<Cells>,
    region: RegionRef,
    size: usize,
}

impl Otp {
    fn new(props: &Props) -> Result<Otp> {
        let mut r = props.reader();
        let size = r.or_range("size", 0x210, 1..=0x1_0000)? as usize;
        r.finish()?;
        let cells = Arc::new(Cells {
            bytes: Mutex::with_rank(LockRank::DEVICE, vec![0xff; size]),
        });
        let region = Arc::new(Region::io(
            "otp",
            size as u64,
            Arc::clone(&cells) as Arc<dyn MemOps>,
        ));
        Ok(Otp {
            cells,
            region,
            size,
        })
    }
}

impl Device for Otp {
    fn class(&self) -> &'static DeviceClass {
        &CLASS
    }

    fn realize(&self, _ctx: &mut RealizeCtx<'_>) -> Result<()> {
        Ok(())
    }

    fn reset(&self, _kind: ResetKind) {
        // Non-volatile: a reset changes nothing.
    }

    fn save(&self, w: &mut ChunkWriter<'_>) -> Result<()> {
        for b in self.cells.bytes.lock().iter() {
            w.write_u8(*b)?;
        }
        Ok(())
    }

    fn load(&self, r: &mut ChunkReader<'_>) -> Result<()> {
        let mut v = vec![0u8; self.size];
        for b in &mut v {
            *b = r.read_u8()?;
        }
        *self.cells.bytes.lock() = v;
        Ok(())
    }

    fn region(&self, name: &str) -> Option<RegionRef> {
        matches!(name, "" | "otp").then(|| Arc::clone(&self.region))
    }
}

impl Instance for Otp {}

static CLASS: DeviceClass = DeviceClass {
    name: NAME,
    version: 1,
    summary: "wltemu stop-gap: STM32 OTP bytes, erased, programmable to zero",
    properties: &[PropertySpec {
        name: "size",
        kind: ValueKind::Uint,
        required: false,
        summary: "bytes, lock bytes included (default 0x210, RM0090 3.8)",
    }],
    construct: |props| Ok(Box::new(Otp::new(props)?)),
};

pub(super) fn install(
    registry: &mut rsemu::core::Registry,
    bindings: &mut Bindings,
    classes: &mut ClassTable,
) -> Result<()> {
    registry.add(&CLASS)?;
    bindings.bind(NAME, |props| Ok(Arc::new(Otp::new(props)?)))?;
    classes.insert(
        ClassSchema::new(NAME)
            .prop(PropSchema::new("size", ValueKind::Uint).range(1, 0x1_0000))
            .region("")
            .region("otp"),
    );
    Ok(())
}
