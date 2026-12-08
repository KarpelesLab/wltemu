//! Scenario runs in the browser: the same runner as `wltemu serve`'s
//! ([`crate::drive::runner::execute`]), reporting the same
//! `{"push":"run",...}` messages, here to the page through imports.
//!
//! The runner is synchronous, so the page runs it in a Web Worker with an
//! instance of its own (`web/src/scenario-worker.js`): the worker stages the
//! inputs ([`wltemu_stage`]: the scenario bundle, the image, the bootloader,
//! the font), then calls [`wltemu_scenario_run`], which returns when the run
//! is over. While it runs, messages, screens and files leave through the
//! `wltemu_host` imports below; an `rpc` step's request goes out through
//! `post` (a synchronous `XMLHttpRequest`, which a worker may make). Stop is
//! the page terminating the worker.
//!
//! [`wltemu_scenario`] answers the page's questions on the main thread: the
//! listing of a bundle and the file `bootloader auto` means.
//!
//! Prefix states (`checkpoint`, docs/automation.md "Prefix states") live in
//! the page's IndexedDB, which a blocked worker cannot read. So before the
//! run, the worker asks [`wltemu_scenario_keys`] which states the run would
//! look up (their names: [`script::prefix_name`] of each key, salted with
//! the module's own FNV-1a 128, [`wltemu_build_salt`]), fetches those the
//! page has, and stages them; a state the run keeps leaves through the
//! `prefix_keep` import for the page to store. A `state` header's file is
//! staged the same way, as an input the user picked.

use alloc::boxed::Box;
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::cell::RefCell;

use crate::drive::glyph::Font;
use crate::drive::library::{Bundle, BundleHost, Prefixes, listings_json};
use crate::drive::runner::{self, Options, Prepared, Sink};
use crate::drive::script;
use crate::json::{self, Value};
use crate::wallet::Wallet;

#[cfg(target_arch = "wasm32")]
mod host {
    #[link(wasm_import_module = "wltemu_host")]
    unsafe extern "C" {
        /// A run message (UTF-8 JSON).
        pub fn event(ptr: *const u8, len: u32);
        /// The run's last message.
        pub fn done(ptr: *const u8, len: u32);
        /// The screen, RGBA8888.
        pub fn frame(ptr: *const u8, len: u32, width: u32, height: u32);
        /// A file the scenario saved.
        pub fn file(name: *const u8, name_len: u32, ptr: *const u8, len: u32);
        /// Wall-clock milliseconds (`performance.now()`).
        pub fn now() -> f64;
        /// A JSON-RPC `POST` (`{"url","headers":[[k,v]],"body"}`): the
        /// reply's length, or `-(n + 1)` for an error message of `n` bytes;
        /// either is then copied out with [`take`].
        pub fn post(req: *const u8, len: u32) -> i32;
        /// Copy the pending reply of [`post`] to `ptr`.
        pub fn take(ptr: *mut u8);
        /// A prefix state the run kept: its name and bytes.
        pub fn prefix_keep(name: *const u8, name_len: u32, ptr: *const u8, len: u32);
    }
}

/// Native builds of the `web` feature have no page: the imports do nothing.
#[cfg(not(target_arch = "wasm32"))]
#[allow(clippy::missing_safety_doc)]
mod host {
    pub unsafe fn event(_: *const u8, _: u32) {}
    pub unsafe fn done(_: *const u8, _: u32) {}
    pub unsafe fn frame(_: *const u8, _: u32, _: u32, _: u32) {}
    pub unsafe fn file(_: *const u8, _: u32, _: *const u8, _: u32) {}
    pub unsafe fn now() -> f64 {
        0.0
    }
    pub unsafe fn post(_: *const u8, _: u32) -> i32 {
        -1
    }
    pub unsafe fn take(_: *mut u8) {}
    pub unsafe fn prefix_keep(_: *const u8, _: u32, _: *const u8, _: u32) {}
}

fn send_event(s: &str) {
    // SAFETY: a valid UTF-8 slice for the duration of the call.
    unsafe { host::event(s.as_ptr(), s.len() as u32) }
}

