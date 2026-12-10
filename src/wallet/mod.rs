//! The boards, and the one interface every front end drives them through.
//!
//! The CLI, the local WebSocket server, the browser build and the automation
//! driver all hold a `Box<dyn Wallet>` and nothing more specific. That is what
//! keeps the three goals (docs/PLAN.md) one code path: whatever a test script
//! can do, a person in the web UI can do, and the other way round.
//!
//! **Time is virtual.** [`Wallet::run_for`] advances the machine by an amount
//! of guest time; the caller decides how that maps to the wall clock (real
//! time in the UI, as fast as possible in a test). Inputs are stamped with the
//! virtual instant they take effect, through rsemu's record/replay seam, so a
//! session replays identically on every host.

use alloc::boxed::Box;

use crate::catalog::{self, Model};
use crate::firmware::{self, Image};
use crate::{Error, Result};

#[cfg(feature = "bitbox")]
pub mod bitbox;
#[cfg(feature = "coldcard")]
pub mod coldcard;
#[cfg(feature = "keepkey")]
pub mod keepkey;
#[cfg(feature = "krux")]
pub mod krux;
#[cfg(feature = "ledger")]
pub mod ledger;
#[cfg(feature = "onekey")]
pub mod onekey;
#[cfg(feature = "passport")]
pub mod passport;
#[cfg(feature = "specter")]
pub mod specter;
#[cfg(any(feature = "bitbox", feature = "specter"))]
#[allow(dead_code)] // each board uses part of it
pub(crate) mod specter_board;
pub mod state;
#[cfg(feature = "trezor")]
pub mod trezor;
#[cfg(any(
    feature = "coldcard",
    feature = "trezor",
    feature = "specter",
    feature = "bitbox",
    feature = "keepkey",
    feature = "onekey",
    feature = "ledger"
))]
pub(crate) mod usb;

/// The capacity of the microSD card in every board's socket (the Coldcard
/// boards, Specter DIY, BitBox02, Passport): 32 MiB.
#[cfg(any(
    feature = "coldcard",
    feature = "specter",
    feature = "bitbox",
    feature = "passport"
))]
pub(crate) const CARD_BYTES: usize = 32 << 20;

/// The card [`Wallet::insert_card`] pushes into a socket: [`CARD_BYTES`]
/// long, `image` at its start and the rest erased (zero). rsemu's socket
/// door (0.0.29 on) takes a card as large as the medium it is given, so the
/// fixed capacity is ours to keep; an image larger than the card is refused.
#[cfg(any(
    feature = "coldcard",
    feature = "specter",
    feature = "bitbox",
    feature = "passport"
))]
pub(crate) fn card_medium(image: &[u8]) -> Result<alloc::sync::Arc<rsemu::core::space::RamStore>> {
    if image.len() > CARD_BYTES {
        return Err(Error::BadImage(
            "the card image is larger than the socket's 32 MiB card",
        ));
    }
    let store = rsemu::core::space::RamStore::try_new(CARD_BYTES as u64)
        .map_err(|e| Error::Emulator(alloc::format!("{e}")))?;
    if !image.is_empty() {
        store
            .write_at(0, image)
            .map_err(|e| Error::Emulator(alloc::format!("card image: {e}")))?;
    }
    Ok(alloc::sync::Arc::new(store))
}

/// Non-character keys for [`InputEvent::Key`], above the Unicode range so
/// they can never collide with a character. Printable keys send their
/// Unicode scalar (lowercase letters, digits, punctuation as engraved; the
/// board applies its own Shift/Sym logic, so the firmware sees the key, not
/// the character). The names follow the Coldcard Q's key caps.
pub mod keys {
    /// First code of the non-character range.
    pub const BASE: u32 = 0x11_0000;
    /// Up arrow.
    pub const UP: u32 = BASE + 1;
    /// Down arrow.
    pub const DOWN: u32 = BASE + 2;
    /// Left arrow.
    pub const LEFT: u32 = BASE + 3;
    /// Right arrow.
    pub const RIGHT: u32 = BASE + 4;
    /// ENTER (the Q's confirm key).
    pub const ENTER: u32 = BASE + 5;
    /// CANCEL.
    pub const CANCEL: u32 = BASE + 6;
    /// Backspace (the erase key, bottom right).
    pub const BACKSPACE: u32 = BASE + 7;
    /// Tab (the arrow-to-bar key).
    pub const TAB: u32 = BASE + 8;
    /// SHIFT / CAPS.
    pub const SHIFT: u32 = BASE + 9;
    /// SYM.
    pub const SYM: u32 = BASE + 10;
    /// Power.
    pub const POWER: u32 = BASE + 11;
    /// QR (scan).
    pub const QR: u32 = BASE + 12;
    /// NFC.
    pub const NFC: u32 = BASE + 13;
    /// The light key (torch).
    pub const LAMP: u32 = BASE + 14;
    /// Space bar.
    pub const SPACE: u32 = 0x20;
}

/// One thing the user does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputEvent {
    /// A push button or keypad key, by its index in the model's
    /// [`catalog::Input`] list.
    Button {
        /// Index of the key in the model's label list.
        index: u8,
        /// Pressed (`true`) or released.
        down: bool,
    },
    /// A key on a keyboard (Coldcard Q1), as a Unicode scalar or one of the
    /// `KEY_*` codes above `0x11_0000`.
    Key {
        /// Unicode scalar or a [`keys`] code.
        code: u32,
        /// Pressed (`true`) or released.
        down: bool,
    },
    /// A touch panel contact, in display pixels.
    Touch {
        /// X in display pixels.
        x: u16,
        /// Y in display pixels.
        y: u16,
        /// Finger down (`true`) or lifted.
        down: bool,
    },
}

