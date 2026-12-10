//! The browser boundary: plain C-ABI exports, no wasm-bindgen.
//!
//! The page (`web/src/wltemu.js`) owns the instance and does three things:
//! copies bytes in through [`wltemu_alloc`], calls an export, and reads the
//! export's reply out of the *result buffer* ([`wltemu_result_ptr`] /
//! [`wltemu_result_len`]). Replies are JSON, built by [`crate::json`].
//!
//! The same calls, one-for-one, are what the local server (`wltemu serve`,
//! docs/PLAN.md §4) answers over its WebSocket, so the UI has one protocol and
//! two transports.
//!
//! Single-threaded by design: GitHub Pages cannot send the COOP/COEP headers
//! threaded wasm needs, and rsemu's non-threaded path is the deterministic one.

#![allow(unsafe_code)]

use alloc::string::String;
use alloc::vec::Vec;
use core::cell::RefCell;

use crate::drive::Driver;
use crate::wallet::InputEvent;

pub mod scenarios;

std::thread_local! {
    static RESULT: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
    /// The one running wallet, in the driver every front end runs it in
    /// (attachments such as a Trezor host session ride along): the page
    /// shows one device at a time.
    static SESSION: RefCell<Option<Driver>> = const { RefCell::new(None) };
    /// The bootloader the flash keeps across images (`wallet::BootMemory`).
    static FLASH: RefCell<crate::wallet::BootMemory> = RefCell::new(Default::default());
}

fn reply(s: String) -> u32 {
    let len = s.len() as u32;
    RESULT.with(|r| *r.borrow_mut() = s.into_bytes());
    len
}

/// Allocate `len` bytes for the page to write into. Free with [`wltemu_free`].
#[unsafe(no_mangle)]
pub extern "C" fn wltemu_alloc(len: u32) -> *mut u8 {
    let mut v = Vec::<u8>::with_capacity(len as usize);
    let p = v.as_mut_ptr();
    core::mem::forget(v);
    p
}

/// Free a buffer from [`wltemu_alloc`].
///
/// # Safety
///
/// `ptr`/`len` must be exactly a pointer and length [`wltemu_alloc`] returned,
/// not yet freed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn wltemu_free(ptr: *mut u8, len: u32) {
    // SAFETY: the caller passes back an allocation of capacity `len` made by
    // `wltemu_alloc`; a zero-length Vec owns nothing to drop element-wise.
    drop(unsafe { Vec::from_raw_parts(ptr, 0, len as usize) });
}

/// Address of the last reply.
#[unsafe(no_mangle)]
pub extern "C" fn wltemu_result_ptr() -> *const u8 {
    RESULT.with(|r| r.borrow().as_ptr())
}

/// Length of the last reply.
#[unsafe(no_mangle)]
pub extern "C" fn wltemu_result_len() -> u32 {
    RESULT.with(|r| r.borrow().len() as u32)
}

/// The crate version, as the reply.
#[unsafe(no_mangle)]
pub extern "C" fn wltemu_version() -> u32 {
    reply(String::from(env!("CARGO_PKG_VERSION")))
}

/// The model catalog, as a JSON array.
#[unsafe(no_mangle)]
pub extern "C" fn wltemu_catalog() -> u32 {
    reply(crate::json::catalog())
}

/// Identify and parse a firmware image; the reply is a JSON report.
///
/// # Safety
///
/// `ptr` must point at `len` initialised bytes (a [`wltemu_alloc`] buffer the
/// page has filled).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn wltemu_inspect(ptr: *const u8, len: u32) -> u32 {
    // SAFETY: the caller guarantees `len` readable bytes at `ptr`.
    let bytes = unsafe { core::slice::from_raw_parts(ptr, len as usize) };
    reply(crate::json::image_report(bytes))
}

/// Build model `model` (UTF-8 id) with `image` and make it the session,
/// replacing any previous one. The reply is `{"ok":true}` or
/// `{"error": ...}` (a board that does not exist yet says so).
///
/// # Safety
///
/// Both pointer/length pairs must describe initialised bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn wltemu_open(
    model: *const u8,
    model_len: u32,
    image: *const u8,
    image_len: u32,
) -> u32 {
    // SAFETY: the caller guarantees both ranges are readable.
    let (id, img) = unsafe {
        (
            core::slice::from_raw_parts(model, model_len as usize),
            core::slice::from_raw_parts(image, image_len as usize),
        )
    };
    reply(open(id, img, None))
}

