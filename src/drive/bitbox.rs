//! The host side of the BitBox02's USB protocol, spoken natively: what the
//! BitBoxApp or BitBox's Python library does, done by the scenario itself,
//! as [`super::trezor`] does for Trezor's wire protocol and
//! [`super::ckcc`] for Coldcard's.
//!
//! The firmware and its host library are Apache-2.0, so this follows their
//! sources (read for it: `py/bitbox02/bitbox02/communication/u2fhid/`,
//! `bitbox_api_protocol.py`, `src/hww.c`, `src/usb/usb_frame.h` and
//! `messages/*.proto` of `BitBoxSwiss/bitbox02-firmware`;
//! docs/wallets/bitbox02.md):
//!
//! * **Framing**: U2F-HID style 64-byte reports. The first is the channel
//!   id (big-endian u32), the command (`0xC1`, the first vendor command
//!   `0xC0` + 1: HWW), the length (big-endian u16) and 57 bytes; each next
//!   one the channel id, a sequence number and 59 bytes. [`frame`],
//!   [`Reassembly`].
//! * **Arbitration** (firmware 7.0 on): a request starts with `00` (new),
//!   `01` (retry), `02` (cancel) or `03` (reset); a reply with `00` (ack,
//!   then the payload), `01` (not ready: poll with a retry), `02` (busy) or
//!   `03` (nack). `i` alone asks for the device info, answered bare.
//! * **Ops** inside a new request: `h` (start a handshake), `H` (a
//!   handshake message), `v` (wait for the pairing to be confirmed on the
//!   device), `n` (an encrypted message), each answered by a status byte
//!   (`00` success) and its data.
//! * **The channel**: [`noise`], `Noise_XX_25519_ChaChaPoly_SHA256`; the
//!   pairing code is the handshake hash in base 32.
//! * **Messages**: protobuf `Request`/`Response` ([`SCHEMA`], from
//!   `messages/hww.proto` and the files it imports, the fields a scenario
//!   uses).
//!
//! A [`Session`] is a driver [`Attachment`], pumped every millisecond of
//! virtual time. A scenario queues [`Op`]s; the session runs them one at a
//! time and each ends in one entry in [`Session::inbox`]. The host's keys
//! and channel ids come from a counter, not a random source: a run is a
//! pure function of its inputs (CLAUDE.md).

pub mod noise;
pub mod sign;
pub mod u2f;

use alloc::collections::VecDeque;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

use purecrypto::hash::sha256;

use super::Attachment;
use super::proto::{self, Field, Fields, Message, Schema, Ty, Value, hex};
use super::trezor::{Dir, Logged};
use crate::wallet::Wallet;

/// A HID report.
pub const REPORT: usize = 64;
/// The HWW command: the first vendor command (`0x80 | 0x40`) plus one.
pub const HWW_CMD: u8 = 0xc1;
/// The error command (`0x80 | 0x3f`): its one byte is the error code.
pub const ERROR_CMD: u8 = 0xbf;
/// How long the session waits before it polls a request the device is
/// still working on (or busy with), in virtual nanoseconds (the Python
/// library's 0.2 s).
pub const POLL_NS: u64 = 200_000_000;

/// The reports of one message to the device on channel `cid`.
pub fn frame(cid: u32, cmd: u8, payload: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let first = payload.len().min(REPORT - 7);
    out.extend_from_slice(&cid.to_be_bytes());
    out.push(cmd);
    out.extend_from_slice(&(payload.len() as u16).to_be_bytes());
    out.extend_from_slice(&payload[..first]);
    out.resize(REPORT, 0xee);
    for (seq, chunk) in payload[first..].chunks(REPORT - 5).enumerate() {
        let start = out.len();
        out.extend_from_slice(&cid.to_be_bytes());
        out.push(seq as u8);
        out.extend_from_slice(chunk);
        out.resize(start + REPORT, 0xee);
    }
    out
}

/// Reassembles the device's messages from its reports.
#[derive(Debug, Default)]
pub struct Reassembly {
    pending: Vec<u8>,
    head: Option<(u32, u8, usize)>,
    buf: Vec<u8>,
}

impl Reassembly {
    /// Feed bytes as the device sent them; every message completed, as
    /// (channel, command, payload).
    pub fn feed(&mut self, bytes: &[u8]) -> Vec<(u32, u8, Vec<u8>)> {
        self.pending.extend_from_slice(bytes);
        let mut done = Vec::new();
        while self.pending.len() >= REPORT {
            let r: Vec<u8> = self.pending.drain(..REPORT).collect();
            let cid = u32::from_be_bytes([r[0], r[1], r[2], r[3]]);
            match self.head {
                None if r[4] & 0x80 != 0 => {
                    let len = usize::from(u16::from_be_bytes([r[5], r[6]]));
                    self.head = Some((cid, r[4], len));
                    self.buf.clear();
                    self.buf.extend_from_slice(&r[7..]);
                }
                None => continue,
                Some(_) => self.buf.extend_from_slice(&r[5..]),
            }
            if let Some((cid, cmd, len)) = self.head
                && self.buf.len() >= len
            {
                self.buf.truncate(len);
                done.push((cid, cmd, core::mem::take(&mut self.buf)));
                self.head = None;
            }
        }
        done
    }

    /// Nothing half-received.
    pub fn is_idle(&self) -> bool {
        self.head.is_none() && self.pending.is_empty()
    }
}

macro_rules! f {
    ($name:literal, $tag:literal, $ty:expr) => {
        Field {
            name: $name,
            tag: $tag,
            ty: $ty,
            repeated: false,
        }
    };
    ($name:literal, $tag:literal, $ty:expr, repeated) => {
        Field {
            name: $name,
            tag: $tag,
            ty: $ty,
            repeated: true,
        }
    };
}

macro_rules! m {
    ($name:literal, [$($f:expr),* $(,)?]) => {
        Message {
            name: $name,
            wire_id: None,
            fields: &[$($f),*],
        }
    };
}

