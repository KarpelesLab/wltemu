//! SE1, the ATECC608 every Coldcard carries: what wltemu adds around rsemu's
//! `atmel.atecc` model.
//!
//! * [`Se1Tap`]: a listener on the single wire between the MCU's UART and the
//!   part, which decodes the traffic into commands and responses (opcode,
//!   parameters, status) for bring-up. With the `std` feature,
//!   `WLTEMU_SE1=1` prints every exchange to stderr as it happens; without it
//!   the tap still counts commands and keeps the last line for
//!   [`Se1Tap::last`].
//!
//! Shared by every Coldcard generation (Mk3's ATECC608A, Mk4/Mk5/Q's
//! 608B/608C): the wire and the packet layer are the same (the SE1 analysis
//! on rsemu#27 §2, `../coldcard/hw-reference/se1-driver-spec.md`).
//!
//! Sources: DS40002249B §8 (the single wire: tokens, flags, groups),
//! DS40001977 §9 (the packet layer and opcodes). Nothing here is taken from
//! firmware: the decode is of the wire.

use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::fmt::Write as _;

use rsemu::bus::swi::{SwiSlave, Token};
use rsemu::core::Captured;
use rsemu::core::sync::{LockRank, Mutex};
use rsemu::dev::atmel::atecc::Atecc;

use crate::wallet::state::{Reader, Writer};

/// The name of an ATECC opcode (DS40001977 §9, Table 9-4).
fn opcode_name(op: u8) -> &'static str {
    match op {
        0x02 => "Read",
        0x08 => "MAC",
        0x0F => "AES",
        0x11 => "HMAC",
        0x12 => "Write",
        0x15 => "GenDig",
        0x16 => "Nonce",
        0x17 => "Lock",
        0x1B => "Random",
        0x1C => "DeriveKey",
        0x20 => "UpdateExtra",
        0x24 => "Counter",
        0x28 => "CheckMac",
        0x30 => "Info",
        0x40 => "GenKey",
        0x41 => "Sign",
        0x43 => "ECDH",
        0x45 => "Verify",
        0x46 => "PrivWrite",
        0x47 => "SHA",
        0x56 => "KDF",
        0x77 => "SelfTest",
        _ => "?",
    }
}

/// A status byte's meaning (DS40001977 §9.1.2, Table 9-3).
fn status_name(s: u8) -> &'static str {
    match s {
        0x00 => "ok",
        0x01 => "checkmac/verify miscompare",
        0x03 => "parse error",
        0x05 => "ECC fault",
        0x07 => "self-test error",
        0x08 => "health test error",
        0x0F => "execution error",
        0x11 => "after wake",
        0xEE => "watchdog about to expire",
        0xFF => "CRC or communication error",
        _ => "?",
    }
}

/// Which way a byte under assembly is heading.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HostPhase {
    /// The next byte is a flag.
    Flag,
    /// The bytes are a command group after the `0x77` flag.
    Command,
}

/// The decoder: tokens in, lines out.
#[derive(Debug)]
struct Decoder {
    // Host to part.
    phase: HostPhase,
    acc: u8,
    bits: u32,
    group: Vec<u8>,
    // Part to host.
    racc: u8,
    rbits: u32,
    reply: Vec<u8>,
    /// The last decoded line.
    last: String,
    /// Print as well as keep.
    /// Echo each line to stderr (`std` builds only; ignored without `std`).
    #[cfg_attr(not(feature = "std"), allow(dead_code))]
    print: bool,
    /// Exchanges seen, for a test or a status line.
    commands: u64,
}

impl Decoder {
    fn emit(&mut self, line: String) {
        #[cfg(feature = "std")]
        if self.print {
            std::eprintln!("se1 {line}");
        }
        self.last = line;
    }

