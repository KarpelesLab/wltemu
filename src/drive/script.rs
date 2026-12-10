//! The scenario format: a small line-based script over the [`Driver`].
//!
//! ```text
//! # Coldcard Mk3: the bootloader's first screen
//! model   coldcard-mk3
//! image   fw:3.0.6
//! font    coldcard-mk3.glyphs
//! wait    screen changed            within 5s
//! wait    screen ~ "Replug"         within 10s
//! press   ok
//! type    1234
//! expect  screen ~ "Confirm PIN"
//! expect  entropy STM32L496RGT6 delivered >= 32
//! png     after-pin.png
//! ```
//!
//! One command per line; `#` starts a comment; arguments are words or
//! `"double-quoted strings"` (with `\"` and `\\`). The header directives
//! (`model`, `image`, `seed`, `font`) may appear anywhere but take effect
//! before the first step. `docs/automation.md` lists every command.
//!
//! The runner stops at the first failing step and reports it with its line
//! number; what ran before it is in the report too.

use alloc::boxed::Box;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

use super::{DriveError, Driver, Predicate, Rect};

mod runstate;
pub use runstate::prefix_group;

/// A parse error, with its 1-based line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseError {
    /// Line number, from 1.
    pub line: usize,
    /// What is wrong.
    pub msg: String,
}

impl core::fmt::Display for ParseError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "line {}: {}", self.line, self.msg)
    }
}

/// Which entropy counter.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Counter {
    /// [`crate::wallet::EntropyCount::draws`].
    Draws,
    /// [`crate::wallet::EntropyCount::delivered`].
    Delivered,
    /// [`crate::wallet::EntropyCount::internal`].
    Internal,
}

/// A comparison.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cmp {
    /// `>=`
    Ge,
    /// `>`
    Gt,
    /// `<=`
    Le,
    /// `<`
    Lt,
    /// `==`
    Eq,
}

impl Cmp {
    fn holds(self, a: u64, b: u64) -> bool {
        match self {
            Cmp::Ge => a >= b,
            Cmp::Gt => a > b,
            Cmp::Le => a <= b,
            Cmp::Lt => a < b,
            Cmp::Eq => a == b,
        }
    }
    fn as_str(self) -> &'static str {
        match self {
            Cmp::Ge => ">=",
            Cmp::Gt => ">",
            Cmp::Le => "<=",
            Cmp::Lt => "<",
            Cmp::Eq => "==",
        }
    }
}

/// One step.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    /// `run 500ms`: advance time.
    Run(u64),
    /// `press ok`: press and release a key.
    Press(String),
    /// `hold ok`: put a key down.
    Hold(String),
    /// `release ok`: let it up.
    Release(String),
    /// `touch x y`: tap the touch panel.
    Touch(u16, u16),
    /// `touch x y down` / `touch x y up`: put a finger down there and leave
    /// it, or lift it: a contact held while other steps run (the BitBox02's
    /// two sliders, held at once to confirm).
    TouchContact(u16, u16, bool),
    /// `swipe x0 y0 x1 y1 [<time>]`: drag across the touch panel (default
    /// 300 ms).
    Swipe(u16, u16, u16, u16, u64),
    /// `type 1234`: one key per character.
    Type(String),
    /// `wait <cond> within <time>` (also `boot until <cond> within <time>`).
    Wait(Predicate, u64),
    /// `expect <cond>` (with `within <time>`, a wait).
    Expect(Predicate),
    /// `expect entropy <source> <counter> <op> <n>`: counters since the
    /// last `mark entropy` (or the start).
    Entropy(String, Counter, Cmp, u64),
    /// `mark` / `mark screen`: the reference for `changed`.
    Mark,
    /// `mark entropy`: the reference for `expect entropy`.
    MarkEntropy,
    /// `png <file>`: save the screen.
    Png(String),
    /// `show`: log the screen's hash and text.
    Show,
    /// `diag`: log the wallet's diagnostics line (PC, faults, USB state).
    Diag,
    /// `power cycle`: cut and restore power ([`crate::wallet::Wallet::power_cycle`]):
    /// what a person does when the device asks to be unplugged.
    PowerCycle,
    /// `power usb off|on`: pull or plug external power on a board that can
    /// run from its battery ([`crate::wallet::Wallet::external_power`]).
    ExternalPower(bool),
    /// `qr <text>`: hold a code up to the QR scanner
    /// ([`crate::wallet::Wallet::show_code`]); the rest of the line, verbatim.
    Qr(String),
    /// `nfc tap [TEXT]`: a phone taps the NFC antenna
    /// ([`crate::wallet::Wallet::nfc_tap`]); with TEXT, what it reads from
    /// the tag must contain it.
    NfcTap(Option<String>),
    /// `keytime <down> <gap> [settle <quiet>]`: how long `press` holds a
    /// key, the pause, and how long the screen must then stay unchanged
    /// (0: not waited for).
    KeyTime(u64, u64, u64),
    /// `snapshot <name>`: keep the wallet's save state and the driver's
    /// clock under `name` ([`Driver::save_state`]), in memory, for
    /// `restore`.
    Snapshot(String),
    /// `restore <name>`: continue from the `snapshot` of that name: the
    /// wallet, its screen and the virtual clock as they were. Scenario
    /// variables are not rewound, and a Trezor host session stops
    /// ([`Driver::load_state`]).
    Restore(String),
    /// `checkpoint <name>`: where a run's prefix state may be kept, and
    /// later runs of any scenario with the same steps up to here resume
    /// from it, when the front end keeps a prefix cache
    /// ([`Host::prefix_enabled`]); otherwise nothing.
    Checkpoint(String),
    /// `state save <file>`: write the run state (the wallet, the clock, the
    /// variables, a Trezor host session's settings) for a scenario's
    /// `state` header ([`Host::save`]).
    StateSave(String),
    /// `usb send <hex>`.
    UsbSend(Vec<u8>),
    /// `usb line TEXT...`: TEXT, variables expanded, then CR LF (a text
    /// protocol's command line, Specter's).
    UsbLine(String),
    /// `usb interfaces CLASS N`: the configuration the host enumerated
    /// (`Wallet::usb_configuration`) has N interfaces of class CLASS (hex,
    /// `03` HID); all of them are logged.
    UsbInterfaces(u8, usize),
    /// `usb select N`: move the USB packets on interface N's endpoints
    /// (`Wallet::usb_select_interface`; the BitBox02's U2F interface is 1).
    UsbSelect(u8),
    /// `usb expect <hex>`: the next bytes the device sends start with this.
    UsbExpect(Vec<u8>, u64),
    /// `card [slot N] ...`: the microSD card in slot N (default 0; the
    /// Coldcard Q's slot B is 1), see [`CardOp`].
    Card(usize, CardOp),
    /// `camera ...`: what the camera sees, see [`CameraOp`].
    Camera(CameraOp),
    /// `bridge <spec>`: open a bridge (the front end's [`Host::bridge`]) and
    /// pump it from now on.
    Bridge(String),
    /// `env NAME value`: a variable, exported to host commands.
    Env(String, String),
    /// `capture NAME <what>` / `append NAME <what>`: text into a variable.
    Capture {
        /// The variable.
        name: String,
        /// Add to it (space-separated) instead of replacing it.
        append: bool,
        /// Where the text comes from.
        from: Source,
    },
    /// `host start [@name] <cmd>`: a host command in the background.
    HostStart(String, String),
    /// `host run [@name] <cmd>`: start it, wait (within the `host timeout`),
    /// fail unless it exits 0.
    HostRun(String, String),
    /// `host wait [@name] [within <time>]`: run the wallet until it exits.
    HostWait(String, u64),
    /// `host send [@name] <text>`: a line to its standard input.
    HostSend(String, String),
    /// `host type [@name] <text>`: characters to its standard input, no
    /// newline (for a program that reads key by key).
    HostType(String, String),
    /// `host kill [@name]`.
    HostKill(String),
    /// `host timeout <time>`: the default for `host run` / `host wait`.
    HostTimeout(u64),
    /// `expect host [@name] exit [== n]` (default 0).
    HostExit(String, i32),
    /// `expect host [@name] output ~ "text"` (`!~` negated).
    HostOutput(String, String, bool),
    /// `repeat <n>`: run the block up to `end` n times (`break if` leaves
    /// it early). The count is a number, or a variable (`$D`) holding one,
    /// read when the loop starts.
    Repeat(String),
    /// `settle <time> [within <time>]`: run until the screen has not changed
    /// for that long (an animation is over).
    Settle(u64, u64),
    /// `end` of a `repeat` block.
    End,
    /// `break if <cond>`: leave the innermost `repeat` when it holds.
    BreakIf(Cond),
    /// `fail <message>`: stop the scenario here.
    Fail(String),
    /// `btc mnemonic|address|xpub|message ...`: an independent check
    /// (`drive::btc`), the arguments as written (expanded when run).
    Btc(Vec<String>),
    /// `rpc <method> args... [== value]`: a Bitcoin Core JSON-RPC call to
    /// `$BTC_RPC` (default rpc.modchain.net), its result compared when
    /// `== value` is given, and kept for `capture NAME rpc`.
    Rpc(Vec<String>),
    /// `nth NAME LIST TEXT`: NAME is item N (from 1) of the space-separated
    /// LIST, N being the first number in TEXT ("Select word 2 of 12:").
    Nth(String, String, String),
    /// `multitap TEXT KEY=X,Y ... [gap T]`: type TEXT on a multi-tap
    /// touch keyboard: each key is the letters it cycles through (`abc`)
    /// and where it is; a letter is its key tapped once per position, and
    /// two letters on the same key are `gap` apart (default 1.2 s, longer
    /// than the keyboard's cycle timeout).
    Multitap(String, Vec<(String, u16, u16)>, u64),
    /// `prefix NAME TEXT N`: NAME is the first N characters of TEXT.
    Prefix(String, String, usize),
    /// `qrparts NAME bbqr|ur SIZE TEXT`: NAME is the space-separated codes
    /// a phone wallet would animate to show TEXT ([`super::qr::sequence`]:
    /// BBQr parts of at most SIZE characters, or UR parts of fragments of
    /// at most SIZE bytes; a PSBT goes as binary), and `NAME_COUNT` how
    /// many; `nth` picks one for `camera qr`.
    QrParts(String, String, usize, String),
    /// `char NAME TEXT N`: NAME is TEXT's Nth character (from 1; empty past
    /// its end). N is expanded when the step runs, so a loop's `$N` works.
    Char(String, String, String),
    /// `tap-match TEXT region X Y W H [region X Y W H ...]`: touch the
    /// centre of the region whose text (spaces ignored) is TEXT.
    TapMatch(String, Vec<Rect>),
    /// `press-match TEXT KEY region X Y W H [KEY region X Y W H ...]`: press
    /// the key of the region whose text (spaces ignored) is TEXT: a quiz on
    /// a device with keys, each choice on its own line beside its key.
    PressMatch(String, Vec<(String, Rect)>),
    /// `nest-pick WORD [DOWN OK] [region X Y W H]`: pick WORD in a nested word menu (the
    /// Coldcard's Seed Word Nest Menu): a sorted list of entries, a prefix
    /// ending in `-` opening the next level, the selected entry drawn
    /// inverted (so not read). At each level the entry below the selection
    /// is read and the selection moved down while that entry (without its
    /// `-`) sorts at or before WORD; then OK. Keys `8` and `ok` by default;
    /// the list read in the region (the whole screen by default: leave out a
    /// line the screen cuts off).
    NestPick(String, String, String, Option<Rect>),
    /// `menu-pick TEXT [DOWN OK] [region X Y W H]`: in a menu whose
    /// selected entry is drawn inverted (a lit bar, as [`Command::NestPick`]
    /// reads it), move the selection down until it is the entry that begins
    /// with TEXT (spaces and case ignored: `Advanced` picks `Advanced/Tools`),
    /// then OK. Fails once the selection has
    /// gone round the whole menu without finding it. For menus whose order
    /// differs between releases.
    MenuPick(String, String, String, Option<Rect>),
    /// `trezor start`: a native Trezor host session on the device's USB.
    TrezorStart,
    /// `trezor send <Message> [name=value ...]`.
    TrezorSend(String, Vec<String>),
    /// `trezor expect <Message> [name=value ...] [within <time>]`: the next
    /// message from the device is that one, with those field values.
    TrezorExpect(String, Vec<String>, u64),
    /// `trezor passphrase <text>`: answer `PassphraseRequest` with it.
    TrezorPassphrase(String),
    /// `trezor autoack on|off`: answer `ButtonRequest` by itself.
    TrezorAutoAck(bool),
    /// `trezor sign-tx in PATH ADDRESS AMOUNT ... out ADDRESS AMOUNT ...
    /// [change PATH AMOUNT ...]`: send `SignTx` and answer the device's
    /// `TxRequest`s from that transaction (each input funded by a made-up
    /// previous transaction paying ADDRESS); `trezor expect TxRequest
    /// request_type=TXFINISHED` then carries `signed_tx`.
    TrezorSignTx(Vec<String>),
    /// `trezor matrix <mnemonic>`: read the matrix-recovery grid on the
    /// screen and answer `WordAck` with the key of the cell holding the word
    /// the device asks for.
    TrezorMatrix(String),
    /// `trezor cipher <mnemonic>`: a KeepKey recovery: read the cipher on
    /// the screen at each `CharacterRequest` and answer `CharacterAck` with
    /// the next letter of the word through it (`drive::keepkey`).
    TrezorCipher(String),
    /// `trezor words <mnemonic>`: a KeepKey scrambled-word recovery (5.6.1
    /// to 6.2.2): at each `WordRequest` read the word the screen asks for
    /// (a decoy by name, or the Nth word of the seed) and answer `WordAck`
    /// with it (`drive::keepkey::word_asked`). It and `trezor cipher` each
    /// answer whichever of the two the device asks, so one scenario
    /// recovers on every release.
    TrezorWords(String),
    /// `trezor upload <file|fw:VERSION>`: install that firmware image through
    /// the bootloader: `FirmwareErase` with its length, then every
    /// `FirmwareRequest` answered with the bytes it asks for
    /// (`drive::trezor::update`); `trezor expect Success` then waits for the
    /// bootloader's verdict.
    TrezorUpload(String),
    /// `ckcc ...`: Coinkite's ckcc protocol on the device's USB, spoken
    /// natively (`drive::ckcc`).
    Ckcc(CkccStep),
    /// `bitbox ...`: the BitBox02's HWW protocol on its USB, spoken
    /// natively (`drive::bitbox`).
    Bitbox(BitboxStep),
    /// `catcard ...`: CatCard's own USB protocol and its paired encrypted
    /// channel, spoken natively (`drive::catcard`).
    Catcard(super::catcard::Step),
}

/// A `bitbox` step.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BitboxStep {
    /// `bitbox start`: a host session (no channel yet).
    Start,
    /// `bitbox info`: the unencrypted device info (`info`).
    Info,
    /// `bitbox reset`: reset the device's HWW session (`reset`).
    Reset,
    /// `bitbox pair`: the Noise handshake; the device shows the pairing
    /// code and waits for it to be confirmed on its sliders (`paired`, with
    /// `code` and `confirmed`).
    Pair,
    /// `bitbox send NAME [field=value ...]`: one encrypted `Request`, its
    /// oneof field `NAME` (`device_name name=Emu`).
    Send(String, Vec<String>),
    /// `bitbox type TEXT`: type TEXT (letters and digits) on the device's
    /// password keyboard as it opens for the passphrase (lowercase first),
    /// tapping the lower slider's groups and the keyboard switch in the
    /// upper slider's middle (`drive::bitbox::password_taps`).
    Type(String),
    /// `bitbox pin TEXT`: the same on the keyboard as it opens for the
    /// device password of an OPTIGA unit (digits first).
    Pin(String),
    /// `bitbox word WORD`: enter a BIP-39 word on the device's recovery-word
    /// keyboard, which offers only the letters that continue a word and
    /// completes a unique prefix.
    Word(String),
    /// `bitbox words MNEMONIC`: the whole phrase (12 or 18 words), each word
    /// typed and confirmed (upper right), the last from the words that
    /// complete its checksum and confirmed twice, as the device asks.
    Words(String),
    /// `bitbox expect NAME [field=value ...] [within T]`: the next result
    /// (`info`, `reset`, `paired`, a `Response` field such as `success`,
    /// `device_info`, `pub`, or `failed`), with these fields. Its fields
    /// are left in `$BITBOX_<FIELD>`.
    Expect(String, Vec<String>, u64),
    /// `bitbox backup-put NAME TIMESTAMP MNEMONIC`: a microSD backup of the
    /// phrase's seed, named NAME and made at TIMESTAMP (Unix time), written
    /// onto the card as the device writes one (`drive::bitbox::backup`: the
    /// directory `bitbox02/<id>`, three copies); `$BITBOX_BACKUP_ID` is the
    /// id.
    BackupPut(String, String, String),
    /// `bitbox backup-read`: the one backup on the card (`bitbox02/<id>`),
    /// read and checked as the device would read it
    /// (`drive::bitbox::backup_read`: checksum, id, canonical encoding);
    /// `$BITBOX_BACKUP_WORDS` is its seed as BIP-39 words,
    /// `$BITBOX_BACKUP_ID` and `$BITBOX_BACKUP_NAME` the rest.
    BackupRead,
    /// `bitbox sign-tx ACCOUNT XPUB in PATH AMOUNT ... out ADDRESS AMOUNT
    /// ... [change PATH AMOUNT ...]`: sign a P2WPKH transaction
    /// (`drive::bitbox::sign`): each input spends a made-up transaction
    /// paying AMOUNT to the key at PATH, which the host derives from the
    /// account's XPUB (at ACCOUNT, `m/84h/0h/0h`); the session answers every
    /// request of the device and ends in `signed` with `tx`.
    SignTx(Vec<String>),
    /// `bitbox u2f-init`: `U2FHID_INIT` on the selected interface (`usb
    /// select 1` first): `u2f_init` with the channel id (`drive::bitbox::u2f`).
    U2fInit,
    /// `bitbox u2f-register APP_ID CHALLENGE`: U2F `REGISTER`, sent again
    /// while the device asks on its screen: `u2f_register`, its attestation
    /// signature checked under the certificate's key.
    U2fRegister(String, String),
    /// `bitbox u2f-auth APP_ID CHALLENGE`: U2F `AUTHENTICATE` with the
    /// credential registered for APP_ID: `u2f_authenticate` with `counter`,
    /// its signature checked under the registered key.
    U2fAuth(String, String),
}

/// A `ckcc` step.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CkccStep {
    /// `ckcc start [v1|v2|clear]`: a host session; unless `clear`, it sets
    /// up the encrypted link first (`ncry` version 1 by default) and the
    /// device's `mypb` is the first thing to `ckcc expect`.
    Start(Option<u32>),
    /// `ckcc send OPCODE [hex:BYTES | TEXT...]`: one request as is.
    Send(String, Option<String>),
    /// `ckcc expect NAME [field=value ...] [within T]`: the next outcome
    /// is NAME (a reply code, or a helper's: `xpub`, `addr`, `msg`,
    /// `psbt`, `tx`, `mitm`), with those field values.
    Expect(String, Vec<String>, u64),
    /// `ckcc xpub PATH`.
    Xpub(String),
    /// `ckcc addr PATH FORMAT`: `show`.
    Addr(String, String),
    /// `ckcc msg PATH FORMAT TEXT...`: sign a message, polled.
    Msg(String, String, String),
    /// `ckcc sign-psbt FILE [finalize]`: upload, sign, poll, download.
    SignPsbt(String, bool),
    /// `ckcc mitm`: the device signs the session key; checked.
    Mitm,
    /// `ckcc passphrase TEXT`: `pass`, then `pwok` polled.
    Passphrase(String),
    /// `ckcc backup`: `back`, `bkok` polled, the file downloaded.
    Backup,
    /// `ckcc enroll FILE`: a multisig setup file uploaded and `enrl`.
    Enroll(String),
    /// `ckcc restore [FILE] [flag N]`: a backup file uploaded and `rest`
    /// with flag byte N (default 0); without FILE, the backup the last
    /// `ckcc expect backup` took.
    Restore(Option<String>, u8),
    /// `ckcc multisig-addr FILE SUBPATH`: `p2sh` for the address of that
    /// setup file's wallet at SUBPATH (`0/0`).
    MultisigAddr(String, String),
    /// `ckcc msck FILE`: `msck` with that setup file's M, N and
    /// fingerprints.
    Msck(String),
    /// `ckcc backup-check WORDS [contains TEXT]`: the backup the last
    /// `ckcc expect backup` took is a 7-Zip archive (signature, header
    /// CRCs), encrypted with AES-256 under WORDS (the password the device
    /// showed, words joined by single spaces), whose files decrypt and pass
    /// their CRCs; with `contains`, one of them contains TEXT.
    BackupCheck(String, Option<String>),
    /// `ckcc save FIELD FILE`: write a bytes field of the last outcome
    /// `ckcc expect` took (`backup`, `psbt`, `tx`) to FILE in the output
    /// directory.
    Save(String, String),
}

/// How `capture` keeps the text it read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextMode {
    /// As read.
    Plain,
    /// Without whitespace (`nospace`).
    NoSpace,
    /// Its words of letters only (`words`).
    Words,
}

/// Where `capture` takes its text from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    /// The screen, or a region of it, read with the font: its non-empty
    /// lines joined by ` | ` (or line `n` only, from 0); with `nospace`,
    /// without the spaces read inside it (a word in a large font, whose
    /// letter gaps can be as wide as the font's space); with `words`, only
    /// its words of letters, space-separated (a numbered word list
    /// "1. live | 2. guess" reads "live guess").
    Screen(Option<Rect>, Option<usize>, TextMode),
    /// `region A or B ...`: the first of these regions that reads cleanly
    /// (no unknown glyph; with `nospace`/`words`, letters and digits only)
    /// and is not empty; else the first's text.
    FirstOf(Vec<Rect>, Option<usize>, TextMode),
    /// A host command's output: its last non-empty line, trimmed.
    HostOutput(String),
    /// The result of the last `rpc` step, as text.
    Rpc,
    /// A field of the last message `trezor expect` took (`address`,
    /// `node.public_key`, `path[2]`).
    Trezor(String),
    /// A field of the last outcome `ckcc expect` took (`xpub`, `address`,
    /// `signature`, `psbt`; `:base64` for bytes in Base64).
    Ckcc(String),
    /// `catcard code|payload|text`: the pairing code (`123 456`), or the
    /// last reply `catcard expect` took (hex, or as text).
    Catcard(String),
    /// The QR code on the screen (`drive::qr`'s reader), as text; with
    /// `parts`, the wallet runs (up to the time given) until every part of
    /// an animated code has been seen, and the parts are joined.
    Qr {
        /// Collect an animated code's parts.
        parts: bool,
        /// How long to run for them (ns).
        within: u64,
    },
    /// `usb [within T]`: the next line of text the device sends on USB (up
    /// to CR or LF, trimmed), skipping empty lines and a text protocol's
    /// `ACK` (Specter's "processing" answer); default limit 10 s.
    Usb(u64),
}

/// What `break if` tests.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Cond {
    /// A screen condition.
    Screen(Predicate),
    /// `host [@name] exited`.
    HostExited(String),
    /// `host [@name] output ~ "text"`.
    HostOutput(String, String),
    /// `trezor received <Message>`: that message from the device is
    /// waiting to be taken (by `trezor expect`).
    TrezorReceived(String),
    /// `ckcc received <NAME>`: that outcome is waiting to be taken (by
    /// `ckcc expect`).
    CkccReceived(String),
}

/// What a `camera` step puts in front of the lens ([`Wallet::camera`]).
///
/// [`Wallet::camera`]: crate::wallet::Wallet::camera
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CameraOp {
    /// `camera qr <text...>`: a QR code of the text (level M, alphanumeric
    /// mode when the text allows it, byte mode otherwise),
    /// black on white, centred in a 640 × 480 picture ([`super::qr`]).
    Qr(String),
    /// `camera qr-close <text...>`: the same code held close to the lens:
    /// the code and its four-module quiet zone fill the field's height
    /// ([`CameraImage::qr_close`]), as a person holds a dense code up to
    /// fill the viewfinder.
    QrClose(String),
    /// `camera <file.png>`: a picture from a file ([`Host::load`]; a PNG
    /// [`super::png::decode`] reads).
    Picture(String),
    /// `camera noise [SEED]`: a 64 × 48 picture of random colours (a
    /// SplitMix64 stream from SEED, default 0), the same every run: a scene
    /// for a wallet that draws entropy from its camera.
    Noise(u64),
    /// `camera none`: nothing in front of the lens.
    None,
}

/// What a `card` step does. Images and files are named as the front end
/// resolves them ([`Host::load`], [`Host::save`]); names on the card are
/// paths in its FAT filesystem ([`crate::fat`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CardOp {
    /// `card insert <image>` (or `card insert blank`: a freshly formatted
    /// card): push a card in.
    Insert(String),
    /// `card eject`: take it out.
    Eject,
    /// `card put <name> <file>`: what a person does at a PC: take the card
    /// out (or take a blank one if the slot is empty), write `file` onto it
    /// as `name`, and push it back in.
    Put(String, String),
    /// `card get <name-or-glob> <file>`: read the card in the slot as it
    /// stands and save the one file matching the name (`*` and `?` work:
    /// `*-signed.psbt`) as `file`.
    Get(String, String),
    /// `card expect <name-or-glob> [within <time>]`: exactly one file on the
    /// card matches; with a time, keep looking (every 500 ms of virtual time)
    /// until one does.
    Expect(String, u64),
    /// `card save <file>`: save the whole card image.
    Save(String),
}

/// A step and where it came from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Step {
    /// Line number, from 1.
    pub line: usize,
    /// The line as written (trimmed).
    pub source: String,
    /// What it does.
    pub command: Command,
}