/// The messages a scenario uses (`messages/hww.proto` and its imports, as
/// of firmware 9.29: the fields kept are those named here).
pub static SCHEMA: Schema = Schema {
    messages: &[
        m!(
            "Request",
            [
                f!("device_name", 2, Ty::Msg("SetDeviceNameRequest")),
                f!("device_language", 3, Ty::Msg("SetDeviceLanguageRequest")),
                f!("device_info", 4, Ty::Msg("Empty")),
                f!("set_password", 5, Ty::Msg("SetPasswordRequest")),
                f!("create_backup", 6, Ty::Msg("CreateBackupRequest")),
                f!("show_mnemonic", 7, Ty::Msg("Empty")),
                f!("btc_pub", 8, Ty::Msg("BTCPubRequest")),
                f!("btc_sign_init", 9, Ty::Msg("BTCSignInitRequest")),
                f!("btc_sign_input", 10, Ty::Msg("BTCSignInputRequest")),
                f!("btc_sign_output", 11, Ty::Msg("BTCSignOutputRequest")),
                f!(
                    "insert_remove_sdcard",
                    12,
                    Ty::Msg("InsertRemoveSDCardRequest")
                ),
                f!("check_sdcard", 13, Ty::Msg("Empty")),
                f!(
                    "set_mnemonic_passphrase_enabled",
                    14,
                    Ty::Msg("SetMnemonicPassphraseEnabledRequest")
                ),
                f!("list_backups", 15, Ty::Msg("Empty")),
                f!("restore_backup", 16, Ty::Msg("RestoreBackupRequest")),
                f!("reboot", 18, Ty::Msg("RebootRequest")),
                f!("check_backup", 19, Ty::Msg("CheckBackupRequest")),
                f!("reset", 21, Ty::Msg("Empty")),
                f!("restore_from_mnemonic", 22, Ty::Msg("CreateBackupRequest")),
                f!("fingerprint", 24, Ty::Msg("Empty")),
                f!("btc", 25, Ty::Msg("BTCRequest")),
                f!("change_password", 30, Ty::Msg("Empty")),
                f!("unlock", 32, Ty::Msg("Empty")),
                f!("unlock_continue", 33, Ty::Msg("UnlockContinueRequest")),
            ]
        ),
        m!(
            "Response",
            [
                f!("success", 1, Ty::Msg("Empty")),
                f!("error", 2, Ty::Msg("Error")),
                f!("device_info", 4, Ty::Msg("DeviceInfoResponse")),
                f!("pub", 5, Ty::Msg("PubResponse")),
                f!("btc_sign_next", 6, Ty::Msg("BTCSignNextResponse")),
                f!("list_backups", 7, Ty::Msg("ListBackupsResponse")),
                f!("check_backup", 8, Ty::Msg("CheckBackupResponse")),
                f!("check_sdcard", 10, Ty::Msg("CheckSDCardResponse")),
                f!("fingerprint", 12, Ty::Msg("RootFingerprintResponse")),
                f!("btc", 13, Ty::Msg("BTCResponse")),
                f!("unlock", 19, Ty::Msg("UnlockResponse")),
            ]
        ),
        m!("Empty", []),
        m!(
            "Error",
            [f!("code", 1, Ty::Uint), f!("message", 2, Ty::Str)]
        ),
        m!("SetDeviceNameRequest", [f!("name", 1, Ty::Str)]),
        m!("SetDeviceLanguageRequest", [f!("language", 1, Ty::Str)]),
        m!("SetPasswordRequest", [f!("entropy", 1, Ty::Bytes)]),
        // Also RestoreFromMnemonicRequest: the same two fields.
        m!(
            "CreateBackupRequest",
            [
                f!("timestamp", 1, Ty::Uint),
                f!("timezone_offset", 2, Ty::Uint)
            ]
        ),
        m!(
            "BTCPubRequest",
            [
                f!("coin", 1, Ty::Enum("BTCCoin")),
                f!("keypath", 2, Ty::Uint, repeated),
                f!("xpub_type", 3, Ty::Enum("XPubType")),
                f!("script_config", 4, Ty::Msg("BTCScriptConfig")),
                f!("display", 5, Ty::Bool),
            ]
        ),
        m!(
            "BTCScriptConfig",
            [f!("simple_type", 1, Ty::Enum("SimpleType"))]
        ),
        // `messages/btc.proto` (and `antiklepto.proto`, whose fields are
        // left out: no host nonce, so the device signs without anti-klepto).
        m!(
            "BTCScriptConfigWithKeypath",
            [
                f!("script_config", 2, Ty::Msg("BTCScriptConfig")),
                f!("keypath", 3, Ty::Uint, repeated),
            ]
        ),
        m!(
            "BTCSignInitRequest",
            [
                f!("coin", 1, Ty::Enum("BTCCoin")),
                f!(
                    "script_configs",
                    2,
                    Ty::Msg("BTCScriptConfigWithKeypath"),
                    repeated
                ),
                f!("version", 4, Ty::Uint),
                f!("num_inputs", 5, Ty::Uint),
                f!("num_outputs", 6, Ty::Uint),
                f!("locktime", 7, Ty::Uint),
            ]
        ),
        m!(
            "BTCSignNextResponse",
            [
                f!("type", 1, Ty::Enum("BTCSignNextType")),
                f!("index", 2, Ty::Uint),
                f!("has_signature", 3, Ty::Bool),
                f!("signature", 4, Ty::Bytes),
                f!("prev_index", 5, Ty::Uint),
            ]
        ),
        m!(
            "BTCSignInputRequest",
            [
                f!("prevOutHash", 1, Ty::Bytes),
                f!("prevOutIndex", 2, Ty::Uint),
                f!("prevOutValue", 3, Ty::Uint),
                f!("sequence", 4, Ty::Uint),
                f!("keypath", 6, Ty::Uint, repeated),
                f!("script_config_index", 7, Ty::Uint),
            ]
        ),
        m!(
            "BTCSignOutputRequest",
            [
                f!("ours", 1, Ty::Bool),
                f!("type", 2, Ty::Enum("BTCOutputType")),
                f!("value", 3, Ty::Uint),
                f!("payload", 4, Ty::Bytes),
                f!("keypath", 5, Ty::Uint, repeated),
                f!("script_config_index", 6, Ty::Uint),
            ]
        ),
        m!(
            "BTCPrevTxInitRequest",
            [
                f!("version", 1, Ty::Uint),
                f!("num_inputs", 2, Ty::Uint),
                f!("num_outputs", 3, Ty::Uint),
                f!("locktime", 4, Ty::Uint),
            ]
        ),
        m!(
            "BTCPrevTxInputRequest",
            [
                f!("prev_out_hash", 1, Ty::Bytes),
                f!("prev_out_index", 2, Ty::Uint),
                f!("signature_script", 3, Ty::Bytes),
                f!("sequence", 4, Ty::Uint),
            ]
        ),
        m!(
            "BTCPrevTxOutputRequest",
            [f!("value", 1, Ty::Uint), f!("pubkey_script", 2, Ty::Bytes)]
        ),
        m!(
            "BTCSignMessageRequest",
            [
                f!("coin", 1, Ty::Enum("BTCCoin")),
                f!("script_config", 2, Ty::Msg("BTCScriptConfigWithKeypath")),
                f!("msg", 3, Ty::Bytes),
            ]
        ),
        m!(
            "BTCRequest",
            [
                f!("prevtx_init", 3, Ty::Msg("BTCPrevTxInitRequest")),
                f!("prevtx_input", 4, Ty::Msg("BTCPrevTxInputRequest")),
                f!("prevtx_output", 5, Ty::Msg("BTCPrevTxOutputRequest")),
                f!("sign_message", 6, Ty::Msg("BTCSignMessageRequest")),
            ]
        ),
        m!(
            "BTCResponse",
            [
                f!("success", 1, Ty::Msg("Empty")),
                f!("sign_next", 3, Ty::Msg("BTCSignNextResponse")),
                f!("sign_message", 4, Ty::Msg("BTCSignMessageResponse")),
            ]
        ),
        m!("BTCSignMessageResponse", [f!("signature", 1, Ty::Bytes)]),
        m!(
            "InsertRemoveSDCardRequest",
            [f!("action", 1, Ty::Enum("SDCardAction"))]
        ),
        m!(
            "SetMnemonicPassphraseEnabledRequest",
            [f!("enabled", 1, Ty::Bool)]
        ),
        m!(
            "RestoreBackupRequest",
            [
                f!("id", 1, Ty::Str),
                f!("timestamp", 2, Ty::Uint),
                f!("timezone_offset", 3, Ty::Uint),
            ]
        ),
        m!("RebootRequest", [f!("purpose", 1, Ty::Enum("Purpose"))]),
        m!("CheckBackupRequest", [f!("silent", 1, Ty::Bool)]),
        m!(
            "UnlockContinueRequest",
            [f!("request_host_entry", 1, Ty::Bool)]
        ),
        m!(
            "DeviceInfoResponse",
            [
                f!("name", 1, Ty::Str),
                f!("initialized", 2, Ty::Bool),
                f!("version", 3, Ty::Str),
                f!("mnemonic_passphrase_enabled", 4, Ty::Bool),
                f!("monotonic_increments_remaining", 5, Ty::Uint),
                f!("securechip_model", 6, Ty::Str),
                f!("bluetooth", 7, Ty::Msg("DeviceInfoBluetooth")),
                f!("password_stretching_algo", 8, Ty::Str),
                f!("language", 10, Ty::Str),
                f!("supported_languages", 11, Ty::Str, repeated),
            ]
        ),
        m!(
            "DeviceInfoBluetooth",
            [
                f!("firmware_hash", 1, Ty::Bytes),
                f!("firmware_version", 2, Ty::Str),
                f!("enabled", 3, Ty::Bool),
            ]
        ),
        m!("PubResponse", [f!("pub", 1, Ty::Str)]),
        m!(
            "ListBackupsResponse",
            [f!("info", 1, Ty::Msg("BackupInfo"), repeated)]
        ),
        m!(
            "BackupInfo",
            [
                f!("id", 1, Ty::Str),
                f!("timestamp", 2, Ty::Uint),
                f!("name", 4, Ty::Str),
            ]
        ),
        m!("CheckBackupResponse", [f!("id", 1, Ty::Str)]),
        m!("CheckSDCardResponse", [f!("inserted", 1, Ty::Bool)]),
        m!("RootFingerprintResponse", [f!("fingerprint", 1, Ty::Bytes)]),
        m!("UnlockResponse", [f!("state", 1, Ty::Enum("UnlockState"))]),
    ],
    enums: &[
        proto::Enum {
            name: "BTCCoin",
            values: &[
                ("BTC", 0),
                ("TBTC", 1),
                ("LTC", 2),
                ("TLTC", 3),
                ("RBTC", 4),
            ],
        },
        proto::Enum {
            name: "XPubType",
            values: &[
                ("TPUB", 0),
                ("XPUB", 1),
                ("YPUB", 2),
                ("ZPUB", 3),
                ("VPUB", 4),
                ("UPUB", 5),
                ("CAPITAL_VPUB", 6),
                ("CAPITAL_ZPUB", 7),
                ("CAPITAL_UPUB", 8),
                ("CAPITAL_YPUB", 9),
            ],
        },
        proto::Enum {
            name: "BTCSignNextType",
            values: &[
                ("INPUT", 0),
                ("OUTPUT", 1),
                ("DONE", 2),
                ("PREVTX_INIT", 3),
                ("PREVTX_INPUT", 4),
                ("PREVTX_OUTPUT", 5),
                ("HOST_NONCE", 6),
                ("PAYMENT_REQUEST", 7),
            ],
        },
        proto::Enum {
            name: "BTCOutputType",
            values: &[
                ("UNKNOWN", 0),
                ("P2PKH", 1),
                ("P2SH", 2),
                ("P2WPKH", 3),
                ("P2WSH", 4),
                ("P2TR", 5),
                ("OP_RETURN", 6),
            ],
        },
        proto::Enum {
            name: "SimpleType",
            values: &[("P2WPKH_P2SH", 0), ("P2WPKH", 1), ("P2TR", 2)],
        },
        proto::Enum {
            name: "SDCardAction",
            values: &[("REMOVE_CARD", 0), ("INSERT_CARD", 1)],
        },
        proto::Enum {
            name: "Purpose",
            values: &[("UPGRADE", 0), ("SETTINGS", 1)],
        },
        proto::Enum {
            name: "UnlockState",
            values: &[
                ("PASSPHRASE_PENDING", 0),
                ("HOST_ENTRY_READY", 1),
                ("PASSPHRASE_ENTERED", 2),
                ("DONE", 3),
            ],
        },
    ],
};

