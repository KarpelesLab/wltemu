//! `onekey.ble`: the Classic and Classic 1S's Bluetooth / power co-processor,
//! at its serial protocol.
//!
//! The MCU talks to a second chip over USART2 (PA2/PA3, AF7). Its firmware is
//! not run here, so this is a **protocol-level model**, learned black-box from
//! what the MCU sends and how it reacts to answers (docs/wallets/onekey.md,
//! *BLE co-processor*). Nothing here is from OneKey's source.
//!
//! # Framing (observed)
//!
//! ```text
//! 5A A5  LEN_HI LEN_LO  CMD ARG...  XOR      LEN counts CMD .. XOR
//! ```
//!
//! `XOR` is the exclusive-or of every byte before it, `5A A5` included: the
//! Classic bootloader's `5A A5 00 04 04 01 01 FF`, `… 06 01 01 FD` and
//! `… 05 01 01 FE` all check out that way.
//!
//! # Commands
//!
//! | frame | who | answer |
//! |---|---|---|
//! | `04 01 01`, `05 01 01` | Classic bootloader, repeated | none modelled |
//! | `06 01 01` | get version | `06 05 "1.5.3"` [?] |
//! | `0B 00` | 1S application, first boot: get the public key | `0B 40` + X ‖ Y |
//! | `0B 01` | 1S application, first boot: lock the public key | `0B 01 00` (status 0: done) |
//! | `0C` + 16 bytes | 1S application, every boot: sign a challenge | `0C 40` + r ‖ s |
//! | `0F 01 01` | 1S application, version 1.5.3 on: get the hardware version | `0F 02` + 3300 LE [?] |
//!
//! The key is a secp256k1 key minted by the emulator from the board's
//! `seed` ([`Ble::public_key`]); the signature is ECDSA over the SHA-256 of
//! the 16 bytes, which the application checks against the public key it
//! pinned in its flash OTP on first boot (*from the image's code*;
//! docs/wallets/onekey.md, *BLE co-processor*). Everything else is not
//! modelled: the model records the frames ([`Ble::take_log`]) and a bring-up
//! tool can answer by hand ([`Ble::script_answer`]).

use alloc::boxed::Box;
use alloc::collections::VecDeque;
use alloc::string::{String, ToString};
use alloc::sync::Arc;
use alloc::vec;
use alloc::vec::Vec;

use purecrypto::ec::secp256k1_ecdsa::Secp256k1EcdsaPrivateKey;
use purecrypto::hash::{Sha256, sha256};
use rsemu::bus::uart::{LinkEnd, Side, links};
use rsemu::core::device::{Device, DeviceClass, PropertySpec, RealizeCtx, ResetKind};
use rsemu::core::props::{Props, ValueKind};
use rsemu::core::sched::{Budget, Consumed};
use rsemu::core::state::{ChunkReader, ChunkWriter, Sink, Source};
use rsemu::core::sync::{LockRank, Mutex};
use rsemu::host::chardev::CharDevice;
use rsemu::machine::validate::{ClassSchema, PropSchema};
use rsemu::machine::{Bindings, Instance};

/// The class name a board file writes.
pub const CLASS_NAME: &str = "onekey.ble";

/// The frame's start bytes.
const SYNC: [u8; 2] = [0x5A, 0xA5];
/// The longest frame kept whole; longer ones are dropped.
const MAX_FRAME: usize = 1024;

#[derive(Debug, Default)]
struct State {
    /// The co-processor's signing key (secp256k1, big-endian), minted from
    /// the board's seed.
    key: [u8; 32],
    /// Bytes from the MCU not yet framed.
    rx: Vec<u8>,
    /// Bytes on their way to the MCU.
    tx: VecDeque<u8>,
    /// Every complete frame from the MCU (payload: `CMD ..`, without the
    /// sync, length and checksum).
    log: Vec<Vec<u8>>,
    /// Bring-up: raw bytes to send after the next frame, in order.
    scripted: VecDeque<Vec<u8>>,
    /// The OneKey Pro's command set ([`super::blepro`]) instead of the
    /// Classic's.
    pro: bool,
}