/// The screen as the panel currently shows it.
#[derive(Debug, Clone, Copy)]
pub struct Frame<'a> {
    /// Width in pixels.
    pub width: u16,
    /// Height in pixels.
    pub height: u16,
    /// RGBA8888, row-major, `width * height * 4` bytes: already converted
    /// from the panel's own format, so every front end blits it as is.
    pub rgba: &'a [u8],
    /// Increments whenever the content changes; a front end redraws on change.
    pub generation: u64,
}

/// A picture in front of a wallet's camera (the QR-airgapped wallets read
/// PSBTs and seeds through one). Row-major, top row first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CameraImage {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// `width * height` grey levels, or `width * height * 3` RGB bytes.
    pub pixels: alloc::vec::Vec<u8>,
}

impl CameraImage {
    /// A grey picture; `None` if `pixels` is not `width * height` long.
    pub fn grey(width: u32, height: u32, pixels: alloc::vec::Vec<u8>) -> Option<CameraImage> {
        (pixels.len() == width as usize * height as usize).then_some(CameraImage {
            width,
            height,
            pixels,
        })
    }

    /// A grey (`width * height` bytes) or RGB (`* 3`) picture; `None` if
    /// `pixels` is neither, or the picture is empty.
    pub fn from_pixels(
        width: u32,
        height: u32,
        pixels: alloc::vec::Vec<u8>,
    ) -> Option<CameraImage> {
        let n = width as usize * height as usize;
        (n > 0 && (pixels.len() == n || pixels.len() == n * 3)).then_some(CameraImage {
            width,
            height,
            pixels,
        })
    }

    /// A QR code of `data` (level M; alphanumeric mode when every character
    /// allows it, as a phone's QR library encodes BBQr or an upper-case UR,
    /// byte mode otherwise), black on white, centred in
    /// a 640 × 480 picture, the VGA frame the wallets' sensors deliver.
    /// `None` when it is too long for a QR code. What a scenario's `camera
    /// qr`, the web UI and the server's `camera` call show.
    pub fn qr(data: &[u8]) -> Option<CameraImage> {
        const W: u32 = 640;
        const H: u32 = 480;
        let s = crate::drive::qr::encode_auto(data, crate::drive::qr::Ecc::M)?;
        Some(CameraImage {
            width: W,
            height: H,
            pixels: crate::drive::qr::render(&s, W, H),
        })
    }

    /// The same code held close to the lens: the code and its four-module
    /// quiet zone fill the picture's height, four pixels a module, in a
    /// 4:3 picture (the sensors scale a scene to their field of view, so
    /// it fills the field's height). As a person holds a dense code up to
    /// fill the viewfinder; a scenario's `camera qr-close`.
    pub fn qr_close(data: &[u8]) -> Option<CameraImage> {
        let s = crate::drive::qr::encode_auto(data, crate::drive::qr::Ecc::M)?;
        let h = (s.size as u32 + 8) * 4;
        let w = h * 4 / 3;
        Some(CameraImage {
            width: w,
            height: h,
            pixels: crate::drive::qr::render(&s, w, h),
        })
    }

    /// A QR code of `data` held at `distance`: [`CameraImage::qr`] or
    /// [`CameraImage::qr_close`].
    pub fn qr_at(data: &[u8], distance: QrDistance) -> Option<CameraImage> {
        match distance {
            QrDistance::Normal => CameraImage::qr(data),
            QrDistance::Close => CameraImage::qr_close(data),
        }
    }

    /// rsemu's form of it, for a board's camera scene.
    #[cfg(any(feature = "krux", feature = "passport"))]
    pub(crate) fn into_rsemu(self) -> rsemu::dev::camera::Image {
        let n = self.width as usize * self.height as usize;
        let img = if self.pixels.len() == n * 3 {
            rsemu::dev::camera::Image::rgb888(self.width, self.height, self.pixels)
        } else {
            rsemu::dev::camera::Image::gray8(self.width, self.height, self.pixels)
        };
        // The sizes were checked where the picture was made.
        img.unwrap_or_else(|_| rsemu::dev::camera::Image::gray8(1, 1, alloc::vec![0]).expect("1x1"))
    }
}

/// How far from the lens a QR code is held ([`Wallet::camera_qr`]): the
/// one option every front end offers with a code of text (a scenario's
/// `camera qr` / `camera qr-close`, the web UI's distance choice, the
/// server's `camera {qr, distance}`, wasm's `wltemu_camera_qr_at`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum QrDistance {
    /// At reading distance: the code centred in a 640 x 480 picture with
    /// room around it ([`CameraImage::qr`]).
    #[default]
    Normal,
    /// Held close, as a person holds a dense code up to fill the
    /// viewfinder: the code and its quiet zone fill the picture's height,
    /// four pixels a module ([`CameraImage::qr_close`]).
    Close,
}

impl QrDistance {
    /// Its name on the wire and in the UI: `normal` or `close`.
    pub fn name(self) -> &'static str {
        match self {
            QrDistance::Normal => "normal",
            QrDistance::Close => "close",
        }
    }

    /// The distance [`QrDistance::name`] names.
    pub fn from_name(name: &str) -> Option<QrDistance> {
        match name {
            "normal" => Some(QrDistance::Normal),
            "close" => Some(QrDistance::Close),
            _ => None,
        }
    }
}