/// What a scenario asks of the session.
#[derive(Debug, Clone, PartialEq)]
pub enum Op {
    /// `i`: version, platform, edition, unlocked, initialized.
    Info,
    /// Reset the device's HWW session (firmware 9.28 on).
    Reset,
    /// The handshake, and the pairing confirmation on the device when it
    /// asks for one. Ends in `paired` with the pairing code.
    Pair,
    /// One `Request`, its one field set (the oneof); ends in the
    /// `Response`'s field name with its fields.
    Request(Fields),
    /// Sign a transaction: `btc_sign_init`, then every `BTCSignNext` the
    /// device asks answered ([`sign`]); ends in `signed` with `tx` (hex),
    /// or the first other response.
    SignTx(alloc::boxed::Box<sign::Signer>),
    /// U2F ([`u2f`], on the interface the USB host has selected):
    /// `U2FHID_INIT` on the broadcast channel; ends in `u2f_init` with the
    /// channel id the device gives and its versions.
    U2fInit,
    /// U2F `REGISTER` for application id `.0` (a facet) with the challenge
    /// text `.1`, sent again while the device asks its user; ends in
    /// `u2f_register` with the credential, its attestation checked.
    U2fRegister(String, String),
    /// U2F `AUTHENTICATE` with the credential registered for `.0`, challenge
    /// text `.1`; ends in `u2f_authenticate` with the flags and the counter,
    /// the signature checked under the registered key.
    U2fAuthenticate(String, String),
}

/// The U2F request in progress: its APDU, application and challenge
/// parameters, and the registered key (for an authentication).
#[derive(Debug, Clone)]
struct U2fPending {
    apdu: Vec<u8>,
    app: [u8; 32],
    challenge: [u8; 32],
    key: Option<[u8; 65]>,
}

/// Where the op in progress is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stage {
    Idle,
    Info,
    Reset,
    /// `h` sent.
    Kick,
    /// The first handshake message sent.
    First,
    /// The third sent.
    Third,
    /// `v` sent (or being polled).
    Verify,
    /// An encrypted request sent (or being polled).
    Noise,
    /// `U2FHID_INIT` sent.
    U2fInit,
    /// A U2F APDU sent (or sent again while the device waits).
    U2fMsg,
}

/// A host session with a BitBox02.
pub struct Session {
    out: VecDeque<Vec<u8>>,
    rx: Reassembly,
    ops: VecDeque<Op>,
    stage: Stage,
    /// The request in progress (for a retry after BUSY).
    request: Vec<u8>,
    cid: u32,
    /// Poll (send a retry, or the request again) at this time.
    poll_at: Option<(u64, bool)>,
    handshake: Option<noise::Handshake>,
    channel: Option<noise::Transport>,
    code: String,
    device_static: Option<[u8; 32]>,
    counter: u64,
    /// Results, oldest first.
    pub inbox: VecDeque<Logged>,
    /// Every exchange both ways.
    pub history: Vec<Logged>,
    /// Lines not yet given to the scenario's log.
    pub log: Vec<String>,
    now_ns: u64,
    reported: usize,
    /// The transaction being signed, while `Op::SignTx` runs.
    signer: Option<alloc::boxed::Box<sign::Signer>>,
    /// The U2F channel the device gave (`U2FHID_INIT`).
    u2f_cid: Option<u32>,
    /// The U2F request in progress.
    u2f: Option<U2fPending>,
    /// Credentials registered in this session: application parameter, key
    /// handle, public key.
    credentials: Vec<([u8; 32], Vec<u8>, [u8; 65])>,
}

impl core::fmt::Debug for Session {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Session")
            .field("stage", &self.stage)
            .field("paired", &self.channel.is_some())
            .finish_non_exhaustive()
    }
}

impl Default for Session {
    fn default() -> Self {
        Session::new()
    }
}

impl Session {
    /// A session with no channel yet.
    pub fn new() -> Session {
        Session {
            out: VecDeque::new(),
            rx: Reassembly::default(),
            ops: VecDeque::new(),
            stage: Stage::Idle,
            request: Vec::new(),
            cid: 0,
            poll_at: None,
            handshake: None,
            channel: None,
            code: String::new(),
            device_static: None,
            counter: 0,
            inbox: VecDeque::new(),
            history: Vec::new(),
            log: Vec::new(),
            now_ns: 0,
            reported: 0,
            signer: None,
            u2f_cid: None,
            u2f: None,
            credentials: Vec::new(),
        }
    }

    /// Queue an op.
    pub fn queue(&mut self, op: Op) {
        self.ops.push_back(op);
    }

    /// Take the oldest result.
    pub fn take(&mut self) -> Option<Logged> {
        self.inbox.pop_front()
    }

    /// History entries added since the last call.
    pub fn take_new(&mut self) -> &[Logged] {
        let from = self.reported;
        self.reported = self.history.len();
        &self.history[from..]
    }

    /// The pairing code of the last handshake (`XXXXX XXXXX XXXXX XXXXX`).
    pub fn pairing_code(&self) -> &str {
        &self.code
    }

