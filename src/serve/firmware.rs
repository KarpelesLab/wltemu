//! Published firmware, fetched by the server for the page: the web UI
//! connected to `wltemu serve` lists a model's versions and opens one without
//! the browser reaching the internet. The server does the downloading, into
//! the same cache and with the same checks as `wltemu fw` (docs/firmware.md):
//! the CLI hands it a [`Firmware`] built on its own fetcher, so there is one
//! code path for both.
//!
//! The calls (src/serve/session.rs):
//!
//! - `firmwareList {model}`: one entry per source of the model's catalog
//!   `firmware`, in that order: `{"versions":[{file, label, date, sha256,
//!   note, needsFactory}], "warnings":[...]}`, or `{"error":"..."}` for a
//!   source that failed. `sha256` is `null` where the source publishes none
//!   (Trezor). `needsFactory`: a plain Coldcard Mk4/Mk5/Q build, which boots
//!   only on the bootloader a `(factory)` build has left in flash; the list
//!   puts each release's factory build before it
//!   ([`crate::firmware::sources::coldcard_order`]).
//! - `firmwareFetch {model, source, file, bootloader?}`: the image `file` of
//!   source `source` (its index), from the cache or downloaded, checked
//!   against its list either way; with `bootloader: true`, also the stock
//!   bootloader its listing names (a scenario's `bootloader auto`). The answer
//!   is `{name, label, file, size, sha256, verified, note, boot, report}`
//!   (`boot`: `{file, size, verified}` or `null`; `report`: what `inspect` answers);
//!   the bytes stay on the server, staged for `open {model, staged: true}`.
//!
//! Both run on a thread of their own (a download takes a while); the session
//! answers when they are done and the emulator keeps running meanwhile.

use std::fmt;

use crate::catalog::Model;

/// One image a source lists.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Published {
    /// The file name: what [`Firmware::fetch`] takes.
    pub file: String,
    /// `5.4.5`, `5.4.5 (factory)`.
    pub label: String,
    /// `YYYY-MM-DD`, or empty.
    pub date: String,
    /// From a list we trust, or `None` (the source publishes none).
    pub sha256: Option<String>,
    /// `edge`, `btc pre`, `unverified; bootloader 2.1.16`...
    pub note: String,
    /// It carries no bootloader and its model needs one: it boots only after
    /// an image that leaves one in flash, a Coldcard Mk4/Mk5/Q release's
    /// `(factory)` build ([`crate::firmware::sources::coldcard_needs_factory`]).
    pub needs_factory: bool,
}

/// What one source lists.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Listed {
    /// Newest first, as the source lists them.
    pub versions: Vec<Published>,
    /// What went wrong without stopping the list (a stale cached copy used).
    pub warnings: Vec<String>,
}

/// A fetched, checked image.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fetched {
    /// Its [`Published::label`].
    pub label: String,
    /// The file name.
    pub file: String,
    /// The image.
    pub bytes: Vec<u8>,
    /// Its SHA-256, hex.
    pub sha256: String,
    /// Whether that matched a list we trust (else it is only the first
    /// download's, recorded beside the cached copy).
    pub verified: bool,
    /// Its [`Published::note`].
    pub note: String,
    /// The stock bootloader, when asked for: file name and bytes.
    pub boot: Option<(String, Vec<u8>)>,
    /// Whether every file of `boot` matched a SHA-256 pinned in the source
    /// tree (a OneKey's, a KeepKey's), rather than only the first
    /// download's (Trezor publishes none for its bootloaders).
    pub boot_verified: bool,
}

/// Where the server's published firmware comes from. The CLI implements it
/// over its firmware cache (`wltemu fw`).
pub trait Firmware: Send + Sync + fmt::Debug {
    /// What source `source` (an index into `model.firmware`) lists.
    fn list(&self, model: &'static Model, source: usize) -> Result<Listed, String>;
    /// The image `file` of source `source`, from the cache or downloaded,
    /// checked either way; with `bootloader`, also the stock bootloader its
    /// listing names. May take a while.
    fn fetch(
        &self,
        model: &'static Model,
        source: usize,
        file: &str,
        bootloader: bool,
    ) -> Result<Fetched, String>;
}

/// `firmwareList`'s answer.
pub(super) fn list_json(fw: &dyn Firmware, model: &'static Model) -> String {
    let mut o = String::from("[");
    for i in 0..model.firmware.len() {
        if i > 0 {
            o.push(',');
        }
        match fw.list(model, i) {
            Ok(l) => {
                o.push_str("{\"versions\":[");
                for (j, v) in l.versions.iter().enumerate() {
                    if j > 0 {
                        o.push(',');
                    }
                    o.push_str("{\"file\":");
                    crate::json::string(&mut o, &v.file);
                    o.push_str(",\"label\":");
                    crate::json::string(&mut o, &v.label);
                    o.push_str(",\"date\":");
                    crate::json::string(&mut o, &v.date);
                    o.push_str(",\"sha256\":");
                    opt_string(&mut o, v.sha256.as_deref());
                    o.push_str(",\"note\":");
                    crate::json::string(&mut o, &v.note);
                    o.push_str(&format!(",\"needsFactory\":{}}}", v.needs_factory));
                }
                o.push_str("],\"warnings\":");
                strings(&mut o, &l.warnings);
                o.push('}');
            }
            Err(e) => {
                o.push_str("{\"error\":");
                crate::json::string(&mut o, &e);
                o.push('}');
            }
        }
    }
    o.push(']');
    o
}

/// `firmwareFetch`'s answer for `f`.
pub(super) fn fetched_json(model: &Model, f: &Fetched) -> String {
    let mut o = String::from("{\"name\":");
    crate::json::string(&mut o, &format!("{} {}", model.name, f.label));
    o.push_str(",\"label\":");
    crate::json::string(&mut o, &f.label);
    o.push_str(",\"file\":");
    crate::json::string(&mut o, &f.file);
    o.push_str(&format!(",\"size\":{}", f.bytes.len()));
    o.push_str(",\"sha256\":");
    crate::json::string(&mut o, &f.sha256);
    o.push_str(&format!(",\"verified\":{}", f.verified));
    o.push_str(",\"note\":");
    crate::json::string(&mut o, &f.note);
    o.push_str(",\"boot\":");
    match &f.boot {
        Some((file, b)) => {
            o.push_str("{\"file\":");
            crate::json::string(&mut o, file);
            o.push_str(&format!(
                ",\"size\":{},\"verified\":{}}}",
                b.len(),
                f.boot_verified
            ));
        }
        None => o.push_str("null"),
    }
    o.push_str(",\"report\":");
    o.push_str(&crate::json::image_report(&f.bytes));
    o.push('}');
    o
}

fn opt_string(o: &mut String, s: Option<&str>) {
    match s {
        Some(s) => crate::json::string(o, s),
        None => o.push_str("null"),
    }
}

fn strings(o: &mut String, v: &[String]) {
    o.push('[');
    for (i, s) in v.iter().enumerate() {
        if i > 0 {
            o.push(',');
        }
        crate::json::string(o, s);
    }
    o.push(']');
}