/// What the worker staged for the next run.
#[derive(Default, Clone)]
struct Staged {
    bundle: Bundle,
    image: Option<Vec<u8>>,
    boot: Option<Vec<u8>>,
    font: Option<String>,
    /// Files the scenario reads by name (a `state` header's).
    inputs: Vec<(String, Vec<u8>)>,
    /// Prefix states the page found, by name.
    prefixes: Vec<(String, Vec<u8>)>,
}

std::thread_local! {
    static STAGED: RefCell<Staged> = RefCell::new(Staged::default());
}

/// Stage an input of the next [`wltemu_scenario_run`]: `kind` 0 = a bundle
/// file (`name` its path, `data` its text), 1 = the image, 2 = the boot code
/// (empty: direct boot), 3 = the glyph font's text, 4 = a file the scenario
/// reads (`name` as it names it: a `state` header's), 5 = a prefix state
/// (`name` as [`wltemu_scenario_keys`] gave it), 9 = forget everything
/// staged.
///
/// # Safety
///
/// Both pointer/length pairs must describe initialised bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn wltemu_stage(
    kind: u32,
    name: *const u8,
    name_len: u32,
    data: *const u8,
    data_len: u32,
) {
    // SAFETY: the caller guarantees both ranges are readable.
    let (name, data) = unsafe {
        (
            core::slice::from_raw_parts(name, name_len as usize),
            core::slice::from_raw_parts(data, data_len as usize),
        )
    };
    let name = core::str::from_utf8(name).unwrap_or("");
    STAGED.with(|s| {
        let mut s = s.borrow_mut();
        match kind {
            0 => s.bundle.insert(name, &String::from_utf8_lossy(data)),
            1 => s.image = Some(data.to_vec()),
            2 => s.boot = Some(data.to_vec()),
            3 => s.font = Some(String::from_utf8_lossy(data).into_owned()),
            4 => s.inputs.push((name.into(), data.to_vec())),
            5 => s.prefixes.push((name.into(), data.to_vec())),
            _ => *s = Staged::default(),
        }
    });
}

/// The worker's [`Sink`]: the `wltemu_host` imports.
struct Page;

impl Sink for Page {
    fn text(&self, msg: String) {
        send_event(&msg);
    }
    fn done(&self, msg: String) {
        // SAFETY: a valid slice for the duration of the call.
        unsafe { host::done(msg.as_ptr(), msg.len() as u32) }
    }
    fn frame(&self, w: &dyn Wallet) {
        let f = w.frame();
        // SAFETY: as above.
        unsafe {
            host::frame(
                f.rgba.as_ptr(),
                f.rgba.len() as u32,
                u32::from(f.width),
                u32::from(f.height),
            )
        }
    }
    fn file_url(&self, name: &str) -> String {
        // The page keeps the bytes and maps the name to an object URL.
        name.into()
    }
    fn wall_ms(&self) -> f64 {
        // SAFETY: no arguments.
        unsafe { host::now() }
    }
    fn stopped(&self) -> bool {
        // The page stops a run by terminating its worker.
        false
    }
}

/// An `rpc` step's `POST`, through the page.
fn post(url: &str, body: &[u8], headers: &[(&str, &str)]) -> Result<Vec<u8>, String> {
    let mut req = String::from("{\"url\":");
    json::string(&mut req, url);
    req.push_str(",\"headers\":[");
    for (i, (k, v)) in headers.iter().enumerate() {
        if i > 0 {
            req.push(',');
        }
        req.push('[');
        json::string(&mut req, k);
        req.push(',');
        json::string(&mut req, v);
        req.push(']');
    }
    req.push_str("],\"body\":");
    json::string(&mut req, &String::from_utf8_lossy(body));
    req.push('}');
    // SAFETY: a valid slice for the call; `take` writes exactly the length
    // `post` returned into a buffer of that size.
    unsafe {
        let n = host::post(req.as_ptr(), req.len() as u32);
        let len = if n < 0 {
            (-(n + 1)) as usize
        } else {
            n as usize
        };
        let mut out = alloc::vec![0u8; len];
        host::take(out.as_mut_ptr());
        if n < 0 {
            Err(String::from_utf8_lossy(&out).into_owned())
        } else {
            Ok(out)
        }
    }
}

