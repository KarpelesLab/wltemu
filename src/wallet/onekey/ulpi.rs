//! `wltemu.ulpi-vndctl`: **STOP-GAP** for a gap in rsemu's `usb.dwc2` (rsemu#223): the
//! core's PHY vendor control register (`GPVNDCTL`, offset 0x34), through
//! which software reads and writes the registers of the external ULPI PHY.
//!
//! The OneKey Pro's application learns whether a USB cable is plugged in by
//! reading its ULPI PHY's *USB Interrupt Status* register (0x13) through
//! `OTG_HS_GPVNDCTL` (*from the image's code*: pro 4.21.0's 0x0811913C, the
//! register read, and 0x08117BF0, which takes bit 2, `SessValid`), and only
//! then has its MicroPython `usb.bus.connect_ctrl(True)` clear `DCTL.SDIS`
//! (docs/wallets/onekey.md, *Pro: USB*). rsemu's dwc2 reads 0 at 0x34, so the
//! read never completes (`VStsDone` stays clear), the answer is 0 and the
//! device stays soft-disconnected for good. Remove when rsemu models
//! `GPVNDCTL` and the PHY behind it (the issue text is in the docs).
//!
//! The register, as the DWC2 core documents it (Synopsys DWC_otg databook,
//! `GPVNDCTL`; ST's reference manuals leave offset 0x34 out): `RegData`
//! 7:0, `VCtrl` 13:8, `RegAddr` 21:16, `RegWr` 22, `NewRegReq` 25,
//! `VStsBsy` 26, `VStsDone` 27. A write with `NewRegReq` does the access at
//! once here (no ULPI cycle timing) and leaves `VStsDone` set, with the
//! register's value in `RegData` for a read.
//!
//! The PHY behind it is a ULPI 1.1 PHY's immediate register set (UTMI+ Low
//! Pin Interface Specification rev 1.1, §4.1, Table 32): IDs 0x00-0x03, the
//! read / set / clear triplets 0x04-0x12 and the scratch register
//! 0x16-0x18, *USB Interrupt Status* 0x13 (`VbusValid` 1, `SessValid` 2,
//! `SessEnd` 3, `IdGnd` 4, §4.1.13). Which PHY the Pro fits is not known
//! [?]: the IDs are a Microchip USB3300's (VID 0x0424, PID 0x0007, USB3300
//! datasheet §7.1) [?]. The cable is always plugged into wltemu's host, so
//! the status reads a B-device with V<sub>BUS</sub> valid: `VbusValid`,
//! `SessValid`, `IdGnd` (ID floating).
//!
//! Not modelled: the latch and interrupt-enable semantics (0x0D-0x12, 0x14:
//! stored only), the PHY's carkit and vendor-extended registers, ULPI
//! timing.

use alloc::boxed::Box;
use alloc::sync::Arc;

use rsemu::core::device::{Device, DeviceClass, RealizeCtx, ResetKind};
use rsemu::core::error::BusError;
use rsemu::core::space::{AccessConstraints, MemAttrs, MemOps, MemResult, Region, RegionRef};
use rsemu::core::state::{ChunkReader, ChunkWriter, Sink, Source};
use rsemu::core::sync::{LockRank, Mutex};
use rsemu::core::value::{Endian, Width};
use rsemu::machine::validate::ClassSchema;
use rsemu::machine::{Bindings, Instance};

/// The class name a board file writes.
pub const CLASS_NAME: &str = "wltemu.ulpi-vndctl";

const NEW_REG_REQ: u32 = 1 << 25;
const REG_WR: u32 = 1 << 22;
const VSTS_DONE: u32 = 1 << 27;

/// *USB Interrupt Status*: `VbusValid`, `SessValid`, `IdGnd`.
const STATUS_PLUGGED: u8 = 0x02 | 0x04 | 0x10;

/// What a power-on PHY holds (ULPI 1.1 Table 32's reset values; the IDs a
/// USB3300's [?]).
fn reset_regs() -> [u8; 0x19] {
    let mut r = [0u8; 0x19];
    r[0x00] = 0x24;
    r[0x01] = 0x04;
    r[0x02] = 0x07;
    r[0x03] = 0x00;
    r[0x04] = 0x41; // Function Control: XcvrSelect FS, SuspendM
    r[0x0A] = 0x06; // OTG Control: DpPulldown, DmPulldown
    r[0x0D] = 0x1F; // interrupt enables, rising
    r[0x10] = 0x1F; // and falling
    r
}

/// A read / set / clear register's own address, and which of the three
/// `addr` is (0 write, 1 set, 2 clear).
fn triplet(addr: usize) -> (usize, usize) {
    let first = if addr >= 0x16 { 0x16 } else { 0x04 };
    let op = (addr - first) % 3;
    (addr - op, op)
}

#[derive(Debug)]
struct State {
    /// `GPVNDCTL` as it reads.
    word: u32,
    regs: [u8; 0x19],
}