    /// 32 bytes from the session's counter: keys a run derives rather than
    /// draws (`what` keeps the uses apart).
    fn derive(&mut self, what: &str) -> [u8; 32] {
        self.counter += 1;
        let mut b = format!("wltemu bitbox02 host {what} ").into_bytes();
        b.extend_from_slice(&self.counter.to_le_bytes());
        sha256(&b)
    }

    /// The host's static key: fixed, so a device paired once knows it.
    fn static_key() -> [u8; 32] {
        sha256(b"wltemu bitbox02 host static key")
    }

    fn record(&mut self, dir: Dir, name: &str, fields: Fields) {
        let l = Logged {
            dir,
            at_ns: self.now_ns,
            name: name.to_string(),
            wire_id: 0,
            fields,
            auto: false,
        };
        let arrow = if dir == Dir::Out { "->" } else { "<-" };
        self.log.push(format!(
            "bitbox {arrow} {name} {}",
            Value::Msg(l.fields.clone()).text()
        ));
        self.history.push(l);
    }

    fn done(&mut self, name: &str, fields: Fields) {
        self.record(Dir::In, name, fields.clone());
        self.inbox.push_back(Logged {
            dir: Dir::In,
            at_ns: self.now_ns,
            name: name.to_string(),
            wire_id: 0,
            fields,
            auto: false,
        });
        self.stage = Stage::Idle;
    }

    fn fail(&mut self, why: String) {
        self.done("failed", alloc::vec![("why".to_string(), Value::Str(why))]);
    }

    /// Send `payload` on a fresh channel id.
    fn send_new(&mut self, payload: Vec<u8>) {
        self.cid = (self.derive("cid")[0..4]
            .iter()
            .fold(0u32, |a, b| a << 8 | u32::from(*b)))
        .clamp(1, 0xffff_fffe);
        self.request = payload.clone();
        self.out.push_back(frame(self.cid, HWW_CMD, &payload));
    }

    /// A new request: `00`, the op, its data.
    fn send_op(&mut self, op: u8, data: &[u8]) {
        let mut p = alloc::vec![0x00, op];
        p.extend_from_slice(data);
        self.send_new(p);
    }

    fn start(&mut self, op: Op) {
        match op {
            Op::Info => {
                self.record(Dir::Out, "info", Vec::new());
                self.stage = Stage::Info;
                self.send_new(alloc::vec![b'i']);
            }
            Op::Reset => {
                self.record(Dir::Out, "reset", Vec::new());
                self.stage = Stage::Reset;
                self.send_new(alloc::vec![0x03]);
            }
            Op::Pair => {
                self.record(Dir::Out, "pair", Vec::new());
                self.channel = None;
                let e = self.derive("ephemeral");
                self.handshake = Some(noise::Handshake::new(Self::static_key(), e));
                self.stage = Stage::Kick;
                self.send_op(b'h', &[]);
            }
            Op::SignTx(signer) => {
                let init = signer.init();
                self.signer = Some(signer);
                self.start(Op::Request(init));
            }
            Op::Request(fields) => {
                let Some(ch) = self.channel.as_mut() else {
                    self.fail("no channel: `bitbox pair` first".into());
                    return;
                };
                let req = SCHEMA.message("Request").expect("in the schema");
                let body = match proto::encode(&SCHEMA, req, &fields) {
                    Ok(b) => b,
                    Err(e) => {
                        self.fail(e);
                        return;
                    }
                };
                let enc = ch.encrypt(&body);
                self.record(Dir::Out, "request", fields);
                self.stage = Stage::Noise;
                self.send_op(b'n', &enc);
            }
            Op::U2fInit => {
                let nonce: [u8; 8] = self.derive("u2f nonce")[..8].try_into().expect("8");
                self.record(
                    Dir::Out,
                    "u2f_init",
                    alloc::vec![("nonce".to_string(), Value::Bytes(nonce.to_vec()))],
                );
                self.stage = Stage::U2fInit;
                self.cid = u2f::BROADCAST;
                self.request = nonce.to_vec();
                self.out.push_back(frame(u2f::BROADCAST, u2f::INIT, &nonce));
            }
            Op::U2fRegister(app_id, text) => {
                let (app, challenge) = (u2f::app_param(&app_id), u2f::challenge_param(&text));
                self.u2f_send(
                    "u2f_register",
                    &app_id,
                    U2fPending {
                        apdu: u2f::register(&app, &challenge),
                        app,
                        challenge,
                        key: None,
                    },
                );
            }
            Op::U2fAuthenticate(app_id, text) => {
                let (app, challenge) = (u2f::app_param(&app_id), u2f::challenge_param(&text));
                let Some((_, kh, key)) = self.credentials.iter().find(|c| c.0 == app).cloned()
                else {
                    return self.fail(format!("u2f: nothing registered for {app_id}"));
                };
                self.u2f_send(
                    "u2f_authenticate",
                    &app_id,
                    U2fPending {
                        apdu: u2f::authenticate(&app, &challenge, &kh),
                        app,
                        challenge,
                        key: Some(key),
                    },
                );
            }
        }
    }

    /// Send a U2F APDU on the channel `U2FHID_INIT` gave.
    fn u2f_send(&mut self, name: &str, app_id: &str, p: U2fPending) {
        let Some(cid) = self.u2f_cid else {
            return self.fail("u2f: no channel (`bitbox u2f-init` first)".into());
        };
        self.record(
            Dir::Out,
            name,
            alloc::vec![
                ("app_id".to_string(), Value::Str(app_id.to_string())),
                ("apdu".to_string(), Value::Bytes(p.apdu.clone())),
            ],
        );
        self.cid = cid;
        self.request = p.apdu.clone();
        self.out.push_back(frame(cid, u2f::MSG, &p.apdu));
        self.u2f = Some(p);
        self.stage = Stage::U2fMsg;
    }

    /// A U2F reply: `INIT`'s, or an APDU's answer.
    fn u2f_reply(&mut self, cmd: u8, p: &[u8]) {
        if self.stage == Stage::U2fInit {
            // nonce (8), channel (4), interface version, major, minor,
            // build, capabilities (U2F HID Protocol §4.1.3).
            if cmd != u2f::INIT || p.len() < 17 || p[..8] != self.request[..] {
                return self.fail(format!("u2f init: {:02x} {}", cmd, hex(p)));
            }
            let cid = u32::from_be_bytes([p[8], p[9], p[10], p[11]]);
            self.u2f_cid = Some(cid);
            let int = |i: usize| Value::Int(i64::from(p[i]));
            return self.done(
                "u2f_init",
                alloc::vec![
                    ("cid".to_string(), Value::Str(format!("{cid:08x}"))),
                    ("interface".to_string(), int(12)),
                    ("major".to_string(), int(13)),
                    ("minor".to_string(), int(14)),
                    ("build".to_string(), int(15)),
                    ("capabilities".to_string(), int(16)),
                ],
            );
        }
        let Some((data, sw)) = u2f::status(p).filter(|_| cmd == u2f::MSG) else {
            return self.fail(format!("u2f: {:02x} {}", cmd, hex(p)));
        };
        if sw == u2f::SW_WAIT {
            // The device asks its user: the same APDU again, as a browser
            // polls.
            self.poll_at = Some((self.now_ns + POLL_NS, false));
            return;
        }
        let pending = self.u2f.take().expect("a U2F request");
        if sw != u2f::SW_OK {
            return self.fail(format!("u2f: status {sw:04x}"));
        }
        match pending.key {
            None => match u2f::read_registration(data, &pending.app, &pending.challenge) {
                Ok(r) => {
                    let f = alloc::vec![
                        ("pubkey".to_string(), Value::Bytes(r.pubkey.to_vec())),
                        ("key_handle".to_string(), Value::Bytes(r.key_handle.clone())),
                        ("cert".to_string(), Value::Bytes(r.cert.clone())),
                        ("attestation".to_string(), Value::Str("verified".into())),
                    ];
                    self.credentials.retain(|c| c.0 != pending.app);
                    self.credentials.push((pending.app, r.key_handle, r.pubkey));
                    self.done("u2f_register", f);
                }
                Err(e) => self.fail(format!("u2f register: {e}")),
            },
            Some(key) => match u2f::read_assertion(data, &pending.app, &pending.challenge, &key) {
                Ok((flags, counter)) => self.done(
                    "u2f_authenticate",
                    alloc::vec![
                        ("user_present".to_string(), Value::Bool(flags & 1 == 1)),
                        ("counter".to_string(), Value::Int(i64::from(counter))),
                        ("signature".to_string(), Value::Str("verified".into())),
                    ],
                ),
                Err(e) => self.fail(format!("u2f authenticate: {e}")),
            },
        }
    }

