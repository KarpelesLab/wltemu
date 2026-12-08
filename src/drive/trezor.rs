//! The host side of the Trezor wire protocol, spoken natively: what a host
//! tool does over USB, done by the scenario itself, so a run needs nothing
//! installed beside wltemu and the browser can do the same.
//!
//! Framing, as observed on the emulated interrupt endpoint and on trezorlib's
//! UDP transport (docs/automation.md, `udp:`; no Trezor source read): a
//! message is `##`, its type (u16, big-endian), its length (u32,
//! big-endian) and its protobuf payload, cut into 64-byte reports that each
//! start with `?` (63 bytes of message per report, the last zero-padded).
//!
//! The schema ([`schema`]) was learned from a published firmware image
//! (docs/wallets/trezor.md, *Wire protocol*), never from Trezor's source.
//!
//! A [`Session`] is a driver [`Attachment`]: pumped every millisecond of
//! virtual time, it sends what the scenario queued, reassembles what the
//! device answers, and does what any host does without being asked:
//! `ButtonAck` for a `ButtonRequest` (the device then waits for its own
//! button, which the scenario presses), the passphrase for a
//! `PassphraseRequest` when one is set. Every message both ways is kept
//! in [`Session::history`], for a log or a web page.

use alloc::collections::VecDeque;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

use super::Attachment;
use super::proto::{self, Fields, Schema, Value};
use crate::wallet::Wallet;

pub mod live;
pub mod matrix;
pub mod schema;
#[cfg(feature = "btc")]
pub mod sign;
pub mod update;

/// The bytes of one message on the wire: 64-byte reports.
pub fn frame(wire_id: u16, payload: &[u8]) -> Vec<u8> {
    let mut msg = b"##".to_vec();
    msg.extend_from_slice(&wire_id.to_be_bytes());
    msg.extend_from_slice(&(payload.len() as u32).to_be_bytes());
    msg.extend_from_slice(payload);
    let mut out = Vec::with_capacity(msg.len().div_ceil(63) * 64);
    for chunk in msg.chunks(63) {
        out.push(b'?');
        out.extend_from_slice(chunk);
        out.resize(out.len().next_multiple_of(64), 0);
    }
    out
}

/// Reassembles messages from reports.
#[derive(Debug, Default)]
pub struct Reassembly {
    buf: Vec<u8>,
    /// Type and length of the message being collected.
    head: Option<(u16, usize)>,
    pending: Vec<u8>,
}

impl Reassembly {
    /// Feed bytes as the device sent them; every message completed.
    pub fn feed(&mut self, bytes: &[u8]) -> Vec<(u16, Vec<u8>)> {
        self.pending.extend_from_slice(bytes);
        let mut done = Vec::new();
        while self.pending.len() >= 64 {
            let report: Vec<u8> = self.pending.drain(..64).collect();
            if report[0] != b'?' {
                continue;
            }
            match self.head {
                None if report.starts_with(b"?##") => {
                    let id = u16::from_be_bytes([report[3], report[4]]);
                    let len = u32::from_be_bytes([report[5], report[6], report[7], report[8]]);
                    self.head = Some((id, len as usize));
                    self.buf.clear();
                    self.buf.extend_from_slice(&report[9..]);
                }
                None => continue,
                Some(_) => self.buf.extend_from_slice(&report[1..]),
            }
            if let Some((id, len)) = self.head
                && self.buf.len() >= len
            {
                self.buf.truncate(len);
                done.push((id, core::mem::take(&mut self.buf)));
                self.head = None;
            }
        }
        done
    }

    /// Nothing half-received: no partial report or message held.
    pub fn is_idle(&self) -> bool {
        self.head.is_none() && self.pending.is_empty()
    }
}

/// Which way a message went.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dir {
    /// Host to device.
    Out,
    /// Device to host.
    In,
}

/// One message, as kept in [`Session::history`].
#[derive(Clone, Debug)]
pub struct Logged {
    /// Which way.
    pub dir: Dir,
    /// Virtual time it was queued or completed, in nanoseconds since the
    /// session started.
    pub at_ns: u64,
    /// The message type's name (`#<id>` when the schema lacks it).
    pub name: String,
    /// Its wire type.
    pub wire_id: u16,
    /// Its fields.
    pub fields: Fields,
    /// Whether the session answered it by itself.
    pub auto: bool,
}

impl Logged {
    /// `-> Name {fields}` / `<- Name {fields}`, for logs.
    pub fn line(&self) -> String {
        let arrow = if self.dir == Dir::Out { "->" } else { "<-" };
        let auto = if self.auto { " (auto)" } else { "" };
        format!(
            "trezor {arrow} {} {}{auto}",
            self.name,
            Value::Msg(self.fields.clone()).text()
        )
    }
}

