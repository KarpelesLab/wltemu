//! The host end of a wallet's USB link, shared by every board that has one:
//! a small USB host that enumerates what the firmware presents and then
//! moves 64-byte packets on one IN and one OUT endpoint
//! ([`crate::wallet::Wallet::usb_send`], [`crate::wallet::Wallet::usb_take`]).
//! Written for the Trezor boards (first in `trezor/t1.rs`, then
//! `trezor/usb.rs`), and moved here so the Coldcard boards use the same one.
//!
//! Which endpoints: by default the first IN and the first OUT endpoint of
//! the configuration, which is the vendor interface on a Trezor. A board
//! whose transport may sit behind another interface (a stock Coldcard
//! presents mass storage beside its HID interface, hw-reference
//! usb-ckcc-protocol.md §1.1; CatCard a CCID reader beside its own) names
//! the interface class to use with [`UsbHost::with_class`].

use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;

use rsemu::bus::usb::host::{self as usbhost, ControlTransfer, Progress};
use rsemu::bus::usb::{DeviceAddress, Status, UsbBus};
use rsemu::core::state::SliceSource;

use crate::wallet::state::{Reader, Writer};
use crate::{Error, Result};

/// How often the host side looks at the bus: the 1 ms of a full-speed frame
/// (USB 2.0 §8.4.3.1). Interrupt endpoints are polled at most this often.
pub(crate) const FRAME_NS: u64 = 1_000_000;

/// The address the host gives the device.
const ADDRESS: DeviceAddress = DeviceAddress(1);

/// How long a control transfer may be NAKed before the host gives up on it.
const TRANSFER_TIMEOUT_FRAMES: u32 = 5000;
/// How many times a failed enumeration is retried with a port reset.
const ENUMERATION_RETRIES: u8 = 2;

/// Where the host is in bringing the device up (USB 2.0 §9.1.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    /// Nothing on the port yet.
    Detached,
    /// Asking the default address for its device descriptor.
    Device,
    /// `SET_ADDRESS`.
    Address,
    /// `SET_ADDRESS` done this many frames ago: the recovery interval.
    AddressRecovery(u8),
    /// Reading the configuration descriptor's first 9 bytes (for its
    /// wTotalLength).
    ConfigHead,
    /// Reading the configuration descriptor set (all of it).
    Config,
    /// `SET_CONFIGURATION 1`.
    Configure,
    /// Configured: the interrupt/bulk endpoints are live.
    Ready,
    /// The port was reset this many frames ago (USB 2.0 §7.1.7.3: the host
    /// gives a device 10 ms of reset recovery before addressing it).
    Reset(u8),
    /// A request failed, in this phase, with this handshake; the device
    /// stays where it is.
    Failed(&'static str, Status),
}

/// A small USB host on the board's bus: enumerates what the firmware
/// presents, then moves 64-byte packets on the first IN and OUT endpoints of
/// the configuration. It does what a PC's host stack does on plug-in; the
/// vendor protocol framing on top is the caller's (rsemu's `bus::usb::host`
/// does the control-transfer state machine).
pub(crate) struct UsbHost {
    bus: Arc<UsbBus>,
    phase: Phase,
    xfer: Option<ControlTransfer>,
    max0: u16,
    device: Vec<u8>,
    config: Vec<u8>,
    ep_in: Option<u8>,
    ep_out: Option<u8>,
    /// Use the endpoints of the first interface of this class
    /// (`bInterfaceClass`, USB 2.0 §9.6.5), when one has both.
    class: Option<u8>,
    pub(crate) outgoing: Vec<Vec<u8>>,
    pub(crate) received: Vec<u8>,
    /// Frames the current control transfer has been NAKed in a row.
    naks: u32,
    /// Enumeration attempts that failed and were retried.
    tries: u8,
    /// What the last failed attempt said.
    last_error: Option<String>,
}

impl UsbHost {
    pub(crate) fn new(bus: Arc<UsbBus>) -> UsbHost {
        UsbHost {
            bus,
            phase: Phase::Detached,
            xfer: None,
            max0: 64,
            device: Vec::new(),
            config: Vec::new(),
            ep_in: None,
            ep_out: None,
            class: None,
            outgoing: Vec::new(),
            received: Vec::new(),
            naks: 0,
            tries: 0,
            last_error: None,
        }
    }