    /// Whatever the part had started to say, said.
    fn flush_reply(&mut self) {
        if self.reply.is_empty() && self.rbits == 0 {
            return;
        }
        let mut s = String::from("  <- ");
        if self.reply.len() == 4 {
            let st = self.reply[1];
            let _ = write!(s, "status {st:02x} ({})", status_name(st));
        } else {
            let _ = write!(s, "{} bytes:", self.reply.len());
            for b in &self.reply {
                let _ = write!(s, " {b:02x}");
            }
        }
        if self.rbits != 0 {
            let _ = write!(s, " (+{} stray tokens)", self.rbits);
        }
        let count = self.reply.first().copied().map_or(0, usize::from);
        if !self.reply.is_empty() && count != self.reply.len() {
            let _ = write!(s, " [count byte says {count}]");
        }
        self.reply.clear();
        self.racc = 0;
        self.rbits = 0;
        self.emit(s);
    }

    fn command(&mut self) {
        let g = core::mem::take(&mut self.group);
        self.commands += 1;
        let mut s = String::from("->");
        if g.len() >= 7 {
            let (op, p1, p2) = (g[1], g[2], u16::from_le_bytes([g[3], g[4]]));
            let _ = write!(s, " {} ({op:02x}) p1={p1:02x} p2={p2:04x}", opcode_name(op));
            let data = &g[5..g.len() - 2];
            if !data.is_empty() {
                let _ = write!(s, " data[{}]=", data.len());
                for b in data {
                    let _ = write!(s, "{b:02x}");
                }
            }
        } else {
            let _ = write!(s, " short group:");
            for b in &g {
                let _ = write!(s, " {b:02x}");
            }
        }
        self.emit(s);
    }

    /// A byte the host finished sending.
    fn host_byte(&mut self, b: u8) {
        match self.phase {
            HostPhase::Flag => match b {
                0x77 => {
                    self.flush_reply();
                    self.phase = HostPhase::Command;
                    self.group.clear();
                }
                0x88 => self.flush_reply(),
                0xBB => {
                    self.flush_reply();
                    self.emit(String::from("-> idle"));
                }
                0xCC => {
                    self.flush_reply();
                    self.emit(String::from("-> sleep"));
                }
                other => {
                    self.flush_reply();
                    self.emit(alloc::format!("-> unknown flag {other:02x}"));
                }
            },
            HostPhase::Command => {
                self.group.push(b);
                let count = usize::from(self.group[0]);
                if count < 7 || self.group.len() >= count {
                    self.phase = HostPhase::Flag;
                    self.command();
                }
            }
        }
    }

    fn host_token(&mut self, token: Token, low_ns: u64) {
        match token.bit() {
            Some(bit) => {
                self.acc |= u8::from(bit) << self.bits;
                self.bits += 1;
                if self.bits == 8 {
                    let b = self.acc;
                    self.acc = 0;
                    self.bits = 0;
                    self.host_byte(b);
                }
            }
            None => {
                // A wake (or a malformed frame): anything half-assembled is
                // lost, as it is for the part.
                self.flush_reply();
                if self.bits != 0 || self.phase != HostPhase::Flag {
                    self.emit(alloc::format!(
                        "-> (abandoned: {} bytes, {} tokens)",
                        self.group.len(),
                        self.bits
                    ));
                }
                self.acc = 0;
                self.bits = 0;
                self.phase = HostPhase::Flag;
                self.group.clear();
                if token == Token::WAKE {
                    self.emit(alloc::format!("-> wake ({low_ns} ns low)"));
                } else {
                    self.emit(alloc::format!("-> bad token {:02x}", token.0));
                }
            }
        }
    }

    fn part_token(&mut self, token: Token) {
        if let Some(bit) = token.bit() {
            self.racc |= u8::from(bit) << self.rbits;
            self.rbits += 1;
            if self.rbits == 8 {
                self.reply.push(self.racc);
                self.racc = 0;
                self.rbits = 0;
                let count = usize::from(self.reply[0]);
                if self.reply.len() >= count.max(1) {
                    self.flush_reply();
                }
            }
        }
    }
}

