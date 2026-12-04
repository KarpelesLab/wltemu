//! `onekey.thd89`: the THD89 secure element, at its I2C protocol.
//!
//! **A stub, not a model yet**: a transaction recorder. It acknowledges its address and
//! records every transfer (address, direction, bytes) so the protocol can be
//! learned black-box from what the firmware sends; reads return `0xFF`
//! (nothing ready). See docs/wallets/onekey.md.

use alloc::boxed::Box;
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;

use rsemu::bus::i2c::{Ack, Address, Direction, I2cBus, I2cSlave, buses};
use rsemu::core::device::{Device, DeviceClass, PropertySpec, RealizeCtx, ResetKind};
use rsemu::core::props::{Props, ValueKind};
use rsemu::core::sync::{LockRank, Mutex};
use rsemu::machine::validate::{ClassSchema, PropSchema};
use rsemu::machine::{Bindings, Instance};

/// The class name a board file writes.
pub const CLASS_NAME: &str = "onekey.thd89";

/// One I2C transfer, START to STOP (or repeated START).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Transfer {
    /// Seven-bit address.
    pub address: u8,
    /// `true` for a read.
    pub read: bool,
    /// The bytes that crossed the bus.
    pub bytes: Vec<u8>,
}

#[derive(Debug, Default)]
struct State {
    open: Option<Transfer>,
    log: Vec<Transfer>,
}

/// The bus face.
#[derive(Debug)]
struct Target {
    address: Option<u8>,
    state: Mutex<State>,
}

impl Target {
    fn close(s: &mut State) {
        if let Some(t) = s.open.take()
            && s.log.len() < 4096
        {
            s.log.push(t);
        }
    }
}

impl I2cSlave for Target {
    fn address(&self, address: Address, dir: Direction) -> Ack {
        let mut s = self.state.lock();
        Target::close(&mut s);
        let Address::Seven(a) = address else {
            return Ack::Nack;
        };
        if self.address.is_some_and(|mine| mine != a) {
            return Ack::Nack;
        }
        s.open = Some(Transfer {
            address: a,
            read: dir == Direction::Read,
            bytes: Vec::new(),
        });
        Ack::Ack
    }

    fn write(&self, byte: u8) -> Ack {
        let mut s = self.state.lock();
        match &mut s.open {
            Some(t) => {
                t.bytes.push(byte);
                Ack::Ack
            }
            None => Ack::Nack,
        }
    }

    fn read(&self) -> u8 {
        let mut s = self.state.lock();
        if let Some(t) = &mut s.open {
            t.bytes.push(0xFF);
        }
        0xFF
    }

    fn stop(&self) {
        Target::close(&mut self.state.lock());
    }
}

/// The device.
#[derive(Debug)]
pub struct Thd89 {
    target: Arc<Target>,
    bus: Arc<I2cBus>,
}

impl Thd89 {
    fn new(props: &Props) -> rsemu::Result<Thd89> {
        let mut r = props.reader();
        let bus = r.require_str("bus")?;
        let address = r.or("address", 0u64)?;
        r.finish()?;
        let bus = buses::attach(props, bus)?;
        let address = (address != 0).then_some(address as u8);
        Ok(Thd89 {
            target: Arc::new(Target {
                address,
                state: Mutex::with_rank(LockRank::DEVICE, State::default()),
            }),
            bus,
        })
    }

    /// The transfers recorded so far, oldest first, and forget them.
    pub fn take_log(&self) -> Vec<Transfer> {
        let mut s = self.target.state.lock();
        let mut log = core::mem::take(&mut s.log);
        log.extend(s.open.clone());
        log
    }
}

static CLASS: DeviceClass = DeviceClass {
    name: CLASS_NAME,
    version: 1,
    summary: "OneKey's THD89 secure element at its I2C protocol (bring-up recorder)",
    properties: &[
        PropertySpec {
            name: "bus",
            kind: ValueKind::Str,
            required: true,
            summary: "the I2C bus it sits on, by name",
        },
        PropertySpec {
            name: "address",
            kind: ValueKind::Uint,
            required: false,
            summary: "its seven-bit address (0: answer every address, for discovery)",
        },
    ],
    construct: |props| Ok(Box::new(Thd89::new(props)?)),
};

impl Device for Thd89 {
    fn class(&self) -> &'static DeviceClass {
        &CLASS
    }

    fn realize(&self, _ctx: &mut RealizeCtx<'_>) -> rsemu::Result<()> {
        self.bus
            .attach(Arc::clone(&self.target) as Arc<dyn I2cSlave>)
    }

    fn reset(&self, kind: ResetKind) {
        let mut s = self.target.state.lock();
        s.open = None;
        if kind.is_power_on() {
            s.log.clear();
        }
    }
}

impl Instance for Thd89 {}

/// Add the class to a build: registry, validator and constructor. `keep`
/// sees every instance constructed.
pub fn install(
    registry: &mut rsemu::core::Registry,
    classes: &mut rsemu::machine::validate::ClassTable,
    bindings: &mut Bindings,
    keep: impl Fn(&Arc<Thd89>) + Send + Sync + 'static,
) -> rsemu::Result<()> {
    registry.add(&CLASS)?;
    classes.insert(
        ClassSchema::new(CLASS_NAME)
            .prop(PropSchema::new("bus", ValueKind::Str).required())
            .prop(PropSchema::new("address", ValueKind::Uint).range(0, 0x7f)),
    );
    bindings.bind(CLASS_NAME, move |props| {
        let dev = Arc::new(Thd89::new(props)?);
        keep(&dev);
        Ok(dev)
    })
}

/// A transfer as one log line: `W 28: 01 02` / `R 28: ff ff`.
pub fn describe(t: &Transfer) -> String {
    let mut s = alloc::format!("{} {:02x}:", if t.read { "R" } else { "W" }, t.address);
    for b in &t.bytes {
        s += &alloc::format!(" {b:02x}");
    }
    s
}
