//! Minimal JSON: a writer for the catalog and image reports the CLI prints and
//! the browser boundary returns, and a reader ([`parse`], [`Value`]) for the
//! manifests the firmware fetcher reads and JSON-RPC replies
//! ([`crate::drive::btc::rpc`]). No serde: the documents are small and
//! entirely ours, and the dependency tree stays `rsemu` alone.

use alloc::collections::BTreeMap;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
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
        FirmwareSource::KeepKeyReleases { repo } => {
            out.push_str("{\"source\":\"keepkey-releases\",\"label\":\"KeepKey\",\"repo\":");
            string(out, repo);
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

/// `bootloader auto` for a published release of `model_id` whose listing
/// note is `note`, as the front ends fetch it: on a Trezor the path in
/// Trezor's data tree its manifest names (a JSON string,
/// [`crate::firmware::sources::trezor_bootloader_auto`]); on a OneKey the
/// pinned file (`{file, url, sha256, version}`,
/// [`crate::firmware::sources::onekey_bootloader_auto`]). A Trezor
/// bootloader wltemu makes itself
/// ([`crate::firmware::sources::TREZOR_DERIVED_BOOTLOADERS`]) is
/// `{"derived": {file, version, installer, on}}`: the front end runs the
/// release `installer` over the bootloader `on` (itself `bootloader auto`
/// of the note `bootloader <on>`) to make it
/// ([`crate::wallet::trezor::t3::derived_bootloader`]).
pub fn bootloader_auto(model_id: &str, note: &str) -> Result<String, String> {
    let m = crate::catalog::model(model_id).ok_or_else(|| format!("{model_id}: unknown model"))?;
    let mut o = String::new();
    if m.vendor == crate::catalog::Vendor::OneKey {
        let (p, version) = crate::firmware::sources::onekey_bootloader_auto(m)?;
        o.push_str("{\"file\":");
        string(&mut o, &p.file);
        o.push_str(",\"url\":");
        string(&mut o, &p.url);
        o.push_str(",\"sha256\":");
        match p.sha256 {
            Some(h) => string(&mut o, h),
            None => o.push_str("null"),
        }
        o.push_str(",\"version\":");
        string(&mut o, version);
        o.push('}');
    } else {
        let path = crate::firmware::sources::trezor_bootloader_auto(m.internal, note)?;
        let slug = m.internal.to_ascii_lowercase();
        let v = crate::firmware::sources::note_bootloader(note).unwrap_or_default();
        match crate::firmware::sources::trezor_derived_bootloader(&slug, v) {
            Some(d) => {
                o.push_str("{\"derived\":{\"file\":");
                string(&mut o, path.rsplit('/').next().unwrap_or(&path));
                for (k, v) in [
                    ("version", d.version),
                    ("installer", d.installer),
                    ("on", d.on),
                ] {
                    o.push_str(",\"");
                    o.push_str(k);
                    o.push_str("\":");
                    string(&mut o, v);
                }
                o.push_str("}}");
            }
            None => string(&mut o, &path),
        }
    }
    Ok(o)
}

/// What [`crate::firmware::identify`] made of an image, as JSON. Errors become
/// `{"error": "..."}`.
pub fn image_report(bytes: &[u8]) -> String {
    let mut out = String::new();
    // Images with no container `identify` knows, which their board checks
    // itself (`wallet::open`): a Specter DIY `initial_firmware`, a BitBox02
    // application (signed or not).
    #[cfg(feature = "specter")]
    if crate::firmware::identify(bytes).is_err()
        && crate::wallet::specter::is_initial_firmware(bytes)
    {
        let _ = write!(
            out,
            "{{\"format\":\"specter-initial\",\"size\":{}}}",
            bytes.len()
        );
        return out;
    }
    // Images of a Ledger Nano S's memories (`wallet::ledger::Parts`): the
    // parts recognised, each with its size.
    #[cfg(feature = "ledger")]
    if crate::firmware::identify(bytes).is_err()
        && let Some(p) = crate::wallet::ledger::recognise(bytes)
    {
        let len = |b: Option<&[u8]>| b.map_or(0, <[u8]>::len);
        let _ = write!(
            out,
            "{{\"format\":\"ledger-nanos\",\"mcuFlash\":{},\"seFlash\":{},\"st31Rom\":{},\"st31Sys\":{}}}",
            len(p.mcu),
            len(p.se_flash),
            len(p.rom),
            len(p.sys)
        );
        return out;
    }
    #[cfg(feature = "bitbox")]
    if crate::firmware::identify(bytes).is_err()
        && let Ok(app) = crate::wallet::bitbox::application(bytes)
    {
        let _ = write!(
            out,
            "{{\"format\":\"bitbox02\",\"signed\":{},\"appLen\":{}}}",
            app.len() != bytes.len(),
            app.len()
        );
        return out;
    }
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
        Ok(Image::Passport(p)) => {
            out.push_str("{\"format\":\"passport\",\"version\":");
            string(&mut out, &p.version);
            out.push_str(",\"date\":");
            string(&mut out, &p.date);
            let _ = write!(out, ",\"codeLen\":{}}}", p.code_len);
        }
        #[cfg(feature = "krux")]
        Ok(Image::Krux(k)) => {
            out.push_str("{\"format\":\"krux\"");
            match &k.kind {
                crate::firmware::krux::Kind::Kfpkg => out.push_str(",\"kind\":\"kfpkg\""),
                crate::firmware::krux::Kind::Release { boards, .. } => {
                    out.push_str(",\"kind\":\"release\",\"version\":");
                    string(&mut out, k.version().unwrap_or(""));
                    out.push_str(",\"boards\":");
                    list(&mut out, boards, |out, b| string(out, b));
                }
            }
            out.push('}');
        }
        Ok(Image::KeepKey(k)) => {
            let _ = write!(
                out,
                "{{\"format\":\"keepkey\",\"codeOffset\":{},\"codeLen\":{},\"updater\":{}",
                crate::firmware::keepkey::HEADER_LEN,
                k.code_len,
                k.updater
            );
            if let Some(v) = &k.version {
                out.push_str(",\"version\":");
                string(&mut out, v);
            }
            out.push('}');
        }
    }
    out
}