    /// A host that moves packets on the endpoints of the first interface of
    /// class `class` (`0x03` for HID), falling back to the first endpoints
    /// of the configuration when no interface of that class has an IN and
    /// an OUT endpoint.
    #[cfg_attr(not(feature = "coldcard"), allow(dead_code))]
    pub(crate) fn with_class(bus: Arc<UsbBus>, class: u8) -> UsbHost {
        UsbHost {
            class: Some(class),
            ..UsbHost::new(bus)
        }
    }

    /// Configured: the vendor endpoints are live (what a PC's host stack
    /// reports as "plugged in").
    #[cfg_attr(not(feature = "coldcard"), allow(dead_code))]
    pub(crate) fn ready(&self) -> bool {
        self.phase == Phase::Ready
    }

    /// The configuration descriptor set, once read.
    #[cfg_attr(not(feature = "bitbox"), allow(dead_code))]
    pub(crate) fn configuration(&self) -> &[u8] {
        &self.config
    }

    pub(crate) fn describe(&self) -> String {
        match self.phase {
            Phase::Detached => String::from(" usb=detached"),
            Phase::Ready if self.device.len() >= 12 => {
                let vid = u16::from_le_bytes([self.device[8], self.device[9]]);
                let pid = u16::from_le_bytes([self.device[10], self.device[11]]);
                alloc::format!(" usb={vid:04x}:{pid:04x} configured")
            }
            p => {
                let mut s = alloc::format!(" usb={p:?}").to_lowercase();
                if let Some(e) = &self.last_error {
                    s += &alloc::format!(" (tries={}, last: {e})", self.tries);
                }
                s
            }
        }
    }

    /// One frame's worth of host activity.
    pub(crate) fn frame(&mut self) {
        if !self.bus.connected(0) {
            if self.phase != Phase::Detached {
                let class = self.class;
                *self = UsbHost::new(Arc::clone(&self.bus));
                self.class = class;
            }
            return;
        }
        match self.phase {
            Phase::Detached => {
                self.bus.reset_port(0);
                self.bus.set_enabled(0, true);
                self.phase = Phase::Reset(0);
            }
            Phase::Reset(n) if n < 10 => self.phase = Phase::Reset(n + 1),
            Phase::Reset(_) => {
                self.start(Phase::Device, usbhost::get_descriptor(1, 0, 18), None);
            }
            Phase::Ready => self.traffic(),
            Phase::AddressRecovery(n) if n < 2 => self.phase = Phase::AddressRecovery(n + 1),
            Phase::AddressRecovery(_) => {
                self.start(Phase::ConfigHead, usbhost::get_descriptor(2, 0, 9), None);
            }
            Phase::Failed(..) => {}
            _ => self.control(),
        }
    }

    fn start(&mut self, phase: Phase, setup: rsemu::bus::usb::SetupPacket, out: Option<&[u8]>) {
        self.phase = phase;
        self.xfer = Some(match out {
            Some(d) => ControlTransfer::host_to_device(setup, d),
            None => ControlTransfer::device_to_host(setup),
        });
    }