/// [`wltemu_open`] with boot code: a bootloader to put in front of an image
/// that carries none (a Trezor Model T release on the bootloader its
/// manifest names, as a scenario's `bootloader auto`), or empty for direct
/// boot. Without it ([`wltemu_open`]) an image that carries no bootloader
/// runs on the one an earlier image of the model left in flash
/// (`wallet::BootMemory`).
///
/// # Safety
///
/// The three pointer/length pairs must describe initialised bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn wltemu_open_boot(
    model: *const u8,
    model_len: u32,
    image: *const u8,
    image_len: u32,
    boot: *const u8,
    boot_len: u32,
) -> u32 {
    // SAFETY: the caller guarantees the three ranges are readable.
    let (id, img, boot) = unsafe {
        (
            core::slice::from_raw_parts(model, model_len as usize),
            core::slice::from_raw_parts(image, image_len as usize),
            core::slice::from_raw_parts(boot, boot_len as usize),
        )
    };
    reply(open(id, img, Some(boot)))
}

fn open(id: &[u8], img: &[u8], boot: Option<&[u8]>) -> String {
    let id = core::str::from_utf8(id).unwrap_or("");
    let mut out = String::new();
    SESSION.with(|s| *s.borrow_mut() = None);
    // The tab has no JIT (rsemu's code generators are native): the
    // interpreter, said in the answer as `wltemu serve` says its engine.
    let engine = crate::wallet::Engine::Interp;
    match FLASH.with(|f| f.borrow_mut().open_engine(id, img, boot, engine)) {
        Ok((w, used, eng)) => {
            SESSION.with(|s| *s.borrow_mut() = Some(Driver::new(w)));
            out.push_str(&used.reply_with(eng));
        }
        Err(e) => {
            out.push_str("{\"error\":");
            crate::json::string(&mut out, &alloc::format!("{e}"));
            out.push('}');
        }
    }
    out
}

/// `bootloader auto`'s unpublished Trezor bootloader `version` (UTF-8; one
/// of [`crate::firmware::sources::TREZOR_DERIVED_BOOTLOADERS`]) of model
/// `model`, made as the CLI makes it: the release that installs it
/// (`installer`, its image) run over the bootloader it is installed on
/// (`base`, its file) until it has written its own, read back out of the
/// emulated flash; or, for one the release carries, inflated from its image
/// (`base` empty) ([`crate::wallet::trezor::t3::derived_bootloader`]).
/// Returns 1 and the result buffer holds the bootloader's bytes, or 0 and
/// `{"error": ...}`. Up to 10 s of virtual time: the page calls it from a
/// worker (`web/src/derive-worker.js`). The session is not touched.
///
/// # Safety
///
/// The four pointer/length pairs must describe initialised bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn wltemu_derive_bootloader(
    model: *const u8,
    model_len: u32,
    version: *const u8,
    version_len: u32,
    installer: *const u8,
    installer_len: u32,
    base: *const u8,
    base_len: u32,
) -> u32 {
    // SAFETY: the caller guarantees the four ranges are readable.
    let (id, version, installer, base) = unsafe {
        (
            core::slice::from_raw_parts(model, model_len as usize),
            core::slice::from_raw_parts(version, version_len as usize),
            core::slice::from_raw_parts(installer, installer_len as usize),
            core::slice::from_raw_parts(base, base_len as usize),
        )
    };
    let id = core::str::from_utf8(id).unwrap_or("");
    let version = core::str::from_utf8(version).unwrap_or("");
    let r = crate::catalog::model(id)
        .ok_or_else(|| alloc::format!("{id}: unknown model"))
        .and_then(|m| {
            let slug = m.internal.to_ascii_lowercase();
            crate::firmware::sources::trezor_derived_bootloader(&slug, version)
                .ok_or_else(|| alloc::format!("{id}: wltemu makes no bootloader {version}"))
        })
        .and_then(|d| {
            crate::wallet::trezor::t3::derived_bootloader(id, d, installer, base)
                .map_err(|e| alloc::format!("{e}"))
        });
    match r {
        Ok(bytes) => {
            RESULT.with(|r| *r.borrow_mut() = bytes);
            1
        }
        Err(e) => {
            reply(error_json(&e));
            0
        }
    }
}

