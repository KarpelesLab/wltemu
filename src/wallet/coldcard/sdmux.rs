//! The Coldcard Q's microSD slot mux (`SD_MUX`): two sockets, one SDMMC1.
//!
//! hw-reference storage.md, "Card-detect", Q1 [C]: the Q has two microSD
//! slots on one controller, switched by an **analog** mux whose select line is
//! `SD_MUX` (PC13): **0 = slot A** (top), **1 = slot B** (bottom). Each slot
//! has its own detect switch (`SD_DETECT` PD3, `SD_DETECT2` PD4, active low)
//! and activity LED. coldcard-emu DEVICES.md §4 adds that the bootloader
//! drives the line low (slot A) and knows no slot B.
//!
//! The mux part is not named in the clean-room material, so it is modelled at
//! the level the firmware can see: the SD bus (CMD, CLK, DAT0-3) of the
//! selected socket reaches SDMMC1, and the other socket's card hears nothing.
//! In rsemu terms a controller looks for its card in a named slot
//! (`rsemu::dev::sd::slots`); each socket (`sd.card`) has a slot of its own,
//! and this part keeps the controller's slot holding the selected socket's
//! card, or nothing when that socket is empty.
//!
//! A card stays powered while it is switched away (an analog switch is in the
//! signal lines, not the supply), so it keeps its state, RCA included, as a
//! card on a quiet bus does.
//!
//! The wallet calls [`Switch::sync`] after it moves a card through a socket's
//! door, and after a snapshot loads: a socket tells nobody when its card
//! changes.
//!
//! Not modelled: the switch's on-resistance and propagation delay, and
//! anything electrical about a slot whose card is switched away.

use alloc::boxed::Box;
use alloc::string::ToString;
use alloc::sync::Arc;
use core::fmt;
use core::sync::atomic::{AtomicBool, Ordering};

use rsemu::core::Captured;
use rsemu::core::device::{Device, DeviceClass, PropertySpec, RealizeCtx, ResetKind, SinkPin};
use rsemu::core::props::{Props, ValueKind};
use rsemu::core::state::{ChunkReader, ChunkWriter, Sink, Source};
use rsemu::core::wire::{Level, WireId, WireSink};
use rsemu::dev::sd::slots::{self, Slot};
use rsemu::machine::Bindings;
use rsemu::machine::realize::Instance;
use rsemu::machine::validate::{ClassSchema, ClassTable, PortDir, PropSchema};

/// The class name a machine description writes.
pub const CLASS_NAME: &str = "wltemu.coldcard-q-sd-mux";

/// The snapshot chunk version.
const STATE_VERSION: u32 = 1;

/// The select input: low is slot A, high is slot B.
pub const SELECT_PIN: &str = "select";

/// The switch itself: which socket's card the controller sees.
pub struct Switch {
    /// The slot the controller looks in.
    host: Arc<Slot>,
    /// Each socket's own slot.
    a: Arc<Slot>,
    b: Arc<Slot>,
    /// `SD_MUX` high: slot B.
    b_selected: AtomicBool,
}

impl fmt::Debug for Switch {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Switch")
            .field("b_selected", &self.b_selected.load(Ordering::Relaxed))
            .finish_non_exhaustive()
    }
}

impl Switch {
    /// Put the selected socket's card, or nothing, where the controller
    /// looks.
    pub fn sync(&self) {
        let from = if self.b_selected.load(Ordering::Relaxed) {
            &self.b
        } else {
            &self.a
        };
        let want = from.card();
        let have = self.host.card();
        let same = match (&want, &have) {
            (Some(w), Some(h)) => Arc::ptr_eq(w, h),
            (None, None) => true,
            _ => false,
        };
        if same {
            return;
        }
        let _ = self.host.eject();
        if let Some(card) = want {
            // The controller's slot was just emptied, and nothing else puts
            // a card in it.
            let _ = self.host.insert(card);
        }
    }

    /// Which slot is selected: 0 (A) or 1 (B).
    pub fn selected(&self) -> usize {
        usize::from(self.b_selected.load(Ordering::Relaxed))
    }

    fn select(&self, b: bool) {
        self.b_selected.store(b, Ordering::Relaxed);
        self.sync();
    }
}

/// `SD_MUX` as its net sees it.
struct SelectPin(Arc<Switch>);

impl fmt::Debug for SelectPin {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SelectPin")
    }
}

impl WireSink for SelectPin {
    fn set_level(&self, _src: WireId, _line: u32, level: Level) {
        self.0.select(level.is_high());
    }
}

/// The mux on the board.
pub struct Mux {
    switch: Arc<Switch>,
    pin: Arc<SelectPin>,
}

impl fmt::Debug for Mux {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Mux").field("switch", &self.switch).finish()
    }
}