/// A listener spliced into SE1's single wire.
///
/// The MCU's UART is pointed at one link and the part sits on another; the
/// tap is the slave on the UART's link and hands every token on to the part
/// unchanged, decoding both directions on the way. It changes no timing: a
/// token reaches the part in the same call that delivered it.
///
/// STOP-GAP (rsemu#225): a token the host sends while the part is busy is
/// not handed on. rsemu 0.0.30's part, having seen tokens while busy, starts
/// its next byte only on a token that follows an idle line (rsemu#214), and
/// it stamps a token from the UART link with its own last published tick
/// rather than the instant the frame was on the wire, so inside a transmit
/// flag it sees gaps of two token frames and resynchronises mid-flag. The
/// Mk4/Mk5/Q bootloader polls through `GenDig` on slot 3 while provisioning
/// SE1; the part then misreads every flag, never answers, and the unit
/// stops on a blank screen five seconds after reset. The part ignores those
/// tokens anyway (DS40002249B §8.2), and the next token after the command
/// then starts a byte, as on rsemu 0.0.29. Goes when rsemu#225 stamps link
/// tokens with their frame's own instant.
#[derive(Debug)]
pub(crate) struct Se1Tap {
    /// The part, once the machine has constructed it.
    part: Arc<Captured<dyn SwiSlave>>,
    /// The same part as an ATECC, to ask whether it is busy (the STOP-GAP
    /// above).
    atecc: Arc<Captured<Atecc>>,
    decoder: Mutex<Decoder>,
}

impl Se1Tap {
    /// A tap for the part `part` will capture. `print` echoes each decoded
    /// line to stderr (with `std`).
    pub(crate) fn new(
        part: Arc<Captured<dyn SwiSlave>>,
        atecc: Arc<Captured<Atecc>>,
        print: bool,
    ) -> Se1Tap {
        Se1Tap {
            part,
            atecc,
            decoder: Mutex::with_rank(
                LockRank::LEAF,
                Decoder {
                    phase: HostPhase::Flag,
                    acc: 0,
                    bits: 0,
                    group: Vec::new(),
                    racc: 0,
                    rbits: 0,
                    reply: Vec::new(),
                    last: String::new(),
                    print,
                    commands: 0,
                },
            ),
        }
    }

    /// The last line decoded.
    pub(crate) fn last(&self) -> String {
        self.decoder.lock().last.clone()
    }

    /// Command groups the host has sent.
    pub(crate) fn commands(&self) -> u64 {
        self.decoder.lock().commands
    }

    /// The decoder's state, for a save state (`wallet::state`): a token
    /// half way through a byte, a group half way through a command, and
    /// the counters [`Se1Tap::commands`] and [`Se1Tap::last`] report.
    pub(crate) fn save(&self, w: &mut Writer) {
        let d = self.decoder.lock();
        w.bool(d.phase == HostPhase::Command);
        w.u8(d.acc);
        w.u32(d.bits);
        w.bytes(&d.group);
        w.u8(d.racc);
        w.u32(d.rbits);
        w.bytes(&d.reply);
        w.str(&d.last);
        w.u64(d.commands);
    }

    /// Read what [`Se1Tap::save`] wrote.
    pub(crate) fn load(&self, r: &mut Reader<'_>) -> crate::Result<()> {
        let phase = if r.bool()? {
            HostPhase::Command
        } else {
            HostPhase::Flag
        };
        let (acc, bits, group) = (r.u8()?, r.u32()?, r.bytes()?.to_vec());
        let (racc, rbits, reply) = (r.u8()?, r.u32()?, r.bytes()?.to_vec());
        let (last, commands) = (r.str()?, r.u64()?);
        let mut d = self.decoder.lock();
        d.phase = phase;
        (d.acc, d.bits, d.group) = (acc, bits, group);
        (d.racc, d.rbits, d.reply) = (racc, rbits, reply);
        (d.last, d.commands) = (last, commands);
        Ok(())
    }
}

impl SwiSlave for Se1Tap {
    fn token(&self, token: Token, low_ns: u64) {
        self.decoder.lock().host_token(token, low_ns);
        // STOP-GAP (rsemu#225): see the type's docs.
        if self.atecc.last().is_some_and(|p| p.busy()) {
            return;
        }
        if let Some(part) = self.part.last() {
            part.token(token, low_ns);
        }
    }

    fn next_token(&self) -> Option<Token> {
        let token = self.part.last()?.next_token()?;
        self.decoder.lock().part_token(token);
        Some(token)
    }

    fn peek_token(&self) -> Option<Token> {
        self.part.last()?.peek_token()
    }
}