impl State {
    /// Cut complete frames out of `rx`.
    fn frames(&mut self) {
        loop {
            let Some(at) = self.rx.windows(2).position(|w| w == SYNC) else {
                // Keep a trailing 0x5A: it may start the next frame.
                let keep = usize::from(self.rx.last() == Some(&SYNC[0]));
                let cut = self.rx.len() - keep;
                self.rx.drain(..cut);
                return;
            };
            self.rx.drain(..at);
            let Some(&[hi, lo]) = self.rx.get(2..4).map(|b| <&[u8; 2]>::try_from(b).unwrap())
            else {
                return;
            };
            let len = usize::from(u16::from_be_bytes([hi, lo]));
            if len == 0 || len > MAX_FRAME {
                self.rx.drain(..2);
                continue;
            }
            let Some(frame) = self.rx.get(..4 + len) else {
                return;
            };
            let (body, check) = frame.split_at(frame.len() - 1);
            if xor(body) == check[0] {
                let payload = frame[4..frame.len() - 1].to_vec();
                let reply = if self.pro {
                    super::blepro::answer(&self.key, &payload)
                } else {
                    answer(&self.key, &payload)
                };
                if self.log.len() < 4096 {
                    self.log.push(payload);
                }
                if let Some(scripted) = self.scripted.pop_front() {
                    self.tx.extend(scripted);
                } else if let Some(reply) = reply {
                    if self.pro {
                        self.tx.extend(super::blepro::frame(&reply));
                    } else {
                        self.tx.extend(self::frame(&reply));
                    }
                }
                self.rx.drain(..4 + len);
            } else {
                self.rx.drain(..2);
            }
        }
    }
}

/// The version string the model reports [?]: the co-processor's real
/// version is not known. The 1S application holds "1.5.1" and "1.5.3"
/// beside its "Please update BLE"; 1.5.3 is the newest it names.
pub const VERSION: &str = "1.5.3";

/// The hardware version the model reports [?]. The 1S application takes
/// only 984, 2072 or 3300 (anything else and it asks again); 984 selects
/// other assets in a few places (*from the image's code*). Which one a
/// given device reports is not known.
pub const HW_VERSION: u16 = 3300;

/// The co-processor's key from the board's seed: the SHA-256 of a label and
/// the seed, re-hashed until it is a valid scalar. Minted, never a real
/// device's (CLAUDE.md).
pub(super) fn mint_key(seed: u64) -> [u8; 32] {
    let mut m = b"wltemu onekey ble key".to_vec();
    m.extend_from_slice(&seed.to_le_bytes());
    let mut k = sha256(&m);
    while Secp256k1EcdsaPrivateKey::from_bytes(&k).is_err() {
        k = sha256(&k);
    }
    k
}

/// The public key (X ‖ Y) of `key`; `None` for a key out of range.
pub(super) fn public_key(key: &[u8; 32]) -> Option<[u8; 64]> {
    let sec1 = Secp256k1EcdsaPrivateKey::from_bytes(key)
        .ok()?
        .public_key()
        .to_sec1();
    let mut out = [0u8; 64];
    out.copy_from_slice(&sec1[1..]);
    Some(out)
}

/// The model's answer to a request, as a payload.
///
/// Answers carry `CMD LEN DATA..`: the 1S application reads an answer's
/// byte 4 as its command, byte 5 as the length of what follows
/// (docs/wallets/onekey.md, *BLE co-processor*). Requests are `CMD LEN
/// ARG..` for the queries, `CMD ARG..` for the key commands.
fn answer(key: &[u8; 32], request: &[u8]) -> Option<Vec<u8>> {
    match request {
        // Get version: the version string, at most 14 bytes.
        [0x06, 0x01, 0x01] => {
            let mut a = vec![0x06, VERSION.len() as u8];
            a.extend_from_slice(VERSION.as_bytes());
            Some(a)
        }
        // Get the public key: 64 bytes.
        [0x0B, 0x00] => {
            let mut a = vec![0x0B, 0x40];
            a.extend_from_slice(&public_key(key)?);
            Some(a)
        }
        // Lock the public key: a one-byte status, 0 for done.
        [0x0B, 0x01] => Some(vec![0x0B, 0x01, 0x00]),
        // Sign: ECDSA over SHA-256 of the bytes, r ‖ s.
        [0x0C, msg @ ..] => {
            let sig = Secp256k1EcdsaPrivateKey::from_bytes(key)
                .ok()?
                .sign::<Sha256>(msg)
                .ok()?;
            let mut a = vec![0x0C, 0x40];
            a.extend_from_slice(&sig.to_bytes());
            Some(a)
        }
        // Get the hardware version: two bytes, little-endian.
        [0x0F, 0x01, 0x01] => {
            let [lo, hi] = HW_VERSION.to_le_bytes();
            Some(vec![0x0F, 0x02, lo, hi])
        }
        _ => None,
    }
}

pub(super) fn xor(b: &[u8]) -> u8 {
    b.iter().fold(0, |a, b| a ^ b)
}