/// A parsed scenario.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Scenario {
    /// `model <id>`.
    pub model: Option<String>,
    /// `image <path | fw:<version>>`: the front end resolves it.
    pub image: Option<String>,
    /// `seed <n>`: recorded in reports. The `Wallet` trait has no seed input
    /// yet, so a run is deterministic per image but not per seed.
    pub seed: Option<u64>,
    /// `font <file>`: the front end loads it.
    pub font: Option<String>,
    /// `bootloader <path | auto | none>`: boot code for an image that does
    /// not carry its own (a Trezor Model T's): a file, the one the vendor's
    /// manifest names for the image (`auto`), or none (direct boot). The
    /// front end resolves it.
    pub bootloader: Option<String>,
    /// `resources <path | auto>`: files the device carries beside its
    /// firmware, as its factory leaves them (the OneKey Touch's resource
    /// package on its eMMC, [`crate::wallet::OpenOptions::resources`]): a
    /// file, or the package the vendor publishes for the image's version
    /// (`auto`). The front end resolves it.
    pub resources: Option<String>,
    /// `state <file>`: start from this save state (a `state save` file, or
    /// any `.wltstate` of the same model and image) instead of power-on.
    /// The runner reads it through [`Host::load`].
    pub state: Option<String>,
    /// `engine <interp | jit>`: the engine the scenario asks to run on when
    /// its front end is told none (`--engine`, the page's choice and the
    /// matrix's `--engine` win over it). A speed knob only: the run is the
    /// same on either, and where the JIT cannot run it interprets, saying so
    /// ([`crate::drive::runner::open_driver`]).
    pub engine: Option<crate::wallet::Engine>,
    /// The steps, in order.
    pub steps: Vec<Step>,
}

/// Split a line into words, honouring double quotes.
fn words(line: &str) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut chars = line.chars().peekable();
    let mut in_word = false;
    while let Some(c) = chars.next() {
        match c {
            '"' => {
                in_word = true;
                loop {
                    match chars.next() {
                        Some('"') => break,
                        Some('\\') => match chars.next() {
                            Some(e) => cur.push(e),
                            None => return Err("unterminated string".into()),
                        },
                        Some(c) => cur.push(c),
                        None => return Err("unterminated string".into()),
                    }
                }
            }
            '#' if !in_word => break,
            c if c.is_whitespace() => {
                if in_word {
                    out.push(core::mem::take(&mut cur));
                    in_word = false;
                }
            }
            c => {
                in_word = true;
                cur.push(c);
            }
        }
    }
    if in_word {
        out.push(cur);
    }
    Ok(out)
}

/// `30s`, `500ms`, `2m`, `100us`, `20ns`; a bare number is milliseconds.
pub fn parse_duration(s: &str) -> Option<u64> {
    let split = s
        .find(|c: char| !c.is_ascii_digit() && c != '.')
        .unwrap_or(s.len());
    let (num, unit) = s.split_at(split);
    let scale: u64 = match unit {
        "" | "ms" => 1_000_000,
        "s" => 1_000_000_000,
        "m" | "min" => 60_000_000_000,
        "us" => 1_000,
        "ns" => 1,
        _ => return None,
    };
    if let Some((i, f)) = num.split_once('.') {
        let i: u64 = if i.is_empty() { 0 } else { i.parse().ok()? };
        let mut frac = 0u64;
        let mut div = 1u64;
        for d in f.chars().take(9) {
            frac = frac * 10 + u64::from(d.to_digit(10)?);
            div *= 10;
        }
        Some(i * scale + frac * scale / div)
    } else {
        num.parse::<u64>().ok()?.checked_mul(scale)
    }
}

/// The interfaces of a configuration descriptor set: (bInterfaceNumber,
/// class, subclass, protocol) of each interface descriptor (USB 2.0
/// §9.6.5: type 4, the number at +2, the class triple at +5), alternate
/// settings included.
fn usb_interfaces(cfg: &[u8]) -> Vec<(u8, u8, u8, u8)> {
    let mut out = Vec::new();
    let mut at = 0;
    while at + 2 <= cfg.len() {
        let len = usize::from(cfg[at]);
        if len < 2 {
            break;
        }
        if cfg[at + 1] == 4 && len >= 9 && at + 9 <= cfg.len() {
            out.push((cfg[at + 2], cfg[at + 5], cfg[at + 6], cfg[at + 7]));
        }
        at += len;
    }
    out
}

fn hex_bytes(s: &str) -> Option<Vec<u8>> {
    let s: String = s
        .chars()
        .filter(|c| !c.is_whitespace() && *c != ':')
        .collect();
    if !s.len().is_multiple_of(2) {
        return None;
    }
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).ok())
        .collect()
}

/// Parse a condition from words: `[not] <subject> <relation>`, where subject
/// is `screen` or `region x y w h` and relation is `~ "text"`, `!~ "text"`,
/// `== <hash>`, `!= <hash>`, `changed`, `lit` or `blank`, or for a region
/// `colour <rrggbb> <tolerance>`. Returns the predicate and how many words
/// it used.
fn predicate(w: &[String]) -> Result<(Predicate, usize), String> {
    let mut i = 0;
    let mut negate = false;
    if w.first().is_some_and(|s| s == "not") {
        negate = true;
        i += 1;
    }
    let region = match w.get(i).map(String::as_str) {
        Some("screen") => {
            i += 1;
            None
        }
        Some("region") => {
            let n = |k: usize| -> Result<u16, String> {
                w.get(i + k)
                    .and_then(|v| v.parse().ok())
                    .ok_or_else(|| "region wants x y w h".to_string())
            };
            let r = Rect {
                x: n(1)?,
                y: n(2)?,
                w: n(3)?,
                h: n(4)?,
            };
            i += 5;
            Some(r)
        }
        _ => return Err("a condition starts with `screen` or `region x y w h`".into()),
    };
    let rel = w.get(i).map(String::as_str).ok_or("missing relation")?;
    i += 1;
    let arg = |k: usize| {
        w.get(k)
            .cloned()
            .ok_or_else(|| format!("{rel} wants an argument"))
    };
    let hash = |s: String| {
        u64::from_str_radix(s.trim_start_matches("0x"), 16)
            .map_err(|_| format!("{s:?} is not a hex hash"))
    };
    let (p, flip) = match (rel, region) {
        ("~", None) => (Predicate::Text(arg(i)?), false),
        ("!~", None) => (Predicate::Text(arg(i)?), true),
        ("~", Some(r)) => (Predicate::RegionText(r, arg(i)?), false),
        ("!~", Some(r)) => (Predicate::RegionText(r, arg(i)?), true),
        ("==", None) => (Predicate::Hash(hash(arg(i)?)?), false),
        ("!=", None) => (Predicate::Hash(hash(arg(i)?)?), true),
        ("==", Some(r)) => (Predicate::RegionHash(r, hash(arg(i)?)?), false),
        ("!=", Some(r)) => (Predicate::RegionHash(r, hash(arg(i)?)?), true),
        ("colour", Some(r)) => {
            let rgb = arg(i)?;
            let v = u32::from_str_radix(&rgb, 16)
                .ok()
                .filter(|_| rgb.len() == 6)
                .ok_or_else(|| format!("{rgb:?} is not an rrggbb colour"))?;
            let t = arg(i + 1)?;
            let t = t
                .parse()
                .map_err(|_| format!("{t:?} is not a tolerance (0-255)"))?;
            let [_, cr, cg, cb] = v.to_be_bytes();
            i += 2;
            (Predicate::RegionColour(r, [cr, cg, cb], t), false)
        }
        ("changed", None) => (Predicate::Changed, false),
        ("changed", Some(r)) => (Predicate::RegionChanged(r), false),
        ("unchanged", None) => (Predicate::Changed, true),
        ("unchanged", Some(r)) => (Predicate::RegionChanged(r), true),
        ("lit", None) => (Predicate::Lit, false),
        ("blank", None) => (Predicate::Lit, true),
        (other, _) => return Err(format!("unknown relation {other:?}")),
    };
    if matches!(rel, "~" | "!~" | "==" | "!=") {
        i += 1;
    }
    let p = if flip ^ negate {
        Predicate::Not(Box::new(p))
    } else {
        p
    };
    Ok((p, i))
}

fn within(w: &[String]) -> Result<Option<u64>, String> {
    match w {
        [] => Ok(None),
        [k, t] if k == "within" => parse_duration(t)
            .map(Some)
            .ok_or_else(|| format!("{t:?} is not a duration")),
        _ => Err(format!("unexpected {:?}", w.join(" "))),
    }
}

fn command(w: &[String]) -> Result<Command, String> {
    let one = |what: &str| -> Result<String, String> {
        match w {
            [_, a] => Ok(a.clone()),
            _ => Err(format!("{} wants one {what}", w[0])),
        }
    };
    let dur = |s: &String| parse_duration(s).ok_or_else(|| format!("{s:?} is not a duration"));
    Ok(match w[0].as_str() {
        "run" => Command::Run(dur(&one("duration")?)?),
        "press" => Command::Press(one("key")?),
        "hold" => Command::Hold(one("key")?),
        "release" => Command::Release(one("key")?),
        "type" => Command::Type(w[1..].join(" ")),
        "touch" => match w {
            [_, x, y] => Command::Touch(
                x.parse().map_err(|_| "touch wants x y")?,
                y.parse().map_err(|_| "touch wants x y")?,
            ),
            // `touch x y down|up`: a contact left in place, or lifted.
            [_, x, y, s] if s == "down" || s == "up" => Command::TouchContact(
                x.parse().map_err(|_| "touch wants x y [down|up|<time>]")?,
                y.parse().map_err(|_| "touch wants x y [down|up|<time>]")?,
                s == "down",
            ),
            // `touch x y <time>`: a long press (a finger that stays put).
            [_, x, y, t] => {
                let (x, y) = (
                    x.parse().map_err(|_| "touch wants x y [<time>]")?,
                    y.parse().map_err(|_| "touch wants x y [<time>]")?,
                );
                Command::Swipe(x, y, x, y, dur(t)?)
            }
            _ => return Err("touch wants x y [<time>]".into()),
        },
        "swipe" => {
            let n = |k: usize| -> Result<u16, String> {
                w.get(k)
                    .and_then(|v| v.parse().ok())
                    .ok_or_else(|| "swipe wants x0 y0 x1 y1 [<time>]".to_string())
            };
            let t = match w.get(5) {
                Some(t) => dur(t)?,
                None => super::ms(300),
            };
            if w.len() > 6 {
                return Err("swipe wants x0 y0 x1 y1 [<time>]".into());
            }
            Command::Swipe(n(1)?, n(2)?, n(3)?, n(4)?, t)
        }
        "wait" | "boot" => {
            let rest = match w.get(1).map(String::as_str) {
                Some("until") => &w[2..],
                _ => &w[1..],
            };
            let (p, n) = predicate(rest)?;
            let t = within(&rest[n..])?.ok_or("wait needs `within <time>`")?;
            Command::Wait(p, t)
        }
        "expect" if w.get(1).is_some_and(|s| s == "host") => host_cond(&w[2..])?,
        "expect" if w.get(1).is_some_and(|s| s == "entropy") => {
            let [_, _, src, ctr, op, n] = w else {
                return Err("expect entropy <source> <draws|delivered|internal> <op> <n>".into());
            };
            let ctr = match ctr.as_str() {
                "draws" => Counter::Draws,
                "delivered" | "bytes" => Counter::Delivered,
                "internal" => Counter::Internal,
                _ => return Err(format!("unknown counter {ctr:?}")),
            };
            let op = match op.as_str() {
                ">=" => Cmp::Ge,
                ">" => Cmp::Gt,
                "<=" => Cmp::Le,
                "<" => Cmp::Lt,
                "==" => Cmp::Eq,
                _ => return Err(format!("unknown comparison {op:?}")),
            };
            Command::Entropy(
                src.clone(),
                ctr,
                op,
                n.parse().map_err(|_| format!("{n:?} is not a number"))?,
            )
        }
        "expect" => {
            let (p, n) = predicate(&w[1..])?;
            match within(&w[1 + n..])? {
                Some(t) => Command::Wait(p, t),
                None => Command::Expect(p),
            }
        }
        "mark" => match w.get(1).map(String::as_str) {
            None | Some("screen") => Command::Mark,
            Some("entropy") => Command::MarkEntropy,
            Some(o) => return Err(format!("mark what? {o:?}")),
        },
        "png" => Command::Png(one("file name")?),
        "show" => Command::Show,
        "diag" => Command::Diag,
        "replug" => Command::PowerCycle,
        "qr" => match w.len() {
            1 => return Err("qr wants the text the code holds".into()),
            _ => Command::Qr(w[1..].join(" ")),
        },
        "power" => match w.get(1).map(String::as_str) {
            Some("cycle") if w.len() == 2 => Command::PowerCycle,
            Some("usb") if w.len() == 3 && (w[2] == "on" || w[2] == "off") => {
                Command::ExternalPower(w[2] == "on")
            }
            _ => return Err("power cycle | power usb off|on".into()),
        },
        "nfc" => match w.get(1).map(String::as_str) {
            Some("tap") if w.len() == 2 => Command::NfcTap(None),
            Some("tap") => Command::NfcTap(Some(w[2..].join(" "))),
            _ => return Err("nfc tap [TEXT]".into()),
        },
        "keytime" => match w {
            [_, d, g] => Command::KeyTime(dur(d)?, dur(g)?, 0),
            [_, d, g, s, q] if s == "settle" => Command::KeyTime(dur(d)?, dur(g)?, dur(q)?),
            _ => return Err("keytime wants <down> <gap> [settle <quiet>]".into()),
        },
        "snapshot" => Command::Snapshot(one("name")?),
        "restore" => Command::Restore(one("name")?),
        "checkpoint" => Command::Checkpoint(one("name")?),
        "trezor" => trezor_command(w)?,
        "ckcc" => Command::Ckcc(ckcc_command(w)?),
        "bitbox" => Command::Bitbox(bitbox_command(w)?),
        "catcard" => Command::Catcard(super::catcard::parse(w, &|t: &str| {
            parse_duration(t).ok_or_else(|| format!("{t:?} is not a duration"))
        })?),
        "nth" => match w {
            [_, n, list, text] if valid_name(n) => {
                Command::Nth(n.clone(), list.clone(), text.clone())
            }
            _ => return Err("nth NAME LIST TEXT".into()),
        },
        "prefix" => match w {
            [_, n, t, k] if valid_name(n) => Command::Prefix(
                n.clone(),
                t.clone(),
                k.parse().map_err(|_| "prefix NAME TEXT N")?,
            ),
            _ => return Err("prefix NAME TEXT N".into()),
        },
        "qrparts" => match w {
            [_, n, f, k, t @ ..]
                if valid_name(n) && (f == "bbqr" || f == "ur") && !t.is_empty() =>
            {
                Command::QrParts(
                    n.clone(),
                    f.clone(),
                    k.parse().map_err(|_| "qrparts NAME bbqr|ur SIZE TEXT")?,
                    t.join(" "),
                )
            }
            _ => return Err("qrparts NAME bbqr|ur SIZE TEXT".into()),
        },
        "char" => match w {
            [_, n, t, k] if valid_name(n) => Command::Char(n.clone(), t.clone(), k.clone()),
            _ => return Err("char NAME TEXT N".into()),
        },
        "multitap" if w.len() >= 3 => {
            let usage = "multitap TEXT KEY=X,Y ... [gap T]";
            let mut keys = Vec::new();
            let mut gap = 1_200_000_000;
            let mut i = 2;
            while i < w.len() {
                if w[i] == "gap" {
                    gap = w.get(i + 1).and_then(|t| parse_duration(t)).ok_or(usage)?;
                    i += 2;
                    continue;
                }
                let (k, at) = w[i].split_once('=').ok_or(usage)?;
                let (x, y) = at.split_once(',').ok_or(usage)?;
                keys.push((
                    k.to_string(),
                    x.parse().map_err(|_| usage)?,
                    y.parse().map_err(|_| usage)?,
                ));
                i += 1;
            }
            Command::Multitap(w[1].clone(), keys, gap)
        }
        "tap-match" if w.len() >= 7 => {
            let mut rects = Vec::new();
            for c in w[2..].chunks(5) {
                let n = |k: usize| -> Result<u16, String> {
                    c.get(k).and_then(|v| v.parse().ok()).ok_or_else(|| {
                        "tap-match TEXT region X Y W H [region X Y W H ...]".to_string()
                    })
                };
                if c[0] != "region" {
                    return Err("tap-match TEXT region X Y W H [region X Y W H ...]".into());
                }
                rects.push(Rect {
                    x: n(1)?,
                    y: n(2)?,
                    w: n(3)?,
                    h: n(4)?,
                });
            }
            Command::TapMatch(w[1].clone(), rects)
        }
        "press-match" if w.len() >= 8 => {
            let usage = "press-match TEXT KEY region X Y W H [KEY region X Y W H ...]";
            let mut choices = Vec::new();
            for c in w[2..].chunks(6) {
                let n = |k: usize| -> Result<u16, String> {
                    c.get(k)
                        .and_then(|v| v.parse().ok())
                        .ok_or_else(|| usage.to_string())
                };
                if c.get(1).map(String::as_str) != Some("region") {
                    return Err(usage.into());
                }
                let r = Rect {
                    x: n(2)?,
                    y: n(3)?,
                    w: n(4)?,
                    h: n(5)?,
                };
                choices.push((c[0].clone(), r));
            }
            Command::PressMatch(w[1].clone(), choices)
        }
        "nest-pick" | "menu-pick" => {
            let menu = w[0] == "menu-pick";
            let usage = if menu {
                "menu-pick TEXT [DOWN-KEY OK-KEY] [region X Y W H]"
            } else {
                "nest-pick WORD [DOWN-KEY OK-KEY] [region X Y W H]"
            };
            let (keys, region) = match w.iter().position(|x| x == "region") {
                Some(i) => {
                    let n = |k: usize| -> Result<u16, String> {
                        w.get(i + k)
                            .and_then(|v| v.parse().ok())
                            .ok_or(usage.into())
                    };
                    if w.len() != i + 5 {
                        return Err(usage.into());
                    }
                    let r = Rect {
                        x: n(1)?,
                        y: n(2)?,
                        w: n(3)?,
                        h: n(4)?,
                    };
                    (&w[..i], Some(r))
                }
                None => (w, None),
            };
            let (word, down, ok) = match keys {
                [_, word] => (word.clone(), "8".to_string(), "ok".to_string()),
                [_, word, down, ok] => (word.clone(), down.clone(), ok.clone()),
                _ => return Err(usage.into()),
            };
            if menu {
                Command::MenuPick(word, down, ok, region)
            } else {
                Command::NestPick(word, down, ok, region)
            }
        }
        "btc" if w.len() >= 3 => Command::Btc(w[1..].to_vec()),
        "rpc" if w.len() >= 2 => Command::Rpc(w[1..].to_vec()),
        "usb" => match w {
            [_, s, hex @ ..] if s == "send" => {
                Command::UsbSend(hex_bytes(&hex.join("")).ok_or("usb send wants hex bytes")?)
            }
            [_, s, rest @ ..] if s == "line" => Command::UsbLine(rest.join(" ")),
            [_, s, class, n] if s == "interfaces" => Command::UsbInterfaces(
                u8::from_str_radix(class, 16).map_err(|_| "usb interfaces CLASS(hex) N")?,
                n.parse().map_err(|_| "usb interfaces CLASS(hex) N")?,
            ),
            [_, s, n] if s == "select" => Command::UsbSelect(
                n.parse()
                    .map_err(|_| "usb select N (an interface number)")?,
            ),
            [_, s, hex, rest @ ..] if s == "expect" => Command::UsbExpect(
                hex_bytes(hex).ok_or("usb expect wants hex bytes")?,
                within(rest)?.unwrap_or(super::ms(1000)),
            ),
            _ => {
                return Err(
                    "usb send <hex> | usb line <text> | usb expect <hex> [within <time>] | usb interfaces CLASS N | usb select N".into(),
                );
            }
        },
        "card" => {
            // `card slot N <op> ...`: the same steps on slot N.
            let (slot, w) = match w {
                [c, s, n, rest @ ..] if s == "slot" => {
                    let n: usize = n.parse().map_err(|_| "card slot N: a slot number")?;
                    let mut v = alloc::vec![c.clone()];
                    v.extend(rest.iter().cloned());
                    (n, v)
                }
                _ => (0, w.to_vec()),
            };
            Command::Card(
                slot,
                match w.as_slice() {
                    [_, op, a] if op == "insert" => CardOp::Insert(a.clone()),
                    [_, op] if op == "eject" => CardOp::Eject,
                    [_, op, n, f] if op == "put" => CardOp::Put(n.clone(), f.clone()),
                    [_, op, n, f] if op == "get" => CardOp::Get(n.clone(), f.clone()),
                    [_, op, n, rest @ ..] if op == "expect" => {
                        CardOp::Expect(n.clone(), within(rest)?.unwrap_or(0))
                    }
                    [_, op, f] if op == "save" => CardOp::Save(f.clone()),
                    _ => {
                        return Err(
                    "card [slot N] insert <image>|blank | card eject | card put <name> <file> | \
                     card get <name> <file> | card expect <name> [within <time>] | card save <file>"
                        .into(),
                );
                    }
                },
            )
        }
        "camera" => Command::Camera(match w {
            [_, q, text @ ..] if q == "qr" && !text.is_empty() => CameraOp::Qr(text.join(" ")),
            [_, q, text @ ..] if q == "qr-close" && !text.is_empty() => {
                CameraOp::QrClose(text.join(" "))
            }
            [_, n] if n == "none" => CameraOp::None,
            [_, n] if n == "noise" => CameraOp::Noise(0),
            [_, n, seed] if n == "noise" => {
                CameraOp::Noise(seed.parse().map_err(|_| "camera noise [SEED]")?)
            }
            [_, f] if f != "qr" && f != "qr-close" => CameraOp::Picture(f.clone()),
            _ => {
                return Err(
                    "camera qr|qr-close <text> | camera <file.png> | camera noise [SEED] | camera none"
                        .into(),
                );
            }
        }),
        "bridge" => Command::Bridge(one("spec (udp:21324)")?),
        "env" => match w {
            [_, n, v @ ..] if valid_name(n) => Command::Env(n.clone(), v.join(" ")),
            _ => return Err("env wants NAME value".into()),
        },
        "capture" | "append" => {
            let append = w[0] == "append";
            let [_, name, rest @ ..] = w else {
                return Err(format!("{} wants NAME and what to read", w[0]));
            };
            if !valid_name(name) {
                return Err(format!("{name:?} is not a variable name"));
            }
            let from = match rest.first().map(String::as_str) {
                Some("host") => {
                    let (p, r) = proc_name(&rest[1..]);
                    match r {
                        [o] if o == "output" => Source::HostOutput(p),
                        _ => return Err("capture NAME host [@name] output".into()),
                    }
                }
                Some("screen") => {
                    let (l, ns) = line_no(&rest[1..])?;
                    Source::Screen(None, l, ns)
                }
                Some("region") if rest.len() >= 5 => {
                    let n = |k: usize| -> Result<u16, String> {
                        rest[k]
                            .parse()
                            .map_err(|_| "capture NAME region x y w h [line n]".to_string())
                    };
                    let r = Rect {
                        x: n(1)?,
                        y: n(2)?,
                        w: n(3)?,
                        h: n(4)?,
                    };
                    // `or X Y W H`: alternatives, for screens that moved
                    // between releases.
                    let mut more = Vec::new();
                    let mut k = 5;
                    while rest.get(k).is_some_and(|w| w == "or") && rest.len() >= k + 5 {
                        more.push(Rect {
                            x: n(k + 1)?,
                            y: n(k + 2)?,
                            w: n(k + 3)?,
                            h: n(k + 4)?,
                        });
                        k += 5;
                    }
                    let (l, ns) = line_no(&rest[k..])?;
                    if more.is_empty() {
                        Source::Screen(Some(r), l, ns)
                    } else {
                        more.insert(0, r);
                        Source::FirstOf(more, l, ns)
                    }
                }
                Some("trezor") if rest.len() == 2 => Source::Trezor(rest[1].clone()),
                Some("ckcc") if rest.len() == 2 => Source::Ckcc(rest[1].clone()),
                Some("catcard") if rest.len() == 2 => Source::Catcard(rest[1].clone()),
                Some("rpc") if rest.len() == 1 => Source::Rpc,
                Some("usb") => Source::Usb(within(&rest[1..])?.unwrap_or(super::ms(10_000))),
                Some("qr") => {
                    let parts = rest.get(1).is_some_and(|w| w == "parts");
                    let t = within(&rest[1 + usize::from(parts)..])?;
                    Source::Qr {
                        parts,
                        within: t.unwrap_or(if parts { 30_000_000_000 } else { 0 }),
                    }
                }
                _ => {
                    return Err(
                        "capture NAME screen|region x y w h|host [@name] output|trezor FIELD|ckcc FIELD|usb [within T]|qr [parts] [within T]"
                            .into(),
                    );
                }
            };
            Command::Capture {
                name: name.clone(),
                append,
                from,
            }
        }
        "host" => {
            let sub = w.get(1).map(String::as_str).unwrap_or("");
            let (p, rest) = proc_name(&w[2.min(w.len())..]);
            match sub {
                "start" | "run" if !rest.is_empty() => {
                    let cmd = rest.join(" ");
                    if sub == "start" {
                        Command::HostStart(p, cmd)
                    } else {
                        Command::HostRun(p, cmd)
                    }
                }
                "wait" => Command::HostWait(p, within(rest)?.unwrap_or(0)),
                "send" => Command::HostSend(p, rest.join(" ")),
                "type" => Command::HostType(p, rest.join(" ")),
                "kill" if rest.is_empty() => Command::HostKill(p),
                "timeout" => match rest {
                    [t] => Command::HostTimeout(dur(t)?),
                    _ => return Err("host timeout <time>".into()),
                },
                _ => {
                    return Err(
                        "host start|run [@name] <cmd> | host wait [@name] [within <time>] | host send [@name] <text> | host kill [@name] | host timeout <time>"
                            .into(),
                    );
                }
            }
        }
        "repeat" => {
            let n = one("count")?;
            let var = n.strip_prefix('$').is_some_and(valid_name);
            if !var && n.parse::<u32>().is_err() {
                return Err("repeat wants a count (a number or a $variable)".into());
            }
            Command::Repeat(n)
        }
        "end" if w.len() == 1 => Command::End,
        "break" => match w.get(1).map(String::as_str) {
            Some("if") => Command::BreakIf(cond(&w[2..])?),
            _ => return Err("break if <condition>".into()),
        },
        "fail" => Command::Fail(w[1..].join(" ")),
        "settle" => match w {
            [_, t, rest @ ..] => {
                Command::Settle(dur(t)?, within(rest)?.unwrap_or(super::ms(10_000)))
            }
            _ => return Err("settle <time> [within <time>]".into()),
        },
        other => return Err(format!("unknown command {other:?}")),
    })
}