    /// A reply to the request in progress.
    fn received(&mut self, cid: u32, cmd: u8, payload: Vec<u8>) {
        if cid != self.cid {
            self.log
                .push(format!("bitbox: a reply on channel {cid:08x} ignored"));
            return;
        }
        if cmd == ERROR_CMD {
            let code = payload.first().copied().unwrap_or(0);
            self.u2f = None;
            self.fail(format!("U2F-HID error {code:#04x}"));
            return;
        }
        match self.stage {
            Stage::U2fInit | Stage::U2fMsg => self.u2f_reply(cmd, &payload),
            Stage::Idle => {
                self.log
                    .push(format!("bitbox: unasked reply {}", hex(&payload)));
            }
            Stage::Info => self.info(&payload),
            Stage::Reset => match payload.first() {
                Some(0x00) => self.done("reset", Vec::new()),
                Some(0x02) => self.poll_at = Some((self.now_ns + POLL_NS, false)),
                _ => self.fail(format!("reset: {}", hex(&payload))),
            },
            _ => self.arbitrated(&payload),
        }
    }

    fn info(&mut self, p: &[u8]) {
        let Some(&n) = p.first() else {
            return self.fail("info: empty".into());
        };
        let n = usize::from(n);
        let (Some(v), Some(rest)) = (p.get(1..1 + n), p.get(1 + n..)) else {
            return self.fail(format!("info: {}", hex(p)));
        };
        let byte = |i: usize| rest.get(i).map_or(-1, |b| i64::from(*b));
        let mut f: Fields = alloc::vec![(
            "version".to_string(),
            Value::Str(String::from_utf8_lossy(v).into_owned())
        )];
        f.push(("platform".into(), Value::Int(byte(0))));
        f.push(("edition".into(), Value::Int(byte(1))));
        f.push(("unlocked".into(), Value::Bool(byte(2) == 1)));
        if rest.len() > 3 {
            f.push(("initialized".into(), Value::Bool(byte(3) == 1)));
        }
        self.done("info", f);
    }

    /// A reply in the arbitration layer: `00` + data, `01` not ready, `02`
    /// busy, `03` nack.
    fn arbitrated(&mut self, p: &[u8]) {
        match p.first() {
            Some(0x00) => {}
            Some(0x01) => {
                self.poll_at = Some((self.now_ns + POLL_NS, true));
                return;
            }
            Some(0x02) => {
                self.poll_at = Some((self.now_ns + POLL_NS, false));
                return;
            }
            _ => return self.fail(format!("nack: {}", hex(p))),
        }
        let data = &p[1..];
        let status = data.first().copied();
        let body = data.get(1..).unwrap_or(&[]);
        match self.stage {
            Stage::Kick => {
                if status != Some(0) {
                    return self.fail(format!("handshake refused: {}", hex(data)));
                }
                let m1 = self.handshake.as_mut().expect("pairing").write_first();
                self.stage = Stage::First;
                self.send_op(b'H', &m1);
            }
            Stage::First => {
                if status != Some(0) {
                    return self.fail(format!("handshake: {}", hex(data)));
                }
                let mut hs = self.handshake.take().expect("pairing");
                if hs.read_second(body).is_none() {
                    return self.fail("handshake: the device's message does not decrypt".into());
                }
                self.device_static = hs.remote_static();
                let (m3, channel, h) = hs.write_third();
                self.code = noise::pairing_code(&h);
                self.channel = Some(channel);
                self.stage = Stage::Third;
                self.send_op(b'H', &m3);
            }
            Stage::Third => {
                if status != Some(0) {
                    self.channel = None;
                    return self.fail(format!("handshake: {}", hex(data)));
                }
                // The device asks for the pairing to be confirmed (`01`)
                // or knows this host already (`00`: its static key was
                // confirmed before, and the device kept it), as the
                // BitBoxApp then goes on without `v`.
                let known = body.first() != Some(&1);
                self.log.push(format!(
                    "bitbox: pairing code {} (device {})",
                    self.code,
                    if known {
                        "knows this host"
                    } else {
                        "asks to confirm"
                    }
                ));
                if known {
                    return self.paired(true, true);
                }
                self.stage = Stage::Verify;
                self.send_op(b'v', &[]);
            }
            Stage::Verify => {
                let ok = status == Some(0);
                if !ok {
                    self.channel = None;
                }
                self.paired(ok, false);
            }
            Stage::Noise => {
                if status != Some(0) {
                    return self.fail(format!("encrypted request refused: {}", hex(data)));
                }
                let Some(plain) = self.channel.as_mut().and_then(|c| c.decrypt(body)) else {
                    return self.fail("the response does not decrypt".into());
                };
                let resp = SCHEMA.message("Response").expect("in the schema");
                match proto::decode(&SCHEMA, resp, &plain) {
                    Ok(fields) => {
                        let (name, inner) = match fields.into_iter().next() {
                            Some((n, Value::Msg(inner))) => (n, inner),
                            Some((n, v)) => (n.clone(), alloc::vec![(n, v)]),
                            None => ("empty".to_string(), Vec::new()),
                        };
                        if self.signer.is_some() {
                            return self.sign_next(&name, inner);
                        }
                        self.done(&name, inner);
                    }
                    Err(e) => self.fail(format!("response: {e}: {}", hex(&plain))),
                }
            }
            Stage::Idle | Stage::Info | Stage::Reset | Stage::U2fInit | Stage::U2fMsg => {}
        }
    }

    /// The pairing's outcome: `paired` with the code, `confirmed` (on the
    /// device, or before: `known`) and the device's static key.
    fn paired(&mut self, ok: bool, known: bool) {
        let mut f: Fields = alloc::vec![
            ("code".to_string(), Value::Str(self.code.clone())),
            ("confirmed".to_string(), Value::Bool(ok)),
            ("known".to_string(), Value::Bool(known)),
        ];
        if let Some(k) = self.device_static {
            f.push(("device_static".to_string(), Value::Bytes(k.to_vec())));
        }
        self.done("paired", f);
    }

    /// A response while signing: the next request the device asks for, or
    /// the transaction once it is done; anything else ends the signing.
    fn sign_next(&mut self, name: &str, inner: Fields) {
        let next = match (name, inner.first()) {
            ("btc_sign_next", _) => Some(inner.clone()),
            ("btc", Some((n, Value::Msg(f)))) if n == "sign_next" => Some(f.clone()),
            _ => None,
        };
        let Some(next) = next else {
            self.signer = None;
            return self.done(name, inner);
        };
        self.record(Dir::In, "btc_sign_next", next.clone());
        let step = self.signer.as_mut().map(|s| s.next(&next));
        match step {
            Some(Ok(sign::Step::Send(req))) => {
                self.stage = Stage::Idle;
                self.start(Op::Request(req));
            }
            Some(Ok(sign::Step::Done(tx))) => {
                self.signer = None;
                self.done("signed", alloc::vec![("tx".to_string(), Value::Str(tx))]);
            }
            Some(Err(e)) => {
                self.signer = None;
                self.fail(e);
            }
            None => {}
        }
    }

    /// Advance the session's clock.
    pub fn tick(&mut self, ns: u64) {
        self.now_ns += ns;
    }