/// Build what runs the scenario at `path` from what was staged; with a
/// `salt`, its host keeps prefix states (the staged ones found, new ones
/// out through `prefix_keep`).
fn prepare(
    staged: Staged,
    path: &str,
    image_label: &str,
    seed: Option<u64>,
    salt: Option<&str>,
) -> Result<Prepared, String> {
    let Staged {
        bundle,
        image,
        boot,
        font,
        inputs,
        prefixes,
    } = staged;
    let mut scenario = bundle.load(path)?;
    let model = scenario
        .model
        .clone()
        .ok_or("no model: the scenario has no `model <id>`")?;
    let image = image.ok_or("no image was given for the run")?;
    let font = match (&scenario.font, font) {
        (_, Some(t)) => Some(Font::parse(&t).map_err(|e| format!("glyph font: {e}"))?),
        (Some(name), None) => {
            return Err(format!(
                "this scenario reads the screen with the glyph font {name:?}, which is not in \
                 the page: pick the file (learned with `wltemu glyphs learn`) in the font box"
            ));
        }
        (None, None) => None,
    };
    if seed.is_some() {
        scenario.seed = seed;
    }
    let mut host = BundleHost::new(
        bundle,
        path,
        Box::new(|name, bytes| {
            // SAFETY: valid slices for the duration of the call.
            unsafe {
                host::file(
                    name.as_ptr(),
                    name.len() as u32,
                    bytes.as_ptr(),
                    bytes.len() as u32,
                )
            }
        }),
        // The runner reports log lines itself (`log` messages).
        Box::new(|_| {}),
        Some(Box::new(post)),
    );
    for (n, b) in inputs {
        host.add_input(&n, b);
    }
    if let Some(salt) = salt {
        host.set_prefixes(Prefixes {
            salt: salt.into(),
            found: prefixes,
            keep: Box::new(|name, bytes| {
                // SAFETY: valid slices for the duration of the call.
                unsafe {
                    host::prefix_keep(
                        name.as_ptr(),
                        name.len() as u32,
                        bytes.as_ptr(),
                        bytes.len() as u32,
                    )
                }
            }),
        });
    }
    // No resource packages in the browser yet: a `resources` header is
    // not resolved here (docs/automation.md).
    let driver = runner::open_driver(
        &scenario,
        &model,
        &image,
        boot.as_deref(),
        None,
        font,
        &mut host,
    )?;
    Ok(Prepared {
        scenario,
        model,
        image: image_label.into(),
        driver,
        host: Box::new(host),
    })
}

/// A run request's fields: path, image label, seed, salt.
struct Req {
    path: String,
    label: String,
    seed: Option<u64>,
    salt: Option<String>,
}

fn req_fields(req: &Value) -> Req {
    Req {
        path: req.get("path").str().unwrap_or("").to_string(),
        label: req.get("image").str().unwrap_or("image").to_string(),
        seed: match req.get("seed") {
            Value::Str(s) => s.trim().parse::<u64>().ok(),
            Value::Num(n) => Some(*n as u64),
            _ => None,
        },
        salt: req
            .get("prefix")
            .str()
            .filter(|s| !s.is_empty())
            .map(str::to_string),
    }
}

/// The names of the prefix states a run of what was staged would look up,
/// last `checkpoint` first ([`script::prefix_keys`], each salted with
/// [`script::prefix_name`]): the reply is `{"ok": [name, ...]}` (empty
/// without a `prefix` salt or a checkpoint) or `{"error": ...}`. `req` is
/// the run's ([`wltemu_scenario_run`]); what was staged stays staged.
///
/// # Safety
///
/// `ptr` must point at `len` initialised bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn wltemu_scenario_keys(ptr: *const u8, len: u32) -> u32 {
    // SAFETY: the caller guarantees `len` readable bytes at `ptr`.
    let req = unsafe { core::slice::from_raw_parts(ptr, len as usize) };
    let r = json::parse(req).and_then(|v| {
        let r = req_fields(&v);
        let Some(salt) = r.salt else {
            return Ok(Vec::new());
        };
        let staged = STAGED.with(|s| s.borrow().clone());
        let mut p = prepare(staged, &r.path, &r.label, r.seed, None)?;
        let keys = script::prefix_keys(&p.scenario, &mut p.driver, &mut *p.host)?;
        Ok(keys.iter().map(|k| script::prefix_name(&salt, k)).collect())
    });
    let mut o = String::new();
    match r {
        Ok(names) => {
            o.push_str("{\"ok\":[");
            for (i, n) in names.iter().enumerate() {
                if i > 0 {
                    o.push(',');
                }
                json::string(&mut o, n);
            }
            o.push_str("]}");
        }
        Err(e) => {
            o.push_str("{\"error\":");
            json::string(&mut o, &e);
            o.push('}');
        }
    }
    super::reply(o)
}