/// `host start|run`: the command line is handed to the shell as written
/// (quotes and all), not as the words the scenario parser split it into.
fn shell_verbatim(c: Command, raw: &str) -> Command {
    let rest = |named: bool| {
        // Skip `host`, `start|run` and the `@name`, then drop a trailing
        // comment (a `#` after whitespace, outside quotes).
        let mut t = raw.trim_start();
        for _ in 0..(2 + usize::from(named)) {
            t = t.trim_start();
            t = &t[t.find(char::is_whitespace).unwrap_or(t.len())..];
        }
        let t = t.trim();
        let (mut quote, mut prev_ws) = (None, true);
        let mut end = t.len();
        for (i, ch) in t.char_indices() {
            match (quote, ch) {
                (None, '"' | '\'') => quote = Some(ch),
                (Some(q), c) if c == q => quote = None,
                (None, '#') if prev_ws => {
                    end = i;
                    break;
                }
                _ => {}
            }
            prev_ws = ch.is_whitespace();
        }
        String::from(t[..end].trim_end())
    };
    let named = raw
        .split_whitespace()
        .nth(2)
        .is_some_and(|w| w.starts_with('@'));
    match c {
        Command::HostStart(p, _) => Command::HostStart(p, rest(named)),
        Command::HostRun(p, _) => Command::HostRun(p, rest(named)),
        o => o,
    }
}

/// A variable name: letters, digits, `_`, not starting with a digit.
fn valid_name(n: &str) -> bool {
    n.chars()
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && n.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// An optional `@name` (a host process); the default is `host`.
fn proc_name(w: &[String]) -> (String, &[String]) {
    match w.first().and_then(|s| s.strip_prefix('@')) {
        Some(n) if !n.is_empty() => (n.into(), &w[1..]),
        _ => ("host".into(), w),
    }
}

/// An optional `line <n>` and an optional `nospace`.
fn line_no(w: &[String]) -> Result<(Option<usize>, TextMode), String> {
    let (mut line, mut nospace) = (None, TextMode::Plain);
    let mut i = 0;
    while i < w.len() {
        match w[i].as_str() {
            "nospace" => nospace = TextMode::NoSpace,
            "words" => nospace = TextMode::Words,
            "line" if i + 1 < w.len() => {
                line = Some(
                    w[i + 1]
                        .parse()
                        .map_err(|_| format!("{:?} is not a line number", w[i + 1]))?,
                );
                i += 1;
            }
            _ => return Err(format!("unexpected {:?}", w[i..].join(" "))),
        }
        i += 1;
    }
    Ok((line, nospace))
}

/// `expect host ...` and `break if host ...`: the words after `host`.
fn host_cond(w: &[String]) -> Result<Command, String> {
    let (p, rest) = proc_name(w);
    Ok(match rest {
        [e] if e == "exit" => Command::HostExit(p, 0),
        [e, op, n] if e == "exit" && op == "==" => {
            Command::HostExit(p, n.parse().map_err(|_| format!("{n:?} is not a number"))?)
        }
        [o, op, t] if o == "output" && (op == "~" || op == "!~") => {
            Command::HostOutput(p, t.clone(), op == "!~")
        }
        _ => return Err("expect host [@name] exit [== n] | output ~ \"text\"".into()),
    })
}

fn cond(w: &[String]) -> Result<Cond, String> {
    if w.first().is_some_and(|s| s == "host") {
        let (p, rest) = proc_name(&w[1..]);
        return match rest {
            [e] if e == "exited" => Ok(Cond::HostExited(p)),
            [o, op, t] if o == "output" && op == "~" => Ok(Cond::HostOutput(p, t.clone())),
            _ => Err("break if host [@name] exited | host [@name] output ~ \"text\"".into()),
        };
    }
    if w.first().is_some_and(|s| s == "trezor") {
        return match w {
            [_, r, m] if r == "received" => Ok(Cond::TrezorReceived(m.clone())),
            _ => Err("break if trezor received MESSAGE".into()),
        };
    }
    if w.first().is_some_and(|s| s == "ckcc") {
        return match w {
            [_, r, m] if r == "received" => Ok(Cond::CkccReceived(m.clone())),
            _ => Err("break if ckcc received NAME".into()),
        };
    }
    let (p, n) = predicate(w)?;
    if n != w.len() {
        return Err(format!("unexpected {:?}", w[n..].join(" ")));
    }
    Ok(Cond::Screen(p))
}

/// Parse a scenario. Every bad line is reported, not just the first.
pub fn parse(text: &str) -> Result<Scenario, Vec<ParseError>> {
    parse_with(text, &mut |_| {
        Err(String::from("`include` is not supported by this front end"))
    })
}

/// How deep `include` may nest.
const MAX_INCLUDE: usize = 8;

/// [`parse`], with `include <file>` lines: `read` returns the named file's
/// text (the front end resolves the name). The included file's steps run in
/// its place, each reported at the `include` line with the file and its own
/// line in its source; its header directives apply where the including file
/// gives none.
pub fn parse_with(
    text: &str,
    read: &mut dyn FnMut(&str) -> Result<String, String>,
) -> Result<Scenario, Vec<ParseError>> {
    parse_depth(text, read, 0)
}

fn parse_depth(
    text: &str,
    read: &mut dyn FnMut(&str) -> Result<String, String>,
    depth: usize,
) -> Result<Scenario, Vec<ParseError>> {
    let mut s = Scenario::default();
    let mut errors = Vec::new();
    for (n, raw) in text.lines().enumerate() {
        let line = n + 1;
        let w = match words(raw) {
            Ok(w) => w,
            Err(msg) => {
                errors.push(ParseError { line, msg });
                continue;
            }
        };
        if w.is_empty() {
            continue;
        }
        let mut err = |msg: String| errors.push(ParseError { line, msg });
        let header = |slot: &mut Option<String>, err: &mut dyn FnMut(String)| match &w[..] {
            [_, v] => *slot = Some(v.clone()),
            _ => err(format!("{} wants one value", w[0])),
        };
        match w[0].as_str() {
            "model" => header(&mut s.model, &mut err),
            "image" => header(&mut s.image, &mut err),
            "font" => header(&mut s.font, &mut err),
            "bootloader" => header(&mut s.bootloader, &mut err),
            "resources" => header(&mut s.resources, &mut err),
            "state" => match &w[..] {
                [_, save, f] if save == "save" => s.steps.push(Step {
                    line,
                    source: raw.trim().into(),
                    command: Command::StateSave(f.clone()),
                }),
                [_, f] if f != "save" => s.state = Some(f.clone()),
                _ => err("state <file> (a header), or state save <file>".into()),
            },
            "seed" => match w.get(1).and_then(|v| v.parse().ok()) {
                Some(v) if w.len() == 2 => s.seed = Some(v),
                _ => err("seed wants a number".into()),
            },
            "engine" => match w.get(1).and_then(|v| crate::wallet::Engine::parse(v)) {
                Some(e) if w.len() == 2 => s.engine = Some(e),
                _ => err("engine interp | jit".into()),
            },
            "include" => match &w[..] {
                [_, f] if depth < MAX_INCLUDE => match read(f) {
                    Ok(t) => match parse_depth(&t, read, depth + 1) {
                        Ok(inner) => {
                            s.model = s.model.take().or(inner.model);
                            s.image = s.image.take().or(inner.image);
                            s.font = s.font.take().or(inner.font);
                            s.bootloader = s.bootloader.take().or(inner.bootloader);
                            s.resources = s.resources.take().or(inner.resources);
                            s.state = s.state.take().or(inner.state);
                            s.seed = s.seed.or(inner.seed);
                            s.engine = s.engine.or(inner.engine);
                            for st in inner.steps {
                                s.steps.push(Step {
                                    line,
                                    source: format!("{f}:{}: {}", st.line, st.source),
                                    command: st.command,
                                });
                            }
                        }
                        Err(es) => {
                            for e in es {
                                err(format!("{f}:{}: {}", e.line, e.msg));
                            }
                        }
                    },
                    Err(e) => err(format!("include {f}: {e}")),
                },
                [_, _] => err(format!("include nests deeper than {MAX_INCLUDE}")),
                _ => err("include wants one file".into()),
            },
            _ => match command(&w).map(|c| shell_verbatim(c, raw)) {
                Ok(command) => s.steps.push(Step {
                    line,
                    source: raw.trim().into(),
                    command,
                }),
                Err(msg) => err(msg),
            },
        }
    }
    let mut open: Vec<usize> = Vec::new();
    for st in &s.steps {
        match st.command {
            Command::Repeat(_) => open.push(st.line),
            Command::End if open.pop().is_none() => errors.push(ParseError {
                line: st.line,
                msg: "`end` without `repeat`".into(),
            }),
            Command::BreakIf(_) if open.is_empty() => errors.push(ParseError {
                line: st.line,
                msg: "`break` outside `repeat`".into(),
            }),
            Command::Checkpoint(_) if !open.is_empty() => errors.push(ParseError {
                line: st.line,
                msg: "`checkpoint` inside `repeat`".into(),
            }),
            _ => {}
        }
    }
    for line in open {
        errors.push(ParseError {
            line,
            msg: "`repeat` without `end`".into(),
        });
    }
    if errors.is_empty() {
        errors.sort_by_key(|e| e.line);
        Ok(s)
    } else {
        errors.sort_by_key(|e| e.line);
        Err(errors)
    }
}

/// Side effects a scenario asks of the front end (the library does no I/O).
///
/// Only `save` is required; the host-command and bridge methods default to
/// "not supported here", so a front end without processes or sockets (the
/// browser, a test) still runs every scenario that does not use them.
pub trait Host {
    /// Save a file the scenario produced (`png`, `card get`).
    fn save(&mut self, name: &str, bytes: &[u8]) -> Result<(), String>;
    /// Read a file the scenario names (`card insert`, `card put`). A front
    /// end that has no files says so.
    fn load(&mut self, name: &str) -> Result<Vec<u8>, String> {
        Err(format!("cannot read {name:?}: this front end has no files"))
    }
    /// A line for the log (`show`, warnings).
    fn log(&mut self, line: &str) {
        let _ = line;
    }
    /// Whether this front end keeps a prefix cache (`checkpoint` steps:
    /// docs/automation.md, "Prefix states"). Without one (the default),
    /// a `checkpoint` does nothing.
    fn prefix_enabled(&self) -> bool {
        false
    }
    /// The prefix state kept under `key`, if any.
    fn prefix_load(&mut self, key: &str) -> Option<Vec<u8>> {
        let _ = key;
        None
    }
    /// Keep a prefix state under `key`.
    fn prefix_save(&mut self, key: &str, bytes: &[u8]) -> Result<(), String> {
        let _ = (key, bytes);
        Err("this front end keeps no prefix states".into())
    }
    /// Start host command `cmd` (a shell command line) in the background as
    /// process `name`, with `env` added to its environment.
    fn start(&mut self, name: &str, cmd: &str, env: &[(String, String)]) -> Result<(), String> {
        let _ = (name, cmd, env);
        Err("host commands are not supported by this front end".into())
    }
    /// Its exit code once it has exited (`None` while it runs). Never blocks.
    fn exited(&mut self, name: &str) -> Result<Option<i32>, String> {
        let _ = name;
        Err("host commands are not supported by this front end".into())
    }
    /// Everything it wrote so far, standard output and error interleaved.
    fn output(&mut self, name: &str) -> Result<String, String> {
        let _ = name;
        Err("host commands are not supported by this front end".into())
    }
    /// Write `text` to its standard input.
    fn write(&mut self, name: &str, text: &str) -> Result<(), String> {
        let _ = (name, text);
        Err("host commands are not supported by this front end".into())
    }
    /// Stop it.
    fn kill(&mut self, name: &str) -> Result<(), String> {
        let _ = name;
        Err("host commands are not supported by this front end".into())
    }
    /// Open a bridge from its spec (`udp:21324`).
    fn bridge(&mut self, spec: &str) -> Result<Box<dyn super::Attachment>, String> {
        let _ = spec;
        Err("bridges are not supported by this front end".into())
    }
    /// `POST` `body` (JSON) to `url` with the extra header fields: the
    /// reply's body, whatever its status (`rpc` steps). No network unless
    /// the front end has one.
    fn post(
        &mut self,
        url: &str,
        body: &[u8],
        headers: &[(&str, &str)],
    ) -> Result<Vec<u8>, String> {
        let _ = (url, body, headers);
        Err("this front end has no network".into())
    }
}

/// A host that keeps files in memory, for tests and for the matrix runner
/// when it does not want the files.
#[derive(Debug, Default)]
pub struct MemoryHost {
    /// Files saved, in order.
    pub files: Vec<(String, Vec<u8>)>,
    /// Log lines.
    pub log: Vec<String>,
    /// Files a scenario may read ([`Host::load`]), by name.
    pub inputs: Vec<(String, Vec<u8>)>,
    /// A prefix cache (`checkpoint` steps), when `Some`: the states kept,
    /// by key.
    pub prefixes: Option<Vec<(String, Vec<u8>)>>,
}

impl Host for MemoryHost {
    fn save(&mut self, name: &str, bytes: &[u8]) -> Result<(), String> {
        self.files.push((name.into(), bytes.into()));
        Ok(())
    }
    fn load(&mut self, name: &str) -> Result<Vec<u8>, String> {
        self.inputs
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, b)| b.clone())
            .ok_or_else(|| format!("no input {name:?}"))
    }
    fn log(&mut self, line: &str) {
        self.log.push(line.into());
    }
    fn prefix_enabled(&self) -> bool {
        self.prefixes.is_some()
    }
    fn prefix_load(&mut self, key: &str) -> Option<Vec<u8>> {
        let p = self.prefixes.as_ref()?;
        p.iter().find(|(k, _)| k == key).map(|(_, b)| b.clone())
    }
    fn prefix_save(&mut self, key: &str, bytes: &[u8]) -> Result<(), String> {
        let p = self.prefixes.as_mut().ok_or("no prefix cache")?;
        p.retain(|(k, _)| k != key);
        p.push((key.into(), bytes.into()));
        Ok(())
    }
}

/// How one step went.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StepResult {
    /// Its line.
    pub line: usize,
    /// The line as written.
    pub source: String,
    /// Virtual time when it finished, in nanoseconds.
    pub at_ns: u64,
    /// `None` if it passed, or why it failed.
    pub error: Option<String>,
}

/// How a run went.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Outcome {
    /// Steps that ran, the failing one last.
    pub steps: Vec<StepResult>,
    /// Virtual time at the end, in nanoseconds.
    pub virtual_ns: u64,
    /// [`super::frame_hash`] of the final screen.
    pub final_hash: u64,
    /// The final screen.
    pub final_png: Vec<u8>,
    /// Log lines (`show`, notes).
    pub log: Vec<String>,
    /// A failed run whose final screen holds glyphs the font cannot read
    /// (each read as `�`, [`super::glyph::UNKNOWN`]): what every front end reports so the font can be
    /// taught them ([`UnknownGlyphs::note`]). `None` for a run that passed,
    /// one with no font, or a screen the font reads whole.
    pub unknown_glyphs: Option<UnknownGlyphs>,
}

/// Glyphs on a failed run's final screen that its font does not know
/// ([`super::glyph::Font::unknown_glyphs`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnknownGlyphs {
    /// How many.
    pub count: usize,
    /// The font's name (its `# font` header).
    pub font: String,
}

impl UnknownGlyphs {
    /// The one note every front end prints (`wltemu script`, each row of
    /// `wltemu matrix`, the log of a run from the web UI): how many glyphs,
    /// which font, and how to see and teach them. `font_file` is the font's
    /// file and `frame` the saved final screen, where the front end knows
    /// them (the browser build knows neither: its font is the one stored in
    /// the page, its final screen the run's `final.png`).
    pub fn note(&self, font_file: Option<&str>, frame: Option<&str>) -> String {
        let file = font_file.unwrap_or("<font file>");
        let frame = frame.unwrap_or("final.png");
        let mut s = format!(
            "note: {} glyph(s) on the final screen are unknown to font {:?}",
            self.count, self.font
        );
        if let Some(f) = font_file {
            s += &format!(" ({f})");
        }
        s += &format!(
            ", read as `\u{FFFD}`; see them with `wltemu glyphs show {frame} --font {file}` and teach them with \
             `wltemu glyphs learn {file} {frame} --text \"line 1|line 2\"` (docs/automation.md, \"Reading text\")"
        );
        s
    }
}

impl Outcome {
    /// Every step passed.
    pub fn passed(&self) -> bool {
        self.steps.iter().all(|s| s.error.is_none())
    }

    /// The failing step, if any.
    pub fn failure(&self) -> Option<&StepResult> {
        self.steps.iter().find(|s| s.error.is_some())
    }
}

fn source_index(d: &Driver, src: &str) -> Option<usize> {
    if let Ok(i) = src.parse::<usize>() {
        return Some(i);
    }
    d.wallet().model().entropy_sources().position(|c| {
        c.part.eq_ignore_ascii_case(src)
            || c.part
                .to_ascii_lowercase()
                .starts_with(&src.to_ascii_lowercase())
    })
}

/// What a run carries between steps beyond the driver.
#[derive(Debug)]
struct State {
    vars: Vec<(String, String)>,
    host_timeout: u64,
    /// Host processes whose output is in the log already.
    logged: Vec<String>,
    /// The fields of the last message `trezor expect` took.
    trezor_last: super::proto::Fields,
    /// The fields of the last outcome `ckcc expect` took.
    ckcc_last: super::proto::Fields,
    /// The `catcard` steps' host: its channel and the last reply.
    #[cfg(feature = "btc")]
    catcard: super::catcard::Host,
    /// The result of the last `rpc` step.
    rpc_last: String,
    /// The innermost `repeat`'s pass, from 1: `$N` unless a variable of
    /// that name is set.
    pass: Option<u32>,
    /// `snapshot` states by name, for `restore`.
    snapshots: Vec<(String, Vec<u8>)>,
    /// The first step that reached outside the machine (a host command, a
    /// bridge, an `rpc`, a file), if any: a prefix through it is not kept.
    external: Option<String>,
}

impl State {
    fn new() -> State {
        State {
            vars: Vec::new(),
            host_timeout: 60_000_000_000,
            logged: Vec::new(),
            trezor_last: Vec::new(),
            ckcc_last: Vec::new(),
            #[cfg(feature = "btc")]
            catcard: Default::default(),
            rpc_last: String::new(),
            pass: None,
            snapshots: Vec::new(),
            external: None,
        }
    }
}

impl State {
    fn set(&mut self, name: &str, value: String) {
        match self.vars.iter_mut().find(|(n, _)| n == name) {
            Some(v) => v.1 = value,
            None => self.vars.push((name.into(), value)),
        }
    }

    /// `$NAME` and `${NAME}` replaced by their values (unknown ones stay).
    fn expand(&self, s: &str) -> String {
        let mut out = String::new();
        let mut rest = s;
        while let Some(i) = rest.find('$') {
            out.push_str(&rest[..i]);
            let after = &rest[i + 1..];
            let (name, used) = if let Some(b) = after.strip_prefix('{') {
                match b.find('}') {
                    Some(j) => (&b[..j], j + 2),
                    None => ("", 0),
                }
            } else {
                let j = after
                    .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                    .unwrap_or(after.len());
                (&after[..j], j)
            };
            match self.vars.iter().find(|(n, _)| n == name) {
                Some((_, v)) if !name.is_empty() => out.push_str(v),
                None if name == "N" && self.pass.is_some() => {
                    out.push_str(&self.pass.unwrap_or(0).to_string());
                }
                _ => {
                    out.push('$');
                    out.push_str(&after[..used]);
                }
            }
            rest = &after[used..];
        }
        out.push_str(rest);
        out
    }

    fn expand_pred(&self, p: &Predicate) -> Predicate {
        match p {
            Predicate::Text(t) => Predicate::Text(self.expand(t)),
            Predicate::RegionText(r, t) => Predicate::RegionText(*r, self.expand(t)),
            Predicate::Not(q) => Predicate::Not(Box::new(self.expand_pred(q))),
            o => o.clone(),
        }
    }
}

/// The first token of a menu line if it is an entry: letters, with a
/// trailing `-` for a prefix (a `>` cursor before it dropped).
fn nest_entry(line: &str) -> Option<String> {
    let t = line.split_whitespace().next().unwrap_or("");
    let t = t.strip_prefix('>').unwrap_or(t);
    let t = if t.is_empty() {
        line.split_whitespace().nth(1).unwrap_or("")
    } else {
        t
    };
    let body = t.strip_suffix('-').unwrap_or(t);
    (!body.is_empty() && body.chars().all(|c| c.is_ascii_lowercase())).then(|| t.to_string())
}

/// The entries above a nested word menu's selection, the selected one,
/// and those below.
type NestScreen = (Vec<String>, Option<String>, Vec<String>);

/// What a nested word menu shows: the entries above the selection, the
/// selected one (drawn inverted: a lit bar across the list), and those
/// below. The bar is found by its rows (most of their right half lit), and
/// each part is read on its own, the bar against its own light background,
/// so the inverted line reads like the others and a descender touching the
/// bar does not join two lines.
fn nest_screen(d: &Driver, region: Rect) -> Result<NestScreen, String> {
    let (above, bar, below) = menu_screen(d, region)?;
    let check = |l: &String| -> Result<(), String> {
        let t = l.split_whitespace().next().unwrap_or("");
        let t = t.strip_prefix('>').unwrap_or(t);
        if t.contains(super::glyph::UNKNOWN) {
            return Err(format!("an entry the font cannot read ({l:?})"));
        }
        Ok(())
    };
    for l in above.iter().chain(&bar).chain(&below) {
        check(l)?;
    }
    Ok((
        above.iter().filter_map(|l| nest_entry(l)).collect(),
        bar.iter().find_map(|l| nest_entry(l)),
        below.iter().filter_map(|l| nest_entry(l)).collect(),
    ))
}

/// The lines of a menu whose selection is a lit bar: those above it, the
/// bar's, those below ([`nest_screen`]).
type MenuScreen = (Vec<String>, Vec<String>, Vec<String>);

/// [`nest_screen`]'s reading, the lines as read.
fn menu_screen(d: &Driver, region: Rect) -> Result<MenuScreen, String> {
    if d.font().is_none() {
        return Err("no font".into());
    }
    let bm = d.bitmap_in(region);
    // A bar row: most of its right half lit (the entry's text is at the
    // left, and a long one darkens much of a row).
    let half = bm.width / 2;
    let lit = |y: usize| {
        bm.ink[y * bm.width + half..(y + 1) * bm.width]
            .iter()
            .filter(|&&i| i)
            .count()
            * 10
            > (bm.width - half) * 6
    };
    let top = (0..bm.height).find(|&y| lit(y)).ok_or("no selection bar")?;
    let bottom = (top..bm.height)
        .take_while(|&y| lit(y))
        .last()
        .unwrap_or(top);
    // The bar's own rows reach a little past its lit rows only where a
    // glyph hole crosses a row; take the whole run of lit rows, and one row
    // of margin each side.
    let part = |y0: usize, y1: usize| -> Vec<String> {
        if y1 <= y0 {
            return Vec::new();
        }
        d.read(&d.bitmap_in(Rect {
            x: region.x,
            y: region.y + y0 as u16,
            w: region.w,
            h: (y1 - y0) as u16,
        }))
        .unwrap_or_default()
        .into_iter()
        .filter(|l| !l.trim().is_empty())
        .collect()
    };
    // The other entries sit one per band of the bar's height plus one row,
    // the first below starting a row past the bar: read band by band, so a
    // descender or an i's dot never lands in the neighbouring line.
    let pitch = bottom - top + 2;
    let band = |y0: usize| part(y0, (y0 + pitch).min(bm.height));
    let mut above = Vec::new();
    let mut y = top;
    while y >= pitch {
        y -= pitch;
        above.splice(0..0, band(y));
    }
    let bar = part(top, bottom + 1);
    let mut below = Vec::new();
    let mut y = bottom + 2;
    while y + pitch / 2 < bm.height {
        below.extend(band(y));
        y += pitch;
    }
    Ok((above, bar, below))
}

/// A menu entry as compared by [`menu_pick`]: no spaces, no `>` marker,
/// lower case.
fn menu_key(line: &str) -> String {
    line.trim_start_matches('>')
        .chars()
        .filter(|c| !c.is_whitespace())
        .flat_map(char::to_lowercase)
        .collect()
}

/// [`Command::MenuPick`].
fn menu_pick(
    d: &mut Driver,
    text: &str,
    down: &str,
    ok: &str,
    region: Option<Rect>,
) -> Result<(), DriveError> {
    let fail = |seen: String| DriveError::Failed {
        what: format!("menu-pick {text}"),
        seen,
    };
    let want = menu_key(text);
    let quiet = super::ms(300);
    let region = region.unwrap_or_else(|| {
        let f = d.wallet().frame();
        Rect {
            x: 0,
            y: 0,
            w: f.width,
            h: f.height,
        }
    });
    // What the selection was moved onto, read below it the moment before
    // (the inverted line may not read), and every entry it has been on.
    let mut moved_onto: Option<String> = None;
    let mut seen: Vec<String> = Vec::new();
    for _ in 0..64 {
        d.settle(quiet, super::ms(5000))?;
        let (_, bar, below) = menu_screen(d, region).map_err(&fail)?;
        let sel = bar
            .first()
            .map(|l| menu_key(l))
            .filter(|k| !k.is_empty() && !k.contains(super::glyph::UNKNOWN))
            .or_else(|| moved_onto.take());
        #[cfg(feature = "std")]
        if std::env::var_os("WLTEMU_NEST").is_some() {
            std::eprintln!("menu {text}: [{sel:?}] {below:?}");
        }
        if sel.as_deref().is_some_and(|s| s.starts_with(want.as_str())) {
            d.press(ok)?;
            let _ = d.wait_until(&super::Predicate::Changed, super::ms(5000));
            return Ok(());
        }
        if let Some(s) = sel {
            if seen.contains(&s) {
                return Err(fail(format!("not in the menu: went round {seen:?}")));
            }
            seen.push(s);
        }
        moved_onto = below.first().map(|l| menu_key(l));
        d.press(down)?;
        let _ = d.wait_until(&super::Predicate::Changed, super::ms(5000));
    }
    Err(fail(format!("not found in 64 moves: {seen:?}")))
}