impl Mux {
    fn new(props: &Props) -> rsemu::Result<Mux> {
        let mut r = props.reader();
        let host = r.require_str("host")?.to_string();
        let a = r.require_str("a")?.to_string();
        let b = r.require_str("b")?.to_string();
        r.finish()?;
        let switch = Arc::new(Switch {
            host: slots::attach(props, &host)?,
            a: slots::attach(props, &a)?,
            b: slots::attach(props, &b)?,
            b_selected: AtomicBool::new(false),
        });
        Ok(Mux {
            pin: Arc::new(SelectPin(Arc::clone(&switch))),
            switch,
        })
    }
}

static CLASS: DeviceClass = DeviceClass {
    name: CLASS_NAME,
    version: STATE_VERSION,
    summary: "the Coldcard Q's analog microSD slot mux (SD_MUX): which socket's card SDMMC1 sees",
    properties: &[
        PropertySpec {
            name: "host",
            kind: ValueKind::Str,
            required: true,
            summary: "the card slot the controller looks in",
        },
        PropertySpec {
            name: "a",
            kind: ValueKind::Str,
            required: true,
            summary: "slot A's socket (select low)",
        },
        PropertySpec {
            name: "b",
            kind: ValueKind::Str,
            required: true,
            summary: "slot B's socket (select high)",
        },
    ],
    construct: |props| Ok(Box::new(Mux::new(props)?)),
};

impl Device for Mux {
    fn class(&self) -> &'static DeviceClass {
        &CLASS
    }

    fn realize(&self, _ctx: &mut RealizeCtx<'_>) -> rsemu::Result<()> {
        self.switch.sync();
        Ok(())
    }

    fn reset(&self, _kind: ResetKind) {
        // Nothing of its own: the select is a level the MCU's pin gives it.
    }

    fn sink(&self, port: &str, _sources: &[WireId]) -> Option<SinkPin> {
        (port == SELECT_PIN).then(|| SinkPin {
            sink: Arc::clone(&self.pin) as Arc<dyn WireSink>,
            line: 0,
        })
    }

    fn save(&self, w: &mut ChunkWriter<'_>) -> rsemu::Result<()> {
        w.write_bool(self.switch.b_selected.load(Ordering::Relaxed))
    }

    fn load(&self, r: &mut ChunkReader<'_>) -> rsemu::Result<()> {
        // The sockets may load after this part; the wallet syncs again once
        // the whole machine is in.
        self.switch.select(r.read_bool()?);
        Ok(())
    }
}

impl Instance for Mux {}

/// Add the class to a build; every switch built is pushed to `seen`.
pub(crate) fn install(
    registry: &mut rsemu::core::Registry,
    classes: &mut ClassTable,
    bindings: &mut Bindings,
    seen: Arc<Captured<Switch>>,
) -> rsemu::Result<()> {
    registry.add(&CLASS)?;
    classes.insert(
        ClassSchema::new(CLASS_NAME)
            .prop(PropSchema::new("host", ValueKind::Str).required())
            .prop(PropSchema::new("a", ValueKind::Str).required())
            .prop(PropSchema::new("b", ValueKind::Str).required())
            .port(SELECT_PIN, PortDir::In),
    );
    bindings.bind(CLASS_NAME, move |props| {
        let mux = Mux::new(props)?;
        seen.push(&mux.switch);
        Ok(Arc::new(mux))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_selected_sockets_card_is_the_one_the_controller_sees() {
        let card = || {
            Arc::new(
                rsemu::dev::sd::SdCard::with_identity(
                    rsemu::dev::sd::Identity::new(
                        1 << 20,
                        false,
                        false,
                        rsemu::dev::sd::IdentityText {
                            manufacturer: 1,
                            oem: "WL",
                            product: "TEST",
                            revision: 1,
                            serial: 1,
                            year: 2026,
                            month: 1,
                        },
                    )
                    .unwrap(),
                    rsemu::dev::sd::BusMode::Sd,
                    1,
                )
                .unwrap(),
            )
        };
        let s = Switch {
            host: Arc::new(Slot::new()),
            a: Arc::new(Slot::new()),
            b: Arc::new(Slot::new()),
            b_selected: AtomicBool::new(false),
        };
        let (ca, cb) = (card(), card());
        s.a.insert(Arc::clone(&ca)).unwrap();
        s.sync();
        assert!(Arc::ptr_eq(&s.host.card().unwrap(), &ca));
        s.select(true);
        assert!(s.host.card().is_none());
        s.b.insert(Arc::clone(&cb)).unwrap();
        s.sync();
        assert!(Arc::ptr_eq(&s.host.card().unwrap(), &cb));
        s.select(false);
        assert!(Arc::ptr_eq(&s.host.card().unwrap(), &ca));
        let _ = s.a.eject();
        s.sync();
        assert!(s.host.card().is_none());
    }
}