/// A frame for the wire around `payload` (`CMD ARG..`).
pub fn frame(payload: &[u8]) -> Vec<u8> {
    let mut f = SYNC.to_vec();
    f.extend_from_slice(&((payload.len() + 1) as u16).to_be_bytes());
    f.extend_from_slice(payload);
    f.push(xor(&f));
    f
}

/// The device.
#[derive(Debug)]
pub struct Ble {
    line: Arc<LinkEnd>,
    state: Mutex<State>,
}

impl Ble {
    fn new(props: &Props) -> rsemu::Result<Ble> {
        let mut r = props.reader();
        let link = r.require_str("link")?.to_string();
        let side = r.or_enum("side", "b", &["a", "b"])?;
        let seed = r.or("seed", 0x626c_655f_6b65_7931u64)?;
        let variant = r.or_enum("variant", "classic", &["classic", "pro"])?;
        let pro = variant == "pro";
        r.finish()?;
        let side = Side::parse(side).unwrap_or(Side::B);
        Ok(Ble {
            line: links::attach(props, &link)?.end(side),
            state: Mutex::with_rank(
                LockRank::DEVICE,
                State {
                    key: mint_key(seed),
                    pro,
                    ..State::default()
                },
            ),
        })
    }

    /// The co-processor's public key (X ‖ Y, secp256k1), minted from the
    /// board's seed: what the 1S application pins in its flash OTP.
    pub fn public_key(&self) -> [u8; 64] {
        public_key(&self.state.lock().key).expect("minted in range")
    }

    /// Bring-up: send `payload` (framed here) after the next frame from the
    /// MCU. For learning what the firmware accepts.
    pub fn script_answer(&self, payload: &[u8]) {
        self.state.lock().scripted.push_back(frame(payload));
    }

    /// Bring-up: send `bytes` as they are (no framing) after the next frame.
    pub fn script_raw(&self, bytes: &[u8]) {
        self.state.lock().scripted.push_back(bytes.to_vec());
    }

    /// The frames received so far (payloads), oldest first, and forget them.
    pub fn take_log(&self) -> Vec<Vec<u8>> {
        core::mem::take(&mut self.state.lock().log)
    }

    fn pump(&self) {
        let mut buf = [0u8; 256];
        let out: Vec<u8> = {
            let mut s = self.state.lock();
            loop {
                let n = self.line.read(&mut buf);
                if n == 0 {
                    break;
                }
                s.rx.extend_from_slice(&buf[..n]);
                s.frames();
            }
            s.tx.iter().copied().collect()
        };
        if out.is_empty() {
            return;
        }
        // Outside the lock: the far end may answer at once.
        let sent = self.line.write(&out);
        let mut s = self.state.lock();
        let sent = sent.min(s.tx.len());
        s.tx.drain(..sent);
    }
}

static CLASS: DeviceClass = DeviceClass {
    name: CLASS_NAME,
    version: 1,
    summary: "OneKey's Bluetooth / power co-processor at its serial protocol (protocol-level model)",
    properties: &[
        PropertySpec {
            name: "link",
            kind: ValueKind::Str,
            required: true,
            summary: "the serial link to the MCU's USART, by name",
        },
        PropertySpec {
            name: "side",
            kind: ValueKind::Str,
            required: false,
            summary: "which end of the link this is (default \"b\")",
        },
        PropertySpec {
            name: "seed",
            kind: ValueKind::Uint,
            required: false,
            summary: "mints its signing key (by the emulator, per device)",
        },
        PropertySpec {
            name: "variant",
            kind: ValueKind::Str,
            required: false,
            summary: "`classic` (the Classic and Classic 1S, default) or `pro` (the OneKey Pro's command set)",
        },
    ],
    construct: |props| Ok(Box::new(Ble::new(props)?)),
};

impl Device for Ble {
    fn class(&self) -> &'static DeviceClass {
        &CLASS
    }

    fn realize(&self, _ctx: &mut RealizeCtx<'_>) -> rsemu::Result<()> {
        Ok(())
    }

    fn reset(&self, kind: ResetKind) {
        if kind.is_power_on() {
            let mut s = self.state.lock();
            s.rx.clear();
            s.tx.clear();
            s.log.clear();
        }
    }

    fn is_runnable(&self) -> bool {
        true
    }

    fn run(&self, budget: Budget) -> Consumed {
        self.pump();
        Consumed::new(budget.ticks)
    }

    fn save(&self, w: &mut ChunkWriter<'_>) -> rsemu::Result<()> {
        {
            let s = self.state.lock();
            w.write_bytes(&s.rx)?;
            let tx: Vec<u8> = s.tx.iter().copied().collect();
            w.write_bytes(&tx)?;
        }
        // What the MCU sent and the model has not read yet.
        rsemu::bus::uart::save_in_flight(Some(&self.line), w)
    }

    fn load(&self, r: &mut ChunkReader<'_>) -> rsemu::Result<()> {
        let rx = r.read_bytes()?.to_vec();
        let tx = r.read_bytes()?.iter().copied().collect();
        rsemu::bus::uart::load_in_flight(Some(&self.line), r)?;
        let mut s = self.state.lock();
        s.rx = rx;
        s.tx = tx;
        Ok(())
    }
}