/// [`Command::NestPick`].
fn nest_pick(
    d: &mut Driver,
    word: &str,
    down: &str,
    ok: &str,
    region: Option<Rect>,
) -> Result<(), DriveError> {
    let fail = |seen: String| DriveError::Failed {
        what: format!("nest-pick {word}"),
        seen,
    };
    let quiet = super::ms(300);
    let region = region.unwrap_or_else(|| {
        let f = d.wallet().frame();
        Rect {
            x: 0,
            y: 0,
            w: f.width,
            h: f.height,
        }
    });
    let mut unread = 0;
    // The entry the selection was moved onto, read below it the moment
    // before: the inverted line itself may not read (a descender at the
    // bar's edge).
    let mut moved_onto: Option<String> = None;
    for _ in 0..400 {
        d.settle(quiet, super::ms(5000))?;
        let (_above, sel, below) = nest_screen(d, region).map_err(&fail)?;
        #[cfg(feature = "std")]
        if std::env::var_os("WLTEMU_NEST").is_some() {
            std::eprintln!("nest {word}: {_above:?} [{sel:?}] {below:?}");
        }
        let Some(sel) = sel.or_else(|| moved_onto.clone()) else {
            // Still being drawn; or not a list at all.
            unread += 1;
            if unread > 20 {
                return Err(fail("no selected entry to read".into()));
            }
            d.run(quiet)?;
            continue;
        };
        unread = 0;
        if let Some(n) = below.first()
            && n.trim_end_matches('-') <= word
        {
            moved_onto = Some(n.clone());
            d.press(down)?;
            // The next look is at the screen this press made.
            let _ = d.wait_until(&super::Predicate::Changed, super::ms(5000));
            continue;
        }
        if !word.starts_with(sel.trim_end_matches('-')) || (!sel.ends_with('-') && sel != word) {
            return Err(fail(format!("no entry for it: stopped at {sel}")));
        }
        moved_onto = None;
        d.press(ok)?;
        let _ = d.wait_until(&super::Predicate::Changed, super::ms(5000));
        if !sel.ends_with('-') {
            return Ok(());
        }
    }
    Err(fail("no end after 400 moves".into()))
}

/// After a loop ends, `$N` is the enclosing loop's pass again.
fn restore_pass(state: &mut State, loops: &[(usize, u32, u32)]) {
    state.pass = loops.last().map(|(_, count, left)| count - left + 1);
}

fn host_err(e: String) -> DriveError {
    DriveError::Host(e)
}

/// A failed write to a process: most often it has exited, so say what it
/// said last.
fn host_fail(host: &mut dyn Host, p: &str, e: String) -> DriveError {
    let out = host.output(p).unwrap_or_default();
    DriveError::Host(format!("{e}; its last output: {:?}", tail(&out, 5)))
}

/// The last `n` lines of a process's output, for error messages.
fn tail(out: &str, n: usize) -> String {
    let t: Vec<&str> = out.lines().rev().take(n).collect();
    t.into_iter().rev().collect::<Vec<_>>().join(" / ")
}

/// Run the wallet until host process `name` exits, for at most `t`.
fn host_wait(
    d: &mut Driver,
    host: &mut dyn Host,
    name: &str,
    t: u64,
    st: &mut State,
) -> Result<i32, DriveError> {
    let start = d.now_ns();
    loop {
        if let Some(code) = host.exited(name).map_err(host_err)? {
            // Its output goes to the log once, when it is seen to exit.
            if !st.logged.iter().any(|n| n == name) {
                st.logged.push(name.into());
                for l in host.output(name).unwrap_or_default().lines() {
                    host.log(&format!("[{name}] {l}"));
                }
                host.log(&format!("[{name}] exit {code}"));
            }
            return Ok(code);
        }
        if d.now_ns() - start >= t {
            let out = host.output(name).unwrap_or_default();
            return Err(DriveError::Timeout {
                what: format!("host process {name} to exit"),
                waited_ns: d.now_ns() - start,
                seen: format!("{}; its last output: {:?}", d.describe(), tail(&out, 5)),
            });
        }
        d.run(d.poll_ns)?;
    }
}

fn read_text(d: &Driver, r: Option<Rect>, line: Option<usize>) -> Result<String, DriveError> {
    let bm = match r {
        Some(r) => d.bitmap_in(r),
        None => d.bitmap(),
    };
    let lines = d.read(&bm)?;
    let lines: Vec<&str> = lines
        .iter()
        .map(|l| l.trim())
        .filter(|l| !l.is_empty())
        .collect();
    Ok(match line {
        Some(n) => lines.get(n).copied().unwrap_or("").into(),
        None => lines.join(" | "),
    })
}

fn check_cond(d: &Driver, st: &State, host: &mut dyn Host, c: &Cond) -> Result<bool, DriveError> {
    Ok(match c {
        Cond::Screen(p) => d.check(&st.expand_pred(p))?,
        Cond::HostExited(n) => host.exited(n).map_err(host_err)?.is_some(),
        Cond::HostOutput(n, t) => host.output(n).map_err(host_err)?.contains(&st.expand(t)),
        Cond::TrezorReceived(m) => d
            .attachment::<super::trezor::Session>()
            .is_some_and(|s| s.inbox.iter().any(|l| l.name == *m)),
        #[cfg(feature = "btc")]
        Cond::CkccReceived(m) => d
            .attachment::<super::ckcc::Session>()
            .is_some_and(|s| s.inbox.iter().any(|l| l.name == *m)),
        #[cfg(not(feature = "btc"))]
        Cond::CkccReceived(_) => false,
    })
}

/// `capture NAME qr [parts]`: the screen's QR code, or every part of an
/// animated one (pMofN, BBQr or UR: [`super::qr::Parts`]), read as the
/// wallet runs (every 20 ms of virtual time, within `within`), as text (a
/// binary PSBT in Base64), and a log line naming the format.
fn read_qr(d: &mut Driver, parts: bool, within: u64) -> Result<(String, String), DriveError> {
    const POLL: u64 = 20_000_000;
    let mut all = super::qr::Parts::default();
    let mut seen = u64::MAX;
    let mut waited = 0;
    loop {
        let f = d.frame();
        if f.generation != seen {
            seen = f.generation;
            if let Some(code) = super::qr::read_rgba(f.width.into(), f.height.into(), f.rgba) {
                all.add(&code.data).map_err(|e| DriveError::Failed {
                    what: format!("a QR code's parts: {e}"),
                    seen: d.describe(),
                })?;
                if !parts || all.complete() {
                    break;
                }
            }
        }
        if waited >= within {
            let (got, of) = all.count();
            return Err(DriveError::Failed {
                what: if parts {
                    format!("all parts of the QR code on the screen ({got} of {of} read)")
                } else {
                    "a QR code on the screen".into()
                },
                seen: d.describe(),
            });
        }
        d.run(POLL)?;
        waited += POLL;
    }
    let (got, of) = all.count();
    let what = format!("qr: {} ({got} of {of})", all.format().name());
    Ok((all.text().unwrap_or_default(), what))
}

fn step(
    d: &mut Driver,
    cmd: &Command,
    host: &mut dyn Host,
    log: &mut Vec<String>,
    st: &mut State,
) -> Result<(), DriveError> {
    let r = match cmd {
        Command::Repeat(_) | Command::End | Command::BreakIf(_) => Ok(()),
        Command::Settle(quiet, t) => d.settle(*quiet, *t).map(|_| ()),
        Command::Fail(m) => Err(DriveError::Failed {
            what: st.expand(m),
            seen: d.describe(),
        }),
        Command::Bridge(spec) => {
            let b = host.bridge(spec).map_err(host_err)?;
            host.log(&format!("bridge {}", b.describe()));
            if let Some(e) = b.endpoint() {
                st.set("BRIDGE", e);
            }
            d.attach(b);
            Ok(())
        }
        Command::Env(n, v) => {
            let v = st.expand(v);
            st.set(n, v);
            Ok(())
        }
        Command::Capture { name, append, from } => {
            let text = match from {
                Source::Screen(..) | Source::FirstOf(..) => {
                    let (t, mode) = match from {
                        Source::Screen(r, line, mode) => (read_text(d, *r, *line)?, mode),
                        Source::FirstOf(rs, line, mode) => {
                            let mut first = None;
                            let mut good = None;
                            for r in rs {
                                let t = read_text(d, Some(*r), *line)?;
                                // A word capture reads cleanly as letters only.
                                let clean = match mode {
                                    TextMode::Plain => !t.contains(super::glyph::UNKNOWN),
                                    _ => {
                                        t.chars().all(|c| c.is_alphanumeric() || c.is_whitespace())
                                    }
                                };
                                if !t.trim().is_empty() && clean {
                                    good = Some(t);
                                    break;
                                }
                                first.get_or_insert(t);
                            }
                            (good.or(first).unwrap_or_default(), mode)
                        }
                        _ => unreachable!(),
                    };
                    match mode {
                        TextMode::Plain => t,
                        TextMode::NoSpace => t.chars().filter(|c| !c.is_whitespace()).collect(),
                        TextMode::Words => t
                            .split(|c: char| !c.is_alphabetic())
                            .filter(|w| !w.is_empty())
                            .collect::<Vec<_>>()
                            .join(" "),
                    }
                }
                Source::Rpc => st.rpc_last.clone(),
                Source::Qr { parts, within } => {
                    let (t, l) = read_qr(d, *parts, *within)?;
                    host.log(&l);
                    log.push(l);
                    t
                }
                Source::Usb(t) => usb_line(d, *t)?,
                Source::Trezor(path) => {
                    let (path, b64) = match path.strip_suffix(":base64") {
                        Some(p) => (p, true),
                        None => (path.as_str(), false),
                    };
                    super::proto::get(&st.trezor_last, path)
                        .map(|v| match v {
                            super::proto::Value::Bytes(b) if b64 => base64(b),
                            v => v.text(),
                        })
                        .ok_or_else(|| DriveError::Failed {
                            what: format!("trezor field {path}"),
                            seen: format!(
                                "last message: {}",
                                super::proto::Value::Msg(st.trezor_last.clone()).text()
                            ),
                        })?
                }
                Source::Ckcc(path) => {
                    let (path, b64) = match path.strip_suffix(":base64") {
                        Some(p) => (p, true),
                        None => (path.as_str(), false),
                    };
                    super::proto::get(&st.ckcc_last, path)
                        .map(|v| match v {
                            super::proto::Value::Bytes(b) if b64 => base64(b),
                            v => v.text(),
                        })
                        .ok_or_else(|| DriveError::Failed {
                            what: format!("ckcc field {path}"),
                            seen: format!(
                                "last outcome: {}",
                                super::proto::Value::Msg(st.ckcc_last.clone()).text()
                            ),
                        })?
                }
                Source::Catcard(f) => catcard_field(st, f)?,
                Source::HostOutput(p) => host
                    .output(p)
                    .map_err(host_err)?
                    .lines()
                    .map(str::trim)
                    .rfind(|l| !l.is_empty())
                    .unwrap_or("")
                    .into(),
            };
            let v = match st.vars.iter().find(|(n, _)| n == name) {
                Some((_, old)) if *append && !old.is_empty() => format!("{old} {text}"),
                _ => text,
            };
            let l = format!("{name} = {v:?}");
            host.log(&l);
            log.push(l);
            st.set(name, v);
            Ok(())
        }
        Command::HostStart(p, c) => {
            st.logged.retain(|n| n != p);
            host.start(p, c, &st.vars).map_err(host_err)
        }
        Command::HostRun(p, c) => {
            st.logged.retain(|n| n != p);
            host.start(p, c, &st.vars).map_err(host_err)?;
            let code = host_wait(d, host, p, st.host_timeout, st)?;
            if code == 0 {
                Ok(())
            } else {
                let out = host.output(p).unwrap_or_default();
                Err(DriveError::Host(format!(
                    "{p} exited with {code}; its last output: {:?}",
                    tail(&out, 5)
                )))
            }
        }
        Command::HostWait(p, t) => {
            let t = if *t == 0 { st.host_timeout } else { *t };
            host_wait(d, host, p, t, st).map(|_| ())
        }
        Command::HostSend(p, text) => {
            let mut line = st.expand(text);
            line.push('\n');
            host.write(p, &line).map_err(|e| host_fail(host, p, e))
        }
        Command::HostType(p, text) => host
            .write(p, &st.expand(text))
            .map_err(|e| host_fail(host, p, e)),
        Command::HostKill(p) => host.kill(p).map_err(host_err),
        Command::HostTimeout(t) => {
            st.host_timeout = *t;
            Ok(())
        }
        Command::HostExit(p, want) => match host.exited(p).map_err(host_err)? {
            Some(c) if c == *want => Ok(()),
            got => Err(DriveError::Failed {
                what: format!("host process {p} exited with {want}"),
                seen: match got {
                    Some(c) => format!(
                        "exit {c}; its last output: {:?}",
                        tail(&host.output(p).unwrap_or_default(), 5)
                    ),
                    None => "still running".into(),
                },
            }),
        },
        Command::HostOutput(p, t, negate) => {
            let out = host.output(p).map_err(host_err)?;
            let t = st.expand(t);
            if out.contains(&t) != *negate {
                Ok(())
            } else {
                Err(DriveError::Failed {
                    what: format!(
                        "host process {p} output {} {t:?}",
                        if *negate { "!~" } else { "~" }
                    ),
                    seen: format!("output ends {:?}", tail(&out, 8)),
                })
            }
        }
        Command::Run(ns) => d.run(*ns),
        Command::Press(k) => d.press(k),
        Command::Hold(k) => d.hold(k),
        Command::Release(k) => d.release(k),
        Command::Touch(x, y) => d.touch(*x, *y),
        Command::TouchContact(x, y, down) => d.touch_contact(*x, *y, *down),
        Command::Swipe(x0, y0, x1, y1, t) => d.swipe(*x0, *y0, *x1, *y1, *t),
        Command::Type(t) => d.type_text(&st.expand(t)),
        Command::Wait(p, t) => d.wait_until(&st.expand_pred(p), *t).map(|_| ()),
        Command::Expect(p) => d.expect(&st.expand_pred(p)),
        Command::Mark => {
            d.mark();
            Ok(())
        }
        Command::MarkEntropy => {
            d.mark_entropy();
            Ok(())
        }
        Command::Entropy(src, ctr, op, n) => {
            let i = source_index(d, src).ok_or_else(|| {
                let names: Vec<&str> = d
                    .wallet()
                    .model()
                    .entropy_sources()
                    .map(|c| c.part)
                    .collect();
                DriveError::Unsupported(format!(
                    "no entropy source {src:?}; this model has {names:?}"
                ))
            })?;
            let c = d.entropy_since_mark().get(i).copied().unwrap_or_default();
            let v = match ctr {
                Counter::Draws => c.draws,
                Counter::Delivered => c.delivered,
                Counter::Internal => c.internal,
            };
            if op.holds(v, *n) {
                Ok(())
            } else {
                Err(DriveError::Failed {
                    what: format!("entropy {src} {ctr:?} {} {n}", op.as_str()),
                    seen: format!("{v}"),
                })
            }
        }
        Command::Png(name) => {
            let name = st.expand(name);
            host.save(&name, &d.png())
                .map_err(|e| DriveError::Host(format!("cannot save {name}: {e}")))
        }
        Command::Show => {
            let mut l = format!("t={} ms {}", d.now_ns() / 1_000_000, d.describe());
            if d.font().is_none() {
                l += " (no font)";
            }
            host.log(&l);
            log.push(l);
            Ok(())
        }
        Command::Diag => {
            let l = format!("t={} ms {}", d.now_ns() / 1_000_000, d.wallet().diag());
            host.log(&l);
            log.push(l);
            Ok(())
        }
        Command::PowerCycle => d.wallet_mut().power_cycle().map_err(DriveError::Wallet),
        Command::ExternalPower(on) => d
            .wallet_mut()
            .external_power(*on)
            .map_err(DriveError::Wallet),
        Command::Qr(text) => d
            .wallet_mut()
            .show_code(st.expand(text).as_bytes())
            .map_err(DriveError::Wallet),
        Command::NfcTap(want) => {
            d.mark();
            let read = d.wallet_mut().nfc_tap().map_err(DriveError::Wallet)?;
            let text: String = read
                .iter()
                .map(|&b| {
                    if (0x20..0x7f).contains(&b) {
                        b as char
                    } else {
                        '.'
                    }
                })
                .collect();
            let l = format!(
                "nfc: read {} bytes: {}",
                read.len(),
                text.trim_end_matches('.')
            );
            host.log(&l);
            log.push(l);
            match want {
                Some(t) if !text.contains(t.as_str()) => Err(DriveError::Failed {
                    what: format!("nfc tap {t:?}"),
                    seen: text,
                }),
                _ => Ok(()),
            }
        }
        Command::KeyTime(down, gap, settle) => {
            d.key_down_ns = *down;
            d.key_gap_ns = *gap;
            d.key_settle_ns = *settle;
            Ok(())
        }
        Command::Snapshot(name) => {
            let bytes = d.save_state()?;
            host.log(&format!("snapshot {name}: {} bytes", bytes.len()));
            st.snapshots.retain(|(n, _)| n != name);
            st.snapshots.push((name.clone(), bytes));
            Ok(())
        }
        Command::Restore(name) => match st.snapshots.iter().find(|(n, _)| n == name) {
            Some((_, bytes)) => d.load_state(bytes),
            None => Err(DriveError::Failed {
                what: format!("restore {name}"),
                seen: if st.snapshots.is_empty() {
                    "no snapshot taken yet".into()
                } else {
                    format!(
                        "snapshots: {}",
                        st.snapshots
                            .iter()
                            .map(|(n, _)| n.as_str())
                            .collect::<Vec<_>>()
                            .join(", ")
                    )
                },
            }),
        },
        Command::Checkpoint(_) => Ok(()),
        Command::StateSave(f) => {
            let f = st.expand(f);
            let bytes = runstate::save(d, st, None)?;
            host.save(&f, &bytes).map_err(host_err)?;
            host.log(&format!(
                "state save {f}: {} bytes at {} ms",
                bytes.len(),
                d.now_ns() / 1_000_000
            ));
            Ok(())
        }
        Command::UsbSend(b) => {
            d.wallet_mut().usb_send(b);
            Ok(())
        }
        Command::UsbSelect(n) => d
            .wallet_mut()
            .usb_select_interface(*n)
            .map_err(DriveError::Wallet),
        Command::UsbInterfaces(class, n) => {
            let cfg = d.wallet().usb_configuration();
            let ifaces = usb_interfaces(&cfg);
            let shown: Vec<String> = ifaces
                .iter()
                .map(|(num, c, sub, proto)| format!("#{num} {c:02x}/{sub:02x}/{proto:02x}"))
                .collect();
            let l = format!("usb interfaces: {}", shown.join(", "));
            host.log(&l);
            log.push(l);
            let got = ifaces.iter().filter(|i| i.1 == *class).count();
            if got == *n {
                Ok(())
            } else {
                Err(DriveError::Failed {
                    what: format!("usb interfaces {class:02x} {n}"),
                    seen: format!("{got}: {}", shown.join(", ")),
                })
            }
        }
        Command::UsbLine(text) => {
            let mut b = st.expand(text).into_bytes();
            b.extend_from_slice(b"\r\n");
            d.wallet_mut().usb_send(&b);
            Ok(())
        }
        Command::UsbExpect(want, t) => {
            let mut got = Vec::new();
            let start = d.now_ns();
            while got.len() < want.len() && d.now_ns() - start < *t {
                d.run(d.poll_ns)?;
                got.extend_from_slice(&d.wallet_mut().usb_take());
            }
            if got.starts_with(want) {
                Ok(())
            } else {
                Err(DriveError::Failed {
                    what: format!("usb {}", hex(want)),
                    seen: format!("usb {}", hex(&got)),
                })
            }
        }
        // `card put NAME ckcc:FIELD`: a bytes field of the last outcome
        // `ckcc expect` took (a backup the device made) onto the card.
        Command::Card(slot, CardOp::Put(name, f)) if f.starts_with("ckcc:") => {
            match super::proto::get(&st.ckcc_last, &f["ckcc:".len()..]) {
                Some(super::proto::Value::Bytes(b)) => {
                    let b = b.clone();
                    card_put(d, *slot, name, &b)
                }
                _ => Err(card_err(format!("no ckcc field {f} (`ckcc expect` first)"))),
            }
        }
        Command::Card(slot, op) => {
            // The file a step reads, as every step that reads one expands it.
            let op = match op {
                CardOp::Insert(f) => CardOp::Insert(st.expand(f)),
                CardOp::Put(n, f) => CardOp::Put(n.clone(), st.expand(f)),
                other => other.clone(),
            };
            card(d, *slot, &op, host)
        }
        Command::Camera(op) => {
            let op = match op {
                CameraOp::Qr(t) => CameraOp::Qr(st.expand(t)),
                CameraOp::QrClose(t) => CameraOp::QrClose(st.expand(t)),
                CameraOp::Picture(f) => CameraOp::Picture(st.expand(f)),
                other => other.clone(),
            };
            camera(d, &op, host)
        }
        Command::Nth(name, list, text) => {
            let (list, text) = (st.expand(list), st.expand(text));
            if text.contains(super::glyph::UNKNOWN) {
                return Err(DriveError::Failed {
                    what: format!("a number in {text:?} (learn its unknown glyphs)"),
                    seen: text,
                });
            }
            let n: usize = text
                .split(|c: char| !c.is_ascii_digit())
                .find(|t| !t.is_empty())
                .and_then(|t| t.parse().ok())
                .ok_or_else(|| DriveError::Failed {
                    what: format!("a number in {text:?}"),
                    seen: text.clone(),
                })?;
            let item = list
                .split_whitespace()
                .nth(n.wrapping_sub(1))
                .ok_or_else(|| DriveError::Failed {
                    what: format!("item {n} of {list:?}"),
                    seen: text.clone(),
                })?
                .to_string();
            let l = format!("{name} = {item:?} (item {n})");
            host.log(&l);
            log.push(l);
            st.set(name, item);
            Ok(())
        }
        Command::Prefix(name, text, n) => {
            let v: String = st.expand(text).chars().take(*n).collect();
            st.set(name, v);
            Ok(())
        }
        Command::QrParts(name, format, size, text) => {
            let parts = qr_parts(format, *size, &st.expand(text))?;
            let l = format!("{name} = {} {format} part(s)", parts.len());
            host.log(&l);
            log.push(l);
            st.set(&format!("{name}_COUNT"), parts.len().to_string());
            st.set(name, parts.join(" "));
            Ok(())
        }
        Command::Char(name, text, n) => {
            let n = st.expand(n);
            let k: usize = n.trim().parse().map_err(|_| DriveError::Failed {
                what: format!("char: a number for N, not {n:?}"),
                seen: d.describe(),
            })?;
            let v: String = st
                .expand(text)
                .chars()
                .nth(k.wrapping_sub(1))
                .map(String::from)
                .unwrap_or_default();
            st.set(name, v);
            Ok(())
        }
        Command::Multitap(text, keys, gap) => {
            let text = st.expand(text);
            let mut last: Option<usize> = None;
            let mut r = Ok(());
            for c in text.chars() {
                let Some((k, pos)) = keys
                    .iter()
                    .enumerate()
                    .find_map(|(k, (l, _, _))| l.chars().position(|x| x == c).map(|p| (k, p)))
                else {
                    r = Err(DriveError::Failed {
                        what: format!("a key for {c:?}"),
                        seen: format!("keys {:?}", keys.iter().map(|k| &k.0).collect::<Vec<_>>()),
                    });
                    break;
                };
                if last == Some(k)
                    && let Err(e) = d.run(*gap)
                {
                    r = Err(e);
                    break;
                }
                let (_, x, y) = keys[k];
                for _ in 0..=pos {
                    if let Err(e) = d.touch(x, y) {
                        r = Err(e);
                        break;
                    }
                }
                last = Some(k);
            }
            r
        }
        Command::TapMatch(want, rects) => {
            let want: String = st
                .expand(want)
                .chars()
                .filter(|c| !c.is_whitespace())
                .collect();
            let mut seen = Vec::new();
            let mut hit = None;
            for r in rects {
                let t: String = read_text(d, Some(*r), None)?
                    .chars()
                    .filter(|c| !c.is_whitespace())
                    .collect();
                if t == want {
                    hit = Some((r.x + r.w / 2, r.y + r.h / 2));
                    break;
                }
                seen.push(t);
            }
            match hit {
                Some((x, y)) => {
                    host.log(&format!("tap-match: {want:?} at ({x}, {y})"));
                    d.touch(x, y)
                }
                None => Err(DriveError::Failed {
                    what: format!("a region reading {want:?}"),
                    seen: format!("{seen:?}"),
                }),
            }
        }
        Command::PressMatch(want, choices) => {
            let want: String = st
                .expand(want)
                .chars()
                .filter(|c| !c.is_whitespace())
                .collect();
            let mut seen = Vec::new();
            let mut hit = None;
            for (key, r) in choices {
                let t: String = read_text(d, Some(*r), None)?
                    .chars()
                    .filter(|c| !c.is_whitespace())
                    .collect();
                if t == want {
                    hit = Some(key.clone());
                    break;
                }
                seen.push(t);
            }
            match hit {
                Some(key) => {
                    host.log(&format!("press-match: {want:?} is key {key}"));
                    d.press(&key)
                }
                None => Err(DriveError::Failed {
                    what: format!("a region reading {want:?}"),
                    seen: format!("{seen:?}"),
                }),
            }
        }
        Command::NestPick(word, down, ok, region) => {
            let word = st.expand(word).to_lowercase();
            nest_pick(d, &word, down, ok, *region)?;
            host.log(&format!("nest-pick: {word}"));
            Ok(())
        }
        Command::MenuPick(text, down, ok, region) => {
            let text = st.expand(text);
            menu_pick(d, &text, down, ok, *region)?;
            host.log(&format!("menu-pick: {text}"));
            Ok(())
        }
        Command::Btc(args) => btc_step(args, st, host),
        Command::Rpc(args) => rpc_step(args, st, host),
        Command::TrezorStart
        | Command::TrezorSend(..)
        | Command::TrezorExpect(..)
        | Command::TrezorPassphrase(_)
        | Command::TrezorAutoAck(_)
        | Command::TrezorMatrix(_)
        | Command::TrezorCipher(_)
        | Command::TrezorWords(_)
        | Command::TrezorUpload(_)
        | Command::TrezorSignTx(_) => trezor_step(d, cmd, st, host),
        Command::Ckcc(c) => ckcc_step(d, c, st, host),
        Command::Bitbox(c) => bitbox_step(d, c, st),
        Command::Catcard(c) => catcard_step(d, c, st, host, log),
    };
    if let Some(s) = d.attachment_mut::<super::trezor::Session>() {
        for l in core::mem::take(&mut s.log) {
            host.log(&l);
        }
    }
    #[cfg(feature = "btc")]
    if let Some(s) = d.attachment_mut::<super::ckcc::Session>() {
        for l in core::mem::take(&mut s.log) {
            host.log(&l);
        }
    }
    #[cfg(feature = "btc")]
    if let Some(s) = d.attachment_mut::<super::bitbox::Session>() {
        for l in core::mem::take(&mut s.log) {
            host.log(&l);
        }
    }
    r
}