    fn control(&mut self) {
        let addr = match self.phase {
            Phase::Device | Phase::Address => DeviceAddress::DEFAULT,
            _ => ADDRESS,
        };
        let Some(x) = self.xfer.as_mut() else {
            return;
        };
        // A handful of transactions per frame, as a host fits several in one.
        let mut progress = Progress::Nak;
        let mut moved = false;
        for _ in 0..16 {
            progress = x.step(&self.bus, addr, self.max0);
            if progress != Progress::Moved {
                break;
            }
            moved = true;
        }
        // A request the device keeps NAKing times out, as on a PC: USB 2.0
        // §9.2.6.4 gives a standard request 500 ms per stage; a host gives
        // the whole transfer a few seconds.
        if progress == Progress::Nak && !moved {
            self.naks += 1;
            if self.naks >= TRANSFER_TIMEOUT_FRAMES {
                progress = Progress::Failed(Status::Nak);
            }
        } else {
            self.naks = 0;
        }
        match progress {
            Progress::Done => {}
            Progress::Failed(status) => {
                let during = match self.phase {
                    Phase::Device => "device descriptor",
                    Phase::Address => "set address",
                    Phase::ConfigHead | Phase::Config => "configuration descriptor",
                    _ => "set configuration",
                };
                self.last_error = Some(alloc::format!(
                    "{during}: {status:?} after {} byte(s)",
                    x.data().len()
                ));
                self.xfer = None;
                self.naks = 0;
                // A PC resets the port and tries again a couple of times
                // before it gives up on a device.
                if self.tries < ENUMERATION_RETRIES {
                    self.tries += 1;
                    self.phase = Phase::Detached;
                } else {
                    self.phase = Phase::Failed(during, status);
                }
                return;
            }
            _ => return,
        }
        let data = x.take_data();
        match self.phase {
            Phase::Device => {
                if let Some(&m) = data.get(7) {
                    self.max0 = u16::from(m).max(8);
                }
                self.device = data;
                self.start(Phase::Address, usbhost::set_address(ADDRESS), Some(&[]));
            }
            Phase::Address => {
                // USB 2.0 §9.2.6.3: after SetAddress's status stage the
                // device has 2 ms of recovery before it must answer at the new
                // address, and a host waits that long.
                self.xfer = None;
                self.phase = Phase::AddressRecovery(0);
            }
            Phase::ConfigHead => {
                // The configuration descriptor's own 9 bytes first, then the
                // whole set by its wTotalLength (USB 2.0 §9.6.3), as PC hosts
                // read it.
                let total = match data.get(2..4) {
                    Some(&[lo, hi]) => u16::from_le_bytes([lo, hi]).max(9),
                    _ => 255,
                };
                self.start(Phase::Config, usbhost::get_descriptor(2, 0, total), None);
            }
            Phase::Config => {
                self.find_endpoints(&data);
                self.config = data;
                let value = self.config.get(5).copied().unwrap_or(1);
                self.start(
                    Phase::Configure,
                    usbhost::set_configuration(value),
                    Some(&[]),
                );
            }
            Phase::Configure => {
                self.xfer = None;
                self.phase = Phase::Ready;
            }
            _ => {}
        }
    }

    /// Write the host's state for a save state ([`crate::wallet::state`]).
    ///
    /// Taken at any instant, enumeration included: a control transfer in
    /// flight is written with rsemu's own [`ControlTransfer::save`] and
    /// resumes at the transaction it had reached (restarting it from `SETUP`
    /// would diverge from a straight run, the device having seen the earlier
    /// stages).
    pub(crate) fn save(&self, w: &mut Writer) -> Result<()> {
        let (tag, n) = match self.phase {
            Phase::Detached => (0, 0),
            Phase::Device => (1, 0),
            Phase::Address => (2, 0),
            Phase::AddressRecovery(n) => (3, n),
            Phase::ConfigHead => (4, 0),
            Phase::Config => (5, 0),
            Phase::Configure => (6, 0),
            Phase::Ready => (7, 0),
            Phase::Reset(n) => (8, n),
            Phase::Failed(during, status) => {
                let d = FAILED_DURING.iter().position(|&s| s == during).unwrap_or(0);
                (9 + d as u8, status_code(status))
            }
        };
        w.u8(tag);
        w.u8(n);
        w.u16(self.max0);
        w.bytes(&self.device);
        w.bytes(&self.config);
        w.opt_u8(self.ep_in);
        w.opt_u8(self.ep_out);
        w.opt_u8(self.class);
        w.u32(self.outgoing.len() as u32);
        for p in &self.outgoing {
            w.bytes(p);
        }
        w.bytes(&self.received);
        w.u32(self.naks);
        w.u8(self.tries);
        w.str(self.last_error.as_deref().unwrap_or(""));
        w.bool(self.last_error.is_some());
        // The fabric's port-enable bit is the host's (USB 2.0 §11.5: a port
        // is enabled by the reset the host drives), and rsemu's bus keeps it
        // outside the machine: the controller's own load sets it from its
        // host-mode registers, which say nothing for a gadget's port.
        w.bool(self.bus.enabled(0));
        match &self.xfer {
            Some(x) => {
                let mut b = Vec::new();
                x.save(&mut b).map_err(|e| {
                    Error::State(alloc::format!("the USB host's control transfer: {e}"))
                })?;
                w.bool(true);
                w.bytes(&b);
            }
            None => w.bool(false),
        }
        Ok(())
    }