/// The build's identity for prefix state names: the FNV-1a 128 of the
/// module's bytes (`wltemu.wasm`, as the page fetched it), in hex, as the
/// reply: the CLI salts its names with its executable's the same way.
///
/// # Safety
///
/// `ptr` must point at `len` initialised bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn wltemu_build_salt(ptr: *const u8, len: u32) -> u32 {
    // SAFETY: the caller guarantees `len` readable bytes at `ptr`.
    let b = unsafe { core::slice::from_raw_parts(ptr, len as usize) };
    super::reply(alloc::format!("{:032x}", crate::wallet::state::fnv128(b)))
}

/// Run a scenario from what was staged; returns when it is over (its
/// messages went out through the imports, `done` last). `req` is
/// `{"id": n, "path": "...", "image": "<label>", "seed": "<n>"|null,
/// "speed": <virtual per wall, 0 = flat out>, "prefix": "<salt>"|null}`;
/// with a `prefix` salt, `checkpoint` steps resume from the staged prefix
/// states and keep new ones.
///
/// # Safety
///
/// `ptr` must point at `len` initialised bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn wltemu_scenario_run(ptr: *const u8, len: u32) {
    // SAFETY: the caller guarantees `len` readable bytes at `ptr`.
    let req = unsafe { core::slice::from_raw_parts(ptr, len as usize) };
    let sink: Arc<dyn Sink> = Arc::new(Page);
    let req = match json::parse(req) {
        Ok(v) => v,
        Err(e) => {
            sink.done(alloc::format!(
                "{{\"push\":\"run\",\"run\":0,\"event\":\"done\",\"passed\":false,\"error\":\"bad request: {}\"}}",
                e.replace('"', "'")
            ));
            return;
        }
    };
    let Req {
        path,
        label,
        seed,
        salt,
    } = req_fields(&req);
    let opts = Options {
        id: req.get("id").num().unwrap_or(1.0) as u64,
        seed,
        pace: req.get("speed").num().unwrap_or(0.0).max(0.0),
    };
    let staged = STAGED.with(|s| core::mem::take(&mut *s.borrow_mut()));
    runner::execute(sink, &path, opts, || {
        prepare(staged, &path, &label, seed, salt.as_deref())
    });
}

