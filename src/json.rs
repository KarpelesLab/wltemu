//! A minimal JSON writer, for the catalog and image reports the CLI prints and
//! the browser boundary returns. No serde: the output is small, flat and
//! entirely ours, and the dependency tree stays `rsemu` alone.

use alloc::string::String;
use core::fmt::Write;

use crate::catalog::{FirmwareSource, Input, MODELS, Model};
use crate::firmware::Image;

/// Append `s` as a JSON string literal.
pub fn string(out: &mut String, s: &str) {
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            c if (c as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

fn list<T>(out: &mut String, items: &[T], mut each: impl FnMut(&mut String, &T)) {
    out.push('[');
    for (i, it) in items.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        each(out, it);
    }
    out.push(']');
}

fn chip(out: &mut String, c: &crate::catalog::Chip) {
    out.push_str("{\"part\":");
    string(out, c.part);
    out.push_str(",\"role\":");
    string(out, c.role);
    let _ = write!(out, ",\"trng\":{}", c.trng);
    out.push('}');
}

/// One model as a JSON object.
pub fn model(out: &mut String, m: &'static Model) {
    out.push_str("{\"id\":");
    string(out, m.id);
    out.push_str(",\"vendor\":");
    string(out, m.vendor.id());
    out.push_str(",\"vendorName\":");
    string(out, m.vendor.name());
    out.push_str(",\"name\":");
    string(out, m.name);
    out.push_str(",\"internal\":");
    string(out, m.internal);
    let _ = write!(out, ",\"year\":{}", m.year);
    out.push_str(",\"status\":");
    string(out, m.status.id());
    out.push_str(",\"mcu\":");
    chip(out, &m.mcu);
    out.push_str(",\"secure\":");
    list(out, m.secure, chip);
    out.push_str(",\"other\":");
    list(out, m.other, chip);
    out.push_str(",\"display\":{\"controller\":");
    string(out, m.display.controller);
    let _ = write!(
        out,
        ",\"width\":{},\"height\":{},\"format\":",
        m.display.width, m.display.height
    );
    string(out, m.display.format.id());
    out.push_str("},\"input\":");
    list(out, m.input, |out, i| match i {
        Input::Buttons(l) | Input::Keypad(l) => {
            out.push_str(if matches!(i, Input::Buttons(_)) {
                "{\"kind\":\"buttons\",\"labels\":"
            } else {
                "{\"kind\":\"keypad\",\"labels\":"
            });
            list(out, l, |out, s| string(out, s));
            out.push('}');
        }
        Input::Keyboard => out.push_str("{\"kind\":\"keyboard\"}"),
        Input::Touch(c) => {
            out.push_str("{\"kind\":\"touch\",\"controller\":");
            string(out, c);
            out.push('}');
        }
    });
    out.push_str(",\"entropy\":");
    let sources: alloc::vec::Vec<_> = m.entropy_sources().collect();
    list(out, &sources, |out, c| chip(out, c));
    out.push_str(",\"firmware\":");
    list(out, m.firmware, firmware_source);
    out.push('}');
}

fn firmware_source(out: &mut String, f: &FirmwareSource) {
    match *f {
        FirmwareSource::ColdcardArchive { dir, tag } => {
            out.push_str("{\"source\":\"coldcard-archive\",\"dir\":");
            string(out, dir);
            out.push_str(",\"tag\":");
            string(out, tag);
            out.push('}');
        }
        FirmwareSource::TrezorData { slug } => {
            out.push_str("{\"source\":\"trezor-data\",\"slug\":");
            string(out, slug);
            out.push('}');
        }
        FirmwareSource::GithubReleases {
            label,
            repo,
            prefix,
        } => {
            out.push_str("{\"source\":\"github-releases\",\"label\":");
            string(out, label);
            out.push_str(",\"repo\":");
            string(out, repo);
            out.push_str(",\"prefix\":");
            string(out, prefix);
            out.push('}');
        }
    }
}

/// The whole catalog as a JSON array.
pub fn catalog() -> String {
    let mut out = String::new();
    out.push('[');
    for (i, m) in MODELS.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        model(&mut out, m);
    }
    out.push(']');
    out
}

/// A wallet's entropy counters ([`crate::wallet::Wallet::entropy`]) as
/// `[{"draws":..,"delivered":..,"internal":..}, ...]`.
pub fn entropy(counts: &[crate::wallet::EntropyCount]) -> String {
    let mut out = String::new();
    list(&mut out, counts, |out, c| {
        let _ = write!(
            out,
            "{{\"draws\":{},\"delivered\":{},\"internal\":{}}}",
            c.draws, c.delivered, c.internal
        );
    });
    out
}

/// What [`crate::firmware::identify`] made of an image, as JSON. Errors become
/// `{"error": "..."}`.
pub fn image_report(bytes: &[u8]) -> String {
    let mut out = String::new();
    match crate::firmware::identify(bytes) {
        Err(e) => {
            out.push_str("{\"error\":");
            string(&mut out, &alloc::format!("{e}"));
            out.push('}');
        }
        Ok(Image::DfuSe(d)) => {
            let _ = write!(
                out,
                "{{\"format\":\"dfuse\",\"vid\":{},\"pid\":{},\"elements\":",
                d.vid, d.pid
            );
            let els: alloc::vec::Vec<_> = d.elements().collect();
            list(&mut out, &els, |out, e| {
                let _ = write!(
                    out,
                    "{{\"address\":{},\"size\":{}}}",
                    e.address,
                    e.data.len()
                );
            });
            out.push('}');
        }
        Ok(Image::Trezor(t)) => {
            out.push_str("{\"format\":\"trezor\",\"shape\":");
            string(&mut out, &alloc::format!("{:?}", t.shape).to_lowercase());
            out.push_str(",\"magic\":");
            string(&mut out, &String::from_utf8_lossy(&t.magic));
            let _ = write!(
                out,
                ",\"codeOffset\":{},\"codeLen\":{}",
                t.code_offset, t.code_len
            );
            if let Some(v) = t.version {
                let _ = write!(out, ",\"version\":\"{}.{}.{}\"", v[0], v[1], v[2]);
            }
            if let Some(m) = t.model {
                out.push_str(",\"model\":");
                string(&mut out, &String::from_utf8_lossy(&m));
            }
            out.push('}');
        }
    }
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn catalog_is_an_array() {
        let j = super::catalog();
        assert!(j.starts_with("[{\"id\":\"coldcard-mk3\""));
        assert!(j.ends_with("}]"));
    }

    #[test]
    fn escapes() {
        let mut s = alloc::string::String::new();
        super::string(&mut s, "a\"b\\\n\u{1}");
        assert_eq!(s, r#""a\"b\\\n\u0001""#);
    }
}