    /// Read what [`UsbHost::save`] wrote. Call after the machine is loaded
    /// (the device controller re-attaches its gadget from its registers).
    pub(crate) fn load(&mut self, r: &mut Reader<'_>) -> Result<()> {
        let (tag, n) = (r.u8()?, r.u8()?);
        self.phase = match tag {
            0 => Phase::Detached,
            1 => Phase::Device,
            2 => Phase::Address,
            3 => Phase::AddressRecovery(n),
            4 => Phase::ConfigHead,
            5 => Phase::Config,
            6 => Phase::Configure,
            7 => Phase::Ready,
            8 => Phase::Reset(n),
            t if t >= 9 && usize::from(t - 9) < FAILED_DURING.len() => {
                Phase::Failed(FAILED_DURING[usize::from(t - 9)], status_from(n)?)
            }
            t => return Err(Error::State(alloc::format!("a USB host phase {t}"))),
        };
        self.max0 = r.u16()?;
        self.device = r.bytes()?.to_vec();
        self.config = r.bytes()?.to_vec();
        self.ep_in = r.opt_u8()?;
        self.ep_out = r.opt_u8()?;
        self.class = r.opt_u8()?;
        let n = r.u32()?;
        self.outgoing.clear();
        for _ in 0..n {
            self.outgoing.push(r.bytes()?.to_vec());
        }
        self.received = r.bytes()?.to_vec();
        self.naks = r.u32()?;
        self.tries = r.u8()?;
        let e = r.str()?;
        self.last_error = r.bool()?.then_some(e);
        let enabled = r.bool()?;
        self.bus.set_enabled(0, enabled);
        self.xfer = if r.bool()? {
            let b = r.bytes()?;
            Some(
                ControlTransfer::load(&mut SliceSource::new(b)).map_err(|e| {
                    Error::State(alloc::format!("the USB host's control transfer: {e}"))
                })?,
            )
        } else {
            None
        };
        Ok(())
    }

    /// Move packets on the endpoints of interface `n` from now on (until the
    /// device is enumerated again): false if the configuration has no such
    /// interface with an IN and an OUT endpoint.
    #[cfg_attr(not(feature = "bitbox"), allow(dead_code))]
    pub(crate) fn select_interface(&mut self, n: u8) -> bool {
        match interface_endpoints(&self.config, n) {
            (Some(i), Some(o)) => {
                (self.ep_in, self.ep_out) = (Some(i), Some(o));
                true
            }
            _ => false,
        }
    }

    /// The endpoints to move packets on: see [`endpoints`].
    fn find_endpoints(&mut self, cfg: &[u8]) {
        (self.ep_in, self.ep_out) = endpoints(cfg, self.class);
    }

    fn traffic(&mut self) {
        if let (Some(ep), false) = (self.ep_out, self.outgoing.is_empty()) {
            let c = self.bus.write(ADDRESS, ep, &self.outgoing[0]);
            if c.status == Status::Ack {
                self.outgoing.remove(0);
            }
        }
        if let Some(ep) = self.ep_in {
            let mut buf = [0u8; 64];
            let c = self.bus.read(ADDRESS, ep, &mut buf);
            if c.status == Status::Ack {
                self.received
                    .extend_from_slice(&buf[..(c.len as usize).min(64)]);
            }
        }
    }
}

/// What a failed enumeration was doing ([`Phase::Failed`]), by index for a
/// save state.
const FAILED_DURING: [&str; 4] = [
    "device descriptor",
    "set address",
    "configuration descriptor",
    "set configuration",
];

fn status_code(s: Status) -> u8 {
    match s {
        Status::Ack => 0,
        Status::Nak => 1,
        Status::Stall => 2,
        Status::NoDevice => 3,
        Status::Babble => 4,
        Status::Error => 5,
    }
}