// -- reading ----------------------------------------------------------------

/// A JSON value, as [`parse`] reads it.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    /// `null`.
    Null,
    /// `true` or `false`.
    Bool(bool),
    /// A number (every number is an `f64`, as in JavaScript).
    Num(f64),
    /// A string.
    Str(String),
    /// An array.
    Arr(Vec<Value>),
    /// An object (keys sorted; a repeated key keeps its last value).
    Obj(BTreeMap<String, Value>),
}

impl Value {
    /// The member `k` of an object; [`Value::Null`] when absent.
    pub fn get(&self, k: &str) -> &Value {
        match self {
            Value::Obj(m) => m.get(k).unwrap_or(&Value::Null),
            _ => &Value::Null,
        }
    }
    /// The string, if it is one.
    pub fn str(&self) -> Option<&str> {
        match self {
            Value::Str(s) => Some(s),
            _ => None,
        }
    }
    /// The array's items; empty when it is not an array.
    pub fn arr(&self) -> &[Value] {
        match self {
            Value::Arr(a) => a,
            _ => &[],
        }
    }
    /// Whether it is `true`.
    pub fn truthy(&self) -> bool {
        matches!(self, Value::Bool(true))
    }
    /// The number, if it is one.
    pub fn num(&self) -> Option<f64> {
        match self {
            Value::Num(n) => Some(*n),
            _ => None,
        }
    }
}

struct P<'a> {
    b: &'a [u8],
    i: usize,
}

