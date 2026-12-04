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

std::thread_local! {
    static RESULT: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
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

/// Try to build model `model` (UTF-8 id) with `image`. Until the boards
/// exist, the reply is the reason it cannot, as `{"error": ...}`.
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
    match crate::wallet::open(id, img) {
        Ok(_) => out.push_str("{\"ok\":true}"),
        Err(e) => {
            out.push_str("{\"error\":");
            crate::json::string(&mut out, &alloc::format!("{e}"));
            out.push('}');
        }
    }
    reply(out)
}