fn status_from(n: u8) -> Result<Status> {
    Ok(match n {
        0 => Status::Ack,
        1 => Status::Nak,
        2 => Status::Stall,
        3 => Status::NoDevice,
        4 => Status::Babble,
        5 => Status::Error,
        _ => return Err(Error::State(alloc::format!("a USB status {n}"))),
    })
}

/// The IN and OUT endpoint numbers to move packets on, from a configuration
/// descriptor set (USB 2.0 §9.6.5: an interface descriptor is type 4 with
/// `bInterfaceClass` at +5; §9.6.6: an endpoint descriptor is type 5 with
/// `bEndpointAddress` at +2, bit 7 set for IN). With `class`, the first IN
/// and OUT endpoints of the first interface of that class that has both; if
/// none does, or without `class`, the first IN and the first OUT endpoint of
/// the configuration.
pub(crate) fn endpoints(cfg: &[u8], class: Option<u8>) -> (Option<u8>, Option<u8>) {
    // (interface class, IN, OUT) per interface, in order.
    let mut ifaces: Vec<(Option<u8>, Option<u8>, Option<u8>)> = alloc::vec![(None, None, None)];
    let mut at = 0;
    while at + 2 <= cfg.len() {
        let len = usize::from(cfg[at]);
        if len < 2 {
            break;
        }
        match cfg[at + 1] {
            4 if at + 5 < cfg.len() => ifaces.push((Some(cfg[at + 5]), None, None)),
            5 if at + 2 < cfg.len() => {
                let ep = cfg[at + 2];
                if let Some(cur) = ifaces.last_mut() {
                    if ep & 0x80 != 0 {
                        cur.1.get_or_insert(ep & 0x0F);
                    } else {
                        cur.2.get_or_insert(ep & 0x0F);
                    }
                }
            }
            _ => {}
        }
        at += len;
    }
    if let Some(c) = class
        && let Some(&(_, i, o)) = ifaces
            .iter()
            .find(|(k, i, o)| *k == Some(c) && i.is_some() && o.is_some())
    {
        return (i, o);
    }
    (
        ifaces.iter().find_map(|f| f.1),
        ifaces.iter().find_map(|f| f.2),
    )
}