impl P<'_> {
    fn ws(&mut self) {
        while self.i < self.b.len() && self.b[self.i].is_ascii_whitespace() {
            self.i += 1;
        }
    }
    fn err<T>(&self, m: &str) -> Result<T, String> {
        Err(format!("JSON: {m} at byte {}", self.i))
    }
    fn lit(&mut self, s: &str, v: Value) -> Result<Value, String> {
        if self.b[self.i..].starts_with(s.as_bytes()) {
            self.i += s.len();
            Ok(v)
        } else {
            self.err("bad literal")
        }
    }
    fn value(&mut self, depth: usize) -> Result<Value, String> {
        if depth > 64 {
            return self.err("nested too deep");
        }
        self.ws();
        match self.b.get(self.i) {
            Some(b'{') => {
                self.i += 1;
                let mut m = BTreeMap::new();
                self.ws();
                if self.b.get(self.i) == Some(&b'}') {
                    self.i += 1;
                    return Ok(Value::Obj(m));
                }
                loop {
                    self.ws();
                    let k = match self.value(depth + 1)? {
                        Value::Str(s) => s,
                        _ => return self.err("object key is not a string"),
                    };
                    self.ws();
                    if self.b.get(self.i) != Some(&b':') {
                        return self.err("expected ':'");
                    }
                    self.i += 1;
                    let v = self.value(depth + 1)?;
                    m.insert(k, v);
                    self.ws();
                    match self.b.get(self.i) {
                        Some(b',') => self.i += 1,
                        Some(b'}') => {
                            self.i += 1;
                            return Ok(Value::Obj(m));
                        }
                        _ => return self.err("expected ',' or '}'"),
                    }
                }
            }
            Some(b'[') => {
                self.i += 1;
                let mut a = Vec::new();
                self.ws();
                if self.b.get(self.i) == Some(&b']') {
                    self.i += 1;
                    return Ok(Value::Arr(a));
                }
                loop {
                    a.push(self.value(depth + 1)?);
                    self.ws();
                    match self.b.get(self.i) {
                        Some(b',') => self.i += 1,
                        Some(b']') => {
                            self.i += 1;
                            return Ok(Value::Arr(a));
                        }
                        _ => return self.err("expected ',' or ']'"),
                    }
                }
            }
            Some(b'"') => {
                self.i += 1;
                let mut s = String::new();
                loop {
                    let start = self.i;
                    while self.i < self.b.len() && self.b[self.i] != b'"' && self.b[self.i] != b'\\'
                    {
                        self.i += 1;
                    }
                    s.push_str(
                        core::str::from_utf8(&self.b[start..self.i])
                            .map_err(|_| "JSON: bad UTF-8")?,
                    );
                    match self.b.get(self.i) {
                        Some(b'"') => {
                            self.i += 1;
                            return Ok(Value::Str(s));
                        }
                        Some(b'\\') => {
                            self.i += 1;
                            let e = *self.b.get(self.i).ok_or("JSON: truncated escape")?;
                            self.i += 1;
                            match e {
                                b'"' => s.push('"'),
                                b'\\' => s.push('\\'),
                                b'/' => s.push('/'),
                                b'b' => s.push('\u{8}'),
                                b'f' => s.push('\u{c}'),
                                b'n' => s.push('\n'),
                                b'r' => s.push('\r'),
                                b't' => s.push('\t'),
                                b'u' => {
                                    let mut cp = self.hex4()?;
                                    if (0xd800..0xdc00).contains(&cp)
                                        && self.b[self.i..].starts_with(b"\\u")
                                    {
                                        self.i += 2;
                                        let lo = self.hex4()?;
                                        cp = 0x10000
                                            + ((cp - 0xd800) << 10)
                                            + (lo.wrapping_sub(0xdc00) & 0x3ff);
                                    }
                                    s.push(char::from_u32(cp).unwrap_or('\u{fffd}'));
                                }
                                _ => return self.err("bad escape"),
                            }
                        }
                        _ => return self.err("unterminated string"),
                    }
                }
            }
            Some(b't') => self.lit("true", Value::Bool(true)),
            Some(b'f') => self.lit("false", Value::Bool(false)),
            Some(b'n') => self.lit("null", Value::Null),
            Some(_) => {
                let start = self.i;
                while self.i < self.b.len()
                    && matches!(
                        self.b[self.i],
                        b'-' | b'+' | b'.' | b'e' | b'E' | b'0'..=b'9'
                    )
                {
                    self.i += 1;
                }
                core::str::from_utf8(&self.b[start..self.i])
                    .ok()
                    .and_then(|s| s.parse().ok())
                    .map(Value::Num)
                    .ok_or_else(|| format!("JSON: bad value at byte {start}"))
            }
            None => self.err("unexpected end"),
        }
    }
    fn hex4(&mut self) -> Result<u32, String> {
        let h = self
            .b
            .get(self.i..self.i + 4)
            .ok_or("JSON: truncated \\u")?;
        self.i += 4;
        u32::from_str_radix(core::str::from_utf8(h).map_err(|_| "JSON: bad \\u")?, 16)
            .map_err(|_| "JSON: bad \\u".into())
    }
}

/// Parse one JSON text (RFC 8259); whitespace around it is allowed,
/// anything else after it is an error.
pub fn parse(text: &[u8]) -> Result<Value, String> {
    let mut p = P { b: text, i: 0 };
    let v = p.value(0)?;
    p.ws();
    if p.i != text.len() {
        return p.err("trailing data");
    }
    Ok(v)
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

#[cfg(test)]
mod read_tests {
    use super::*;

    #[test]
    fn parses() {
        let src = r#"[{"version":[1,14,3],"url":"data/x.bin","ok":true,"s":"a\"\u00e9\ud83d\ude00"},null]"#;
        let v = parse(src.as_bytes()).unwrap();
        let e = &v.arr()[0];
        assert_eq!(e.get("url").str(), Some("data/x.bin"));
        assert_eq!(e.get("version").arr().len(), 3);
        assert!(e.get("ok").truthy());
        assert_eq!(e.get("s").str(), Some("a\"é😀"));
        assert!(parse(b"[1,]").is_err());
        assert!(parse(b"{} x").is_err());
    }
}