/// How much one TRNG has been drawn on since the machine was built. Counters
/// only go up; a front end diffs two readings to see activity.
///
/// The two counts are kept apart because they answer different questions in
/// an evaluation. `delivered` is randomness that crossed a bus to the firmware
/// (an RNG data-register read, an SE's Random/Read RNG response), which the
/// firmware can then use, or waste, or ignore. `internal` is randomness a chip
/// used for itself (an SE generating a key or a signing nonce), which the
/// firmware never sees but did cause.
///
/// The counters are observation only: not guest-visible, not in snapshots,
/// not in the state hash (they come from rsemu's exported device cells).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct EntropyCount {
    /// Accesses that drew on the generator (reads, commands).
    pub draws: u64,
    /// Random bytes handed to the firmware.
    pub delivered: u64,
    /// Random bytes the chip consumed internally.
    pub internal: u64,
}

/// How a key is pressed ([`Wallet::key_timing`]), in ns of virtual time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeyTiming {
    /// How long the key is held down.
    pub down_ns: u64,
    /// The pause after it is let up.
    pub gap_ns: u64,
    /// Then, when not zero: wait until the screen has stayed unchanged
    /// this long (at most 5 s), as a person waits to see the key taken
    /// before pressing the next, for a board whose firmware drops keys
    /// pressed while it is still busy with the last one.
    pub settle_ns: u64,
}

impl KeyTiming {
    /// 80 ms down, 120 ms apart, no waiting for the screen.
    pub const DEFAULT: KeyTiming = KeyTiming {
        down_ns: 80_000_000,
        gap_ns: 120_000_000,
        settle_ns: 0,
    };
}