/// The scenarios tab's questions (the listing of the page's scenario bundle,
/// the file `bootloader auto` means): [`scenarios::call`]. Runs themselves
/// happen in a worker ([`scenarios::wltemu_scenario_run`]).
///
/// # Safety
///
/// `ptr` must point at `len` initialised bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn wltemu_scenario(ptr: *const u8, len: u32) -> u32 {
    // SAFETY: the caller guarantees `len` readable bytes at `ptr`.
    let req = unsafe { core::slice::from_raw_parts(ptr, len as usize) };
    reply(scenarios::call(req))
}

/// Drop the session.
#[unsafe(no_mangle)]
pub extern "C" fn wltemu_close() {
    SESSION.with(|s| *s.borrow_mut() = None);
}

/// Run the session for `us` microseconds of virtual time. Returns 1 if it ran,
/// 0 if there is no session or the emulator failed (then the reply holds
/// `{"error": ...}`).
#[unsafe(no_mangle)]
pub extern "C" fn wltemu_run(us: u32) -> u32 {
    SESSION.with(|s| match s.borrow_mut().as_mut() {
        Some(w) => match w.run(u64::from(us) * 1000) {
            Ok(()) => 1,
            Err(e) => {
                let mut out = String::from("{\"error\":");
                crate::json::string(&mut out, &alloc::format!("{e}"));
                out.push('}');
                reply(out);
                0
            }
        },
        None => 0,
    })
}

/// Copy the current frame (RGBA8888) into the result buffer and return its
/// generation; width and height via [`wltemu_frame_size`]. 0 when there is
/// no session.
#[unsafe(no_mangle)]
pub extern "C" fn wltemu_frame() -> u32 {
    SESSION.with(|s| match s.borrow().as_ref() {
        Some(w) => {
            let f = w.frame();
            RESULT.with(|r| {
                let mut r = r.borrow_mut();
                r.clear();
                r.extend_from_slice(f.rgba);
            });
            f.generation as u32
        }
        None => 0,
    })
}

/// `width << 16 | height` of the session's screen, or 0.
#[unsafe(no_mangle)]
pub extern "C" fn wltemu_frame_size() -> u32 {
    SESSION.with(|s| {
        s.borrow().as_ref().map_or(0, |w| {
            let f = w.frame();
            (u32::from(f.width) << 16) | u32::from(f.height)
        })
    })
}

/// An input event: `kind` 0 = button/key by index (`a` = index), 1 = key by
/// code (`a` = code), 2 = touch (`a` = x, `b` = y). `down` is 0 or 1.
#[unsafe(no_mangle)]
pub extern "C" fn wltemu_input(kind: u32, a: u32, b: u32, down: u32) {
    let down = down != 0;
    let ev = match kind {
        0 => InputEvent::Button {
            index: a as u8,
            down,
        },
        1 => InputEvent::Key { code: a, down },
        _ => InputEvent::Touch {
            x: a as u16,
            y: b as u16,
            down,
        },
    };
    SESSION.with(|s| {
        if let Some(w) = s.borrow_mut().as_mut() {
            w.wallet_mut().input(ev);
        }
    });
}

/// Hold a QR code of the `len` bytes at `ptr` in front of the session's
/// camera at reading distance (`len` 0: take it away):
/// [`wltemu_camera_qr_at`] with `distance` 0.
///
/// # Safety
///
/// `ptr` must point at `len` initialised bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn wltemu_camera_qr(ptr: *const u8, len: u32) -> u32 {
    // SAFETY: the caller's guarantee, passed on.
    unsafe { wltemu_camera_qr_at(ptr, len, 0) }
}

