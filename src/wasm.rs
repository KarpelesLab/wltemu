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

use alloc::boxed::Box;

use crate::wallet::{InputEvent, Wallet};

std::thread_local! {
    static RESULT: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
    /// The one running wallet: the page shows one device at a time.
    static SESSION: RefCell<Option<Box<dyn Wallet>>> = const { RefCell::new(None) };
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
    let id = core::str::from_utf8(id).unwrap_or("");
    let mut out = String::new();
    SESSION.with(|s| *s.borrow_mut() = None);
    match crate::wallet::open(id, img) {
        Ok(w) => {
            SESSION.with(|s| *s.borrow_mut() = Some(w));
            out.push_str("{\"ok\":true}");
        }
        Err(e) => {
            out.push_str("{\"error\":");
            crate::json::string(&mut out, &alloc::format!("{e}"));
            out.push('}');
        }
    }
    reply(out)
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
        Some(w) => match w.run_for(u64::from(us) * 1000) {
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
            w.input(ev);
        }
    });
}

/// The session's entropy counters as JSON
/// (`[{"draws":..,"delivered":..,"internal":..}, ...]`), or `null`.
#[unsafe(no_mangle)]
pub extern "C" fn wltemu_entropy() -> u32 {
    let out = SESSION.with(|s| match s.borrow().as_ref() {
        Some(w) => {
            let mut o = String::from("[");
            for (i, c) in w.entropy().iter().enumerate() {
                if i > 0 {
                    o.push(',');
                }
                o += &alloc::format!(
                    "{{\"draws\":{},\"delivered\":{},\"internal\":{}}}",
                    c.draws,
                    c.delivered,
                    c.internal
                );
            }
            o.push(']');
            o
        }
        None => String::from("null"),
    });
    reply(out)
}

/// The session's one-line diagnostic, as the reply.
#[unsafe(no_mangle)]
pub extern "C" fn wltemu_diag() -> u32 {
    reply(SESSION.with(|s| s.borrow().as_ref().map(|w| w.diag()).unwrap_or_default()))
}