impl Instance for Ble {}

/// Add the class to a build. `keep` sees every instance constructed.
pub fn install(
    registry: &mut rsemu::core::Registry,
    classes: &mut rsemu::machine::validate::ClassTable,
    bindings: &mut Bindings,
    keep: impl Fn(&Arc<Ble>) + Send + Sync + 'static,
) -> rsemu::Result<()> {
    registry.add(&CLASS)?;
    classes.insert(
        ClassSchema::new(CLASS_NAME)
            .prop(PropSchema::new("link", ValueKind::Str).required())
            .prop(PropSchema::new("side", ValueKind::Str))
            .prop(PropSchema::new("seed", ValueKind::Uint))
            .prop(PropSchema::new("variant", ValueKind::Str)),
    );
    bindings.bind(CLASS_NAME, move |props| {
        let dev = Arc::new(Ble::new(props)?);
        keep(&dev);
        Ok(dev)
    })
}

/// A payload as one log line: `06 01 01`.
pub fn describe(payload: &[u8]) -> String {
    let mut s = String::new();
    for (i, b) in payload.iter().enumerate() {
        if i > 0 {
            s.push(' ');
        }
        s += &alloc::format!("{b:02x}");
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_match_the_captured_ones() {
        assert_eq!(
            frame(&[0x06, 0x01, 0x01]),
            [0x5A, 0xA5, 0x00, 0x04, 0x06, 0x01, 0x01, 0xFD]
        );
        assert_eq!(frame(&[0x04, 0x01, 0x01])[7], 0xFF);
        let mut s = State::default();
        s.rx.extend_from_slice(&[0x00, 0x5A]);
        s.frames();
        s.rx.extend_from_slice(&frame(&[0x05, 0x01, 0x01])[1..]);
        s.frames();
        assert_eq!(s.log, [vec![0x05, 0x01, 0x01]]);
    }

    #[test]
    fn the_version_request_is_answered_with_the_version() {
        let mut s = State::default();
        s.rx.extend_from_slice(&frame(&[0x06, 0x01, 0x01]));
        s.frames();
        let tx: Vec<u8> = s.tx.iter().copied().collect();
        // 5A A5, LEN = CMD + LEN + "1.5.3" + XOR, then CMD 06, LEN 05.
        assert_eq!(&tx[..6], &[0x5A, 0xA5, 0x00, 0x08, 0x06, 0x05]);
        assert_eq!(&tx[6..11], VERSION.as_bytes());
        assert_eq!(tx[11], xor(&tx[..11]));
        // The key commands: the public key, its lock, a signature that
        // verifies against it over SHA-256 of the challenge.
        let key = mint_key(1);
        let pk = answer(&key, &[0x0B, 0x00]).unwrap();
        assert_eq!(&pk[..2], &[0x0B, 0x40]);
        assert_eq!(answer(&key, &[0x0B, 0x01]), Some(vec![0x0B, 0x01, 0x00]));
        let sig = answer(
            &key,
            &[0x0C, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16],
        )
        .unwrap();
        assert_eq!(&sig[..2], &[0x0C, 0x40]);
        let mut sec1 = vec![0x04];
        sec1.extend_from_slice(&pk[2..]);
        let pubkey =
            purecrypto::ec::secp256k1_ecdsa::Secp256k1EcdsaPublicKey::from_sec1(&sec1).unwrap();
        let sig = purecrypto::ec::secp256k1_ecdsa::Secp256k1EcdsaSignature::from_bytes(
            sig[2..].try_into().unwrap(),
        );
        assert!(
            pubkey
                .verify::<Sha256>(&(1..=16).collect::<Vec<u8>>(), &sig)
                .is_ok()
        );
        assert_eq!(
            answer(&key, &[0x0F, 0x01, 0x01]),
            Some(vec![0x0F, 0x02, 0xE4, 0x0C])
        );
        // Requests the model does not know get no answer.
        let mut s = State::default();
        s.rx.extend_from_slice(&frame(&[0x04, 0x01, 0x01]));
        s.frames();
        assert!(s.tx.is_empty());
    }
}