/// A running wallet.
pub trait Wallet: Send + core::fmt::Debug {
    /// What is being emulated.
    fn model(&self) -> &'static Model;
    /// Advance by `ns` nanoseconds of virtual time.
    fn run_for(&mut self, ns: u64) -> Result<()>;
    /// The current picture.
    fn frame(&self) -> Frame<'_>;
    /// Queue an input at the current virtual instant.
    fn input(&mut self, ev: InputEvent);
    /// A one-line state summary for bring-up and bug reports (PC, faults...).
    fn diag(&self) -> alloc::string::String {
        alloc::string::String::new()
    }
    /// One counter per [`Model::entropy_sources`] entry, in that order.
    fn entropy(&self) -> alloc::vec::Vec<EntropyCount>;
    /// How a person presses this board's keys when nothing says otherwise
    /// (the automation driver's `press`; a scenario's `keytime` overrides
    /// it): [`KeyTiming::DEFAULT`] unless the board's own key handling needs
    /// more.
    fn key_timing(&self) -> KeyTiming {
        KeyTiming::DEFAULT
    }
    /// Bytes the device sent over USB since the last call (HID/CDC payloads,
    /// framed per the vendor's transport), for the automation driver.
    fn usb_take(&mut self) -> Box<[u8]>;
    /// Send bytes to the device over USB.
    fn usb_send(&mut self, data: &[u8]);
    /// Whether the host side has the device enumerated and configured, so a
    /// vendor tool would see it plugged in (the USB bridges answer their
    /// "is a device there?" probes with it). Boards without a USB host model
    /// say yes.
    fn usb_ready(&self) -> bool {
        true
    }
    /// The configuration descriptor set the host read when it enumerated
    /// the device (USB 2.0 §9.4.3: the configuration, interface, class and
    /// endpoint descriptors in order); empty before that, or on a board
    /// whose host does not keep it.
    fn usb_configuration(&self) -> alloc::vec::Vec<u8> {
        alloc::vec::Vec::new()
    }
    /// Move [`Wallet::usb_send`]/[`Wallet::usb_take`] packets on the
    /// endpoints of interface `n` (`bInterfaceNumber`) of the configuration
    /// the host enumerated, instead of those the board chose (a composite
    /// device's second function: the BitBox02's U2F interface). Holds until
    /// the device is enumerated again. Boards whose host cannot say no.
    fn usb_select_interface(&mut self, n: u8) -> crate::Result<()> {
        let _ = n;
        Err(crate::Error::Unimplemented(
            "this board's USB host moves packets on one interface",
        ))
    }
    /// How many removable-media slots the board models (a microSD socket
    /// is one). Slots are numbered from 0 in the order the model's
    /// documentation lists them.
    ///
    /// **Removable media.** A card is a whole image, as `dd` would read it
    /// off a real one: [`crate::fat`] puts files on an image and takes them
    /// off. [`Wallet::insert_card`] is a hot plug at the current virtual
    /// instant: the card comes up in its power-on state and the board's
    /// card-detect switch, where it has one, says so, so the firmware sees
    /// what it sees when a person pushes a card in. A card stays in its
    /// slot across [`Wallet::power_cycle`]. A board's socket holds a card of
    /// a fixed capacity, and a smaller image fills it from the start, the
    /// rest reading as erased (zero).
    fn card_slots(&self) -> usize {
        0
    }
    /// Put a card holding `image` into `slot`, replacing what is there.
    fn insert_card(&mut self, slot: usize, image: &[u8]) -> Result<()> {
        let _ = (slot, image);
        Err(Error::Unimplemented("removable media on this board"))
    }
    /// The bytes of the card in `slot` as they stand now (the whole card,
    /// so at least as long as the image that went in), or `None` when the
    /// slot is empty or does not exist.
    fn card(&self, slot: usize) -> Option<alloc::vec::Vec<u8>> {
        let _ = slot;
        None
    }
    /// Take the card out of `slot` and return its bytes. The firmware sees
    /// the socket go empty.
    fn eject_card(&mut self, slot: usize) -> Result<alloc::vec::Vec<u8>> {
        let _ = slot;
        Err(Error::Unimplemented("removable media on this board"))
    }
    /// Put `image` in front of the camera (`None`: nothing, the lens sees
    /// black). A picture stays until the next one, like a QR code held in
    /// front of the device.
    fn camera(&mut self, image: Option<CameraImage>) -> Result<()> {
        let _ = image;
        Err(Error::Unimplemented("a camera on this board"))
    }
    /// Hold a QR code of `text` in front of the camera at `distance`
    /// ([`CameraImage::qr_at`], then [`Wallet::camera`]): the one way every
    /// front end shows a code of text (scenario, web UI, server, wasm).
    fn camera_qr(&mut self, text: &[u8], distance: QrDistance) -> Result<()> {
        let image =
            CameraImage::qr_at(text, distance).ok_or(Error::BadImage("too long for a QR code"))?;
        self.camera(Some(image))
    }
    /// Unplug and replug: a power-on reset that keeps what is non-volatile
    /// (flash, secure-element EEPROM) and loses the rest. A Coldcard asks for
    /// it after provisioning its secure elements ("Replug").
    fn power_cycle(&mut self) -> Result<()> {
        Err(Error::Unimplemented("power cycle on this board"))
    }
    /// Plug (`true`) or pull (`false`) external power on a board that can
    /// run from a battery: the USB cable's power, as the board's power path
    /// reports it to the MCU (the Coldcard Q's NOT_BATTERY). The USB data
    /// link is not affected. Boards start plugged in.
    fn external_power(&mut self, on: bool) -> Result<()> {
        let _ = on;
        Err(Error::Unimplemented("a battery on this board"))
    }
    /// Hold a code up to the board's QR scanner: `code` is what the scanner
    /// decodes from it, verbatim (no camera image is modelled). Codes shown
    /// faster than the firmware reads them queue, so the frames of an
    /// animated QR can be shown one after another.
    fn show_code(&mut self, code: &[u8]) -> Result<()> {
        let _ = code;
        Err(Error::Unimplemented("a QR scanner on this board"))
    }
    /// A phone tapping the device's NFC antenna, as an NFC-reading app does
    /// it: the field comes up, the reader finds the tag (ISO/IEC 15693
    /// Inventory), reads the start of its user memory (the NDEF message a
    /// wallet shares there), and the field goes away, all at the current
    /// virtual instant. Returns the bytes read (empty when the tag did not
    /// answer: its RF side switched off, or nothing in the field).
    fn nfc_tap(&mut self) -> Result<alloc::vec::Vec<u8>> {
        Err(Error::Unimplemented("NFC on this board"))
    }
    /// What a save state of this wallet belongs to: its model and the image
    /// it was built from ([`state::Identity`]). A wallet from [`open`] and
    /// its siblings knows its image; a board built directly does not, and
    /// says so with an empty image identity.
    fn identity(&self) -> state::Identity {
        state::Identity {
            model: self.model().id.into(),
            image: alloc::string::String::new(),
        }
    }
    /// **Save states, board level**: the board's whole state as bytes, the
    /// rsemu machine snapshot and what the board keeps beside the machine
    /// (its USB host, a secure-element tap, its bookkeeping). Front ends use
    /// [`Wallet::save_state`], which wraps this in a checked state file.
    ///
    /// The state is taken between two [`Wallet::run_for`] calls and does
    /// not change the wallet: running on from here, or from a wallet that
    /// loaded these bytes, gives the same machine, bit for bit. A board
    /// that cannot save yet answers [`Error::Unimplemented`] naming what is
    /// missing; one that cannot save *at this instant* (a USB control
    /// transfer under way) answers [`Error::State`] saying so.
    fn save_board(&self) -> Result<alloc::vec::Vec<u8>> {
        Err(Error::Unimplemented("save states on this board"))
    }
    /// Load what [`Wallet::save_board`] wrote, replacing the whole state.
    fn load_board(&mut self, bytes: &[u8]) -> Result<()> {
        let _ = bytes;
        Err(Error::Unimplemented("save states on this board"))
    }
    /// A save state (a `.wltstate` file, [`state`]): the board's state with
    /// the model, the image identity and the wltemu and rsemu versions, so
    /// [`Wallet::load_state`] refuses it anywhere it does not belong.
    fn save_state(&self) -> Result<alloc::vec::Vec<u8>> {
        state::save(self, &[])
    }
    /// Continue from a save state: the screen, the firmware's RAM, every
    /// peripheral, the virtual clock. A state of another model, image or
    /// version is refused with [`Error::State`] and the wallet is left as
    /// it was.
    fn load_state(&mut self, bytes: &[u8]) -> Result<()> {
        state::load(self, bytes).map(|_| ())
    }
}

/// A wallet as [`open_opts`] returns it: the board, and the identity of the
/// image it was built from, for its save states ([`Wallet::identity`]).
///
/// Every other call is the board's own. `missing_trait_methods` keeps it so:
/// a method added to [`Wallet`] must be passed through here too, or clippy
/// fails, rather than this wrapper silently answering with the default.
struct Opened {
    board: Box<dyn Wallet>,
    identity: state::Identity,
}