/// The first IN and OUT endpoint numbers of interface `n` (its
/// `bInterfaceNumber`, at +2 of the interface descriptor, USB 2.0 §9.6.5;
/// alternate settings other than 0 are skipped).
#[cfg_attr(not(feature = "bitbox"), allow(dead_code))]
pub(crate) fn interface_endpoints(cfg: &[u8], n: u8) -> (Option<u8>, Option<u8>) {
    let (mut inside, mut ep_in, mut ep_out) = (false, None, None);
    let mut at = 0;
    while at + 2 <= cfg.len() {
        let len = usize::from(cfg[at]);
        if len < 2 {
            break;
        }
        match cfg[at + 1] {
            4 if at + 3 < cfg.len() => inside = cfg[at + 2] == n && cfg[at + 3] == 0,
            5 if inside && at + 2 < cfg.len() => {
                let ep = cfg[at + 2];
                if ep & 0x80 != 0 {
                    ep_in.get_or_insert(ep & 0x0F);
                } else {
                    ep_out.get_or_insert(ep & 0x0F);
                }
            }
            _ => {}
        }
        at += len;
    }
    (ep_in, ep_out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rsemu::bus::usb::Speed;
    use rsemu::bus::usb::descriptor::{ConfigurationDescriptor, Descriptors, DeviceDescriptor};
    use rsemu::bus::usb::function::{Function, Peripheral};

    /// A vendor device with an 8-byte control endpoint (so the descriptors
    /// take several data packets) and one interrupt pair; stateless beyond
    /// its control pipe, whose state rsemu's `Endpoint0::save` carries.
    #[derive(Debug)]
    struct Gadget(Descriptors);

    impl Function for Gadget {
        fn descriptors(&self) -> &Descriptors {
            &self.0
        }
        fn speed(&self) -> Speed {
            Speed::Full
        }
    }

    fn gadget() -> (Arc<UsbBus>, Arc<Peripheral>) {
        let device = DeviceDescriptor {
            usb: 0x0200,
            class: 0,
            subclass: 0,
            protocol: 0,
            max_packet0: 8,
            vendor: 0x1209,
            product: 0x0001,
            device: 0x0100,
            manufacturer: 0,
            product_name: 0,
            serial: 0,
            configurations: 1,
        };
        let config = ConfigurationDescriptor {
            interfaces: 1,
            value: 1,
            name: 0,
            attributes: ConfigurationDescriptor::RESERVED,
            max_power: 50,
        };
        let body = [
            9, 4, 0, 0, 2, 0xFF, 0, 0, 0, // interface 0: vendor
            7, 5, 0x81, 3, 64, 0, 1, // interrupt IN 1
            7, 5, 0x01, 3, 64, 0, 1, // interrupt OUT 1
        ];
        let d = Descriptors::new()
            .with_device(&device)
            .configuration(&config, &body);
        let p = Arc::new(Peripheral::new(Arc::new(Gadget(d))));
        let bus = Arc::new(UsbBus::new(1));
        bus.attach(0, p.clone()).unwrap();
        (bus, p)
    }

    /// Host and device saved together, as a board's save does.
    fn save(h: &UsbHost, p: &Peripheral) -> Vec<u8> {
        let mut w = Writer::new();
        h.save(&mut w).unwrap();
        let mut dev = Vec::new();
        p.endpoint0().save(&mut dev).unwrap();
        w.bytes(&dev);
        w.into_vec()
    }

    /// Saved at every frame of the enumeration — a control transfer under
    /// way at most of them — and loaded into a fresh host and device, the
    /// host runs on to the very state of the one that ran straight through.
    #[test]
    fn a_save_mid_enumeration_runs_on_identically() {
        let (bus, p) = gadget();
        let mut straight = UsbHost::new(bus);
        let mut states = Vec::new();
        let mut in_flight = 0;
        for _ in 0..40 {
            straight.frame();
            in_flight += usize::from(straight.xfer.is_some());
            states.push(save(&straight, &p));
        }
        assert!(straight.ready(), "{}", straight.describe());
        assert!(in_flight > 0);
        let end = save(&straight, &p);
        for (i, s) in states.iter().enumerate() {
            let (bus, q) = gadget();
            let mut h = UsbHost::new(bus);
            let mut r = Reader::new(s);
            h.load(&mut r).unwrap();
            q.endpoint0()
                .load(&mut SliceSource::new(r.bytes().unwrap()))
                .unwrap();
            for _ in i + 1..40 {
                h.frame();
            }
            assert!(save(&h, &q) == end, "saved after frame {i}");
        }
    }

    /// A mass-storage interface (bulk 0x81/0x02), then a HID interface
    /// (interrupt 0x83/0x04).
    const MSC_THEN_HID: &[u8] = &[
        9, 2, 55, 0, 2, 1, 0, 0x80, 50, // configuration
        9, 4, 0, 0, 2, 0x08, 6, 0x50, 0, // interface 0: mass storage
        7, 5, 0x81, 2, 64, 0, 0, // bulk IN 1
        7, 5, 0x02, 2, 64, 0, 0, // bulk OUT 2
        9, 4, 1, 0, 2, 0x03, 0, 0, 0, // interface 1: HID
        7, 5, 0x83, 3, 64, 0, 1, // interrupt IN 3
        7, 5, 0x04, 3, 64, 0, 1, // interrupt OUT 4
    ];

    #[test]
    fn the_first_endpoints_by_default() {
        assert_eq!(endpoints(MSC_THEN_HID, None), (Some(1), Some(2)));
    }

    #[test]
    fn the_named_class_when_asked() {
        assert_eq!(endpoints(MSC_THEN_HID, Some(0x03)), (Some(3), Some(4)));
        // No interface of that class: the first endpoints, as by default.
        assert_eq!(endpoints(MSC_THEN_HID, Some(0xFF)), (Some(1), Some(2)));
        assert_eq!(endpoints(&[], Some(0x03)), (None, None));
    }

    #[test]
    fn an_interface_by_number() {
        assert_eq!(interface_endpoints(MSC_THEN_HID, 1), (Some(3), Some(4)));
        assert_eq!(interface_endpoints(MSC_THEN_HID, 0), (Some(1), Some(2)));
        assert_eq!(interface_endpoints(MSC_THEN_HID, 2), (None, None));
    }
}