/// A host session with the device.
#[derive(Debug)]
pub struct Session {
    schema: &'static Schema,
    out: VecDeque<(u16, Vec<u8>)>,
    rx: Reassembly,
    /// Messages from the device the scenario has not consumed, oldest first.
    pub inbox: VecDeque<Logged>,
    /// Every message both ways.
    pub history: Vec<Logged>,
    /// Lines not yet given to the scenario's log.
    pub log: Vec<String>,
    /// Answer `ButtonRequest` with `ButtonAck` (on by default).
    pub auto_button_ack: bool,
    /// Answer `PassphraseRequest` with this passphrase, when set.
    pub passphrase: Option<String>,
    /// Answer `TxRequest` from this transaction, when set (`SignTx`).
    #[cfg(feature = "btc")]
    pub sign: Option<sign::SignPlan>,
    /// Answer `FirmwareRequest` from this image, when set ([`Session::start_upload`]).
    pub upload: Option<update::Upload>,
    now_ns: u64,
    /// History entries [`Session::take_new`] has not returned yet.
    reported: usize,
}

impl Session {
    /// A session speaking `schema` ([`schema::SCHEMA`] for Trezor).
    pub fn new(schema: &'static Schema) -> Session {
        Session {
            schema,
            out: VecDeque::new(),
            rx: Reassembly::default(),
            inbox: VecDeque::new(),
            history: Vec::new(),
            log: Vec::new(),
            auto_button_ack: true,
            passphrase: None,
            #[cfg(feature = "btc")]
            sign: None,
            upload: None,
            now_ns: 0,
            reported: 0,
        }
    }