/// The page's scenario questions: `request` is `{"call": ..., ...}`:
///
/// - `list` `{"bundle": {path: text}}`: the listings ([`Bundle::list`]).
/// - `bootloader` `{"model": id, "note": "<the release's listing note>"}`:
///   the file `bootloader auto` means, as a path in Trezor's data tree
///   ([`crate::firmware::sources::trezor_bootloader_auto`]).
///
/// The reply is `{"ok": ...}` or `{"error": "..."}`.
pub fn call(request: &[u8]) -> String {
    let r = json::parse(request).and_then(|req| match req.get("call").str().unwrap_or("") {
        "list" => Bundle::from_value(req.get("bundle")).map(|b| listings_json(&b.list())),
        "bootloader" => {
            let id = req.get("model").str().unwrap_or("");
            let m =
                crate::catalog::model(id).ok_or_else(|| alloc::format!("{id}: unknown model"))?;
            let p = crate::firmware::sources::trezor_bootloader_auto(
                m.internal,
                req.get("note").str().unwrap_or(""),
            )?;
            let mut o = String::new();
            json::string(&mut o, &p);
            Ok(o)
        }
        c => Err(alloc::format!("unknown call {c:?}")),
    });
    match r {
        Ok(v) => alloc::format!("{{\"ok\":{v}}}"),
        Err(e) => {
            let mut o = String::from("{\"error\":");
            json::string(&mut o, &e);
            o.push('}');
            o
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn questions() {
        let r = call(
            br##"{"call":"list","bundle":{"a/x.wlt":"# X\nmodel trezor-t1b1\nfont f.glyphs\nrun 1s\n"}}"##,
        );
        assert!(
            r.starts_with("{\"ok\":[{\"path\":\"a/x.wlt\",\"title\":\"X\""),
            "{r}"
        );
        assert!(r.contains("\"font\":\"f.glyphs\""), "{r}");
        let r = call(br#"{"call":"bootloader","model":"trezor-t2t1","note":"bootloader 2.1.16"}"#);
        assert_eq!(r, r#"{"ok":"bootloader/t2t1/bootloader-t2t1-2.1.16.bin"}"#);
        assert!(call(br#"{"call":"bootloader","model":"nope","note":""}"#).contains("error"));
        assert!(call(br#"{"call":"x"}"#).contains("unknown call"));
    }

    /// The names of the prefix states a run looks up: salted with the
    /// request's `prefix`, none without one; what was staged stays staged.
    #[test]
    fn keys_name_the_prefix_states_a_run_looks_up() {
        let mut code = alloc::vec![0u8; 0x104];
        code[0..4].copy_from_slice(&0x2002_0000u32.to_le_bytes());
        code[4..8].copy_from_slice(&0x0801_0501u32.to_le_bytes());
        code[0x100..0x102].copy_from_slice(&[0xfe, 0xe7]);
        let mut img = alloc::vec![0u8; 1024];
        img[..4].copy_from_slice(b"TRZF");
        img[12..16].copy_from_slice(&(code.len() as u32).to_le_bytes());
        img[16..20].copy_from_slice(&[1, 99, 0, 0]);
        img[24..28].copy_from_slice(b"T1B1");
        img.extend_from_slice(&code);
        let mut b = Bundle::new();
        b.insert(
            "e/x.wlt",
            "model trezor-t1b1\nrun 1ms\ncheckpoint a\nrun 1ms\ncheckpoint b\n",
        );
        STAGED.with(|s| {
            *s.borrow_mut() = Staged {
                bundle: b,
                image: Some(img),
                ..Staged::default()
            }
        });
        let ask = |req: &str| {
            // SAFETY: a valid slice for the call.
            let n = unsafe { wltemu_scenario_keys(req.as_ptr(), req.len() as u32) };
            super::super::RESULT
                .with(|r| String::from_utf8(r.borrow()[..n as usize].to_vec()))
                .unwrap()
        };
        let r = ask(r#"{"path":"e/x.wlt","prefix":"0123456789abcdef0123"}"#);
        assert!(r.starts_with("{\"ok\":[\"0123456789abcdef-"), "{r}");
        assert_eq!(r.matches(',').count(), 1, "two checkpoints: {r}");
        assert_eq!(ask(r#"{"path":"e/x.wlt"}"#), "{\"ok\":[]}");
        assert!(ask(r#"{"path":"e/nope.wlt","prefix":"s"}"#).contains("error"));
        assert!(STAGED.with(|s| s.borrow().image.is_some()));
    }

    #[test]
    fn preparing_says_what_is_missing() {
        let mut b = Bundle::new();
        b.insert("t/x.wlt", "model trezor-t1b1\nfont t.glyphs\nrun 1s\n");
        let st = Staged {
            bundle: b.clone(),
            image: None,
            ..Staged::default()
        };
        assert!(
            prepare(st, "t/x.wlt", "", None, None)
                .unwrap_err()
                .contains("no image")
        );
        let st = Staged {
            bundle: b,
            image: Some(alloc::vec![0; 16]),
            ..Staged::default()
        };
        let e = prepare(st, "t/x.wlt", "", None, None).unwrap_err();
        assert!(e.contains("glyph font \"t.glyphs\""), "{e}");
    }
}