    /// Why the session cannot be written into a run state: its channel
    /// keys are not kept, so only a session that never paired can be.
    pub fn busy(&self) -> Option<String> {
        if self.channel.is_some()
            || self.stage != Stage::Idle
            || !self.ops.is_empty()
            || self.signer.is_some()
            || self.u2f_cid.is_some()
        {
            return Some("a BitBox02 host session (its channel is not kept)".into());
        }
        None
    }
}

impl Attachment for Session {
    fn pump(&mut self, wallet: &mut dyn Wallet) -> Result<(), String> {
        self.tick(1_000_000);
        for (cid, cmd, payload) in self.rx.feed(&wallet.usb_take()) {
            self.received(cid, cmd, payload);
        }
        if let Some((at, retry)) = self.poll_at
            && self.now_ns >= at
        {
            self.poll_at = None;
            let cmd = if self.stage == Stage::U2fMsg {
                u2f::MSG
            } else {
                HWW_CMD
            };
            let p = if retry {
                alloc::vec![0x01]
            } else {
                self.request.clone()
            };
            self.out.push_back(frame(self.cid, cmd, &p));
        }
        if self.stage == Stage::Idle
            && self.poll_at.is_none()
            && let Some(op) = self.ops.pop_front()
        {
            self.start(op);
        }
        if wallet.usb_ready()
            && let Some(r) = self.out.pop_front()
        {
            wallet.usb_send(&r);
        }
        Ok(())
    }

    fn describe(&self) -> String {
        "bitbox02 host session".into()
    }

    fn as_any(&mut self) -> Option<&mut dyn core::any::Any> {
        Some(self)
    }

    fn as_any_ref(&self) -> Option<&dyn core::any::Any> {
        Some(self)
    }
}

/// A `Request` from a scenario's words: the oneof field's name, then its
/// fields as `name=value` (`device_name name=Emu`, `btc_pub coin=BTC
/// keypath=m/84h/0h/0h xpub_type=ZPUB`). An empty request message (`device_info`)
/// takes no fields.
pub fn request(name: &str, args: &[String]) -> Result<Fields, String> {
    let req = SCHEMA.message("Request").expect("in the schema");
    let f = req
        .fields
        .iter()
        .find(|f| f.name == name)
        .ok_or_else(|| format!("Request has no {name}"))?;
    let Ty::Msg(m) = f.ty else {
        unreachable!("every Request field is a message")
    };
    let def = SCHEMA.message(m).expect("in the schema");
    let inner = proto::parse_fields(&SCHEMA, def, args)?;
    Ok(alloc::vec![(name.to_string(), Value::Msg(inner))])
}

// ---------------------------------------------------------------------------
// microSD backups
// ---------------------------------------------------------------------------
//
// A backup is a directory `bitbox02/<id>` on the card holding three copies
// of one protobuf `Backup` (`messages/backup.proto`), each
// `backup_<weekday>_<date>T<time>Z_<n>.bin`; `<id>` is HMAC-SHA256 keyed
// "backup" over the seed padded to 32 bytes, in hex, and the copy carries a
// SHA-256 checksum over its fields (BitBox02 firmware
// `src/rust/bitbox02-rust/src/backup.rs`, Apache-2.0). The seed is the
// BIP-39 entropy.

/// A backup of `entropy` (16, 24 or 32 bytes) as the device writes it:
/// the directory name (`<id>`), a copy's file name for copy `n`, and the
/// bytes of one copy. `timestamp` is the backup's (and the file name's)
/// time, `birthdate` the seed's.
pub fn backup(
    entropy: &[u8],
    name: &str,
    timestamp: u32,
    birthdate: u32,
    generator: &str,
) -> Result<(String, impl Fn(usize) -> String, Vec<u8>), String> {
    if !matches!(entropy.len(), 16 | 24 | 32) || name.len() > 63 || generator.len() > 19 {
        return Err("backup: a 16-, 24- or 32-byte seed, a name of at most 63 bytes".into());
    }
    let mut seed = [0u8; 32];
    seed[..entropy.len()].copy_from_slice(entropy);
    let mut mac = purecrypto::hash::HmacSha256::new(b"backup");
    mac.update(&seed);
    let id = proto::hex(mac.finalize().as_ref());
    // The checksum (`compute_checksum`): the metadata's timestamp, mode
    // (0, plaintext) and name padded to 64; the data's seed length, seed
    // padded to 32, birthdate and generator padded to 20; the obsolete
    // length (0 since 9.13).
    let mut h = Vec::with_capacity(137);
    h.extend_from_slice(&timestamp.to_le_bytes());
    h.push(0);
    let mut padded = [0u8; 64];
    padded[..name.len()].copy_from_slice(name.as_bytes());
    h.extend_from_slice(&padded);
    h.extend_from_slice(&(entropy.len() as u32).to_le_bytes());
    h.extend_from_slice(&seed);
    h.extend_from_slice(&birthdate.to_le_bytes());
    let mut gen20 = [0u8; 20];
    gen20[..generator.len()].copy_from_slice(generator.as_bytes());
    h.extend_from_slice(&gen20);
    h.extend_from_slice(&0u32.to_le_bytes());
    let checksum = sha256(&h);
    // Protobuf, by hand: proto3 leaves zero scalars out.
    fn key(out: &mut Vec<u8>, tag: u32, wire: u8) {
        varint(out, u64::from(tag << 3 | u32::from(wire)));
    }
    fn varint(out: &mut Vec<u8>, mut v: u64) {
        while v >= 0x80 {
            out.push(v as u8 | 0x80);
            v >>= 7;
        }
        out.push(v as u8);
    }
    fn uint(out: &mut Vec<u8>, tag: u32, v: u32) {
        if v != 0 {
            key(out, tag, 0);
            varint(out, u64::from(v));
        }
    }
    fn bytes(out: &mut Vec<u8>, tag: u32, b: &[u8]) {
        if !b.is_empty() {
            key(out, tag, 2);
            varint(out, b.len() as u64);
            out.extend_from_slice(b);
        }
    }
    let mut meta = Vec::new();
    uint(&mut meta, 1, timestamp);
    bytes(&mut meta, 2, name.as_bytes());
    let mut data = Vec::new();
    uint(&mut data, 1, entropy.len() as u32);
    bytes(&mut data, 2, &seed);
    uint(&mut data, 3, birthdate);
    bytes(&mut data, 4, generator.as_bytes());
    let mut content = Vec::new();
    bytes(&mut content, 1, &checksum);
    bytes(&mut content, 2, &meta);
    bytes(&mut content, 4, &data);
    let mut v1 = Vec::new();
    bytes(&mut v1, 1, &content);
    let mut file = Vec::new();
    bytes(&mut file, 1, &v1);
    let when = datetime(timestamp);
    Ok((id, move |n| format!("backup_{when}_{n}.bin"), file))
}