impl core::fmt::Debug for Opened {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        self.board.fmt(f)
    }
}

#[warn(clippy::missing_trait_methods)]
impl Wallet for Opened {
    fn model(&self) -> &'static Model {
        self.board.model()
    }
    fn camera(&mut self, image: Option<CameraImage>) -> Result<()> {
        self.board.camera(image)
    }
    fn camera_qr(&mut self, text: &[u8], distance: QrDistance) -> Result<()> {
        self.board.camera_qr(text, distance)
    }
    fn run_for(&mut self, ns: u64) -> Result<()> {
        self.board.run_for(ns)
    }
    fn key_timing(&self) -> KeyTiming {
        self.board.key_timing()
    }
    fn frame(&self) -> Frame<'_> {
        self.board.frame()
    }
    fn input(&mut self, ev: InputEvent) {
        self.board.input(ev);
    }
    fn diag(&self) -> alloc::string::String {
        self.board.diag()
    }
    fn entropy(&self) -> alloc::vec::Vec<EntropyCount> {
        self.board.entropy()
    }
    fn usb_take(&mut self) -> Box<[u8]> {
        self.board.usb_take()
    }
    fn usb_send(&mut self, data: &[u8]) {
        self.board.usb_send(data);
    }
    fn usb_ready(&self) -> bool {
        self.board.usb_ready()
    }
    fn usb_configuration(&self) -> alloc::vec::Vec<u8> {
        self.board.usb_configuration()
    }
    fn usb_select_interface(&mut self, n: u8) -> Result<()> {
        self.board.usb_select_interface(n)
    }
    fn card_slots(&self) -> usize {
        self.board.card_slots()
    }
    fn insert_card(&mut self, slot: usize, image: &[u8]) -> Result<()> {
        self.board.insert_card(slot, image)
    }
    fn card(&self, slot: usize) -> Option<alloc::vec::Vec<u8>> {
        self.board.card(slot)
    }
    fn eject_card(&mut self, slot: usize) -> Result<alloc::vec::Vec<u8>> {
        self.board.eject_card(slot)
    }
    fn power_cycle(&mut self) -> Result<()> {
        self.board.power_cycle()
    }
    fn external_power(&mut self, on: bool) -> Result<()> {
        self.board.external_power(on)
    }
    fn show_code(&mut self, code: &[u8]) -> Result<()> {
        self.board.show_code(code)
    }
    fn nfc_tap(&mut self) -> Result<alloc::vec::Vec<u8>> {
        self.board.nfc_tap()
    }
    fn identity(&self) -> state::Identity {
        self.identity.clone()
    }
    fn save_board(&self) -> Result<alloc::vec::Vec<u8>> {
        self.board.save_board()
    }
    fn load_board(&mut self, bytes: &[u8]) -> Result<()> {
        self.board.load_board(bytes)
    }
    // Not the board's: the file carries *this* identity.
    fn save_state(&self) -> Result<alloc::vec::Vec<u8>> {
        state::save(self, &[])
    }
    fn load_state(&mut self, bytes: &[u8]) -> Result<()> {
        state::load(self, bytes).map(|_| ())
    }
}

/// Build a wallet of model `id` and program `image` into it.
pub fn open(id: &str, image: &[u8]) -> Result<Box<dyn Wallet>> {
    open_with(id, image, None)
}

/// [`open`], with the boot code to put in front of `image` when the update
/// image does not carry it: a bootloader file, or another published image
/// that carries one (Trezor, docs/wallets/trezor.md). `None` lets the board
/// choose (the image's own, or a documented fallback); an empty slice asks
/// for no bootloader at all, where the board has a direct-boot mode.
pub fn open_with(id: &str, image: &[u8], boot: Option<&[u8]>) -> Result<Box<dyn Wallet>> {
    open_opts(
        id,
        image,
        OpenOptions {
            boot,
            ..OpenOptions::default()
        },
    )
}

/// How to build a wallet, beyond its model and image.
#[derive(Debug, Clone, Copy, Default)]
pub struct OpenOptions<'a> {
    /// Boot code, as in [`open_with`].
    pub boot: Option<&'a [u8]>,
    /// The machine seed: the initial state every on-board generator (the
    /// MCU's TRNG, the chip UID) derives its numbers from, rsemu's `seed`
    /// machine parameter. `None` keeps the board's default. Boards that do
    /// not take one yet refuse it with [`Error::Unimplemented`].
    pub seed: Option<u64>,
    /// Files the device carries beside its firmware, as its factory leaves
    /// them: the OneKey Touch's resource package (`res-<version>.zip`, the
    /// fonts and pictures on its eMMC; docs/wallets/onekey.md). `None`: the
    /// board's storage holds none. Boards with no such storage refuse it
    /// with [`Error::Unimplemented`].
    pub resources: Option<&'a [u8]>,
    /// Which engine the board's Cortex-M3/M4/M7 cores execute on
    /// ([`Engine`]). A speed knob: the run is the same either way.
    pub engine: Engine,
}