/// Hold a QR code of the `len` bytes at `ptr` in front of the session's
/// camera (`len` 0: take it away), at `distance`: 0 at reading distance,
/// 1 held close ([`crate::wallet::QrDistance`]). The reply is `null`, or
/// the error as a JSON string (no camera on this board, too long for a QR
/// code, an unknown distance). The same as the server's `camera {qr,
/// distance}` and a scenario's `camera qr` / `camera qr-close`
/// ([`crate::wallet::Wallet::camera_qr`]).
///
/// # Safety
///
/// `ptr` must point at `len` initialised bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn wltemu_camera_qr_at(ptr: *const u8, len: u32, distance: u32) -> u32 {
    use crate::wallet::QrDistance;
    // SAFETY: the caller guarantees `len` readable bytes at `ptr`.
    let text = unsafe { core::slice::from_raw_parts(ptr, len as usize) };
    let distance = match distance {
        0 => Some(QrDistance::Normal),
        1 => Some(QrDistance::Close),
        _ => None,
    };
    let out = SESSION.with(|s| match (s.borrow_mut().as_mut(), distance) {
        (None, _) => String::from("\"no session\""),
        (Some(_), None) => String::from("\"the distance is 0 (normal) or 1 (close)\""),
        (Some(w), Some(d)) => {
            let w = w.wallet_mut();
            if text.is_empty() {
                w.camera(None)
            } else {
                w.camera_qr(text, d)
            }
            .map_or_else(
                |e| {
                    let mut o = String::new();
                    crate::json::string(&mut o, &alloc::format!("{e}"));
                    o
                },
                |()| String::from("null"),
            )
        }
    });
    reply(out)
}

/// Hold a picture in front of the session's camera: `width` x `height`,
/// row-major from the top, `len` bytes at `ptr` of one grey level per pixel
/// or three (RGB). The reply is as [`wltemu_camera_qr_at`]'s. The same as the
/// server's `camera {image}` and a scenario's `camera <file.png>`.
///
/// # Safety
///
/// `ptr` must point at `len` initialised bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn wltemu_camera_image(
    width: u32,
    height: u32,
    ptr: *const u8,
    len: u32,
) -> u32 {
    // SAFETY: the caller guarantees `len` readable bytes at `ptr`.
    let px = unsafe { core::slice::from_raw_parts(ptr, len as usize) };
    let out = SESSION.with(|s| match s.borrow_mut().as_mut() {
        None => String::from("\"no session\""),
        Some(w) => match crate::wallet::CameraImage::from_pixels(width, height, px.to_vec()) {
            None => String::from("\"not a width x height grey or RGB picture\""),
            Some(img) => w.wallet_mut().camera(Some(img)).map_or_else(
                |e| {
                    let mut o = String::new();
                    crate::json::string(&mut o, &alloc::format!("{e}"));
                    o
                },
                |()| String::from("null"),
            ),
        },
    });
    reply(out)
}

/// Pull (`on` = 0) or plug (`on` = 1) external power on a board that can
/// run from its battery ([`crate::wallet::Wallet::external_power`]; the
/// Coldcard Q). The reply is `null`, or the error as a JSON string (no
/// battery on this board). The same as the server's `externalPower` call
/// and a scenario's `power usb off|on`.
#[unsafe(no_mangle)]
pub extern "C" fn wltemu_external_power(on: u32) -> u32 {
    let out = SESSION.with(|s| match s.borrow_mut().as_mut() {
        Some(w) => w.wallet_mut().external_power(on != 0).map_or_else(
            |e| {
                let mut o = String::new();
                crate::json::string(&mut o, &alloc::format!("{e}"));
                o
            },
            |()| String::from("null"),
        ),
        None => String::from("\"no session\""),
    });
    reply(out)
}

/// Hold a code up to the session's QR scanner: the `len` bytes at `ptr`
/// are what the scanner decodes from it, verbatim
/// ([`crate::wallet::Wallet::show_code`]; Specter DIY's GM65). Codes shown
/// faster than the firmware reads them queue. The reply is `null`, or the
/// error as a JSON string (no scanner on this board). The same as the
/// server's `showCode` call and a scenario's `qr` step.
///
/// # Safety
///
/// `ptr` must point at `len` initialised bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn wltemu_show_code(ptr: *const u8, len: u32) -> u32 {
    // SAFETY: the caller guarantees `len` readable bytes at `ptr`.
    let code = unsafe { core::slice::from_raw_parts(ptr, len as usize) };
    let out = SESSION.with(|s| match s.borrow_mut().as_mut() {
        Some(w) => w.wallet_mut().show_code(code).map_or_else(
            |e| {
                let mut o = String::new();
                crate::json::string(&mut o, &alloc::format!("{e}"));
                o
            },
            |()| String::from("null"),
        ),
        None => String::from("\"no session\""),
    });
    reply(out)
}