/// What a backup file holds, checked: its seed (the BIP-39 entropy), name
/// and time. The checksum is recomputed and must match, and the file is
/// re-encoded and must be byte for byte what [`backup`] writes (proto3's
/// canonical form): a backup the device made is one the host can make.
/// The directory it sits in must be the seed's id (`dir`).
pub fn backup_read(file: &[u8], dir: &str) -> Result<(Vec<u8>, String, u32), String> {
    /// A field: its tag, its varint value, its bytes.
    type Field<'a> = (u32, u64, &'a [u8]);
    fn fields(mut b: &[u8]) -> Result<Vec<Field<'_>>, String> {
        fn varint(b: &mut &[u8]) -> Result<u64, String> {
            let mut v = 0u64;
            for shift in (0..64).step_by(7) {
                let (&x, rest) = b.split_first().ok_or("truncated varint")?;
                *b = rest;
                v |= u64::from(x & 0x7f) << shift;
                if x & 0x80 == 0 {
                    return Ok(v);
                }
            }
            Err("varint too long".into())
        }
        let mut out = Vec::new();
        while !b.is_empty() {
            let k = varint(&mut b)?;
            match k & 7 {
                0 => out.push(((k >> 3) as u32, varint(&mut b)?, &b[..0])),
                2 => {
                    let n = varint(&mut b)? as usize;
                    let v = b.get(..n).ok_or("truncated field")?;
                    out.push(((k >> 3) as u32, 0, v));
                    b = &b[n..];
                }
                w => return Err(format!("wire type {w}")),
            }
        }
        Ok(out)
    }
    let one = |b: &[u8], tag: u32| -> Result<Vec<u8>, String> {
        fields(b)?
            .into_iter()
            .find(|f| f.0 == tag)
            .map(|f| f.2.to_vec())
            .ok_or_else(|| format!("no field {tag}"))
    };
    let num = |b: &[u8], tag: u32| -> Result<u64, String> {
        Ok(fields(b)?
            .into_iter()
            .find(|f| f.0 == tag)
            .map_or(0, |f| f.1))
    };
    let content = one(&one(file, 1)?, 1)?;
    let meta = one(&content, 2)?;
    let data = one(&content, 4)?;
    let len = num(&data, 1)? as usize;
    let seed = one(&data, 2)?;
    let entropy = seed
        .get(..len)
        .ok_or("seed shorter than its length")?
        .to_vec();
    let name = String::from_utf8(one(&meta, 2).unwrap_or_default()).map_err(|_| "name")?;
    let timestamp = num(&meta, 1)? as u32;
    let birthdate = num(&data, 3)? as u32;
    let generator =
        String::from_utf8(one(&data, 4).unwrap_or_default()).map_err(|_| "generator")?;
    let (id, _, again) = backup(&entropy, &name, timestamp, birthdate, &generator)?;
    if again != file {
        return Err("the file is not the backup its fields make (checksum or encoding)".into());
    }
    if id != dir {
        return Err(format!("the backup is in {dir}, its seed's id is {id}"));
    }
    Ok((entropy, name, timestamp))
}

/// `Mon_2020-09-28T08-30-09Z` for a Unix time (UTC), as the device names
/// its backup files.
pub fn datetime(t: u32) -> String {
    let days = i64::from(t / 86_400);
    let secs = t % 86_400;
    // Days since 1970-01-01 to a civil date (H. Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    let wd = ["Thu", "Fri", "Sat", "Sun", "Mon", "Tue", "Wed"][(days % 7) as usize];
    format!(
        "{wd}_{y:04}-{m:02}-{d:02}T{:02}-{:02}-{:02}Z",
        secs / 3600,
        secs / 60 % 60,
        secs % 60
    )
}

// ---------------------------------------------------------------------------
// The device's text entry
// ---------------------------------------------------------------------------
//
// The firmware types on a "trinary" keyboard on the lower slider: the
// letters on offer split in three groups, a tap picks a group, which splits
// again, until a group of one letter is the letter typed (BitBox02 firmware
// `src/ui/components/trinary_input_char.c`, `trinary_input_string.c`,
// Apache-2.0). For a recovery word the letters on offer are those that
// continue some BIP-39 word, and a prefix only one word has is completed.

/// The letters the password keyboard offers in its first (lowercase) mode.
pub const PASSWORD_LETTERS: &str = "abcdefghijklmnopqrstuvwxyz";

/// How the keyboard splits `alphabet`: thirds, the middle group the smaller
/// when the split is 2-3-3 (`trinary_input_char.c`, `_set_alphabet_internal`).
pub fn split3(alphabet: &str) -> [&str; 3] {
    let len = alphabet.len();
    let (mut left, mut middle) = (len / 3, 2 * len / 3 - len / 3);
    if left == 2 && middle == 3 {
        left = 3;
        middle = 2;
    }
    [
        &alphabet[..left],
        &alphabet[left..left + middle],
        &alphabet[left + middle..],
    ]
}

/// The groups (0 left, 1 middle, 2 right) to tap to type `c` from `alphabet`.
pub fn letter_taps(alphabet: &str, c: char) -> Result<Vec<u8>, String> {
    let mut a = alphabet;
    let mut taps = Vec::new();
    loop {
        let parts = split3(a);
        let i = parts
            .iter()
            .position(|p| p.contains(c))
            .ok_or_else(|| format!("{c:?} is not on the keyboard ({alphabet})"))?;
        taps.push(i as u8);
        if parts[i].len() == 1 {
            return Ok(taps);
        }
        a = parts[i];
    }
}

/// A tap on the upper slider's middle third: the keyboard switch, which
/// shows the next mode's name ("ABC", "123", "&?+" or "abc") and moves the
/// keyboard on to it (`src/ui/components/keyboard_switch.c`). The other taps
/// are the lower slider's groups, 0 to 2.
pub const SWITCH: u8 = 3;

/// The password keyboard's modes (`keyboard_switch.c`, the alphabets of
/// `trinary_input_string.c`). A mode stays until switched again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Keyboard {
    /// `a`-`z`: where the BIP-39 passphrase and the ATECC unit's device
    /// password start.
    Lower,
    /// `A`-`Z`.
    Upper,
    /// `0`-`9`: where the OPTIGA unit's device password starts
    /// (`workflow/password.rs`, `default_to_digits`).
    Digits,
    /// The special characters (the passphrase's keyboard only), offered
    /// two to a group: not typed here.
    Special,
}

impl Keyboard {
    /// The characters the mode offers (`Special`'s are not typed here).
    pub fn alphabet(self) -> &'static str {
        match self {
            Keyboard::Lower => PASSWORD_LETTERS,
            Keyboard::Upper => "ABCDEFGHIJKLMNOPQRSTUVWXYZ",
            Keyboard::Digits => "0123456789",
            Keyboard::Special => "",
        }
    }

    /// The mode a tap on the switch moves to: lower, upper, digits, then
    /// the special characters where the keyboard has them (`special`: the
    /// passphrase's), else lower again.
    pub fn next(self, special: bool) -> Keyboard {
        match self {
            Keyboard::Lower => Keyboard::Upper,
            Keyboard::Upper => Keyboard::Digits,
            Keyboard::Digits if special => Keyboard::Special,
            Keyboard::Digits | Keyboard::Special => Keyboard::Lower,
        }
    }
}

/// The taps that type `text` on the password keyboard, starting in mode
/// `start` (`special`: whether the switch offers the special characters):
/// each character's groups on the lower slider, after as many [`SWITCH`]
/// taps as reach its mode. Letters and digits only.
pub fn password_taps(text: &str, start: Keyboard, special: bool) -> Result<Vec<u8>, String> {
    let mut taps = Vec::new();
    let mut mode = start;
    for c in text.chars() {
        let want = match c {
            'a'..='z' => Keyboard::Lower,
            'A'..='Z' => Keyboard::Upper,
            '0'..='9' => Keyboard::Digits,
            _ => return Err(format!("{c:?}: letters and digits only")),
        };
        while mode != want {
            taps.push(SWITCH);
            mode = mode.next(special);
        }
        taps.extend(letter_taps(mode.alphabet(), c)?);
    }
    Ok(taps)
}

/// The taps that enter `word` from `wordlist` (sorted, lowercase), as the
/// firmware offers it letter by letter and completes a unique prefix; the
/// word is then on the screen, to be confirmed.
pub fn word_taps(word: &str, wordlist: &[&str]) -> Result<Vec<u8>, String> {
    if !wordlist.contains(&word) {
        return Err(format!("{word:?} is not in the word list"));
    }
    let mut typed = String::new();
    let mut taps = Vec::new();
    while typed != word {
        let n = typed.len();
        let mut charset: Vec<u8> = wordlist
            .iter()
            .filter(|w| w.len() > n && w.starts_with(typed.as_str()))
            .map(|w| w.as_bytes()[n])
            .collect();
        charset.dedup();
        let charset = String::from_utf8(charset).map_err(|e| format!("{e}"))?;
        let c = word[n..].chars().next().expect("longer than typed");
        taps.extend(letter_taps(&charset, c)?);
        typed.push(c);
        let mut with = wordlist.iter().filter(|w| w.starts_with(typed.as_str()));
        if let (Some(only), None) = (with.next(), with.next()) {
            typed = only.to_string();
        }
    }
    Ok(taps)
}