/// How a board's ARMv7-M cores (Cortex-M3, M4, M7) execute guest code.
///
/// rsemu holds its translated engine to the interpreter's state hash
/// (registers, memory, cycle counts, SysTick, where every exception is taken,
/// where each scheduler round ends), so the choice changes the wall time a
/// run takes and nothing a scenario, a recording or a save state can see:
/// a session recorded on one replays on the other, and a state saved on one
/// loads on the other.
///
/// Cores of other architectures on the same board (the Coldcard Q's
/// Cortex-M0+ GPU co-processor) stay on the interpreter; a model with no
/// ARMv7-M core at all (Trezor Safe 3/5/7's Cortex-M33, the Ledger Nano S,
/// Krux's K210) refuses [`Engine::Jit`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Engine {
    /// rsemu's interpreter: every build, every host, the browser.
    #[default]
    Interp,
    /// rsemu's lifter and host code generator (its `engine = "jit-host"`).
    /// Needs the `jit` feature. On a host rsemu has no code generator for
    /// (anything but x86-64 Linux and aarch64 Linux or macOS) rsemu runs the
    /// interpreter in its place, which is faster there ([`Engine::native`]
    /// says which).
    Jit,
}

impl Engine {
    /// The engine's name: `interp`, `jit`.
    pub fn name(self) -> &'static str {
        match self {
            Engine::Interp => "interp",
            Engine::Jit => "jit",
        }
    }

    /// The engine named `name` ([`Engine::name`]).
    pub fn parse(name: &str) -> Option<Engine> {
        match name {
            "interp" => Some(Engine::Interp),
            "jit" => Some(Engine::Jit),
            _ => None,
        }
    }

    /// Whether this build and host run `self` as asked: always for the
    /// interpreter; for [`Engine::Jit`], when the build has the `jit`
    /// feature and rsemu a host code generator for this machine. Where it
    /// does not, a JIT-asked core is interpreted.
    pub fn native(self) -> bool {
        match self {
            Engine::Interp => true,
            #[cfg(feature = "jit")]
            Engine::Jit => {
                use rsemu::cpu::arm::v7m::Engine as Rs;
                Rs::JitHost.effective() == Rs::JitHost
            }
            #[cfg(not(feature = "jit"))]
            Engine::Jit => false,
        }
    }
}

impl core::fmt::Display for Engine {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(self.name())
    }
}

/// Whether `model` has a core [`Engine::Jit`] translates: an ARMv7-M one.
fn translatable(model: &Model) -> bool {
    !matches!(
        model.vendor,
        catalog::Vendor::Krux | catalog::Vendor::Ledger
    ) && !model.mcu.part.starts_with("STM32U5")
}

/// [`open`] with [`OpenOptions`].
pub fn open_opts(id: &str, image: &[u8], opts: OpenOptions<'_>) -> Result<Box<dyn Wallet>> {
    let OpenOptions {
        boot,
        seed,
        resources,
        engine,
    } = opts;
    let model = catalog::model(id).ok_or(Error::UnknownModel)?;
    if engine == Engine::Jit {
        if !cfg!(feature = "jit") {
            return Err(Error::Unimplemented(
                "the JIT in this build (it needs the `jit` feature)",
            ));
        }
        if !translatable(model) {
            return Err(Error::Unimplemented(
                "the JIT on this board (it translates ARMv7-M cores only: Cortex-M3, M4, M7)",
            ));
        }
    }
    if resources.is_some() && model.vendor != catalog::Vendor::OneKey {
        return Err(Error::Unimplemented(
            "a resource package on this board (only the OneKey Touch takes one)",
        ));
    }
    if seed.is_some()
        && !matches!(
            model.vendor,
            catalog::Vendor::SatoshiLabs
                | catalog::Vendor::OneKey
                | catalog::Vendor::KeepKey
                | catalog::Vendor::Ledger
        )
    {
        return Err(Error::Unimplemented(
            "a machine seed on this board (only the Trezor, OneKey, KeepKey and Ledger boards take one yet)",
        ));
    }
    // Boards whose images have no container `firmware::identify` knows:
    // the board checks the bytes itself.
    #[cfg(feature = "specter")]
    if model.vendor == catalog::Vendor::CryptoAdvance {
        let identity = state::Identity::new(model.id, image, None, None);
        let board = specter::open(model, image, engine)?;
        return Ok(Box::new(Opened { board, identity }));
    }
    #[cfg(feature = "bitbox")]
    if model.vendor == catalog::Vendor::BitBox {
        let identity = state::Identity::new(model.id, image, boot, None);
        let board = bitbox::open(model, image, boot, engine)?;
        return Ok(Box::new(Opened { board, identity }));
    }
    // A Ledger Nano S runs images the user loads, which have no container:
    // the board recognises each by its shape (`ledger::Parts`).
    #[cfg(feature = "ledger")]
    if model.vendor == catalog::Vendor::Ledger {
        let identity = state::Identity::new(model.id, image, boot, seed);
        let board = ledger::open(model, image, boot, seed)?;
        return Ok(Box::new(Opened { board, identity }));
    }
    #[cfg(feature = "onekey")]
    let raw = image;
    let bytes = image;
    let image = firmware::identify(image)?;
    #[cfg(not(feature = "trezor"))]
    let _ = (boot, seed);
    let mut identity = state::Identity::new(model.id, bytes, boot, seed);
    if let Some(r) = resources {
        identity = identity.with_resources(r);
    }
    #[cfg(not(feature = "onekey"))]
    let _ = resources;
    let board = match model.vendor {
        #[cfg(feature = "coldcard")]
        catalog::Vendor::Coinkite => coldcard::open(model, image, boot, engine),
        #[cfg(feature = "trezor")]
        catalog::Vendor::SatoshiLabs => trezor::open(model, image, bytes, boot, seed, engine),
        #[cfg(feature = "onekey")]
        catalog::Vendor::OneKey => onekey::open(model, image, raw, boot, seed, resources, engine),
        #[cfg(feature = "passport")]
        catalog::Vendor::Foundation => passport::open(model, image, bytes, engine),
        #[cfg(feature = "krux")]
        catalog::Vendor::Krux => krux::open(model, image, bytes),
        #[cfg(feature = "keepkey")]
        catalog::Vendor::KeepKey => keepkey::open(model, image, bytes, boot, seed, engine),
        #[allow(unreachable_patterns)]
        _ => {
            let _ = image;
            Err(Error::Unimplemented(
                "this wallet family is not compiled in",
            ))
        }
    }?;
    Ok(Box::new(Opened { board, identity }))
}