/// The next line of text from the device's USB within `t`: skips empty
/// lines and `ACK`; bytes after the line are dropped.
fn usb_line(d: &mut Driver, t: u64) -> Result<String, DriveError> {
    let start = d.now_ns();
    let mut got: Vec<u8> = Vec::new();
    loop {
        got.extend_from_slice(&d.wallet_mut().usb_take());
        let text = String::from_utf8_lossy(&got).into_owned();
        let mut lines: Vec<&str> = text.split(['\r', '\n']).collect();
        // The last piece is a line not finished yet.
        lines.pop();
        if let Some(l) = lines
            .iter()
            .map(|l| l.trim())
            .find(|l| !l.is_empty() && *l != "ACK")
        {
            return Ok(l.to_string());
        }
        if d.now_ns() - start >= t {
            return Err(DriveError::Timeout {
                what: "a line of text on usb".into(),
                waited_ns: d.now_ns() - start,
                seen: format!("usb {:?}", text),
            });
        }
        d.run(d.poll_ns)?;
    }
}

#[cfg(feature = "btc")]
fn check_failed(what: String, e: impl core::fmt::Display) -> DriveError {
    DriveError::Failed {
        what,
        seen: format!("{e}"),
    }
}

#[cfg(feature = "btc")]
/// A signature as Base64: the device's bytes come as hex (`capture NAME
/// trezor signature`), a host tool's as Base64 already.
fn sig_base64(s: &str) -> String {
    match super::proto::unhex(s.trim()) {
        Some(b) if b.len() == 65 => base64(&b),
        _ => s.trim().into(),
    }
}

#[cfg(feature = "btc")]
/// Run a `btc` step: an independent check of what the device said.
///
/// - `btc mnemonic WORDS [count N]`: valid BIP-39 (and N words).
/// - `btc address WORDS PATH ADDRESS [passphrase P]`: derives ADDRESS.
/// - `btc xpub WORDS PATH XPUB [passphrase P]`: derives that key.
/// - `btc message ADDRESS SIGNATURE MESSAGE`: a valid signed message.
fn btc_step(args: &[String], st: &mut State, host: &mut dyn Host) -> Result<(), DriveError> {
    use super::btc::{self, Network};
    let mut a: Vec<String> = args.iter().map(|x| st.expand(x)).collect();
    // The mnemonic as read off a screen: lower case (1.5.x Model One
    // firmware shows words in capitals, whose I is the bitmap of the bold
    // l, so a word read in capitals means I by l), a word's first four or
    // more letters standing for it.
    if matches!(
        a[0].as_str(),
        "mnemonic" | "address" | "xpub" | "fingerprint"
    ) && a.len() > 1
    {
        a[1] = a[1]
            .split_whitespace()
            .map(|w| {
                let w = if w.chars().any(char::is_uppercase) {
                    w.replace('l', "I").to_lowercase()
                } else {
                    w.to_string()
                };
                // A word cut short where the screen draws over it (Krux's
                // last word under its Go button): BIP-39's English words
                // differ in their first four letters, so four or more
                // letters that begin exactly one word are that word.
                let lang = outscript::bip39::Language::English;
                if w.len() >= 4 && lang.word_index(&w).is_none() {
                    let mut m = lang.words().filter(|x| x.starts_with(w.as_str()));
                    if let (Some(x), None) = (m.next(), m.next()) {
                        return x.to_string();
                    }
                }
                w
            })
            .collect::<Vec<_>>()
            .join(" ");
    }
    // `btc psbt FILE-TEXT spends ... pays ...`: a signed PSBT (Base64 or
    // hex, as a host command printed the file), finalized and extracted
    // here, then checked as `btc tx` checks a transaction.
    // With `signer WORDS`, every input carries exactly one partial signature,
    // that wallet's (a cosigner's partially signed result); with `cosign
    // WORDS`, that wallet signs too before the PSBT is finalized, so a
    // multisig threshold can be met and the first signature is checked by
    // the script interpreter with the rest.
    if a[0] == "psbt" && a.len() > 1 {
        let mut signer = None;
        let mut cosigners = Vec::new();
        while let Some(i) = a[2..]
            .iter()
            .position(|x| x == "signer" || x == "cosign")
            .map(|i| i + 2)
        {
            if i + 1 >= a.len() {
                return Err(check_failed(
                    format!("btc psbt ... {}", a[i]),
                    "WORDS after it",
                ));
            }
            let words = btc::normalize(&a[i + 1]);
            if a[i] == "signer" {
                signer = Some(words);
            } else {
                cosigners.push(words);
            }
            a.drain(i..i + 2);
        }
        let what = format!("btc psbt {}", a[2..].join(" "));
        let mut p = btc::psbt::decode_file(a[1].trim().as_bytes())
            .map_err(|e| check_failed(what.clone(), e))?;
        if let Some(w) = &signer {
            let n = btc::psbt::signed_by(&p, w, "")
                .map_err(|e| check_failed(format!("{what}: signed by the signer only"), e))?;
            host.log(&format!(
                "btc: each of the {n} input(s) holds one partial signature, the signer's"
            ));
        }
        for w in &cosigners {
            p = btc::psbt::cosign(&p, w, "")
                .map_err(|e| check_failed(format!("{what}: cosigned"), e))?;
        }
        let t = btc::psbt::signed_tx(&p).map_err(|e| check_failed(what, e))?;
        host.log(&format!(
            "btc: the PSBT finalizes to txid {}",
            btc::tx::txid_hex(&t)
        ));
        a[0] = "tx".into();
        a[1] = btc::hex(&t.bytes());
    }
    let a = a;
    let opt = |k: &str| -> String {
        a.iter()
            .position(|x| x == k)
            .and_then(|i| a.get(i + 1))
            .cloned()
            .unwrap_or_default()
    };
    let what = format!("btc {}", a.join(" "));
    let line = match (a[0].as_str(), &a[1..]) {
        ("mnemonic", [words, ..]) => {
            let n = btc::check_mnemonic(words).map_err(|e| check_failed(what.clone(), e))?;
            let want = opt("count");
            if !want.is_empty() && want != format!("{n}") {
                return Err(check_failed(what, format!("{n} words")));
            }
            format!("btc: a valid {n}-word BIP-39 mnemonic")
        }
        ("address", [words, path, addr, ..]) => {
            let kind = match opt("script").as_str() {
                "" => None,
                "p2pkh" => Some(btc::ScriptType::P2pkh),
                "p2sh-p2wpkh" => Some(btc::ScriptType::P2shP2wpkh),
                "p2wpkh" => Some(btc::ScriptType::P2wpkh),
                "p2tr" => Some(btc::ScriptType::P2tr),
                k => return Err(check_failed(what, format!("unknown script type {k}"))),
            };
            btc::check_address_as(words, &opt("passphrase"), path, addr, Network::Main, kind)
                .map_err(|e| check_failed(what.clone(), e))?;
            format!("btc: {addr} is the mnemonic's at {path}")
        }
        ("fingerprint", [words, fp, ..]) => {
            btc::check_fingerprint(words, &opt("passphrase"), fp)
                .map_err(|e| check_failed(what.clone(), e))?;
            format!("btc: {fp} is the mnemonic's master key fingerprint")
        }
        ("multisig-address", [file, sub, addr]) => {
            let raw = host.load(file).map_err(|e| check_failed(what.clone(), e))?;
            let ms = btc::multisig::Multisig::parse(&String::from_utf8_lossy(&raw))
                .map_err(|e| check_failed(what.clone(), e))?;
            let got = btc::multisig::subpath(sub)
                .and_then(|s| ms.address(&s, Network::Main))
                .map_err(|e| check_failed(what.clone(), e))?;
            if got != *addr {
                return Err(check_failed(what, format!("the wallet's address is {got}")));
            }
            format!(
                "btc: {addr} is the {}-of-{} {} wallet's at {sub}",
                ms.m,
                ms.n(),
                ms.format.name()
            )
        }
        ("xpub", [words, path, xpub, ..]) => {
            btc::check_xpub(words, &opt("passphrase"), path, xpub)
                .map_err(|e| check_failed(what.clone(), e))?;
            format!("btc: the extended key at {path} is the mnemonic's")
        }
        ("tx", [hex, rest @ ..]) => {
            // spends ADDR AMOUNT ... pays ADDR AMOUNT ...
            let mut spent = Vec::new();
            let mut pays: Vec<(String, u64)> = Vec::new();
            let mut mode = "";
            let mut k = 0;
            while k < rest.len() {
                match rest[k].as_str() {
                    m @ ("spends" | "pays") => {
                        mode = m;
                        k += 1;
                    }
                    addr if k + 1 < rest.len() => {
                        let v: u64 = rest[k + 1]
                            .parse()
                            .map_err(|_| check_failed(what.clone(), "an amount in satoshis"))?;
                        if mode == "spends" {
                            let script_pubkey = btc::address_to_script(addr, Network::Main)
                                .map_err(|e| check_failed(what.clone(), e))?;
                            spent.push(btc::tx::txout(v, script_pubkey));
                        } else if mode == "pays" {
                            pays.push((addr.to_string(), v));
                        } else {
                            return Err(check_failed(what, "spends ... pays ..."));
                        }
                        k += 2;
                    }
                    _ => {
                        return Err(check_failed(
                            what,
                            "spends ADDR AMOUNT ... pays ADDR AMOUNT ...",
                        ));
                    }
                }
            }
            let (t, fee) =
                btc::check_transaction(hex, &spent).map_err(|e| check_failed(what.clone(), e))?;
            let outs = btc::outputs(&t, Network::Main);
            for p in &pays {
                if !outs.contains(p) {
                    return Err(check_failed(
                        format!("{what}: an output {} {}", p.0, p.1),
                        format!("{outs:?}"),
                    ));
                }
            }
            format!(
                "btc: transaction {} signed for all {} inputs, fee {fee} sat, outputs {outs:?}",
                btc::tx::txid_hex(&t),
                t.inputs.len()
            )
        }
        ("message", [addr, sig, msg]) => {
            let kind = btc::check_message(addr, &sig_base64(sig), msg, Network::Main)
                .map_err(|e| check_failed(what.clone(), e))?;
            format!("btc: the signature is {addr}'s ({kind:?})")
        }
        _ => {
            return Err(DriveError::Unsupported(
                "btc mnemonic WORDS [count N] | address WORDS PATH ADDR [passphrase P] | xpub WORDS PATH XPUB [passphrase P] | message ADDR SIG MSG".into(),
            ));
        }
    };
    host.log(&line);
    Ok(())
}

#[cfg(feature = "btc")]
/// A [`super::btc::rpc::Transport`] through the front end's [`Host`].
struct HostTransport<'a>(&'a mut dyn Host);

#[cfg(feature = "btc")]
impl super::btc::rpc::Transport for HostTransport<'_> {
    fn post(
        &mut self,
        url: &str,
        body: &[u8],
        headers: &[(&str, &str)],
    ) -> Result<Vec<u8>, String> {
        self.0.post(url, body, headers)
    }
}

#[cfg(feature = "btc")]
/// Run an `rpc` step: `rpc METHOD ARGS... [== VALUE]`. Arguments that
/// parse as numbers or `true`/`false` go as JSON numbers and booleans, the
/// rest as strings. The result (strings bare, anything else as JSON) is
/// kept for `capture NAME rpc`.
fn rpc_step(args: &[String], st: &mut State, host: &mut dyn Host) -> Result<(), DriveError> {
    use super::btc::rpc::{Client, Param};
    let a: Vec<String> = args.iter().map(|x| st.expand(x)).collect();
    let (call, want) = match a.iter().position(|x| x == "==") {
        Some(i) => (&a[..i], Some(a[i + 1..].join(" "))),
        None => (&a[..], None),
    };
    let url = st
        .vars
        .iter()
        .find(|(n, _)| n == "BTC_RPC")
        .map(|(_, v)| v.clone())
        .unwrap_or_else(|| super::btc::rpc::DEFAULT_ENDPOINT.into());
    let params: Vec<Param> = call[1..]
        .iter()
        .map(|x| match (x.as_str(), x.parse::<i64>()) {
            ("true", _) => Param::from(true),
            ("false", _) => Param::from(false),
            (_, Ok(n)) => Param::from(n),
            _ => Param::from(x.as_str()),
        })
        .collect();
    let what = format!("rpc {}", call.join(" "));
    let mut client = Client::new(&url);
    let v = client
        .call(&mut HostTransport(host), &call[0], &params)
        .map_err(|e| check_failed(what.clone(), e))?;
    let text = match v.str() {
        Some(s) => s.to_string(),
        None => json_text(&v),
    };
    host.log(&format!("rpc {} -> {text}", call[0]));
    st.rpc_last = text.clone();
    if let Some(w) = want
        && w != text
    {
        return Err(check_failed(format!("{what} == {w}"), text));
    }
    Ok(())
}

#[cfg(feature = "btc")]
/// A JSON value as JSON text (numbers that are whole without a fraction).
fn json_text(v: &crate::json::Value) -> String {
    use crate::json::Value;
    match v {
        Value::Null => "null".into(),
        Value::Bool(b) => format!("{b}"),
        Value::Num(n) if (*n as i64) as f64 == *n && *n < 9.0e15 && *n > -9.0e15 => {
            format!("{}", *n as i64)
        }
        Value::Num(n) => format!("{n}"),
        Value::Str(s) => {
            let mut o = String::new();
            crate::json::string(&mut o, s);
            o
        }
        Value::Arr(a) => format!(
            "[{}]",
            a.iter().map(json_text).collect::<Vec<_>>().join(",")
        ),
        Value::Obj(m) => {
            let parts: Vec<String> = m
                .iter()
                .map(|(k, v)| {
                    let mut o = String::new();
                    crate::json::string(&mut o, k);
                    format!("{o}:{}", json_text(v))
                })
                .collect();
            format!("{{{}}}", parts.join(","))
        }
    }
}

#[cfg(not(feature = "btc"))]
fn btc_step(_: &[String], _: &mut State, _: &mut dyn Host) -> Result<(), DriveError> {
    Err(DriveError::Unsupported(
        "btc steps: built without the `btc` feature".into(),
    ))
}

/// `qrparts`'s codes ([`super::qr::sequence`]).
#[cfg(feature = "btc")]
fn qr_parts(format: &str, size: usize, text: &str) -> Result<Vec<String>, DriveError> {
    use super::qr::Sequence;
    let how = if format == "bbqr" {
        Sequence::Bbqr(size)
    } else {
        Sequence::Ur(size)
    };
    super::qr::sequence(text, how).map_err(|e| DriveError::Failed {
        what: format!("qrparts {format} {size}"),
        seen: e.into(),
    })
}

#[cfg(not(feature = "btc"))]
fn qr_parts(_: &str, _: usize, _: &str) -> Result<Vec<String>, DriveError> {
    Err(DriveError::Unsupported(
        "qrparts: built without the `btc` feature".into(),
    ))
}

#[cfg(not(feature = "btc"))]
fn rpc_step(_: &[String], _: &mut State, _: &mut dyn Host) -> Result<(), DriveError> {
    Err(DriveError::Unsupported(
        "rpc steps: built without the `btc` feature".into(),
    ))
}

