//! STOP-GAP ([rsemu#171], docs/wallets/specter.md): byte and half-word
//! access to a register block whose rsemu model takes only words.
//!
//! rsemu 0.0.27's `st.flash` register file answers a byte or half-word access
//! with a bus error. ST's own drivers write `FLASH_ACR`'s latency byte
//! (`ACR_BYTE0_ADDRESS`, 0x40023C00) and the option bytes through
//! `OPTCR_BYTE0`..`OPTCR_BYTE3` one byte at a time (the addresses ST's CMSIS
//! header `stm32f469xx.h` names), and Specter's bootloader does exactly that
//! during its clock set-up: a precise BusFault at its `strb` to 0x40023C00,
//! seen black-box. So the board maps the flash registers a second time, out
//! of the way, and puts this in front of the real address: a word access
//! passes through unchanged, a narrower one becomes a word read and, for a
//! store, a word write of the merged value.
//!
//! What this cannot be exact about: a narrower store also rewrites the other
//! bytes of the word with what they read back. For `ACR`, `OPTCR` and `CR`
//! that is the value they hold (the start bits read back as zero), so nothing
//! is started that the firmware did not start. Goes when rsemu takes
//! narrower accesses on the F4 flash interface.
//!
//! [rsemu#171]: https://github.com/KarpelesLab/rsemu/issues/171

use alloc::boxed::Box;
use alloc::sync::Arc;

use rsemu::core::device::{Device, DeviceClass, PropertySpec, RealizeCtx, ResetKind};
use rsemu::core::error::BusError;
use rsemu::core::props::{Props, ValueKind};
use rsemu::core::space::{AddressSpace, MemAttrs, MemOps, MemResult, Region, RegionRef};
use rsemu::core::sync::{LockRank, Mutex};
use rsemu::core::value::Width;
use rsemu::machine::Bindings;
use rsemu::machine::realize::{BindCtx, Instance};
use rsemu::machine::validate::{ClassSchema, ClassTable, PropSchema};

/// The class name.
pub const CLASS_NAME: &str = "wltemu.byte-lanes";

#[derive(Debug)]
struct Shared {
    target: u64,
    space: Mutex<Option<Arc<AddressSpace>>>,
}

#[derive(Debug)]
struct Lanes(Arc<Shared>);

impl MemOps for Lanes {
    fn read(&self, offset: u64, dst: &mut [u8], attrs: MemAttrs) -> MemResult {
        let space = self.0.space.lock().clone().ok_or(BusError::BadAccess)?;
        let word = offset & !3;
        let v = space.read(self.0.target + word, Width::U32, attrs)? as u32;
        let bytes = v.to_le_bytes();
        let at = (offset - word) as usize;
        let n = dst.len();
        let src = bytes.get(at..at + n).ok_or(BusError::BadAccess)?;
        dst.copy_from_slice(src);
        Ok(())
    }

    fn write(&self, offset: u64, src: &[u8], attrs: MemAttrs) -> MemResult {
        let space = self.0.space.lock().clone().ok_or(BusError::BadAccess)?;
        let word = offset & !3;
        let at = (offset - word) as usize;
        let mut bytes = if src.len() == 4 && at == 0 {
            [0; 4]
        } else {
            (space.read(self.0.target + word, Width::U32, attrs)? as u32).to_le_bytes()
        };
        bytes
            .get_mut(at..at + src.len())
            .ok_or(BusError::BadAccess)?
            .copy_from_slice(src);
        space.write(
            self.0.target + word,
            Width::U32,
            u64::from(u32::from_le_bytes(bytes)),
            attrs,
        )
    }
}

/// The device.
#[derive(Debug)]
pub struct ByteLanes {
    shared: Arc<Shared>,
    region: RegionRef,
}

impl ByteLanes {
    fn new(props: &Props) -> rsemu::Result<ByteLanes> {
        let mut r = props.reader();
        let target = r.require::<u64>("target")?;
        let size = r.or_size("size", 0x400)?;
        r.finish()?;
        let shared = Arc::new(Shared {
            target,
            space: Mutex::with_rank(LockRank::DEVICE, None),
        });
        Ok(ByteLanes {
            region: Arc::new(Region::io(
                "byte-lanes",
                size,
                Arc::new(Lanes(Arc::clone(&shared))),
            )),
            shared,
        })
    }
}

static CLASS: DeviceClass = DeviceClass {
    name: CLASS_NAME,
    version: 1,
    summary: "byte/half-word access in front of a word-only register block (stop-gap)",
    properties: &[
        PropertySpec {
            name: "target",
            kind: ValueKind::Uint,
            required: true,
            summary: "where the word-only block is mapped in the space",
        },
        PropertySpec {
            name: "size",
            kind: ValueKind::Size,
            required: false,
            summary: "how many bytes it decodes",
        },
    ],
    construct: |props| Ok(Box::new(ByteLanes::new(props)?)),
};

impl Device for ByteLanes {
    fn class(&self) -> &'static DeviceClass {
        &CLASS
    }

    fn realize(&self, _ctx: &mut RealizeCtx<'_>) -> rsemu::Result<()> {
        Ok(())
    }

    fn reset(&self, _kind: ResetKind) {}

    fn region(&self, name: &str) -> Option<RegionRef> {
        matches!(name, "" | "regs").then(|| Arc::clone(&self.region))
    }
}

impl Instance for ByteLanes {
    fn bind(&self, ctx: &BindCtx<'_>) -> rsemu::Result<()> {
        *self.shared.space.lock() = ctx.space().cloned();
        Ok(())
    }
}

/// Add the class to a build.
pub fn install(
    registry: &mut rsemu::core::Registry,
    classes: &mut ClassTable,
    bindings: &mut Bindings,
) -> rsemu::Result<()> {
    registry.add(&CLASS)?;
    classes.insert(
        ClassSchema::new(CLASS_NAME)
            .prop(PropSchema::new("target", ValueKind::Uint).required())
            .prop(PropSchema::new("size", ValueKind::Size))
            .region("")
            .region("regs"),
    );
    bindings.bind(CLASS_NAME, |props| Ok(Arc::new(ByteLanes::new(props)?)))
}