#[allow(dead_code)]
fn expect_dfuse(image: Image) -> Result<firmware::dfuse::DfuSe> {
    match image {
        Image::DfuSe(d) => Ok(d),
        _ => Err(Error::WrongModel),
    }
}

/// What a wallet's flash keeps across firmware updates: its bootloader.
///
/// Flashing a release onto a real device replaces the firmware and leaves
/// the bootloader in place, so an image that carries none (CatCard, a
/// Trezor update image) still boots on the bootloader an earlier image
/// brought. The interactive front ends keep one of these and open every
/// image through [`BootMemory::open`]: one rule for the browser build and
/// `wltemu serve`.
#[derive(Debug, Clone, Default)]
pub struct BootMemory {
    model: alloc::string::String,
    boot: alloc::vec::Vec<u8>,
}

/// Which boot code an open used.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BootUsed {
    /// The image's own (or none needed).
    Image,
    /// Boot code given with the image.
    Supplied,
    /// None, on request (empty boot code).
    Direct,
    /// The bootloader an earlier image of this model left in flash.
    Kept,
}

impl BootUsed {
    /// An `open` call's reply on the front ends:
    /// `{"ok":true,"boot":"image"|"supplied"|"direct"|"kept"}`.
    pub fn reply(self) -> &'static str {
        match self {
            BootUsed::Image => "{\"ok\":true,\"boot\":\"image\"}",
            BootUsed::Supplied => "{\"ok\":true,\"boot\":\"supplied\"}",
            BootUsed::Direct => "{\"ok\":true,\"boot\":\"direct\"}",
            BootUsed::Kept => "{\"ok\":true,\"boot\":\"kept\"}",
        }
    }
}

/// Which engine an open runs on ([`BootMemory::open_engine`]): the one
/// asked for, and the one the board's ARMv7-M cores actually execute on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EngineUsed {
    /// The engine the open asked for.
    pub asked: Engine,
    /// The engine in effect: [`Engine::Jit`] only when the build has the
    /// `jit` feature, the board an ARMv7-M core and the host a code
    /// generator ([`Engine::native`]).
    pub running: Engine,
    /// Why `running` is not `asked`, when it is not.
    pub why: Option<&'static str>,
}

impl EngineUsed {
    /// The interpreter, asked for and running.
    pub const INTERP: EngineUsed = EngineUsed {
        asked: Engine::Interp,
        running: Engine::Interp,
        why: None,
    };

    /// The fields the front ends add to an answer, each with a leading
    /// comma: `,"engine":"interp"|"jit","engineAsked":"..."` and, on a
    /// fallback, `,"engineNote":"<why>"`.
    pub fn json_fields(&self, out: &mut alloc::string::String) {
        out.push_str(",\"engine\":\"");
        out.push_str(self.running.name());
        out.push_str("\",\"engineAsked\":\"");
        out.push_str(self.asked.name());
        out.push('"');
        if let Some(why) = self.why {
            out.push_str(",\"engineNote\":");
            crate::json::string(out, why);
        }
    }
}

impl BootUsed {
    /// [`BootUsed::reply`] with the engine in effect:
    /// `{"ok":true,"boot":"...","engine":"...","engineAsked":"...","engineNote"?:"..."}`.
    pub fn reply_with(self, engine: EngineUsed) -> alloc::string::String {
        let r = self.reply();
        let mut o = alloc::string::String::from(&r[..r.len() - 1]);
        engine.json_fields(&mut o);
        o.push('}');
        o
    }
}

impl BootMemory {
    /// Open `image` on `model`. `boot`: `Some(code)` to run on that,
    /// `Some(&[])` for direct boot, `None` for whatever the flash holds
    /// (the bootloader an earlier image of this model brought, if any).
    /// On success, remembers the bootloader this image brought or ran on.
    pub fn open(
        &mut self,
        model: &str,
        image: &[u8],
        boot: Option<&[u8]>,
    ) -> Result<(Box<dyn Wallet>, BootUsed)> {
        self.open_on(model, image, boot, Engine::Interp)
    }

    /// [`BootMemory::open`], the cores on `engine` ([`OpenOptions::engine`];
    /// on the interpreter where the board refuses it).
    pub fn open_on(
        &mut self,
        model: &str,
        image: &[u8],
        boot: Option<&[u8]>,
        engine: Engine,
    ) -> Result<(Box<dyn Wallet>, BootUsed)> {
        self.open_engine(model, image, boot, engine)
            .map(|(w, used, _)| (w, used))
    }