/// The words the device offers for the last word of a 12- or 18-word
/// phrase after `entered`: those that complete a valid BIP-39 checksum
/// (BitBox02 firmware `src/rust/bitbox02-rust/src/workflow/mnemonic.rs`,
/// `lastword_choices`; it asks to confirm the word chosen again).
pub fn last_word_choices(entered: &[&str]) -> Vec<&'static str> {
    let english = outscript::bip39::Language::English;
    let head = entered.join(" ");
    english
        .words()
        .filter(|w| outscript::bip39::validate(english, &format!("{head} {w}")).is_ok())
        .collect()
}

/// What entering `mnemonic` (12 or 18 words) on the device's recovery-word
/// keyboard takes, word after word: the keyboard taps of each, the last one
/// typed from [`last_word_choices`].
pub fn mnemonic_taps(mnemonic: &str) -> Result<Vec<Vec<u8>>, String> {
    let words: Vec<&str> = mnemonic.split_whitespace().collect();
    if words.len() != 12 && words.len() != 18 {
        return Err(format!(
            "{} words: 12 or 18 are typed (24 ends in a menu, not modelled here)",
            words.len()
        ));
    }
    let all: Vec<&str> = outscript::bip39::Language::English.words().collect();
    let (last, head) = words.split_last().expect("not empty");
    let mut out = Vec::new();
    for w in head {
        out.push(word_taps(w, &all)?);
    }
    out.push(word_taps(last, &last_word_choices(head))?);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_keyboard_splits_as_the_device_shows() {
        // The first password screen: "abcd efgh | ijklm nopq | rstuv wxyz".
        assert_eq!(
            split3(PASSWORD_LETTERS),
            ["abcdefgh", "ijklmnopq", "rstuvwxyz"]
        );
        // Then "abc | de | fgh", then "a | b | c" (observed on 9.29).
        assert_eq!(split3("abcdefgh"), ["abc", "de", "fgh"]);
        assert_eq!(letter_taps(PASSWORD_LETTERS, 'a').unwrap(), [0, 0, 0]);
        assert_eq!(letter_taps(PASSWORD_LETTERS, 'z').unwrap(), [2, 2, 2]);
        // Upper case: one switch, then the same groups.
        assert_eq!(
            password_taps("aZ", Keyboard::Lower, true).unwrap(),
            [0, 0, 0, SWITCH, 2, 2, 2]
        );
        // "0123456789": 012 | 345 | 6789, then 0 | 1 | 2.
        assert_eq!(password_taps("1", Keyboard::Digits, false).unwrap(), [0, 1]);
        // From digits back to lower: one switch without the special
        // characters, two with.
        assert_eq!(
            password_taps("9a", Keyboard::Digits, false).unwrap(),
            [2, 2, 2, SWITCH, 0, 0, 0]
        );
        assert_eq!(
            password_taps("a", Keyboard::Digits, true).unwrap(),
            [SWITCH, SWITCH, 0, 0, 0]
        );
        assert!(password_taps("a b", Keyboard::Lower, true).is_err());
        // The first recovery-word screen offers no x (no BIP-39 word starts
        // with one): "abcd efgh | ijkl mnop | qrstu vwyz".
        let words: Vec<&str> = outscript::bip39::Language::English.words().collect();
        // "aba" is only "abandon": three letters, then it is completed.
        let abandon = word_taps("abandon", &words).unwrap();
        assert!(abandon.len() <= 9, "{abandon:?}");
        // "abo" leaves "about" and "above": the fourth letter is typed.
        let about = word_taps("about", &words).unwrap();
        assert_ne!(about, abandon);
        assert!(word_taps("bitbox", &words).is_err());
        // The last word comes from the 128 that complete the checksum, on a
        // keyboard of their own: "abandon" x11 offers "about" and "alpha"
        // among them, and "about" takes other taps there.
        let head = ["abandon"; 11];
        let last = last_word_choices(&head);
        assert_eq!(last.len(), 128);
        assert!(last.contains(&"about") && last.contains(&"alpha"));
        let taps = mnemonic_taps(&[&head[..], &["about"]].concat().join(" ")).unwrap();
        assert_eq!(taps.len(), 12);
        assert_ne!(taps[11], about);
    }

    #[test]
    fn backups_are_named_and_laid_out_as_the_device_writes_them() {
        // The firmware's own test (`backup.rs`, `test_create_uninitialized`)
        // names the files of a backup made at 1601281809 so.
        assert_eq!(datetime(1_601_281_809), "Mon_2020-09-28T08-30-09Z");
        assert_eq!(datetime(0), "Thu_1970-01-01T00-00-00Z");
        let (id, file, bytes) =
            backup(&[0u8; 16], "My BitBox", 1_601_281_809, 0, "v9.29.0").unwrap();
        assert_eq!(id.len(), 64);
        assert_eq!(file(2), "backup_Mon_2020-09-28T08-30-09Z_2.bin");
        // Backup { backup_v1 { content { checksum (32 bytes) ... } } }
        assert_eq!(bytes[0], 0x0a);
        assert!(backup(&[0u8; 15], "x", 0, 0, "").is_err());
        // Read back: the seed, name and time, the checksum and the id.
        let (e, n, t) = backup_read(&bytes, &id).unwrap();
        assert_eq!(
            (e, n.as_str(), t),
            (vec![0u8; 16], "My BitBox", 1_601_281_809)
        );
        let mut bad = bytes.clone();
        let last = bad.len() - 1;
        bad[last] ^= 1;
        assert!(backup_read(&bad, &id).is_err());
        assert!(backup_read(&bytes, "elsewhere").is_err());
    }

    #[test]
    fn frames_and_reassembles() {
        let payload: Vec<u8> = (0..150u8).collect();
        let wire = frame(0x1122_3344, HWW_CMD, &payload);
        // 57 + 59 + 59 >= 150: three reports.
        assert_eq!(wire.len(), 3 * REPORT);
        assert_eq!(&wire[..7], &[0x11, 0x22, 0x33, 0x44, 0xc1, 0x00, 150]);
        assert_eq!(&wire[64..69], &[0x11, 0x22, 0x33, 0x44, 0x00]);
        assert_eq!(&wire[128..133], &[0x11, 0x22, 0x33, 0x44, 0x01]);
        let mut r = Reassembly::default();
        assert!(r.feed(&wire[..70]).is_empty());
        assert_eq!(
            r.feed(&wire[70..]),
            alloc::vec![(0x1122_3344, HWW_CMD, payload)]
        );
        assert!(r.is_idle());
    }

    #[test]
    fn requests_encode_their_oneof() {
        let f = request("device_name", &["name=Emu".into()]).unwrap();
        let req = SCHEMA.message("Request").unwrap();
        let b = proto::encode(&SCHEMA, req, &f).unwrap();
        assert_eq!(b, [0x12, 0x05, 0x0a, 0x03, b'E', b'm', b'u']);
        let f = request("device_info", &[]).unwrap();
        assert_eq!(proto::encode(&SCHEMA, req, &f).unwrap(), [0x22, 0x00]);
        assert!(request("nope", &[]).is_err());
    }

    #[test]
    fn info_is_parsed() {
        let mut s = Session::new();
        s.stage = Stage::Info;
        let mut p = alloc::vec![6];
        p.extend_from_slice(b"v9.29.0");
        p[0] = 7;
        p.extend_from_slice(&[0, 1, 0, 0]);
        s.info(&p);
        let l = s.take().unwrap();
        assert_eq!(l.name, "info");
        assert_eq!(proto::get(&l.fields, "version").unwrap().text(), "v9.29.0");
        assert_eq!(proto::get(&l.fields, "edition").unwrap().text(), "1");
    }
}