    /// The schema.
    pub fn schema(&self) -> &'static Schema {
        self.schema
    }

    /// The message called `name`: the schema's, or one of the bootloader's
    /// ([`update::MESSAGES`]).
    pub fn message(&self, name: &str) -> Option<&'static proto::Message> {
        self.schema.message(name).or_else(|| update::message(name))
    }

    /// Install `image` through the bootloader: send `FirmwareErase` with its
    /// length, then answer each `FirmwareRequest` with the bytes it asks for,
    /// by itself; the bootloader's final `Success` or `Failure` reaches the
    /// inbox ([`update`]).
    pub fn start_upload(&mut self, image: Vec<u8>) -> Result<(), String> {
        let u = update::Upload::new(image);
        let erase = u.erase();
        self.upload = Some(u);
        self.send("FirmwareErase", erase)
    }

    /// Queue message `name` with `fields`; it goes out at the next pump
    /// once the device is configured.
    pub fn send(&mut self, name: &str, fields: Fields) -> Result<(), String> {
        self.send_as(name, fields, false)
    }

    /// Queue a message the schema does not define, by wire id (`#78`), with
    /// its payload as is: for messages older releases use that the schema,
    /// learned from a later image, no longer has.
    pub fn send_raw(&mut self, id: u16, payload: Vec<u8>) {
        let l = Logged {
            dir: Dir::Out,
            at_ns: self.now_ns,
            name: format!("#{id}"),
            wire_id: id,
            fields: alloc::vec![("raw".to_string(), Value::Bytes(payload.clone()))],
            auto: false,
        };
        self.log.push(l.line());
        self.history.push(l);
        self.out.push_back((id, payload));
    }

    fn send_as(&mut self, name: &str, fields: Fields, auto: bool) -> Result<(), String> {
        let m = self
            .message(name)
            .ok_or_else(|| format!("unknown message {name}"))?;
        let id = m
            .wire_id
            .ok_or_else(|| format!("{name} is not a wire message"))?;
        let payload = proto::encode(self.schema, m, &fields)?;
        let l = Logged {
            dir: Dir::Out,
            at_ns: self.now_ns,
            name: name.to_string(),
            wire_id: id,
            fields,
            auto,
        };
        self.log.push(l.line());
        self.history.push(l);
        self.out.push_back((id, payload));
        Ok(())
    }

    /// Take the oldest unconsumed message from the device.
    pub fn take(&mut self) -> Option<Logged> {
        self.inbox.pop_front()
    }

    /// History entries added since the last call (for streaming to a UI).
    pub fn take_new(&mut self) -> &[Logged] {
        let from = self.reported;
        self.reported = self.history.len();
        &self.history[from..]
    }

    /// A `TxRequest` while a [`sign::SignPlan`] is set: answered from it;
    /// `TXFINISHED` goes to the inbox with the signed transaction added as
    /// its `signed_tx` field. Whether it was handled.
    #[cfg(feature = "btc")]
    fn tx_request(&mut self, l: &Logged) -> bool {
        let Some(plan) = self.sign.as_mut() else {
            return false;
        };
        match plan.answer(&l.fields) {
            Ok(Some((name, f))) => {
                if let Err(e) = self.send_as(name, f, true) {
                    self.log
                        .push(format!("trezor: cannot answer TxRequest: {e}"));
                }
            }
            Ok(None) => {
                let mut done = l.clone();
                done.fields.push((
                    "signed_tx".to_string(),
                    Value::Bytes(plan.serialized.clone()),
                ));
                self.inbox.push_back(done);
            }
            Err(e) => {
                self.log.push(format!("trezor: TxRequest: {e}"));
                self.inbox.push_back(l.clone());
            }
        }
        true
    }

    /// A message from the device during an upload ([`update::Upload::reply`]):
    /// whether the session took it (answered it). The bootloader's verdict
    /// ends the upload and is passed on.
    fn upload_reply(&mut self, l: &Logged) -> bool {
        let Some(u) = self.upload.as_mut() else {
            return false;
        };
        match u.reply(&l.name, &l.fields) {
            Ok(update::Step::Send(fields, shown)) => {
                let m = update::message("FirmwareUpload").expect("defined");
                let id = m.wire_id.expect("a wire message");
                match proto::encode(self.schema, m, &fields) {
                    Ok(payload) => {
                        // Logged with the payload's size, not its bytes.
                        let out = Logged {
                            dir: Dir::Out,
                            at_ns: self.now_ns,
                            name: m.name.to_string(),
                            wire_id: id,
                            fields: shown,
                            auto: true,
                        };
                        self.log.push(out.line());
                        self.history.push(out);
                        self.out.push_back((id, payload));
                    }
                    Err(e) => self.log.push(format!("trezor: FirmwareUpload: {e}")),
                }
                true
            }
            Ok(update::Step::Done) => {
                self.log.push(format!(
                    "trezor: firmware upload over: {} of {} bytes in {} piece(s)",
                    u.sent,
                    u.image.len(),
                    u.pieces
                ));
                self.upload = None;
                false
            }
            Ok(update::Step::Pass) => false,
            Err(e) => {
                self.log.push(format!("trezor: {e}"));
                self.upload = None;
                false
            }
        }
    }

    fn received(&mut self, id: u16, payload: &[u8]) {
        let known = self
            .schema
            .by_wire_id(id)
            .or_else(|| update::by_wire_id(id));
        let (name, fields) = match known {
            Some(m) => match proto::decode(self.schema, m, payload) {
                Ok(f) => (m.name.to_string(), f),
                Err(e) => {
                    self.log
                        .push(format!("trezor <- {} undecodable: {e}", m.name));
                    let raw = alloc::vec![("raw".to_string(), Value::Bytes(payload.to_vec()))];
                    (m.name.to_string(), raw)
                }
            },
            None => (
                format!("#{id}"),
                alloc::vec![("raw".to_string(), Value::Bytes(payload.to_vec()))],
            ),
        };
        let auto = match name.as_str() {
            "ButtonRequest" if self.auto_button_ack => Some(("ButtonAck", Vec::new())),
            "PassphraseRequest" => self.passphrase.clone().map(|p| {
                (
                    "PassphraseAck",
                    alloc::vec![("passphrase".to_string(), Value::Str(p))],
                )
            }),
            _ => None,
        };
        #[cfg(feature = "btc")]
        let signing = name == "TxRequest" && self.sign.is_some();
        #[cfg(not(feature = "btc"))]
        let signing = false;
        // During an upload the bootloader's requests (and the Model One's
        // `Success` to the erase) are the session's.
        let uploading = self
            .upload
            .as_ref()
            .is_some_and(|u| name == "FirmwareRequest" || (name == "Success" && u.pieces == 0));
        let signing = signing || uploading;
        let l = Logged {
            dir: Dir::In,
            at_ns: self.now_ns,
            name,
            wire_id: id,
            fields,
            auto: auto.is_some() || signing,
        };
        self.log.push(l.line());
        self.history.push(l.clone());
        if self.upload.is_some() && self.upload_reply(&l) {
            return;
        }
        #[cfg(feature = "btc")]
        if signing && self.tx_request(&l) {
            return;
        }
        match auto {
            Some((reply, f)) => {
                if let Err(e) = self.send_as(reply, f, true) {
                    self.log
                        .push(format!("trezor: cannot answer {}: {e}", l.name));
                }
            }
            None => self.inbox.push_back(l),
        }
    }

    /// Advance the session's clock (the driver's virtual time).
    pub fn tick(&mut self, ns: u64) {
        self.now_ns += ns;
    }

    /// The session's clock: virtual time since it started.
    pub fn clock_ns(&self) -> u64 {
        self.now_ns
    }

    /// Set the session's clock (a session re-created from a run state).
    pub fn set_clock_ns(&mut self, ns: u64) {
        self.now_ns = ns;
    }

    /// Why the session cannot be written into a run state now, if it
    /// cannot: only its settings and clock are kept, so it must hold
    /// nothing in flight (no message queued, half-received or not taken,
    /// no transaction being signed, no log line not yet given out).
    pub fn busy(&self) -> Option<String> {
        if !self.out.is_empty() {
            return Some(format!("{} message(s) queued to send", self.out.len()));
        }
        if !self.rx.is_idle() {
            return Some("a message half received".into());
        }
        if let Some(m) = self.inbox.front() {
            return Some(format!("{} received and not taken", m.name));
        }
        #[cfg(feature = "btc")]
        if self.sign.is_some() {
            return Some("a transaction being signed".into());
        }
        if self.upload.is_some() {
            return Some("a firmware upload".into());
        }
        if !self.log.is_empty() {
            return Some("log lines not given out".into());
        }
        None
    }
}