/// The session's entropy counters as JSON
/// (`[{"draws":..,"delivered":..,"internal":..}, ...]`), or `null`.
#[unsafe(no_mangle)]
pub extern "C" fn wltemu_entropy() -> u32 {
    let out = SESSION.with(|s| match s.borrow().as_ref() {
        Some(w) => crate::json::entropy(&w.wallet().entropy()),
        None => String::from("null"),
    });
    reply(out)
}

/// The session's one-line diagnostic, as the reply.
#[unsafe(no_mangle)]
pub extern "C" fn wltemu_diag() -> u32 {
    reply(SESSION.with(|s| {
        s.borrow()
            .as_ref()
            .map(|w| w.wallet().diag())
            .unwrap_or_default()
    }))
}

/// The Trezor host panel: `request` is `{"call": ..., "args": {...}}` with a
/// call of [`crate::drive::trezor::live::call`] (`schema`, `start`, `stop`,
/// `send`, `history`), run on the session's wallet; the reply is
/// `{"ok": ...}` or `{"error": "..."}`. The same calls the local server
/// answers as `trezorSchema`, `trezorStart`, ...
///
/// # Safety
///
/// `ptr` must point at `len` initialised bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn wltemu_trezor(ptr: *const u8, len: u32) -> u32 {
    // SAFETY: the caller guarantees `len` readable bytes at `ptr`.
    let req = unsafe { core::slice::from_raw_parts(ptr, len as usize) };
    let out = SESSION.with(|s| crate::drive::trezor::live::call_text(s.borrow_mut().as_mut(), req));
    reply(out)
}

/// Save the session's state (`wallet::state`, with the driver's clock):
/// returns 1 and the result buffer holds the `.wltstate` bytes; 0 and the
/// reply is `{"error": ...}` when there is no session or the board cannot
/// save now (a USB enumeration under way says so).
#[unsafe(no_mangle)]
pub extern "C" fn wltemu_save_state() -> u32 {
    let r = SESSION.with(|s| match s.borrow().as_ref() {
        Some(d) => d.save_state().map_err(|e| alloc::format!("{e}")),
        None => Err(String::from("no session")),
    });
    match r {
        Ok(bytes) => {
            RESULT.with(|r| *r.borrow_mut() = bytes);
            1
        }
        Err(e) => {
            reply(error_json(&e));
            0
        }
    }
}

/// Continue the session from a `.wltstate` file: `{"ok":true}`, or
/// `{"error": ...}` (another model, image or version is refused and the
/// session runs on as it was). A Trezor host session stops.
///
/// # Safety
///
/// `ptr` must point at `len` initialised bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn wltemu_load_state(ptr: *const u8, len: u32) -> u32 {
    // SAFETY: the caller guarantees `len` readable bytes at `ptr`.
    let bytes = unsafe { core::slice::from_raw_parts(ptr, len as usize) };
    let r = SESSION.with(|s| match s.borrow_mut().as_mut() {
        Some(d) => d.load_state(bytes).map_err(|e| alloc::format!("{e}")),
        None => Err(String::from(
            "no session: open the image the state was taken on first",
        )),
    });
    reply(match r {
        Ok(()) => String::from("{\"ok\":true}"),
        Err(e) => error_json(&e),
    })
}

/// What a `.wltstate` file is a state of, and whether it fits the open
/// session: `{"ok": {"model", "image", "wltemu", "rsemu", "sections",
/// "fits", "why"?}}` ([`crate::wallet::state::info_json`]) or
/// `{"error": ...}`.
///
/// # Safety
///
/// `ptr` must point at `len` initialised bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn wltemu_state_info(ptr: *const u8, len: u32) -> u32 {
    // SAFETY: the caller guarantees `len` readable bytes at `ptr`.
    let bytes = unsafe { core::slice::from_raw_parts(ptr, len as usize) };
    let current = SESSION.with(|s| s.borrow().as_ref().map(|d| d.wallet().identity()));
    reply(
        match crate::wallet::state::info_json(bytes, current.as_ref()) {
            Ok(j) => alloc::format!("{{\"ok\":{j}}}"),
            Err(e) => error_json(&alloc::format!("{e}")),
        },
    )
}

fn error_json(e: &str) -> String {
    let mut out = String::from("{\"error\":");
    crate::json::string(&mut out, e);
    out.push('}');
    out
}