/// Base64 (RFC 4648, padded), for `capture NAME trezor FIELD:base64`.
fn base64(data: &[u8]) -> String {
    const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for c in data.chunks(3) {
        let n = (u32::from(c[0]) << 16)
            | (u32::from(*c.get(1).unwrap_or(&0)) << 8)
            | u32::from(*c.get(2).unwrap_or(&0));
        for i in 0..4 {
            if i <= c.len() {
                out.push(A[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// Parse a `trezor` step.
fn trezor_command(w: &[String]) -> Result<Command, String> {
    let usage = "trezor start|send MSG [f=v ...]|expect MSG [f=v ...] [within T]|passphrase TEXT|autoack on|off|matrix MNEMONIC|cipher MNEMONIC|words MNEMONIC|upload FILE";
    Ok(match w.get(1).map(String::as_str) {
        Some("start") if w.len() == 2 => Command::TrezorStart,
        Some("send") if w.len() >= 3 => Command::TrezorSend(w[2].clone(), w[3..].to_vec()),
        Some("expect") if w.len() >= 3 => {
            let mut args = w[3..].to_vec();
            let t = match args.iter().position(|a| a == "within") {
                Some(i) => {
                    let t = within(&args[i..])?.ok_or(usage)?;
                    args.truncate(i);
                    t
                }
                None => 60_000_000_000,
            };
            Command::TrezorExpect(w[2].clone(), args, t)
        }
        Some("passphrase") if w.len() >= 3 => Command::TrezorPassphrase(w[2..].join(" ")),
        Some("matrix") if w.len() >= 3 => Command::TrezorMatrix(w[2..].join(" ")),
        Some("cipher") if w.len() >= 3 => Command::TrezorCipher(w[2..].join(" ")),
        Some("words") if w.len() >= 3 => Command::TrezorWords(w[2..].join(" ")),
        Some("sign-tx") if w.len() >= 3 => Command::TrezorSignTx(w[2..].to_vec()),
        Some("upload") if w.len() == 3 => Command::TrezorUpload(w[2].clone()),
        Some("autoack") => match w.get(2).map(String::as_str) {
            Some("on") => Command::TrezorAutoAck(true),
            Some("off") => Command::TrezorAutoAck(false),
            _ => return Err(usage.into()),
        },
        _ => return Err(usage.into()),
    })
}

/// Parse a `ckcc` step.
fn ckcc_command(w: &[String]) -> Result<CkccStep, String> {
    let usage = "ckcc start [v1|v2|v3|clear]|send OPCODE [hex:BYTES|TEXT]|expect NAME [f=v ...] [within T]|xpub PATH|addr PATH FORMAT|msg PATH FORMAT TEXT|sign-psbt FILE [finalize]|mitm|passphrase TEXT|backup|enroll FILE|restore [FILE] [flag N]|multisig-addr FILE SUBPATH|msck FILE|save FIELD FILE|backup-check WORDS [contains TEXT]";
    Ok(match (w.get(1).map(String::as_str), &w[w.len().min(2)..]) {
        (Some("start"), []) => CkccStep::Start(Some(1)),
        (Some("start"), [v]) => CkccStep::Start(match v.as_str() {
            "v1" => Some(1),
            "v2" => Some(2),
            "v3" => Some(3),
            "clear" => None,
            _ => return Err(usage.into()),
        }),
        (Some("send"), [op, rest @ ..]) if op.len() == 4 => {
            CkccStep::Send(op.clone(), (!rest.is_empty()).then(|| rest.join(" ")))
        }
        (Some("expect"), [name, rest @ ..]) => {
            let mut args = rest.to_vec();
            let t = match args.iter().position(|a| a == "within") {
                Some(i) => {
                    let t = within(&args[i..])?.ok_or(usage)?;
                    args.truncate(i);
                    t
                }
                None => 60_000_000_000,
            };
            CkccStep::Expect(name.clone(), args, t)
        }
        (Some("xpub"), [p]) => CkccStep::Xpub(p.clone()),
        (Some("addr"), [p, f]) => CkccStep::Addr(p.clone(), f.clone()),
        (Some("msg"), [p, f, text @ ..]) if !text.is_empty() => {
            CkccStep::Msg(p.clone(), f.clone(), text.join(" "))
        }
        (Some("sign-psbt"), [f]) => CkccStep::SignPsbt(f.clone(), false),
        (Some("sign-psbt"), [f, x]) if x == "finalize" => CkccStep::SignPsbt(f.clone(), true),
        (Some("mitm"), []) => CkccStep::Mitm,
        (Some("passphrase"), [p]) => CkccStep::Passphrase(p.clone()),
        (Some("backup"), []) => CkccStep::Backup,
        (Some("enroll"), [f]) => CkccStep::Enroll(f.clone()),
        (Some("restore"), rest) if rest.len() <= 3 => {
            let (file, flag) = match rest {
                [] => (None, 0),
                [f] => (Some(f.clone()), 0),
                [k, n] if k == "flag" => (None, n.parse().map_err(|_| usage)?),
                [f, k, n] if k == "flag" => (Some(f.clone()), n.parse().map_err(|_| usage)?),
                _ => return Err(usage.into()),
            };
            CkccStep::Restore(file, flag)
        }
        (Some("multisig-addr"), [f, sub]) => CkccStep::MultisigAddr(f.clone(), sub.clone()),
        (Some("msck"), [f]) => CkccStep::Msck(f.clone()),
        (Some("save"), [field, f]) => CkccStep::Save(field.clone(), f.clone()),
        (Some("backup-check"), [words]) => CkccStep::BackupCheck(words.clone(), None),
        (Some("backup-check"), [words, c, text @ ..]) if c == "contains" && !text.is_empty() => {
            CkccStep::BackupCheck(words.clone(), Some(text.join(" ")))
        }
        _ => return Err(usage.into()),
    })
}

fn bitbox_command(w: &[String]) -> Result<BitboxStep, String> {
    let usage = "bitbox start|info|reset|pair|send NAME [field=value ...]|expect NAME [field=value ...] [within T]|type TEXT|pin TEXT|word WORD|words MNEMONIC|backup-put NAME TIMESTAMP MNEMONIC|backup-read|u2f-init|u2f-register APP_ID CHALLENGE|u2f-auth APP_ID CHALLENGE|sign-tx ACCOUNT XPUB in PATH AMOUNT ... out ADDRESS AMOUNT ... [change PATH AMOUNT ...]";
    Ok(match (w.get(1).map(String::as_str), &w[w.len().min(2)..]) {
        (Some("start"), []) => BitboxStep::Start,
        (Some("info"), []) => BitboxStep::Info,
        (Some("reset"), []) => BitboxStep::Reset,
        (Some("pair"), []) => BitboxStep::Pair,
        (Some("send"), [name, rest @ ..]) => BitboxStep::Send(name.clone(), rest.to_vec()),
        (Some("type"), [text]) => BitboxStep::Type(text.clone()),
        (Some("pin"), [text]) => BitboxStep::Pin(text.clone()),
        (Some("word"), [word]) => BitboxStep::Word(word.clone()),
        (Some("words"), rest) if !rest.is_empty() => BitboxStep::Words(rest.join(" ")),
        (Some("sign-tx"), rest) if rest.len() >= 7 => BitboxStep::SignTx(rest.to_vec()),
        (Some("u2f-init"), []) => BitboxStep::U2fInit,
        (Some("u2f-register"), [app, ch]) => BitboxStep::U2fRegister(app.clone(), ch.clone()),
        (Some("u2f-auth"), [app, ch]) => BitboxStep::U2fAuth(app.clone(), ch.clone()),
        (Some("backup-read"), []) => BitboxStep::BackupRead,
        (Some("backup-put"), [name, ts, words @ ..]) if !words.is_empty() => {
            BitboxStep::BackupPut(name.clone(), ts.clone(), words.join(" "))
        }
        (Some("expect"), [name, rest @ ..]) => {
            let mut args = rest.to_vec();
            let t = match args.iter().position(|a| a == "within") {
                Some(i) => {
                    let t = within(&args[i..])?.ok_or(usage)?;
                    args.truncate(i);
                    t
                }
                None => 60_000_000_000,
            };
            BitboxStep::Expect(name.clone(), args, t)
        }
        _ => return Err(usage.into()),
    })
}

#[cfg(not(feature = "btc"))]
fn bitbox_step(_: &mut Driver, _: &BitboxStep, _: &mut State) -> Result<(), DriveError> {
    Err(DriveError::Unsupported(
        "bitbox steps: built without the `btc` feature".into(),
    ))
}

/// Run a `bitbox` step.
#[cfg(feature = "btc")]
fn bitbox_step(d: &mut Driver, c: &BitboxStep, st: &mut State) -> Result<(), DriveError> {
    use super::bitbox::{Op, Session, request};
    let bad = |what: &str, e: String| DriveError::Failed {
        what: what.into(),
        seen: e,
    };
    if let BitboxStep::Words(m) = c {
        let m = st.expand(m);
        let m = m.trim_matches('"');
        let words = super::bitbox::mnemonic_taps(m).map_err(|e| bad("bitbox words", e))?;
        let n = words.len();
        for (i, taps) in words.into_iter().enumerate() {
            for t in taps {
                d.touch([15, 64, 113][usize::from(t)], 58)?;
            }
            // The word's check mark; the last word is shown again to confirm.
            d.touch(122, 4)?;
            if i + 1 == n {
                d.touch(122, 4)?;
            }
        }
        return Ok(());
    }
    if let BitboxStep::Type(t) | BitboxStep::Pin(t) | BitboxStep::Word(t) = c {
        use super::bitbox::{Keyboard, SWITCH, password_taps};
        let t = st.expand(t);
        let taps = match c {
            BitboxStep::Type(_) => password_taps(&t, Keyboard::Lower, true),
            BitboxStep::Pin(_) => password_taps(&t, Keyboard::Digits, false),
            _ => super::bitbox::word_taps(
                &t,
                &outscript::bip39::Language::English
                    .words()
                    .collect::<Vec<_>>(),
            ),
        }
        .map_err(|e| bad("bitbox type/word", e))?;
        // The lower slider's thirds, on the picture's lower half; the
        // keyboard switch in the upper slider's middle.
        for i in taps {
            if i == SWITCH {
                d.touch(64, 4)?;
            } else {
                d.touch([15, 64, 113][usize::from(i)], 58)?;
            }
        }
        return Ok(());
    }
    if *c == BitboxStep::BackupRead {
        let (id, words, name) = card_backup_read(d).map_err(|e| bad("bitbox backup-read", e))?;
        st.set("BITBOX_BACKUP_ID", id);
        st.set("BITBOX_BACKUP_WORDS", words);
        st.set("BITBOX_BACKUP_NAME", name);
        return Ok(());
    }
    if let BitboxStep::BackupPut(name, ts, m) = c {
        let (name, ts, m) = (st.expand(name), st.expand(ts), st.expand(m));
        let words = super::btc::normalize(m.trim_matches('"'));
        let entropy =
            outscript::bip39::mnemonic_to_entropy(outscript::bip39::Language::English, &words)
                .map_err(|e| bad("bitbox backup-put: a BIP-39 phrase", format!("{e:?}")))?;
        let ts: u32 = ts
            .parse()
            .map_err(|_| bad("bitbox backup-put: a Unix time", ts.clone()))?;
        let (id, file, bytes) =
            super::bitbox::backup(entropy.as_ref(), name.trim_matches('"'), ts, ts, "wltemu")
                .map_err(|e| bad("bitbox backup-put", e))?;
        let dir = format!("bitbox02/{id}");
        let files: Vec<(String, Vec<u8>)> = (0..3)
            .map(|n| (format!("{dir}/{}", file(n)), bytes.clone()))
            .collect();
        card_put_dirs(d, &["bitbox02", &dir], &files)?;
        st.set("BITBOX_BACKUP_ID", id);
        return Ok(());
    }
    if *c == BitboxStep::Start {
        d.detach::<Session>();
        d.attach(alloc::boxed::Box::new(Session::new()));
        return Ok(());
    }
    if let BitboxStep::Expect(name, args, t) = c {
        let start = d.now_ns();
        let got = loop {
            let s = d
                .attachment_mut::<Session>()
                .ok_or_else(|| bad("a bitbox session (`bitbox start` first)", "none".into()))?;
            if let Some(m) = s.take() {
                break m;
            }
            if d.now_ns() - start >= *t {
                return Err(DriveError::Timeout {
                    what: format!("bitbox {name}"),
                    waited_ns: d.now_ns() - start,
                    seen: d.describe(),
                });
            }
            d.run(d.poll_ns)?;
        };
        let shown = super::proto::Value::Msg(got.fields.clone()).text();
        if got.name != *name {
            return Err(bad(
                &format!("bitbox {name}"),
                format!("{} {shown}", got.name),
            ));
        }
        for a in args {
            let a = st.expand(a);
            let (k, v) = a
                .split_once('=')
                .ok_or_else(|| bad("bitbox expect NAME field=value", a.clone()))?;
            // `a.b` (`info.name`, `info[1].id`) is a path into the result.
            let ok = if k.contains(['.', '[']) {
                super::proto::get(&got.fields, k).is_some_and(|x| x.text() == v)
            } else {
                super::proto::all(&got.fields, k)
                    .iter()
                    .any(|x| x.text() == v)
            };
            if !ok {
                return Err(bad(
                    &format!("bitbox {name} {k}={v}"),
                    format!("{} {shown}", got.name),
                ));
            }
        }
        for (k, v) in &got.fields {
            st.set(&format!("BITBOX_{}", k.to_uppercase()), v.text());
        }
        // A signed message: `r ‖ s ‖ recid` (BitBox's `BTCSignMessageResponse`),
        // as the Base64 signature `btc message` reads, its header that of a
        // compressed key (27 + 4 + recid), as BitBox's own library makes it.
        if let Some(super::proto::Value::Bytes(b)) =
            super::proto::get(&got.fields, "sign_message.signature")
            && b.len() == 65
        {
            let mut sig = alloc::vec![31 + b[64]];
            sig.extend_from_slice(&b[..64]);
            st.set("BITBOX_SIGNATURE", base64(&sig));
        }
        return Ok(());
    }
    let op = match c {
        BitboxStep::Info => Op::Info,
        BitboxStep::Reset => Op::Reset,
        BitboxStep::Pair => Op::Pair,
        BitboxStep::U2fInit => Op::U2fInit,
        BitboxStep::U2fRegister(a, c) => Op::U2fRegister(st.expand(a), st.expand(c)),
        BitboxStep::U2fAuth(a, c) => Op::U2fAuthenticate(st.expand(a), st.expand(c)),
        BitboxStep::Send(name, args) => {
            let args: Vec<String> = args.iter().map(|a| st.expand(a)).collect();
            Op::Request(request(name, &args).map_err(|e| bad("bitbox send", e))?)
        }
        BitboxStep::SignTx(args) => {
            let a: Vec<String> = args.iter().map(|x| st.expand(x)).collect();
            Op::SignTx(alloc::boxed::Box::new(
                bitbox_signer(&a).map_err(|e| bad("bitbox sign-tx", e))?,
            ))
        }
        BitboxStep::Start
        | BitboxStep::Expect(..)
        | BitboxStep::BackupPut(..)
        | BitboxStep::BackupRead
        | BitboxStep::Type(_)
        | BitboxStep::Pin(_)
        | BitboxStep::Word(_)
        | BitboxStep::Words(_) => unreachable!(),
    };
    d.attachment_mut::<Session>()
        .ok_or_else(|| bad("a bitbox session (`bitbox start` first)", "none".into()))?
        .queue(op);
    Ok(())
}

/// The transaction `bitbox sign-tx` signs.
#[cfg(feature = "btc")]
fn bitbox_signer(a: &[String]) -> Result<super::bitbox::sign::Signer, String> {
    use super::bitbox::sign::{Input, Output, Signer, p2wpkh, pubkey_at};
    use super::btc::{Network, address_to_script, tx::funding_tx};
    let account = super::proto::path(&a[0])?;
    let xpub = &a[1];
    let amount = |x: &String| x.parse::<u64>().map_err(|_| format!("{x}: not satoshis"));
    let (mut inputs, mut outputs) = (Vec::new(), Vec::new());
    let mut i = 2;
    while i < a.len() {
        match (a[i].as_str(), a.get(i + 1), a.get(i + 2)) {
            ("in", Some(p), Some(v)) => {
                let path = super::proto::path(p)?;
                let pubkey = pubkey_at(xpub, &account, &path)?;
                let prev = funding_tx(
                    alloc::vec![super::btc::tx::txout(amount(v)?, p2wpkh(&pubkey))],
                    inputs.len() as u32,
                );
                inputs.push(Input { path, pubkey, prev });
            }
            ("out", Some(addr), Some(v)) => outputs.push(Output {
                path: None,
                value: amount(v)?,
                script: address_to_script(addr, Network::Main).map_err(|e| format!("{e}"))?,
            }),
            ("change", Some(p), Some(v)) => {
                let path = super::proto::path(p)?;
                let pubkey = pubkey_at(xpub, &account, &path)?;
                outputs.push(Output {
                    path: Some(path),
                    value: amount(v)?,
                    script: p2wpkh(&pubkey),
                });
            }
            _ => return Err(format!("at {:?}", a[i..].join(" "))),
        }
        i += 3;
    }
    if inputs.is_empty() || outputs.is_empty() {
        return Err("no inputs or no outputs".into());
    }
    Ok(Signer::new(account, inputs, outputs))
}

#[cfg(not(feature = "btc"))]
fn ckcc_step(
    _: &mut Driver,
    _: &CkccStep,
    _: &mut State,
    _: &mut dyn Host,
) -> Result<(), DriveError> {
    Err(DriveError::Unsupported(
        "ckcc steps: built without the `btc` feature".into(),
    ))
}

/// Run a `catcard` step (`drive::catcard`).
#[cfg(feature = "btc")]
fn catcard_step(
    d: &mut Driver,
    c: &super::catcard::Step,
    st: &mut State,
    host: &mut dyn Host,
    log: &mut Vec<String>,
) -> Result<(), DriveError> {
    use super::catcard::Step as C;
    // Variables in the words a step names (paths, files, a message).
    let c = match c {
        C::AddressAt {
            chain,
            format,
            path,
            show,
        } => C::AddressAt {
            chain: *chain,
            format: *format,
            path: st.expand(path),
            show: *show,
        },
        C::Message {
            chain,
            format,
            scheme,
            path,
            text,
        } => C::Message {
            chain: *chain,
            format: *format,
            scheme: *scheme,
            path: st.expand(path),
            text: st.expand(text),
        },
        C::Sign { chain, file, paths } => C::Sign {
            chain: *chain,
            file: st.expand(file),
            paths: paths.iter().map(|p| st.expand(p)).collect(),
        },
        C::Upgrade(f, t) => C::Upgrade(st.expand(f), *t),
        other => other.clone(),
    };
    let mut lines = Vec::new();
    let r = st
        .catcard
        .step(d, &c, &mut lines, &mut |f: &str| host.load(f));
    for l in lines {
        host.log(&l);
        log.push(l);
    }
    r
}

#[cfg(not(feature = "btc"))]
fn catcard_step(
    _: &mut Driver,
    _: &super::catcard::Step,
    _: &mut State,
    _: &mut dyn Host,
    _: &mut Vec<String>,
) -> Result<(), DriveError> {
    Err(DriveError::Unsupported(
        "catcard steps: built without the `btc` feature".into(),
    ))
}

/// `capture NAME catcard FIELD`.
#[cfg(feature = "btc")]
fn catcard_field(st: &State, f: &str) -> Result<String, DriveError> {
    st.catcard.field(f).ok_or_else(|| DriveError::Failed {
        what: format!("catcard {f} (code, payload, text, or a field of the last result)"),
        seen: "none yet (`catcard pair`, `catcard expect`, `catcard result` first)".into(),
    })
}

#[cfg(not(feature = "btc"))]
fn catcard_field(_: &State, _: &str) -> Result<String, DriveError> {
    Err(DriveError::Unsupported(
        "catcard steps: built without the `btc` feature".into(),
    ))
}

/// Run a `ckcc` step.
#[cfg(feature = "btc")]
fn ckcc_step(
    d: &mut Driver,
    c: &CkccStep,
    st: &mut State,
    host: &mut dyn Host,
) -> Result<(), DriveError> {
    use super::ckcc::{Op, Session, addr_format};
    let bad = |what: &str, e: String| DriveError::Failed {
        what: what.into(),
        seen: e,
    };
    if let CkccStep::Start(v) = c {
        // A new session each time: after a `restore` the device knows
        // nothing of the old one's link.
        d.detach::<Session>();
        d.attach(alloc::boxed::Box::new(Session::new()));
        if let (Some(v), Some(s)) = (v, d.attachment_mut::<Session>()) {
            s.queue(Op::Encrypt(*v));
        }
        return Ok(());
    }
    let fmt = |f: &str| {
        addr_format(&st.expand(f)).ok_or_else(|| {
            bad(
                "an address format (p2pkh, p2wpkh, p2sh-p2wpkh, p2tr or a number)",
                f.into(),
            )
        })
    };
    let op = match c {
        CkccStep::Start(_) => unreachable!(),
        CkccStep::Expect(name, args, t) => {
            let start = d.now_ns();
            let got = loop {
                let s = d
                    .attachment_mut::<Session>()
                    .ok_or_else(|| bad("a ckcc session (`ckcc start` first)", "none".into()))?;
                if let Some(m) = s.take() {
                    break m;
                }
                if d.now_ns() - start >= *t {
                    return Err(DriveError::Timeout {
                        what: format!("ckcc {name}"),
                        waited_ns: d.now_ns() - start,
                        seen: d.describe(),
                    });
                }
                d.run(d.poll_ns)?;
            };
            let shown = super::proto::Value::Msg(got.fields.clone()).text();
            if got.name != *name {
                return Err(bad(
                    &format!("ckcc {name}"),
                    format!("{} {shown}", got.name),
                ));
            }
            for a in args {
                let a = st.expand(a);
                let (k, v) = a
                    .split_once('=')
                    .ok_or_else(|| bad("ckcc expect NAME field=value", a.clone()))?;
                let ok = super::proto::get(&got.fields, k).is_some_and(|x| x.text() == v);
                if !ok {
                    return Err(bad(
                        &format!("ckcc {name} {k}={v}"),
                        format!("{} {shown}", got.name),
                    ));
                }
            }
            st.ckcc_last = got.fields;
            return Ok(());
        }
        CkccStep::Send(op, arg) => {
            let mut r = op.as_bytes().to_vec();
            if let Some(a) = arg.as_ref().map(|a| st.expand(a)) {
                match a.strip_prefix("hex:") {
                    Some(h) => r.extend(
                        super::proto::unhex(h)
                            .ok_or_else(|| bad("ckcc send OPCODE hex:BYTES", a.clone()))?,
                    ),
                    None => r.extend_from_slice(a.as_bytes()),
                }
            }
            Op::Raw(r)
        }
        CkccStep::Xpub(p) => Op::Xpub(st.expand(p)),
        CkccStep::Addr(p, f) => Op::Show(fmt(f)?, st.expand(p)),
        CkccStep::Msg(p, f, m) => Op::SignMessage(fmt(f)?, st.expand(p), st.expand(m).into_bytes()),
        CkccStep::SignPsbt(file, finalize) => {
            let raw = host
                .load(&st.expand(file))
                .map_err(|e| bad("a PSBT file", e))?;
            let psbt = super::btc::psbt::decode_file(&raw)
                .map_err(|e| bad("a PSBT file", format!("{e}")))?;
            Op::SignPsbt(psbt, u32::from(*finalize))
        }
        CkccStep::Mitm => Op::Mitm,
        CkccStep::Passphrase(p) => Op::Passphrase(st.expand(p)),
        CkccStep::Backup => Op::Backup,
        CkccStep::Enroll(file) => Op::Enroll(
            host.load(&st.expand(file))
                .map_err(|e| bad("a multisig setup file", e))?,
        ),
        CkccStep::Restore(file, flag) => {
            let data = match file {
                Some(f) => host
                    .load(&st.expand(f))
                    .map_err(|e| bad("a backup file", e))?,
                None => match super::proto::get(&st.ckcc_last, "backup") {
                    Some(super::proto::Value::Bytes(b)) => b.clone(),
                    _ => {
                        return Err(bad(
                            "ckcc restore",
                            "no backup (`ckcc expect backup` first, or name a file)".into(),
                        ));
                    }
                },
            };
            Op::Restore(data, *flag)
        }
        CkccStep::MultisigAddr(file, _) | CkccStep::Msck(file) => {
            let raw = host
                .load(&st.expand(file))
                .map_err(|e| bad("a multisig setup file", e))?;
            let ms = super::btc::multisig::Multisig::parse(&String::from_utf8_lossy(&raw))
                .map_err(|e| bad("a multisig setup file", format!("{e}")))?;
            if let CkccStep::Msck(_) = c {
                let mut r = b"msck".to_vec();
                for v in [ms.m as u32, ms.n() as u32, ms.xfp_xor()] {
                    r.extend_from_slice(&v.to_le_bytes());
                }
                Op::Raw(r)
            } else if let CkccStep::MultisigAddr(_, sub) = c {
                let sub = super::btc::multisig::subpath(&st.expand(sub))
                    .map_err(|e| bad("a subpath (0/0)", format!("{e}")))?;
                Op::P2sh(
                    super::ckcc::p2sh_args(&ms, &sub)
                        .map_err(|e| bad("a multisig address", format!("{e}")))?,
                )
            } else {
                unreachable!()
            }
        }
        CkccStep::BackupCheck(words, text) => {
            use super::ckcc::backup;
            let what = "ckcc backup-check";
            let Some(super::proto::Value::Bytes(data)) = super::proto::get(&st.ckcc_last, "backup")
            else {
                return Err(bad(what, "no backup (`ckcc expect backup` first)".into()));
            };
            let password = st
                .expand(words)
                .split_whitespace()
                .map(str::to_lowercase)
                .collect::<Vec<_>>()
                .join(" ");
            let shape = backup::structure(data).map_err(|e| bad(what, e))?;
            if !shape.coders.iter().any(|c| c.name() == "AES-256") {
                return Err(bad(what, "the archive is not encrypted".into()));
            }
            let a = backup::open(data, &password).map_err(|e| bad(what, e))?;
            let coders: Vec<String> = shape.coders.iter().map(|c| c.name()).collect();
            host.log(&format!(
                "ckcc: backup: 7-Zip {}.{}, {} (2^{} key rounds), {}",
                shape.version.0,
                shape.version.1,
                coders.join(" + "),
                shape.cycles_power.unwrap_or(0),
                a.files
                    .iter()
                    .map(|(n, b)| format!("{n} ({} bytes)", b.len()))
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
            if let Some(t) = text.as_ref().map(|t| st.expand(t)) {
                let found = a
                    .files
                    .iter()
                    .any(|(_, b)| b.windows(t.len()).any(|w| w == t.as_bytes()));
                if !found {
                    return Err(bad(
                        &format!("{what}: a file containing {t:?}"),
                        "none".into(),
                    ));
                }
            }
            return Ok(());
        }
        CkccStep::Save(field, file) => {
            let bytes = match super::proto::get(&st.ckcc_last, field) {
                Some(super::proto::Value::Bytes(b)) => b.clone(),
                Some(v) => v.text().into_bytes(),
                None => {
                    return Err(bad(
                        &format!("ckcc field {field}"),
                        super::proto::Value::Msg(st.ckcc_last.clone()).text(),
                    ));
                }
            };
            host.save(&st.expand(file), &bytes)
                .map_err(|e| bad("ckcc save", e))?;
            host.log(&format!(
                "ckcc: {field} ({} bytes) saved as {file}",
                bytes.len()
            ));
            return Ok(());
        }
    };
    d.attachment_mut::<Session>()
        .ok_or_else(|| bad("a ckcc session (`ckcc start` first)", "none".into()))?
        .queue(op);
    Ok(())
}

/// Run a `trezor` step.
fn trezor_step(
    d: &mut Driver,
    cmd: &Command,
    st: &mut State,
    host: &mut dyn Host,
) -> Result<(), DriveError> {
    use super::trezor::Session;
    let no_session = || DriveError::Failed {
        what: "a trezor session (`trezor start` first)".into(),
        seen: "none".into(),
    };
    let proto_err = |e: String| DriveError::Failed {
        what: "a valid trezor message".into(),
        seen: e,
    };
    match cmd {
        Command::TrezorStart => {
            if d.attachment_mut::<Session>().is_none() {
                let schema = runstate::session_schema(d);
                d.attach(alloc::boxed::Box::new(Session::new(schema)));
            }
            Ok(())
        }
        Command::TrezorPassphrase(p) => {
            let p = st.expand(p);
            d.attachment_mut::<Session>()
                .ok_or_else(no_session)?
                .passphrase = Some(p);
            Ok(())
        }
        Command::TrezorMatrix(mnemonic) => {
            // Answer every WordRequest from the screen until the device
            // says Success (or anything else, which fails the step).
            let mnemonic = st.expand(mnemonic);
            // The screen a typed word was sent from (scrambled words).
            let mut answered: Option<Vec<u8>> = None;
            loop {
                let start = d.now_ns();
                let got = loop {
                    if let Some(m) = d.attachment_mut::<Session>().ok_or_else(no_session)?.take() {
                        break m;
                    }
                    if d.now_ns() - start >= 120_000_000_000 {
                        return Err(DriveError::Timeout {
                            what: "trezor WordRequest or Success".into(),
                            waited_ns: d.now_ns() - start,
                            seen: d.describe(),
                        });
                    }
                    d.run(d.poll_ns)?;
                };
                match got.name.as_str() {
                    "Success" => {
                        st.trezor_last = got.fields;
                        return Ok(());
                    }
                    "WordRequest" => {}
                    other => {
                        return Err(DriveError::Failed {
                            what: "trezor WordRequest or Success".into(),
                            seen: format!(
                                "{other} {}",
                                super::proto::Value::Msg(got.fields).text()
                            ),
                        });
                    }
                }
                // Releases with no matrix recovery ask for the next word
                // before they draw it: wait (a while) for the screen the
                // last word was typed from to go.
                if let Some(prev) = answered.take() {
                    let since = d.now_ns();
                    while d.frame().rgba == prev.as_slice() && d.now_ns() - since < 5_000_000_000 {
                        d.run(d.poll_ns)?;
                    }
                }
                d.settle(300_000_000, 30_000_000_000)?;
                let mut text = read_text(d, None, None)?;
                // Releases with no matrix recovery name the word to type, on
                // the line under "enter the word", one pixel row below it:
                // close enough for an `i`'s dot to join the line above, so
                // that line is read alone.
                if text.contains("on your computer") && text.contains("enter the word") {
                    let r = Rect {
                        x: 0,
                        y: 17,
                        w: 128,
                        h: 12,
                    };
                    let word = read_text(d, Some(r), None)?;
                    text = format!("Please enter the word {word} on your computer");
                }
                if let Some(w) = super::trezor::matrix::typed_word(&text, &mnemonic) {
                    answered = Some(d.frame().rgba.to_vec());
                    host.log(&format!("typed: {text:?} -> {w}"));
                    let s = d.attachment_mut::<Session>().ok_or_else(no_session)?;
                    let f = alloc::vec![("word".into(), super::proto::Value::Str(w))];
                    s.send("WordAck", f).map_err(proto_err)?;
                    if let Some(s) = d.attachment_mut::<Session>() {
                        for l in core::mem::take(&mut s.log) {
                            host.log(&l);
                        }
                    }
                    continue;
                }
                let k = super::trezor::matrix::key(&text, &mnemonic).map_err(|e| {
                    DriveError::Failed {
                        what: "a matrix-recovery screen".into(),
                        seen: e,
                    }
                })?;
                host.log(&format!("matrix: {text:?} -> {k}"));
                let s = d.attachment_mut::<Session>().ok_or_else(no_session)?;
                let f = alloc::vec![("word".into(), super::proto::Value::Str(format!("{k}")))];
                s.send("WordAck", f).map_err(proto_err)?;
                if let Some(s) = d.attachment_mut::<Session>() {
                    for l in core::mem::take(&mut s.log) {
                        host.log(&l);
                    }
                }
            }
        }
        Command::TrezorCipher(mnemonic) | Command::TrezorWords(mnemonic) => {
            // A KeepKey recovery, whichever way the release asks: answer
            // every CharacterRequest through the cipher on the screen (6.3
            // and later), every WordRequest with the word the screen names
            // (5.6.1 to 6.2.2), until the device says Success.
            use super::keepkey::{
                CIPHER_ROWS, CipherAnswer, WORD_PROMPT, cipher_answer, cipher_table, word_asked,
            };
            let mnemonic = st.expand(mnemonic);
            // The prompt the last word was typed from.
            let mut answered: Option<Vec<u8>> = None;
            loop {
                let start = d.now_ns();
                let got = loop {
                    if let Some(m) = d.attachment_mut::<Session>().ok_or_else(no_session)?.take() {
                        break m;
                    }
                    if d.now_ns() - start >= 120_000_000_000 {
                        return Err(DriveError::Timeout {
                            what: "trezor CharacterRequest, WordRequest or Success".into(),
                            waited_ns: d.now_ns() - start,
                            seen: d.describe(),
                        });
                    }
                    d.run(d.poll_ns)?;
                };
                match got.name.as_str() {
                    "Success" => {
                        st.trezor_last = got.fields;
                        return Ok(());
                    }
                    "CharacterRequest" => {}
                    "WordRequest" => {
                        // The device asks for the next word before it
                        // draws it: wait (a while) for the last prompt to go.
                        if let Some(prev) = answered.take() {
                            let since = d.now_ns();
                            while d.frame().rgba == prev.as_slice()
                                && d.now_ns() - since < 5_000_000_000
                            {
                                d.run(d.poll_ns)?;
                            }
                        }
                        d.settle(300_000_000, 30_000_000_000)?;
                        let text = read_text(d, Some(WORD_PROMPT), None)?;
                        let w = word_asked(&text, &mnemonic).map_err(|e| DriveError::Failed {
                            what: "a scrambled-word recovery prompt".into(),
                            seen: e,
                        })?;
                        answered = Some(d.frame().rgba.to_vec());
                        host.log(&format!("words: {text:?} -> {w}"));
                        let s = d.attachment_mut::<Session>().ok_or_else(no_session)?;
                        let f = alloc::vec![("word".into(), super::proto::Value::Str(w))];
                        s.send("WordAck", f).map_err(proto_err)?;
                        if let Some(s) = d.attachment_mut::<Session>() {
                            for l in core::mem::take(&mut s.log) {
                                host.log(&l);
                            }
                        }
                        continue;
                    }
                    other => {
                        return Err(DriveError::Failed {
                            what: "trezor CharacterRequest, WordRequest or Success".into(),
                            seen: format!(
                                "{other} {}",
                                super::proto::Value::Msg(got.fields).text()
                            ),
                        });
                    }
                }
                let pos = |name: &str| {
                    super::proto::get(&got.fields, name)
                        .and_then(super::proto::Value::as_int)
                        .unwrap_or(0) as usize
                };
                let (wp, cp) = (pos("word_pos"), pos("character_pos"));
                let answer = cipher_answer(&mnemonic, wp, cp).map_err(|e| DriveError::Failed {
                    what: "a word of the mnemonic".into(),
                    seen: e,
                })?;
                let f = match answer {
                    CipherAnswer::Letter(c) => {
                        // The cipher is drawn anew for every letter.
                        d.settle(300_000_000, 30_000_000_000)?;
                        let mut rows = [String::new(), String::new(), String::new(), String::new()];
                        for (i, (p, c)) in CIPHER_ROWS.iter().enumerate() {
                            rows[2 * i] = read_text(d, Some(*p), None)?;
                            rows[2 * i + 1] = read_text(d, Some(*c), None)?;
                        }
                        let t = cipher_table([&rows[0], &rows[1], &rows[2], &rows[3]]).map_err(
                            |e| DriveError::Failed {
                                what: "a cipher screen".into(),
                                seen: e,
                            },
                        )?;
                        let k = t.get(&c).copied().unwrap_or(c);
                        host.log(&format!("cipher: word {wp} letter {cp}: {c} -> {k}"));
                        alloc::vec![("character".into(), super::proto::Value::Str(k.to_string()))]
                    }
                    CipherAnswer::Space => {
                        alloc::vec![("character".into(), super::proto::Value::Str(" ".into()))]
                    }
                    CipherAnswer::Done => {
                        alloc::vec![("done".into(), super::proto::Value::Bool(true))]
                    }
                };
                let s = d.attachment_mut::<Session>().ok_or_else(no_session)?;
                s.send("CharacterAck", f).map_err(proto_err)?;
                if let Some(s) = d.attachment_mut::<Session>() {
                    for l in core::mem::take(&mut s.log) {
                        host.log(&l);
                    }
                }
            }
        }
        #[cfg(feature = "btc")]
        Command::TrezorSignTx(args) => {
            use super::btc::{self, Network, tx::funding_tx_to};
            use super::trezor::sign::{PlanInput, PlanOutput, SignPlan, script_types};
            let a: Vec<String> = args.iter().map(|x| st.expand(x)).collect();
            let bad = |m: String| {
                DriveError::Failed {
                what: "trezor sign-tx in PATH ADDRESS AMOUNT ... out ADDRESS AMOUNT ... [change PATH AMOUNT ...]".into(),
                seen: m,
            }
            };
            let amount = |x: &String| {
                x.parse::<u64>()
                    .map_err(|_| bad(format!("{x}: not satoshis")))
            };
            let mut plan = SignPlan::default();
            let mut i = 0;
            while i < a.len() {
                match (a[i].as_str(), a.get(i + 1), a.get(i + 2), a.get(i + 3)) {
                    ("in", Some(p), Some(addr), Some(v)) => {
                        let path = super::proto::path(p).map_err(bad)?;
                        let (spend, _) = script_types(&path).map_err(bad)?;
                        let nonce = plan.inputs.len() as u32;
                        let prev = funding_tx_to(addr, amount(v)?, Network::Main, nonce)
                            .map_err(|e| bad(format!("{e}")))?;
                        plan.inputs.push(PlanInput {
                            path,
                            script_type: spend,
                            prev,
                            prev_index: 0,
                        });
                        i += 4;
                    }
                    ("out", Some(addr), Some(v), _) => {
                        plan.outputs.push(PlanOutput {
                            address: Some(addr.clone()),
                            path: None,
                            amount: amount(v)?,
                            script_type: "PAYTOADDRESS",
                        });
                        i += 3;
                    }
                    ("change", Some(p), Some(v), _) => {
                        let path = super::proto::path(p).map_err(bad)?;
                        let (_, pay) = script_types(&path).map_err(bad)?;
                        plan.outputs.push(PlanOutput {
                            address: None,
                            path: Some(path),
                            amount: amount(v)?,
                            script_type: pay,
                        });
                        i += 3;
                    }
                    _ => return Err(bad(format!("at {:?}", a[i..].join(" ")))),
                }
            }
            if plan.inputs.is_empty() || plan.outputs.is_empty() {
                return Err(bad("no inputs or no outputs".into()));
            }
            for (n, inp) in plan.inputs.iter().enumerate() {
                host.log(&format!(
                    "sign-tx: input {n} spends made-up {}:0",
                    btc::tx::txid_hex(&inp.prev)
                ));
            }
            let start = plan.sign_tx();
            let s = d.attachment_mut::<Session>().ok_or_else(no_session)?;
            s.sign = Some(plan);
            s.send("SignTx", start).map_err(proto_err)
        }
        Command::TrezorUpload(file) => {
            let name = st.expand(file);
            let image = host.load(&name).map_err(|e| DriveError::Failed {
                what: format!("the firmware image {name}"),
                seen: e,
            })?;
            host.log(&format!("trezor upload: {name}, {} bytes", image.len()));
            d.attachment_mut::<Session>()
                .ok_or_else(no_session)?
                .start_upload(image)
                .map_err(proto_err)
        }
        #[cfg(not(feature = "btc"))]
        Command::TrezorSignTx(_) => Err(DriveError::Unsupported(
            "trezor sign-tx: built without the `btc` feature".into(),
        )),
        Command::TrezorAutoAck(on) => {
            d.attachment_mut::<Session>()
                .ok_or_else(no_session)?
                .auto_button_ack = *on;
            Ok(())
        }
        Command::TrezorSend(name, args) if name.starts_with('#') => {
            let s = d.attachment_mut::<Session>().ok_or_else(no_session)?;
            let id: u16 = name[1..]
                .parse()
                .map_err(|_| proto_err(format!("{name}: a wire id after #")))?;
            let payload = match args.as_slice() {
                [] => Vec::new(),
                [h] => match st.expand(h).strip_prefix("hex:") {
                    Some(h) => super::proto::unhex(h)
                        .ok_or_else(|| proto_err(format!("{name}: bad hex")))?,
                    None => return Err(proto_err(format!("{name}: the payload as hex:..."))),
                },
                _ => return Err(proto_err(format!("{name}: at most one hex:... payload"))),
            };
            s.send_raw(id, payload);
            Ok(())
        }
        Command::TrezorSend(name, args) => {
            let s = d.attachment_mut::<Session>().ok_or_else(no_session)?;
            let m = s
                .message(name)
                .ok_or_else(|| proto_err(format!("unknown message {name}")))?;
            let args: Vec<String> = args.iter().map(|a| st.expand(a)).collect();
            let f = super::proto::parse_fields(s.schema(), m, &args).map_err(proto_err)?;
            s.send(name, f).map_err(proto_err)
        }
        Command::TrezorExpect(name, args, t) => {
            let start = d.now_ns();
            let got = loop {
                if let Some(m) = d.attachment_mut::<Session>().ok_or_else(no_session)?.take() {
                    break m;
                }
                if d.now_ns() - start >= *t {
                    return Err(DriveError::Timeout {
                        what: format!("trezor {name}"),
                        waited_ns: d.now_ns() - start,
                        seen: d.describe(),
                    });
                }
                d.run(d.poll_ns)?;
            };
            let shown = super::proto::Value::Msg(got.fields.clone()).text();
            if got.name != *name {
                return Err(DriveError::Failed {
                    what: format!("trezor {name}"),
                    seen: format!("{} {shown}", got.name),
                });
            }
            for a in args {
                let a = st.expand(a);
                let (k, v) = a
                    .split_once('=')
                    .ok_or_else(|| proto_err(format!("{a}: want name=value")))?;
                let ok = super::proto::get(&got.fields, k).is_some_and(|x| x.text() == v);
                if !ok {
                    return Err(DriveError::Failed {
                        what: format!("trezor {name} {k}={v}"),
                        seen: format!("{} {shown}", got.name),
                    });
                }
            }
            st.trezor_last = got.fields;
            Ok(())
        }
        _ => unreachable!(),
    }
}

/// A `camera` step.
fn camera(d: &mut Driver, op: &CameraOp, host: &mut dyn Host) -> Result<(), DriveError> {
    use crate::wallet::{CameraImage, QrDistance};
    let err = |e: &str| DriveError::Unsupported(format!("camera: {e}"));
    let image = match op {
        CameraOp::None => None,
        CameraOp::Noise(seed) => {
            const W: u32 = 64;
            const H: u32 = 48;
            let mut x = *seed;
            let mut pixels = Vec::with_capacity((W * H * 3) as usize);
            while pixels.len() < (W * H * 3) as usize {
                // SplitMix64 (Steele, Lea, Flood, "Fast splittable
                // pseudorandom number generators", OOPSLA 2014).
                x = x.wrapping_add(0x9e37_79b9_7f4a_7c15);
                let mut z = x;
                z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
                z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
                z ^= z >> 31;
                pixels.extend_from_slice(&z.to_le_bytes()[..6]);
            }
            pixels.truncate((W * H * 3) as usize);
            Some(CameraImage {
                width: W,
                height: H,
                pixels,
            })
        }
        // A code of text goes the way every front end's does.
        CameraOp::Qr(text) | CameraOp::QrClose(text) => {
            let distance = if matches!(op, CameraOp::QrClose(_)) {
                QrDistance::Close
            } else {
                QrDistance::Normal
            };
            return d
                .wallet_mut()
                .camera_qr(text.as_bytes(), distance)
                .map_err(DriveError::Wallet);
        }
        CameraOp::Picture(f) => {
            let bytes = host.load(f).map_err(|e| err(&e))?;
            let p = super::png::decode(&bytes).map_err(err)?;
            let rgb = p
                .rgba
                .chunks(4)
                .flat_map(|px| [px[0], px[1], px[2]])
                .collect();
            Some(CameraImage {
                width: p.width,
                height: p.height,
                pixels: rgb,
            })
        }
    };
    d.wallet_mut().camera(image).map_err(DriveError::Wallet)
}

fn card_err(e: impl core::fmt::Display) -> DriveError {
    DriveError::Unsupported(format!("card: {e}"))
}

/// A `card` step on `slot`.
fn card(d: &mut Driver, slot: usize, op: &CardOp, host: &mut dyn Host) -> Result<(), DriveError> {
    match op {
        CardOp::Insert(f) if f != "blank" => {
            let img = host.load(f).map_err(card_err)?;
            d.wallet_mut()
                .insert_card(slot, &img)
                .map_err(DriveError::Wallet)
        }
        CardOp::Eject => d
            .wallet_mut()
            .eject_card(slot)
            .map(drop)
            .map_err(DriveError::Wallet),
        CardOp::Save(f) => {
            let img = d
                .wallet()
                .card(slot)
                .ok_or_else(|| card_err("the slot is empty"))?;
            host.save(f, &img).map_err(card_err)
        }
        _ => card_files(d, slot, op, host),
    }
}

/// The `card` steps that read or write files on the card. The FAT layer
/// ([`crate::fat`]) is behind the `fat` feature (not in the browser build).
#[cfg(not(feature = "fat"))]
fn card_files(_: &mut Driver, _: usize, _: &CardOp, _: &mut dyn Host) -> Result<(), DriveError> {
    Err(card_err(
        "files on a card need the `fat` feature (not in the browser build)",
    ))
}

/// `card put`: take the card out (or a blank one), write `data` onto it
/// as `name`, push it back in.
#[cfg(feature = "fat")]
fn card_put(d: &mut Driver, slot: usize, name: &str, data: &[u8]) -> Result<(), DriveError> {
    use crate::fat;
    let mut img = match d.wallet().card(slot) {
        Some(_) => d
            .wallet_mut()
            .eject_card(slot)
            .map_err(DriveError::Wallet)?,
        None => fat::format(fat::DEFAULT_CARD, "").map_err(card_err)?,
    };
    fat::write(&mut img, name, data).map_err(card_err)?;
    d.wallet_mut()
        .insert_card(slot, &img)
        .map_err(DriveError::Wallet)
}

/// `bitbox backup-read`: (id, words, name) of the one backup on the card.
#[cfg(all(feature = "fat", feature = "btc"))]
fn card_backup_read(d: &Driver) -> Result<(String, String, String), String> {
    use crate::fat;
    let img = d.wallet().card(0).ok_or("the slot is empty")?;
    let dirs: Vec<String> = fat::list(&img, "bitbox02")
        .map_err(|e| format!("{e:?}"))?
        .into_iter()
        .filter(|e| e.dir && !e.name.starts_with('.'))
        .map(|e| e.name)
        .collect();
    let [id] = dirs.as_slice() else {
        return Err(format!("want one backup on the card, found {dirs:?}"));
    };
    let files = fat::list(&img, &format!("bitbox02/{id}")).map_err(|e| format!("{e:?}"))?;
    let mut read = None;
    for f in files.iter().filter(|f| !f.dir && f.name.ends_with(".bin")) {
        let bytes =
            fat::read(&img, &format!("bitbox02/{id}/{}", f.name)).map_err(|e| format!("{e:?}"))?;
        let got = super::bitbox::backup_read(&bytes, id).map_err(|e| format!("{}: {e}", f.name))?;
        if read.as_ref().is_some_and(|r| *r != got) {
            return Err("the copies differ".into());
        }
        read = Some(got);
    }
    let (entropy, name, _) = read.ok_or("no backup file")?;
    let words =
        outscript::bip39::entropy_to_mnemonic(outscript::bip39::Language::English, &entropy)
            .map_err(|e| format!("{e:?}"))?;
    Ok((id.clone(), words.as_str().into(), name))
}

#[cfg(all(not(feature = "fat"), feature = "btc"))]
fn card_backup_read(_: &Driver) -> Result<(String, String, String), String> {
    Err("files on a card need the `fat` feature (not in the browser build)".into())
}

/// Card out (a blank one if the slot is empty), the directories `dirs`
/// made where missing and `files` written, card back in.
#[cfg(all(feature = "fat", feature = "btc"))]
fn card_put_dirs(
    d: &mut Driver,
    dirs: &[&str],
    files: &[(String, Vec<u8>)],
) -> Result<(), DriveError> {
    use crate::fat;
    let mut img = match d.wallet().card(0) {
        Some(_) => d.wallet_mut().eject_card(0).map_err(DriveError::Wallet)?,
        None => fat::format(fat::DEFAULT_CARD, "").map_err(card_err)?,
    };
    for dir in dirs {
        if fat::list(&img, dir).is_err() {
            fat::mkdir(&mut img, dir).map_err(card_err)?;
        }
    }
    for (name, data) in files {
        fat::write(&mut img, name, data).map_err(card_err)?;
    }
    d.wallet_mut()
        .insert_card(0, &img)
        .map_err(DriveError::Wallet)
}

#[cfg(all(not(feature = "fat"), feature = "btc"))]
fn card_put_dirs(_: &mut Driver, _: &[&str], _: &[(String, Vec<u8>)]) -> Result<(), DriveError> {
    Err(card_err(
        "files on a card need the `fat` feature (not in the browser build)",
    ))
}

#[cfg(not(feature = "fat"))]
fn card_put(_: &mut Driver, _: usize, _: &str, _: &[u8]) -> Result<(), DriveError> {
    Err(card_err(
        "files on a card need the `fat` feature (not in the browser build)",
    ))
}

/// The `card` steps that read or write files on the card.
#[cfg(feature = "fat")]
fn card_files(
    d: &mut Driver,
    slot: usize,
    op: &CardOp,
    host: &mut dyn Host,
) -> Result<(), DriveError> {
    use crate::fat;
    let blank = || fat::format(fat::DEFAULT_CARD, "").map_err(card_err);
    match op {
        CardOp::Put(name, f) => {
            let data = host.load(f).map_err(card_err)?;
            card_put(d, slot, name, &data)
        }
        CardOp::Get(pattern, f) => {
            let img = d
                .wallet()
                .card(slot)
                .ok_or_else(|| card_err("the slot is empty"))?;
            let name = fat::find(&img, pattern).map_err(card_err)?;
            let data = fat::read(&img, &name).map_err(card_err)?;
            host.log(&format!("card: {name} ({} bytes) -> {f}", data.len()));
            host.save(f, &data).map_err(card_err)
        }
        CardOp::Expect(pattern, t) => {
            const POLL: u64 = super::ms(500);
            let start = d.now_ns();
            loop {
                let seen = match d.wallet().card(slot) {
                    None => String::from("the slot is empty"),
                    Some(img) => match fat::find(&img, pattern) {
                        Ok(_) => return Ok(()),
                        Err(e) => e.0,
                    },
                };
                let waited = d.now_ns() - start;
                if waited >= *t {
                    return Err(DriveError::Failed {
                        what: format!("card {pattern}"),
                        seen,
                    });
                }
                d.run(POLL.min(*t - waited))?;
            }
        }
        // `insert blank`; the others are handled by `card`.
        _ => {
            let img = blank()?;
            d.wallet_mut()
                .insert_card(slot, &img)
                .map_err(DriveError::Wallet)
        }
    }
}

/// The index of the `end` matching the `repeat` at `start`.
fn block_end(steps: &[Step], start: usize) -> usize {
    let mut depth = 0;
    for (i, st) in steps.iter().enumerate().skip(start) {
        match st.command {
            Command::Repeat(_) => depth += 1,
            Command::End => {
                depth -= 1;
                if depth == 0 {
                    return i;
                }
            }
            _ => {}
        }
    }
    steps.len()
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// Follows a run step by step, as it happens: what a front end shows live
/// (the CLI's step lines, the web UI's step list). Every method has a no-op
/// default; `()` is the observer that watches nothing.
///
/// Screens and host output between steps are not here: a
/// [`super::Watch`] on the driver sees virtual time pass inside a step, and
/// the [`Host`] sees what the scenario asks of the front end.
pub trait Observer {
    /// Step `index` of [`Scenario::steps`] starts, at `at_ns` of virtual time.
    /// Inside a `repeat`, once per pass.
    fn step_started(&mut self, index: usize, step: &Step, at_ns: u64) {
        let _ = (index, step, at_ns);
    }
    /// Step `index` has passed or failed. Called for every pass, also those
    /// [`Outcome::steps`] folds inside a `repeat`.
    fn step_finished(&mut self, index: usize, result: &StepResult) {
        let _ = (index, result);
    }
    /// A variable was set or changed (`capture`, `append`, `env`, the
    /// `BRIDGE` a `bridge` step sets, ...).
    fn variable(&mut self, name: &str, value: &str) {
        let _ = (name, value);
    }
    /// Asked before each step: `true` stops the run there, the step recorded
    /// as failed with [`DriveError::Stopped`].
    fn stop_requested(&mut self) -> bool {
        false
    }
    /// The run resumed from the prefix state kept at the `checkpoint` step
    /// `index` (docs/automation.md, "Prefix states"), at `at_ns` of virtual
    /// time: the steps before it were not run (their results, already
    /// reported through [`Observer::step_finished`], are the ones the run
    /// that kept the state had).
    fn resumed(&mut self, index: usize, step: &Step, at_ns: u64) {
        let _ = (index, step, at_ns);
    }
}

impl Observer for () {}

/// Run a scenario's steps on a driver (the header has been applied by the
/// caller: the wallet built from `model`/`image`, the font set). Stops at the
/// first failure.
pub fn run(s: &Scenario, d: &mut Driver, host: &mut dyn Host) -> Outcome {
    run_observed(s, d, host, &mut ())
}

/// [`run`], telling `obs` about each step as it starts and ends.
pub fn run_observed(
    s: &Scenario,
    d: &mut Driver,
    host: &mut dyn Host,
    obs: &mut dyn Observer,
) -> Outcome {
    let mut out = Outcome::default();
    let mut state = State::new();
    // The step index of each of `out.steps` (a prefix state keeps them).
    let mut indices: Vec<usize> = Vec::new();
    let mut pc = 0;
    let mut vars_seen: Vec<(String, String)> = Vec::new();

    // `state <file>`: start from it.
    let from = match start_state(s, d, host, &mut state) {
        Ok(f) => f,
        Err(e) => {
            out.steps.push(e);
            return finish(out, d);
        }
    };

    // The prefix cache: resume at the last `checkpoint` a state is kept for.
    let keys: Vec<(usize, String)> = if host.prefix_enabled() {
        checkpoint_keys(s, d, from)
    } else {
        Vec::new()
    };
    // Every glyph read from here on is kept, for the states the
    // checkpoints keep (runstate, "Prefix states").
    if !keys.is_empty() {
        d.record_reads(Some(super::GlyphReads::new()));
    }
    for (i, k) in keys.iter().rev() {
        let Some(bytes) = host.prefix_load(k) else {
            continue;
        };
        let p = match runstate::load(d, &mut state, &bytes, Some(i + 1)) {
            Ok(Some(p)) => p,
            Ok(None) => continue,
            Err(e) => {
                host.log(&format!("prefix state {k}: {e}; ignored"));
                continue;
            }
        };
        d.record_reads(Some(p.reads));
        let mut at = 0;
        for (idx, mut r) in p.results {
            // As this scenario spells it (another one may have kept it).
            let Some(st) = s.steps.get(idx) else { break };
            r.line = st.line;
            r.source.clone_from(&st.source);
            obs.step_started(idx, st, at);
            obs.step_finished(idx, &r);
            at = r.at_ns;
            indices.push(idx);
            out.steps.push(r);
        }
        out.log = p.log;
        let st = &s.steps[*i];
        obs.step_started(*i, st, at);
        let r = StepResult {
            line: st.line,
            source: st.source.clone(),
            at_ns: d.now_ns(),
            error: None,
        };
        for (n, v) in &state.vars {
            obs.variable(n, v);
        }
        vars_seen.clone_from(&state.vars);
        obs.step_finished(*i, &r);
        indices.push(*i);
        out.steps.push(r);
        host.log(&format!(
            "{}: resumed from the prefix state at {} ms (the first {} steps not run)",
            st.source,
            d.now_ns() / 1_000_000,
            i + 1
        ));
        obs.resumed(*i, st, d.now_ns());
        pc = i + 1;
        break;
    }

    // `repeat` blocks: (index of the `repeat`, its count, passes left).
    // `$N` is the innermost loop's pass, from 1.
    let mut loops: Vec<(usize, u32, u32)> = Vec::new();
    while pc < s.steps.len() {
        let st = &s.steps[pc];
        obs.step_started(pc, st, d.now_ns());
        if state.external.is_none() && runstate::external(&st.command) {
            state.external = Some(st.source.clone());
        }
        let mut r = if obs.stop_requested() {
            Err(DriveError::Stopped("by the front end".into()))
        } else {
            step(d, &st.command, host, &mut out.log, &mut state)
        };
        if r.is_ok()
            && let Command::Checkpoint(_) = &st.command
            && let Some((_, k)) = keys.iter().find(|(i, _)| *i == pc)
        {
            keep_prefix(s, d, host, &state, &out, &indices, pc, k);
        }
        // What the step said on the wire, before the step is reported done.
        d.flush_wire();
        let mut next = pc + 1;
        match &st.command {
            Command::Repeat(n) => {
                let n = match state.expand(n).parse::<u32>() {
                    Ok(n) => n,
                    Err(_) => {
                        let got = state.expand(n);
                        r = r.and(Err(DriveError::Failed {
                            what: format!("repeat {n}: a count"),
                            seen: format!("{got:?}"),
                        }));
                        0
                    }
                };
                if n == 0 {
                    next = block_end(&s.steps, pc) + 1;
                } else {
                    loops.push((pc, n, n));
                    state.pass = Some(1);
                }
            }
            Command::End => {
                if let Some((start, count, left)) = loops.last_mut() {
                    *left -= 1;
                    if *left > 0 {
                        next = *start + 1;
                        state.pass = Some(*count - *left + 1);
                    } else {
                        loops.pop();
                        restore_pass(&mut state, &loops);
                    }
                }
            }
            Command::BreakIf(c) if r.is_ok() => match check_cond(d, &state, host, c) {
                Ok(true) => {
                    if let Some((start, _, _)) = loops.pop() {
                        next = block_end(&s.steps, start) + 1;
                        restore_pass(&mut state, &loops);
                    }
                }
                Ok(false) => {}
                Err(e) => r = Err(e),
            },
            _ => {}
        }
        let failed = r.is_err();
        let result = StepResult {
            line: st.line,
            source: st.source.clone(),
            at_ns: d.now_ns(),
            error: r.err().map(|e| e.to_string()),
        };
        if state.vars != vars_seen {
            for (n, v) in &state.vars {
                if !vars_seen.iter().any(|(m, w)| m == n && w == v) {
                    obs.variable(n, v);
                }
            }
            vars_seen.clone_from(&state.vars);
        }
        obs.step_finished(pc, &result);
        // Inside loops, a step's pass is recorded once per line, so a report
        // stays readable; failures are always recorded.
        if failed || loops.is_empty() || !out.steps.iter().any(|x| x.line == st.line) {
            indices.push(pc);
            out.steps.push(result);
        }
        if failed {
            break;
        }
        pc = next;
    }
    finish(out, d)
}

/// Load the scenario's `state` header, if it has one, into `d` and `st`:
/// the FNV-1a 128 of the state's bytes (a prefix key folds it in), or the
/// failed step that reports why it could not.
fn start_state(
    s: &Scenario,
    d: &mut Driver,
    host: &mut dyn Host,
    st: &mut State,
) -> Result<Option<u128>, StepResult> {
    let Some(f) = &s.state else {
        return Ok(None);
    };
    let r = host
        .load(f)
        .map_err(DriveError::Host)
        .and_then(|b| runstate::load(d, st, &b, None).map(|_| b));
    match r {
        Ok(b) => {
            host.log(&format!(
                "state {f}: continuing at {} ms",
                d.now_ns() / 1_000_000
            ));
            Ok(Some(crate::wallet::state::fnv128(&b)))
        }
        Err(e) => Err(StepResult {
            line: 0,
            source: format!("state {f}"),
            at_ns: d.now_ns(),
            error: Some(format!("state {f}: {e}")),
        }),
    }
}

/// The prefix cache key of each `checkpoint` of `s`, with its step index,
/// for a run on `d` as it is before its first step.
fn checkpoint_keys(s: &Scenario, d: &Driver, from: Option<u128>) -> Vec<(usize, String)> {
    s.steps
        .iter()
        .enumerate()
        .filter(|(_, st)| matches!(st.command, Command::Checkpoint(_)))
        .filter_map(|(i, _)| runstate::key(s, i, d, from).map(|k| (i, k)))
        .collect()
}

/// The prefix cache keys a run of `s` on `d` would look up, last
/// `checkpoint` first: for a front end that must fetch its kept states
/// before the run starts (the browser's IndexedDB is not synchronous). The
/// scenario's `state` header is loaded into `d` first, as a run does, so
/// `d` is spent: build another driver for the run itself.
pub fn prefix_keys(
    s: &Scenario,
    d: &mut Driver,
    host: &mut dyn Host,
) -> Result<Vec<String>, String> {
    let mut state = State::new();
    let from = start_state(s, d, host, &mut state).map_err(|e| e.error.unwrap_or_default())?;
    Ok(checkpoint_keys(s, d, from)
        .into_iter()
        .rev()
        .map(|(_, k)| k)
        .collect())
}

/// A file a step reads through [`Host::load`] by name ([`reads`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileRead {
    /// The line of the first step that reads it.
    pub line: usize,
    /// The step: `upload` (`trezor upload`), `card` (`card insert`,
    /// `card put`), `camera` (`camera <file.png>`), `ckcc` (`sign-psbt`,
    /// `enroll`, `restore`, `multisig-addr`, `msck`), `btc`
    /// (`btc multisig-address`) or `catcard` (`sign`, `upgrade`).
    pub step: &'static str,
    /// The name the step reads, its `$` variables expanded as the runner
    /// expands them where they are known before the run.
    pub name: String,
    /// Whether `name` is final: false when a variable in it is known only
    /// when the step runs (set by `capture` and the like, or not set by a
    /// constant `env` before the step).
    pub known: bool,
}

/// Whether `s` still names a variable [`State::expand`] would replace.
fn has_variable(s: &str) -> bool {
    s.match_indices('$').any(|(i, _)| {
        s[i + 1..]
            .chars()
            .next()
            .is_some_and(|c| c == '{' || c.is_ascii_alphanumeric() || c == '_')
    })
}

/// The files `s`'s steps read through [`Host::load`] by name, in order,
/// each name once: for a front end with no file system or firmware cache
/// (the browser build), which must gather them before the run starts.
/// Names are expanded as the step expands them when the variables in them
/// are known before the run: set by `env` steps earlier in the file, always
/// to the same value, from constants, and by no other step (`capture`,
/// `nth`, `prefix`, `qrparts`, `char`, `bridge`, `bitbox`).
pub fn reads(s: &Scenario) -> Vec<FileRead> {
    // Variables a step other than a constant `env` sets.
    let mut dynamic: Vec<String> = Vec::new();
    let mut envs: Vec<(&str, &str)> = Vec::new();
    let mut bitbox = false;
    for st in &s.steps {
        match &st.command {
            Command::Env(n, v) => {
                if envs.iter().any(|(m, w)| m == n && w != v) {
                    dynamic.push(n.clone());
                }
                envs.push((n, v));
            }
            Command::Capture { name, .. }
            | Command::Nth(name, ..)
            | Command::Prefix(name, ..)
            | Command::Char(name, ..) => dynamic.push(name.clone()),
            Command::QrParts(name, ..) => {
                dynamic.push(name.clone());
                dynamic.push(format!("{name}_COUNT"));
            }
            Command::Bridge(_) => dynamic.push("BRIDGE".into()),
            Command::Bitbox(_) => bitbox = true,
            _ => {}
        }
    }
    let is_dynamic =
        |n: &str| dynamic.iter().any(|d| d == n) || (bitbox && n.starts_with("BITBOX_"));
    let mut vars = State::new();
    let mut out: Vec<FileRead> = Vec::new();
    for st in &s.steps {
        let (step, file) = match &st.command {
            Command::Env(n, v) => {
                let v = vars.expand(v);
                if is_dynamic(n) || has_variable(&v) {
                    vars.vars.retain(|(m, _)| m != n);
                } else {
                    vars.set(n, v);
                }
                continue;
            }
            Command::TrezorUpload(f) => ("upload", f),
            Command::Card(_, CardOp::Insert(f)) if f != "blank" => ("card", f),
            Command::Card(_, CardOp::Put(_, f)) if !f.starts_with("ckcc:") => ("card", f),
            Command::Camera(CameraOp::Picture(f)) => ("camera", f),
            Command::Ckcc(
                CkccStep::SignPsbt(f, _)
                | CkccStep::Enroll(f)
                | CkccStep::Restore(Some(f), _)
                | CkccStep::MultisigAddr(f, _)
                | CkccStep::Msck(f),
            ) => ("ckcc", f),
            Command::Btc(a) if a.len() == 4 && a[0] == "multisig-address" => ("btc", &a[1]),
            Command::Catcard(
                super::catcard::Step::Sign { file, .. } | super::catcard::Step::Upgrade(file, _),
            ) => ("catcard", file),
            _ => continue,
        };
        let name = vars.expand(file);
        if !out.iter().any(|r| r.name == name) {
            out.push(FileRead {
                line: st.line,
                step,
                known: !has_variable(&name),
                name,
            });
        }
    }
    out
}

/// The name a prefix cache keeps the state of `key` under, for a build of
/// identity `salt` (the CLI: the FNV-1a 128 of its executable; the browser:
/// of its `wltemu.wasm`): the salt's first 16 characters, a dash, and the
/// FNV-1a 128 of `salt/key`. A rebuilt wltemu (whose emulation may differ
/// while its version does not) never finds an older build's states, and a
/// cache can tell its own build's entries from others' by the name alone
/// (pruning).
pub fn prefix_name(salt: &str, key: &str) -> String {
    let short: String = salt.chars().take(16).collect();
    let h = crate::wallet::state::fnv128(format!("{salt}/{key}").as_bytes());
    format!("{short}-{h:032x}")
}

/// The end of a run: the clock and the last screen.
fn finish(mut out: Outcome, d: &Driver) -> Outcome {
    out.virtual_ns = d.now_ns();
    out.final_hash = d.frame_hash();
    out.final_png = d.png();
    // A failure on a screen holding glyphs the font does not know: what
    // every front end says, to teach them from that very screen.
    if !out.passed()
        && let Some(font) = d.font()
    {
        let count = font.unknown_glyphs(&d.bitmap());
        out.unknown_glyphs = (count > 0).then(|| UnknownGlyphs {
            count,
            font: font.name.clone(),
        });
    }
    out
}

/// At `checkpoint` step `pc`: keep the run state under `key` in the front
/// end's prefix cache, or say in the log why not. Never fails the step.
#[allow(clippy::too_many_arguments)]
fn keep_prefix(
    s: &Scenario,
    d: &Driver,
    host: &mut dyn Host,
    st: &State,
    out: &Outcome,
    indices: &[usize],
    pc: usize,
    key: &str,
) {
    let name = &s.steps[pc].source;
    if let Some(why) = &st.external {
        host.log(&format!(
            "{name}: no prefix state kept: `{why}` reached outside the machine"
        ));
        return;
    }
    // The `catcard` host's channel and counters are not in a run state.
    #[cfg(feature = "btc")]
    if st.catcard.in_use() {
        host.log(&format!(
            "{name}: no prefix state kept: a catcard host channel is in use"
        ));
        return;
    }
    let p = runstate::Prefix {
        next: pc + 1,
        results: indices
            .iter()
            .copied()
            .zip(out.steps.iter().cloned())
            .collect(),
        log: out.log.clone(),
        reads: d.glyph_reads().unwrap_or_default(),
    };
    match runstate::save(d, st, Some(&p)).map_err(|e| e.to_string()) {
        Ok(bytes) => match host.prefix_save(key, &bytes) {
            Ok(()) => host.log(&format!(
                "{name}: prefix state kept ({} KiB at {} ms)",
                bytes.len() / 1024,
                d.now_ns() / 1_000_000
            )),
            Err(e) => host.log(&format!("{name}: no prefix state kept: {e}")),
        },
        Err(e) => host.log(&format!("{name}: no prefix state kept: {e}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::drive::tests::{Fake, font};

    #[test]
    fn durations() {
        assert_eq!(parse_duration("30s"), Some(30_000_000_000));
        assert_eq!(parse_duration("500ms"), Some(500_000_000));
        assert_eq!(parse_duration("250"), Some(250_000_000));
        assert_eq!(parse_duration("1.5s"), Some(1_500_000_000));
        assert_eq!(parse_duration("2m"), Some(120_000_000_000));
        assert_eq!(parse_duration("3h"), None);
    }

    #[test]
    fn parses_a_region_colour() {
        let s = parse(
            "model coldcard-mk3\n\
             expect region 1 2 3 4 colour 0a0B0c 5\n\
             wait not region 1 2 3 4 colour ffffff 0 within 1s\n",
        )
        .unwrap();
        let r = Rect {
            x: 1,
            y: 2,
            w: 3,
            h: 4,
        };
        assert_eq!(
            s.steps[0].command,
            Command::Expect(Predicate::RegionColour(r, [10, 11, 12], 5))
        );
        assert!(matches!(
            &s.steps[1].command,
            Command::Wait(Predicate::Not(p), 1_000_000_000)
                if **p == Predicate::RegionColour(r, [255; 3], 0)
        ));
        for bad in ["colour 0a0b0 5", "colour 0a0b0c", "colour 0a0b0c 256"] {
            assert!(
                parse(&format!(
                    "model coldcard-mk3\nexpect region 1 2 3 4 {bad}\n"
                ))
                .is_err()
            );
        }
    }

    #[test]
    fn parses_and_reports_every_bad_line() {
        let s = parse(
            "model coldcard-mk3 # comment\n\
             image fw:3.0.6\n\
             boot until screen ~ \"Choose PIN\" within 30s\n\
             expect not region 0 0 10 10 == 00ff\n\
             expect screen changed within 1s\n\
             expect entropy stm32 delivered >= 32\n\
             usb send 01 02\n\
             power cycle\n",
        )
        .unwrap();
        assert_eq!(s.model.as_deref(), Some("coldcard-mk3"));
        assert_eq!(s.steps.len(), 6);
        assert_eq!(s.steps[5].command, Command::PowerCycle);
        assert_eq!(
            s.steps[0].command,
            Command::Wait(Predicate::Text("Choose PIN".into()), 30_000_000_000)
        );
        assert!(matches!(
            &s.steps[1].command,
            Command::Expect(Predicate::Not(p)) if matches!(**p, Predicate::RegionHash(_, 0xff))
        ));
        assert!(matches!(
            s.steps[2].command,
            Command::Wait(Predicate::Changed, _)
        ));
        assert_eq!(s.steps[4].command, Command::UsbSend(alloc::vec![1, 2]));

        let e = parse("press\nfrobnicate\nwait screen lit\nok 1\nexpect screen ~ \"x").unwrap_err();
        let lines: Vec<usize> = e.iter().map(|e| e.line).collect();
        assert_eq!(lines, [1, 2, 3, 4, 5], "{e:?}");
    }

    #[test]
    fn parses_ckcc_steps() {
        let s = parse(
            "ckcc start\n\
             ckcc start clear\n\
             ckcc send vers\n\
             ckcc send ping hex:0102\n\
             ckcc expect asci text=4.2.0 within 5s\n\
             ckcc xpub m/84h/0h/0h\n\
             ckcc addr m/84h/0h/0h/0/0 p2wpkh\n\
             ckcc msg m/84h/0h/0h/0/0 p2wpkh hello world\n\
             ckcc sign-psbt unsigned.psbt finalize\n\
             ckcc mitm\n\
             capture X ckcc signature:base64\n\
             repeat 2\n\
             break if ckcc received msg\n\
             end\n",
        )
        .unwrap();
        let c = |i: usize| match &s.steps[i].command {
            Command::Ckcc(c) => c.clone(),
            o => panic!("{o:?}"),
        };
        assert_eq!(c(0), CkccStep::Start(Some(1)));
        assert_eq!(c(1), CkccStep::Start(None));
        assert_eq!(c(3), CkccStep::Send("ping".into(), Some("hex:0102".into())));
        assert_eq!(
            c(4),
            CkccStep::Expect(
                "asci".into(),
                alloc::vec!["text=4.2.0".into()],
                5_000_000_000
            )
        );
        assert_eq!(
            c(7),
            CkccStep::Msg(
                "m/84h/0h/0h/0/0".into(),
                "p2wpkh".into(),
                "hello world".into()
            )
        );
        assert_eq!(c(8), CkccStep::SignPsbt("unsigned.psbt".into(), true));
        assert!(matches!(
            &s.steps[12].command,
            Command::BreakIf(Cond::CkccReceived(m)) if m == "msg"
        ));
        assert!(parse("ckcc start v9").is_err());
        assert!(parse("ckcc send toolong").is_err());
        let s = parse(
            "ckcc backup\n\
             ckcc backup-check \"a b c\" contains x y\n\
             ckcc enroll ms.txt\n\
             ckcc msck ms.txt\n\
             ckcc multisig-addr ms.txt 0/0\n\
             ckcc save backup b.7z\n\
             power usb off\n\
             ckcc restore\n\
             ckcc restore b.7z flag 1\n\
             nest-pick fever region 0 0 112 58\n",
        )
        .unwrap();
        let c = |i: usize| match &s.steps[i].command {
            Command::Ckcc(c) => c.clone(),
            o => panic!("{o:?}"),
        };
        assert_eq!(c(0), CkccStep::Backup);
        assert_eq!(
            c(1),
            CkccStep::BackupCheck("a b c".into(), Some("x y".into()))
        );
        assert_eq!(c(2), CkccStep::Enroll("ms.txt".into()));
        assert_eq!(c(3), CkccStep::Msck("ms.txt".into()));
        assert_eq!(c(4), CkccStep::MultisigAddr("ms.txt".into(), "0/0".into()));
        assert_eq!(c(5), CkccStep::Save("backup".into(), "b.7z".into()));
        assert_eq!(s.steps[6].command, Command::ExternalPower(false));
        assert_eq!(c(7), CkccStep::Restore(None, 0));
        assert_eq!(c(8), CkccStep::Restore(Some("b.7z".into()), 1));
        assert!(matches!(
            &s.steps[9].command,
            Command::NestPick(w, d, o, Some(r)) if w == "fever" && d == "8" && o == "ok" && r.h == 58
        ));
        assert!(parse("power usb maybe").is_err());
    }

    #[test]
    fn parses_keytime_settle_and_menu_pick() {
        let s = parse(
            "keytime 100ms 200ms\n\
             keytime 100ms 200ms settle 800ms\n\
             menu-pick \"View Identity\" region 0 0 122 52\n\
             menu-pick Advanced 2 5\n",
        )
        .unwrap();
        assert_eq!(
            s.steps[0].command,
            Command::KeyTime(crate::drive::ms(100), crate::drive::ms(200), 0)
        );
        assert_eq!(
            s.steps[1].command,
            Command::KeyTime(
                crate::drive::ms(100),
                crate::drive::ms(200),
                crate::drive::ms(800)
            )
        );
        assert!(matches!(
            &s.steps[2].command,
            Command::MenuPick(t, d, o, Some(r)) if t == "View Identity" && d == "8" && o == "ok" && r.w == 122
        ));
        assert!(matches!(
            &s.steps[3].command,
            Command::MenuPick(t, d, o, None) if t == "Advanced" && d == "2" && o == "5"
        ));
        assert!(parse("keytime 100ms 200ms wait 800ms").is_err());
        assert_eq!(menu_key("> View  Identity"), "viewidentity");
    }

    #[test]
    fn runs_and_stops_at_the_first_failure() {
        let s = parse(
            "seed 1\n\
             wait screen ~ \"HI\" within 2s\n\
             mark entropy\n\
             press 1\n\
             type 2\n\
             expect screen ~ \"OK\"\n\
             expect entropy STM32L496RGT6 draws >= 100\n\
             png end.png\n\
             show\n\
             expect screen ~ \"nope\"\n\
             press 1\n",
        )
        .unwrap();
        let mut d = Driver::new(Box::new(Fake::new()));
        d.set_font(Some(font()));
        let mut host = MemoryHost::default();
        let o = run(&s, &mut d, &mut host);
        assert!(!o.passed());
        let f = o.failure().unwrap();
        assert_eq!(f.line, 10);
        assert!(f.error.as_ref().unwrap().contains("nope"), "{f:?}");
        assert_eq!(o.steps.len(), 9);
        assert_eq!(host.files[0].0, "end.png");
        assert!(
            host.log.iter().any(|l| l.contains("HI | OK")),
            "{:?}",
            host.log
        );
        assert!(o.virtual_ns >= 500_000_000);
    }

    /// The font is not in a prefix state's key: a font that learned more
    /// glyphs resumes from the state, one that reads a glyph the run read
    /// otherwise does not (and runs the prefix itself), and either way the
    /// run is the one its own font makes.
    #[test]
    fn a_prefix_state_outlives_learned_glyphs_but_not_a_relabel() {
        use crate::drive::glyph::{self, Bitmap};
        let s = parse(
            "wait screen ~ \"H\" within 2s\n\
             capture T screen\n\
             checkpoint p\n\
             press 1\n\
             run 100ms\n\
             fail [$T]\n",
        )
        .unwrap();
        let fake = || {
            let mut f = Fake::new();
            f.saves = true;
            Box::new(f)
        };
        let run_with = |f: crate::drive::glyph::Font, host: &mut MemoryHost| {
            let mut d = Driver::new(fake());
            d.set_font(Some(f));
            let o = run(&s, &mut d, host);
            (
                o.failure().and_then(|f| f.error.clone()).unwrap(),
                o,
                d.now_ns(),
            )
        };
        let resumed = |h: &MemoryHost, from: usize| {
            h.log[from..]
                .iter()
                .any(|l| l.contains("resumed from the prefix"))
        };
        let mut host = MemoryHost {
            prefixes: Some(Vec::new()),
            ..MemoryHost::default()
        };
        let (e, first, t) = run_with(font(), &mut host);
        assert!(e.contains("[HI]"), "{e}");
        assert_eq!(host.prefixes.as_ref().unwrap().len(), 1, "{:?}", host.log);
        // The same font, and one that learned `_` since: resumed, the same run.
        let mut more = font();
        let px = glyph::tests::render(16, 8, &[(1, 1, "_")]);
        more.learn(&Bitmap::from_rgba(16, 8, &px), None, &["_"], false)
            .unwrap();
        assert_ne!(more, font());
        for f in [font(), more] {
            let n = host.log.len();
            let (e2, o, t2) = run_with(f, &mut host);
            assert!(resumed(&host, n), "{:?}", host.log);
            assert_eq!((e2, t2), (e.clone(), t));
            assert_eq!(o.steps.len(), first.steps.len());
            assert_eq!(o.final_hash, first.final_hash);
        }
        // A font that reads the I as a 1: the kept state's capture was made
        // with another reading, so it is refused, and the prefix runs again.
        let mut relabel = font();
        relabel.glyphs.iter_mut().find(|g| g.ch == "I").unwrap().ch = "1".into();
        let n = host.log.len();
        let (e3, _, t3) = run_with(relabel, &mut host);
        assert!(!resumed(&host, n), "{:?}", host.log);
        assert!(
            host.log[n..].iter().any(|l| l.contains("reads 1 of the")),
            "{:?}",
            host.log
        );
        assert!(e3.contains("[H1]"), "{e3}");
        assert_eq!(t3, t);
        // A font of another `space` is another key.
        let mut spaced = font();
        spaced.space += 1;
        let n = host.log.len();
        run_with(spaced, &mut host);
        assert!(!resumed(&host, n));
        assert!(
            !host.log[n..]
                .iter()
                .any(|l| l.contains("prefix state") && l.contains("ignored"))
        );
    }

    #[test]
    fn nth_takes_a_question_mark_but_refuses_an_unknown_glyph() {
        // A title read whole, its `?` a glyph the font knows: word 5.
        let s = parse("nth W \"a b c d e f\" \"Which is word 5?\"\nfail [$W]\n").unwrap();
        let mut d = Driver::new(Box::new(Fake::new()));
        let o = run(&s, &mut d, &mut MemoryHost::default());
        let f = o.failure().unwrap();
        assert!(f.error.as_ref().unwrap().contains("[e]"), "{f:?}");
        // A glyph the font could not read: refused.
        let s = parse("nth W \"a b c\" \"word 2\u{FFFD}\"\n").unwrap();
        let mut d = Driver::new(Box::new(Fake::new()));
        let o = run(&s, &mut d, &mut MemoryHost::default());
        let e = o.failure().unwrap().error.clone().unwrap();
        assert!(e.contains("learn its unknown glyphs"), "{e}");
        // A `?` in a condition's needle matches an unknown glyph too.
        let l = ["Proceed\u{FFFD}".to_string()];
        assert!(crate::drive::text_matches(&l, "Proceed?"));
        assert!(crate::drive::text_matches(&["Proceed?".into()], "Proceed?"));
        assert!(!crate::drive::text_matches(&["Proceed".into()], "Proceed?"));
    }

    #[test]
    fn char_takes_the_nth_letter_with_n_expanded_when_it_runs() {
        let s = parse(
            "env W abandon\n\
             env OUT \"\"\n\
             repeat 3\n\
             \x20 char C $W $N\n\
             \x20 env OUT \"$OUT$C\"\n\
             end\n\
             char D $W 9\n\
             env OUT \"$OUT[$D]\"\n\
             fail $OUT\n",
        )
        .unwrap();
        let mut d = Driver::new(Box::new(Fake::new()));
        let mut host = MemoryHost::default();
        let o = run(&s, &mut d, &mut host);
        let f = o.failure().unwrap();
        assert!(f.error.as_ref().unwrap().contains("aba[]"), "{f:?}");
        assert!(parse("char C abc x\n").is_ok());
        assert!(parse("char C abc\n").is_err());
    }

    #[test]
    fn repeat_takes_its_count_from_a_variable_when_it_starts() {
        // Digit D of 312 gives D passes of the inner loop; $N there is the
        // inner pass, and the outer one again after it.
        let s = parse(
            "env ROLLS 312\n\
             env OUT \"\"\n\
             repeat 3\n\
             \x20 char D $ROLLS $N\n\
             \x20 repeat $D\n\
             \x20   env OUT \"$OUT$N\"\n\
             \x20 end\n\
             \x20 env OUT \"$OUT/$N \"\n\
             end\n\
             env Z 0\n\
             repeat $Z\n\
             \x20 env OUT never\n\
             end\n\
             fail $OUT\n",
        )
        .unwrap();
        let mut d = Driver::new(Box::new(Fake::new()));
        let mut host = MemoryHost::default();
        let o = run(&s, &mut d, &mut host);
        let f = o.failure().unwrap();
        assert!(
            f.error.as_ref().unwrap().contains("123/1 1/2 12/3"),
            "{f:?}"
        );

        let s = parse("env D x\nrepeat $D\nend\n").unwrap();
        let o = run(&s, &mut d, &mut host);
        let f = o.failure().unwrap();
        assert_eq!(f.line, 2);
        assert!(f.error.as_ref().unwrap().contains("a count"), "{f:?}");
        assert!(parse("repeat D\nend\n").is_err());
        assert!(parse("repeat $1\nend\n").is_err());
    }

    /// A wallet with a card slot that "signs" a PSBT: two seconds after a
    /// card with `unsigned.psbt` goes in, `unsigned-signed.psbt` appears on
    /// it, as a Coldcard writes it.
    #[cfg(feature = "fat")]
    #[derive(Debug)]
    struct Signer {
        fake: Fake,
        card: Option<Vec<u8>>,
        since: u64,
    }

    #[cfg(feature = "fat")]
    impl crate::wallet::Wallet for Signer {
        fn model(&self) -> &'static crate::catalog::Model {
            self.fake.model()
        }
        fn run_for(&mut self, ns: u64) -> crate::Result<()> {
            self.since += ns;
            if self.since >= 2_000_000_000
                && let Some(img) = self.card.as_mut()
                && let Ok(tx) = crate::fat::read(img, "unsigned.psbt")
                && crate::fat::read(img, "unsigned-signed.psbt").is_err()
            {
                let mut signed = tx;
                signed.extend_from_slice(b"+sig");
                crate::fat::write(img, "unsigned-signed.psbt", &signed).unwrap();
            }
            self.fake.run_for(ns)
        }
        fn frame(&self) -> crate::wallet::Frame<'_> {
            self.fake.frame()
        }
        fn input(&mut self, ev: crate::wallet::InputEvent) {
            self.fake.input(ev);
        }
        fn entropy(&self) -> Vec<crate::wallet::EntropyCount> {
            self.fake.entropy()
        }
        fn usb_take(&mut self) -> Box<[u8]> {
            Box::new([])
        }
        fn usb_send(&mut self, _: &[u8]) {}
        fn card_slots(&self) -> usize {
            1
        }
        fn insert_card(&mut self, _: usize, image: &[u8]) -> crate::Result<()> {
            self.card = Some(image.to_vec());
            self.since = 0;
            Ok(())
        }
        fn card(&self, _: usize) -> Option<Vec<u8>> {
            self.card.clone()
        }
        fn eject_card(&mut self, _: usize) -> crate::Result<Vec<u8>> {
            self.card.take().ok_or(crate::Error::Unimplemented("empty"))
        }
    }

    #[test]
    fn camera_steps_parse() {
        let s = parse("camera qr abandon  about\ncamera seed.png\ncamera none\n").unwrap();
        assert_eq!(
            s.steps[0].command,
            Command::Camera(CameraOp::Qr("abandon about".into()))
        );
        assert_eq!(
            s.steps[1].command,
            Command::Camera(CameraOp::Picture("seed.png".into()))
        );
        assert_eq!(s.steps[2].command, Command::Camera(CameraOp::None));
        let s = parse("camera noise\ncamera noise 7\n").unwrap();
        assert_eq!(s.steps[0].command, Command::Camera(CameraOp::Noise(0)));
        assert_eq!(s.steps[1].command, Command::Camera(CameraOp::Noise(7)));
        assert!(parse("camera noise x\n").is_err());
        let s = parse("qrparts P bbqr 120 cHNidP8B\n").unwrap();
        assert_eq!(
            s.steps[0].command,
            Command::QrParts("P".into(), "bbqr".into(), 120, "cHNidP8B".into())
        );
        assert!(parse("qrparts P pmofn 120 x\n").is_err());
        assert!(parse("camera\n").is_err());
        assert!(parse("camera qr\n").is_err());
    }

    #[test]
    fn a_card_step_names_its_slot() {
        let s = parse("card slot 1 insert blank\ncard slot 1 eject\ncard eject\n").unwrap();
        assert_eq!(
            s.steps[0].command,
            Command::Card(1, CardOp::Insert("blank".into()))
        );
        assert_eq!(s.steps[1].command, Command::Card(1, CardOp::Eject));
        assert_eq!(s.steps[2].command, Command::Card(0, CardOp::Eject));
        assert!(parse("card slot b eject\n").is_err());
    }

    #[cfg(feature = "fat")]
    #[test]
    fn card_steps_put_a_psbt_on_and_take_the_signed_one_off() {
        let s = parse(
            "card put unsigned.psbt tx.psbt\n\
             card expect *-signed.psbt within 5s\n\
             card get *-signed.psbt out.psbt\n\
             card save card.img\n\
             card eject\n\
             card get *-signed.psbt again.psbt\n",
        )
        .unwrap();
        assert_eq!(
            s.steps[0].command,
            Command::Card(0, CardOp::Put("unsigned.psbt".into(), "tx.psbt".into()))
        );
        assert_eq!(
            s.steps[1].command,
            Command::Card(0, CardOp::Expect("*-signed.psbt".into(), 5_000_000_000))
        );
        let mut d = Driver::new(Box::new(Signer {
            fake: Fake::new(),
            card: None,
            since: 0,
        }));
        let mut host = MemoryHost {
            inputs: alloc::vec![("tx.psbt".into(), b"psbt-bytes".to_vec())],
            ..MemoryHost::default()
        };
        let o = run(&s, &mut d, &mut host);
        // The last step fails: the card is out.
        assert_eq!(o.failure().map(|f| f.line), Some(6), "{:?}", o.steps);
        assert!(o.steps[1].at_ns >= 2_000_000_000, "{:?}", o.steps);
        assert_eq!(
            host.files[0],
            ("out.psbt".into(), b"psbt-bytes+sig".to_vec())
        );
        assert_eq!(host.files[1].0, "card.img");
        assert_eq!(host.files[1].1.len(), crate::fat::DEFAULT_CARD);
        assert!(parse("card frob\n").is_err());
        assert!(parse("card insert\n").is_err());
    }
}
