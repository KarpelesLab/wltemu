//! A tap on the OPTIGA's I²C bus, between the MCU and rsemu's
//! `infineon.optiga`.
//!
//! The part is moved to a bus of its own that no controller masters
//! ([`INNER_BUS`]); the tap takes its place on the MCU's bus and forwards
//! every call to the part's [`I2cSlave`] face. It adds no time and changes
//! nothing: it is a bring-up trace. `WLTEMU_OPTIGA=1` prints every transfer,
//! both ways, as it happens. Frames are the IFX I2C data link's (FCTR, LEN,
//! packet, FCS; IFX I2C Protocol Specification §3); under the Shielded
//! Connection their payload is encrypted.
//!
//! (Until rsemu 0.0.28 it also re-framed the HMAC verification the Safe
//! 5 and Safe 3 authorize with, the stop-gap for rsemu#155.)

use alloc::sync::Arc;
use alloc::vec::Vec;

use rsemu::bus::i2c::{Ack, Address, Direction, I2cSlave};
use rsemu::core::Captured;
use rsemu::core::sync::{LockRank, Mutex};

/// The bus the part is moved to.
pub const INNER_BUS: &str = "wltemu-optiga-tap";
/// The bus the touch controller is moved to under `WLTEMU_TOUCH_I2C=1`
/// (the same tap, on the touch panel's bus: a bring-up trace).
pub const TOUCH_BUS: &str = "wltemu-touch-tap";

#[derive(Debug, Default)]
struct State {
    /// The direction of the transfer in progress, if one is.
    dir: Option<Direction>,
    /// Its bytes so far (for the trace).
    bytes: Vec<u8>,
    /// The byte the part last put on the bus, delivered at its acknowledge.
    out: u8,
}

/// The tap. See the module documentation.
#[derive(Debug)]
pub struct OptigaTap {
    part: Arc<Captured<dyn I2cSlave>>,
    print: bool,
    /// What the trace calls the part.
    label: &'static str,
    state: Mutex<State>,
}

impl OptigaTap {
    pub fn new(part: Arc<Captured<dyn I2cSlave>>, print: bool) -> OptigaTap {
        OptigaTap::labelled(part, print, "optiga")
    }

    /// A tap whose trace names the part `label`.
    pub fn labelled(
        part: Arc<Captured<dyn I2cSlave>>,
        print: bool,
        label: &'static str,
    ) -> OptigaTap {
        OptigaTap {
            part,
            print,
            label,
            state: Mutex::with_rank(LockRank::LEAF, State::default()),
        }
    }

    /// The end of a transfer: print it.
    fn finish(&self) {
        let (dir, bytes) = {
            let mut s = self.state.lock();
            (s.dir.take(), core::mem::take(&mut s.bytes))
        };
        if let (true, Some(dir)) = (self.print, dir) {
            print(self.label, dir, &bytes);
        }
    }
}

#[cfg(feature = "std")]
fn print(label: &str, dir: Direction, bytes: &[u8]) {
    use core::fmt::Write;
    let mut s = alloc::string::String::new();
    for b in bytes {
        let _ = write!(s, "{b:02x}");
    }
    let arrow = match dir {
        Direction::Write => "->",
        Direction::Read => "<-",
    };
    std::eprintln!("{label} {arrow} {s}");
}

#[cfg(not(feature = "std"))]
fn print(_label: &str, _dir: Direction, _bytes: &[u8]) {}

impl I2cSlave for OptigaTap {
    fn address(&self, address: Address, dir: Direction) -> Ack {
        let Some(part) = self.part.last() else {
            return Ack::Nack;
        };
        // A repeated START ends the transfer before it.
        if self.state.lock().dir.is_some() {
            self.finish();
        }
        let ack = part.address(address, dir);
        if ack == Ack::Ack {
            self.state.lock().dir = Some(dir);
        }
        ack
    }

    fn write(&self, byte: u8) -> Ack {
        self.state.lock().bytes.push(byte);
        self.part.last().map_or(Ack::Nack, |p| p.write(byte))
    }

    fn read(&self) -> u8 {
        let b = self.part.last().map_or(0xff, |p| p.read());
        self.state.lock().out = b;
        b
    }

    fn read_ack(&self, ack: Ack) {
        {
            let mut s = self.state.lock();
            let b = s.out;
            s.bytes.push(b);
        }
        if let Some(p) = self.part.last() {
            p.read_ack(ack);
        }
    }

    fn stop(&self) {
        if let Some(p) = self.part.last() {
            self.finish();
            p.stop();
        }
    }

    fn stretching(&self) -> bool {
        self.part.last().is_some_and(|p| p.stretching())
    }

    fn peek(&self) -> u8 {
        self.part.last().map_or(0xff, |p| p.peek())
    }
}

/// A bring-up tap on an SPI chip select (`WLTEMU_SPI=<bus>`): forwards every
/// word to the part it replaces and prints each selected burst (chip select
/// down to up) as hex on stderr, with the part's own words in brackets when
/// it answers anything but zero. Commands and display data travel the same
/// way, so a 128-byte burst on an OLED is a page of pixels and the short
/// ones between are commands. Native builds only; it adds no time.
#[cfg(feature = "std")]
#[derive(Debug)]
pub struct SpiLog {
    pub name: alloc::string::String,
    pub part: Arc<dyn rsemu::bus::spi::SpiSlave>,
    pub burst: Mutex<Vec<u8>>,
}

#[cfg(feature = "std")]
impl rsemu::bus::spi::SpiSlave for SpiLog {
    fn format(&self) -> rsemu::bus::spi::Format {
        self.part.format()
    }

    fn select(&self, selected: bool) {
        if !selected {
            let b = core::mem::take(&mut *self.burst.lock());
            if !b.is_empty() {
                let hex: alloc::string::String =
                    b.iter().map(|x| alloc::format!("{x:02x}")).collect();
                std::eprintln!("spi {} [{}] {hex}", self.name, b.len());
            }
        }
        self.part.select(selected);
    }

    fn transfer(&self, mosi: u32) -> u32 {
        self.burst.lock().push(mosi as u8);
        self.part.transfer(mosi)
    }

    fn peek(&self) -> u32 {
        self.part.peek()
    }
}
