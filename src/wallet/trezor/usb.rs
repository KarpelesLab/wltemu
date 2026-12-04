//! The host end of a Trezor's USB link, shared by every board: a small USB
//! host that enumerates what the firmware presents and then moves 64-byte
//! packets on its first IN and OUT endpoints ([`crate::wallet::Wallet::usb_send`],
//! [`crate::wallet::Wallet::usb_take`]). Moved here from the Model One's
//! module (`trezor/t1.rs`) so the Model T uses the same one.

use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;

use rsemu::bus::usb::host::{self as usbhost, ControlTransfer, Progress};
use rsemu::bus::usb::{DeviceAddress, Status, UsbBus};

/// How often the host side looks at the bus: the 1 ms of a full-speed frame
/// (USB 2.0 §8.4.3.1). Interrupt endpoints are polled at most this often.
pub(crate) const FRAME_NS: u64 = 1_000_000;

/// The address the host gives the device.
const ADDRESS: DeviceAddress = DeviceAddress(1);

/// Where the host is in bringing the device up (USB 2.0 §9.1.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    /// Nothing on the port yet.
    Detached,
    /// Asking the default address for its device descriptor.
    Device,
    /// `SET_ADDRESS`.
    Address,
    /// Collecting `SET_ADDRESS`'s status stage at the new address (the
    /// rsemu#98 workaround, see [`UsbHost::control`]).
    AddressStatus,
    /// Reading the configuration descriptor (all of it).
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
/// Trezor protocol framing on top is the caller's (rsemu's `bus::usb::host`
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
    pub(crate) outgoing: Vec<Vec<u8>>,
    pub(crate) received: Vec<u8>,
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
            outgoing: Vec::new(),
            received: Vec::new(),
        }
    }

    pub(crate) fn describe(&self) -> String {
        match self.phase {
            Phase::Detached => String::from(" usb=detached"),
            Phase::Ready if self.device.len() >= 12 => {
                let vid = u16::from_le_bytes([self.device[8], self.device[9]]);
                let pid = u16::from_le_bytes([self.device[10], self.device[11]]);
                alloc::format!(" usb={vid:04x}:{pid:04x} configured")
            }
            p => alloc::format!(" usb={p:?}").to_lowercase(),
        }
    }

    /// One frame's worth of host activity.
    pub(crate) fn frame(&mut self) {
        if !self.bus.connected(0) {
            if self.phase != Phase::Detached {
                *self = UsbHost::new(Arc::clone(&self.bus));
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
            Phase::AddressStatus => {
                // The zero-length status `IN` the firmware queued, read where
                // the device now answers.
                if self.bus.read(ADDRESS, 0, &mut []).status == Status::Ack {
                    self.start(Phase::Config, usbhost::get_descriptor(2, 0, 255), None);
                }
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
        for _ in 0..16 {
            progress = x.step(&self.bus, addr, self.max0);
            if progress != Progress::Moved {
                break;
            }
        }
        match progress {
            Progress::Done => {}
            // rsemu's `dwc2` (variant "f4") starts answering at the new
            // address on the `DCFG.DAD` write, before the status stage, so
            // the status `IN` to address 0 finds nobody (rsemu#98). The
            // request did take effect when the device is at its new address:
            // go on. Remove with rsemu#98.
            Progress::Failed(Status::NoDevice)
                if self.phase == Phase::Address && self.bus.find(ADDRESS).is_some() =>
            {
                self.xfer = None;
                self.phase = Phase::AddressStatus;
                return;
            }
            Progress::Failed(status) => {
                let during = match self.phase {
                    Phase::Device => "device descriptor",
                    Phase::Address => "set address",
                    Phase::Config => "configuration descriptor",
                    _ => "set configuration",
                };
                self.phase = Phase::Failed(during, status);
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
                self.start(Phase::Config, usbhost::get_descriptor(2, 0, 255), None);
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

    /// The first IN and first OUT endpoint of the configuration (USB 2.0
    /// §9.6.6: descriptor type 5, address at +2).
    fn find_endpoints(&mut self, cfg: &[u8]) {
        let mut at = 0;
        while at + 2 <= cfg.len() {
            let len = usize::from(cfg[at]);
            if len < 2 {
                break;
            }
            if cfg[at + 1] == 5 && at + 2 < cfg.len() {
                let ep = cfg[at + 2];
                if ep & 0x80 != 0 {
                    self.ep_in.get_or_insert(ep & 0x0F);
                } else {
                    self.ep_out.get_or_insert(ep & 0x0F);
                }
            }
            at += len;
        }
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