    /// [`BootMemory::open_on`], also saying which engine the cores run on
    /// ([`EngineUsed`]): the interpreter where the build, the board or the
    /// host cannot run the JIT, and why.
    pub fn open_engine(
        &mut self,
        model: &str,
        image: &[u8],
        boot: Option<&[u8]>,
        engine: Engine,
    ) -> Result<(Box<dyn Wallet>, BootUsed, EngineUsed)> {
        let kept = (boot.is_none() && self.model == model && !self.boot.is_empty())
            .then(|| self.boot.clone());
        let (use_boot, used) = match (boot, &kept) {
            // Empty boot code is the Trezor boards' "direct boot"; the
            // others take the image as it is.
            (Some([]), _) => {
                let trezor =
                    catalog::model(model).is_some_and(|m| m.vendor == catalog::Vendor::SatoshiLabs);
                (trezor.then_some(&[][..]), BootUsed::Direct)
            }
            (Some(b), _) => (Some(b), BootUsed::Supplied),
            (None, Some(k)) if !carries_bootloader(model, image) => {
                (Some(k.as_slice()), BootUsed::Kept)
            }
            (None, _) => (None, BootUsed::Image),
        };
        let opts = OpenOptions {
            boot: use_boot,
            engine,
            ..OpenOptions::default()
        };
        // The engine is a speed knob: a board the JIT cannot run runs on
        // the interpreter.
        let mut eng = EngineUsed {
            asked: engine,
            running: engine,
            why: None,
        };
        let w = match open_opts(model, image, opts) {
            Err(Error::Unimplemented(why)) if why.starts_with("the JIT") => {
                eng.running = Engine::Interp;
                eng.why = Some(why);
                open_opts(
                    model,
                    image,
                    OpenOptions {
                        engine: Engine::Interp,
                        ..opts
                    },
                )
            }
            r => r,
        }?;
        if eng.running == Engine::Jit && !Engine::Jit.native() {
            eng.running = Engine::Interp;
            eng.why = Some(
                "the JIT on this host (rsemu has no code generator for it; the cores interpret)",
            );
        }
        match used {
            BootUsed::Supplied => self.set(model, boot.unwrap_or_default()),
            BootUsed::Image if carries_bootloader(model, image) => self.set(model, image),
            _ => {}
        }
        Ok((w, used, eng))
    }

    fn set(&mut self, model: &str, boot: &[u8]) {
        self.model = model.into();
        self.boot = boot.to_vec();
    }

    /// Forget what the flash held (a fresh device).
    pub fn clear(&mut self) {
        *self = BootMemory::default();
    }
}

/// Whether `image` brings its own bootloader on `model`, so it can serve as
/// boot code for a later image that has none: a Coldcard DfuSe file with
/// an element at the start of flash, a Trezor Model One image that carries
/// one.
pub fn carries_bootloader(model: &str, image: &[u8]) -> bool {
    let Some(m) = catalog::model(model) else {
        return false;
    };
    #[cfg(not(any(feature = "coldcard", feature = "trezor")))]
    let _ = image;
    match m.vendor {
        #[cfg(feature = "coldcard")]
        catalog::Vendor::Coinkite => crate::firmware::dfuse::parse(image)
            .map(|d| d.elements().any(|e| e.address == 0x0800_0000))
            .unwrap_or(false),
        #[cfg(feature = "trezor")]
        catalog::Vendor::SatoshiLabs => {
            m.id == "trezor-t1b1" && trezor::t1::bootloader_in(image).is_some()
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A board with a camera and nothing else: it keeps what it is shown.
    #[derive(Debug, Default)]
    struct Lens(Option<CameraImage>);

    impl Wallet for Lens {
        fn model(&self) -> &'static Model {
            crate::catalog::model("passport-founders").expect("in the catalog")
        }
        fn run_for(&mut self, _: u64) -> Result<()> {
            Ok(())
        }
        fn frame(&self) -> Frame<'_> {
            Frame {
                width: 0,
                height: 0,
                rgba: &[],
                generation: 0,
            }
        }
        fn input(&mut self, _: InputEvent) {}
        fn entropy(&self) -> alloc::vec::Vec<EntropyCount> {
            alloc::vec::Vec::new()
        }
        fn usb_take(&mut self) -> Box<[u8]> {
            Box::new([])
        }
        fn usb_send(&mut self, _: &[u8]) {}
        fn camera(&mut self, image: Option<CameraImage>) -> Result<()> {
            self.0 = image;
            Ok(())
        }
    }

    #[test]
    fn a_code_of_text_is_held_at_the_distance_asked() {
        let mut w = Lens::default();
        let text = b"UR:CRYPTO-PSBT/HELLO";
        let size = |w: &Lens| w.0.as_ref().map(|i| (i.width, i.height));
        w.camera_qr(text, QrDistance::Normal).unwrap();
        assert_eq!(w.0, CameraImage::qr(text));
        assert_eq!(size(&w), Some((640, 480)));
        w.camera_qr(text, QrDistance::Close).unwrap();
        assert_eq!(w.0, CameraImage::qr_close(text));
        // Version 1 (21 modules) and its quiet zone, four pixels a module.
        assert_eq!(size(&w), Some((154, 116)));
        assert_eq!(
            w.camera_qr(&[b'A'; 5000], QrDistance::Close),
            Err(Error::BadImage("too long for a QR code"))
        );
        for d in [QrDistance::Normal, QrDistance::Close] {
            assert_eq!(QrDistance::from_name(d.name()), Some(d));
        }
        assert_eq!(QrDistance::from_name("far"), None);
        assert_eq!(QrDistance::default(), QrDistance::Normal);
    }
}