impl Attachment for Session {
    fn pump(&mut self, wallet: &mut dyn Wallet) -> Result<(), String> {
        self.tick(1_000_000);
        for (id, payload) in self.rx.feed(&wallet.usb_take()) {
            self.received(id, &payload);
        }
        if wallet.usb_ready()
            && let Some((id, payload)) = self.out.pop_front()
        {
            wallet.usb_send(&frame(id, &payload));
        }
        Ok(())
    }

    fn describe(&self) -> String {
        "trezor host session".into()
    }

    fn as_any(&mut self) -> Option<&mut dyn core::any::Any> {
        Some(self)
    }

    fn as_any_ref(&self) -> Option<&dyn core::any::Any> {
        Some(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_and_reassembles_long_messages() {
        let payload: Vec<u8> = (0..200u8).collect();
        let wire = frame(17, &payload);
        assert_eq!(wire.len(), 4 * 64);
        assert!(wire.starts_with(b"?##\x00\x11\x00\x00\x00\xc8"));
        let mut r = Reassembly::default();
        // In two arbitrary pieces, as a USB take might return them.
        let mut got = r.feed(&wire[..100]);
        assert!(got.is_empty());
        got = r.feed(&wire[100..]);
        assert_eq!(got, alloc::vec![(17, payload)]);
    }

    #[test]
    fn messages_the_schema_lacks_go_by_wire_id() {
        let mut s = Session::new(&schema::SCHEMA);
        s.send_raw(78, alloc::vec![1, 2]);
        assert_eq!(s.out.pop_front(), Some((78, alloc::vec![1, 2])));
        assert!(s.log[0].contains("#78"), "{:?}", s.log);
        s.received(77, &[9; 64]);
        let m = s.take().expect("an unknown message reaches the inbox");
        assert_eq!(m.name, "#77");
        assert_eq!(m.wire_id, 77);
    }

    #[test]
    fn an_upload_answers_the_bootloaders_requests_by_itself() {
        let mut s = Session::new(&schema::SCHEMA);
        let image: Vec<u8> = (0..=255u8).cycle().take(300).collect();
        s.start_upload(image.clone()).unwrap();
        // FirmwareErase {length: 300}.
        assert_eq!(s.out.pop_front(), Some((6, alloc::vec![0x08, 0xac, 0x02])));
        // FirmwareRequest {offset: 100, length: 50}.
        s.received(8, &[0x08, 100, 0x10, 50]);
        assert!(s.inbox.is_empty());
        let (id, payload) = s.out.pop_front().expect("answered");
        assert_eq!(id, 7);
        assert_eq!(payload[..2], [0x0a, 50]);
        assert_eq!(payload[2..], image[100..150]);
        assert!(
            s.log.iter().any(|l| l.contains("<50 bytes at 100>")),
            "{:?}",
            s.log
        );
        assert!(s.busy().is_some());
        // Success ends it and reaches the scenario.
        s.received(2, &[]);
        assert!(s.upload.is_none());
        assert_eq!(s.take().map(|m| m.name), Some("Success".into()));
    }

    #[test]
    fn an_empty_message_is_one_report() {
        let wire = frame(0, &[]);
        assert_eq!(wire.len(), 64);
        let mut r = Reassembly::default();
        assert_eq!(r.feed(&wire), alloc::vec![(0, Vec::new())]);
    }
}