impl State {
    fn access(&mut self, v: u32) {
        if v & NEW_REG_REQ == 0 {
            self.word = v & !VSTS_DONE;
            return;
        }
        let addr = ((v >> 16) & 0x3F) as usize;
        let data = (v & 0xFF) as u8;
        let mut value = 0;
        if v & REG_WR != 0 {
            match addr {
                // Read-only: the IDs and the status.
                0x00..=0x03 | 0x13 => {}
                // A register, its set and its clear address.
                0x04..=0x12 | 0x16..=0x18 => {
                    let (base, op) = triplet(addr);
                    match op {
                        0 => self.regs[base] = data,
                        1 => self.regs[base] |= data,
                        _ => self.regs[base] &= !data,
                    }
                }
                _ => {}
            }
        } else {
            value = match addr {
                0x13 => STATUS_PLUGGED,
                0x04..=0x12 | 0x16..=0x18 => self.regs[triplet(addr).0],
                a => self.regs.get(a).copied().unwrap_or(0),
            };
        }
        self.word = (v & (0x3F << 16 | REG_WR)) | VSTS_DONE | u32::from(value);
    }
}

#[derive(Debug)]
struct Registers {
    state: Mutex<State>,
}

impl MemOps for Registers {
    fn read(&self, offset: u64, dst: &mut [u8], _attrs: MemAttrs) -> MemResult {
        if offset >= 4 {
            return Err(BusError::BadAccess);
        }
        let b = self.state.lock().word.to_le_bytes();
        for (d, s) in dst.iter_mut().zip(b) {
            *d = s;
        }
        Ok(())
    }

    fn write(&self, offset: u64, src: &[u8], attrs: MemAttrs) -> MemResult {
        if offset >= 4 {
            return Err(BusError::BadAccess);
        }
        if attrs.debug {
            return Ok(());
        }
        let mut w = [0u8; 4];
        for (d, s) in w.iter_mut().zip(src) {
            *d = *s;
        }
        self.state.lock().access(u32::from_le_bytes(w));
        Ok(())
    }

    fn constraints(&self) -> AccessConstraints {
        AccessConstraints::word(Width::U32, Endian::Little)
    }
}

/// The register and the PHY behind it.
#[derive(Debug)]
pub struct VndCtl {
    regs: Arc<Registers>,
    region: RegionRef,
}

impl VndCtl {
    fn new() -> VndCtl {
        let regs = Arc::new(Registers {
            state: Mutex::with_rank(
                LockRank::DEVICE,
                State {
                    word: 0,
                    regs: reset_regs(),
                },
            ),
        });
        let region = Arc::new(Region::io(
            "gpvndctl",
            4,
            Arc::clone(&regs) as Arc<dyn MemOps>,
        ));
        VndCtl { regs, region }
    }
}

static CLASS: DeviceClass = DeviceClass {
    name: CLASS_NAME,
    version: 1,
    summary: "STOP-GAP: a DWC2 core's GPVNDCTL and the ULPI PHY registers behind it (rsemu's dwc2 lacks it)",
    properties: &[],
    construct: |_| Ok(Box::new(VndCtl::new())),
};

impl Device for VndCtl {
    fn class(&self) -> &'static DeviceClass {
        &CLASS
    }

    fn realize(&self, _ctx: &mut RealizeCtx<'_>) -> rsemu::Result<()> {
        Ok(())
    }

    fn reset(&self, _kind: ResetKind) {
        let mut s = self.regs.state.lock();
        s.word = 0;
        s.regs = reset_regs();
    }

    fn save(&self, w: &mut ChunkWriter<'_>) -> rsemu::Result<()> {
        let s = self.regs.state.lock();
        w.write_u32(s.word)?;
        w.write_bytes(&s.regs)
    }

    fn load(&self, r: &mut ChunkReader<'_>) -> rsemu::Result<()> {
        let word = r.read_u32()?;
        let b = r.read_bytes()?;
        let mut s = self.regs.state.lock();
        s.word = word;
        let n = b.len().min(s.regs.len());
        s.regs[..n].copy_from_slice(&b[..n]);
        Ok(())
    }

    fn region(&self, name: &str) -> Option<RegionRef> {
        matches!(name, "" | "regs").then(|| Arc::clone(&self.region))
    }
}

impl Instance for VndCtl {}

/// Add the class to a build.
pub fn install(
    registry: &mut rsemu::core::Registry,
    classes: &mut rsemu::machine::validate::ClassTable,
    bindings: &mut Bindings,
) -> rsemu::Result<()> {
    registry.add(&CLASS)?;
    classes.insert(ClassSchema::new(CLASS_NAME));
    bindings.bind(CLASS_NAME, |_| Ok(Arc::new(VndCtl::new())))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(s: &mut State, addr: u32) -> u8 {
        s.access(NEW_REG_REQ | addr << 16);
        assert_ne!(s.word & VSTS_DONE, 0);
        s.word as u8
    }

    /// The Pro's read (0x0811913C): `RegAddr` 0x13 and `NewRegReq`, then
    /// `VStsDone`; bit 2 is `SessValid`.
    #[test]
    fn the_status_read_says_a_session_is_valid() {
        let mut s = State {
            word: 0,
            regs: reset_regs(),
        };
        assert_eq!(read(&mut s, 0x13) & 0x04, 0x04);
        assert_eq!(read(&mut s, 0x00), 0x24);
        // The scratch register: write, set, clear.
        s.access(NEW_REG_REQ | REG_WR | 0x16 << 16 | 0xA0);
        s.access(NEW_REG_REQ | REG_WR | 0x17 << 16 | 0x05);
        s.access(NEW_REG_REQ | REG_WR | 0x18 << 16 | 0x80);
        assert_eq!(read(&mut s, 0x16), 0x25);
        assert_eq!(read(&mut s, 0x18), 0x25);
    }
}
