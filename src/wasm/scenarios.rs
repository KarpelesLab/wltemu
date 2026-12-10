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
    /// Files the scenario reads by name (a `state` header's, and those its steps read).
    inputs: Vec<(String, Vec<u8>)>,
    /// Prefix states the page found, by name.
    prefixes: Vec<(String, Vec<u8>)>,
    /// The `resources` header's package.
    resources: Option<Vec<u8>>,
    /// Files the scenario names that the page could not supply, with why.
    missing: Vec<(String, String)>,
}

std::thread_local! {
    static STAGED: RefCell<Staged> = RefCell::new(Staged::default());
}

/// Stage an input of the next [`wltemu_scenario_run`]: `kind` 0 = a bundle
/// file (`name` its path, `data` its text), 1 = the image, 2 = the boot code
/// (empty: direct boot), 3 = the glyph font's text, 4 = a file the scenario
/// reads (`name` as it names it: a `state` header's, a file a step reads), 5 = a prefix state
/// (`name` as [`wltemu_scenario_keys`] gave it), 6 = the `resources`
/// header's package, 7 = a file the scenario names that the page could not
/// supply (`name` as the scenario names it, `data` why: a step that reads
/// it fails saying so), 9 = forget everything staged. The files of 4, 6
/// and 7 are the ones the `needs` question lists ([`call`]).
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
            6 => s.resources = Some(data.to_vec()),
            7 => s
                .missing
                .push((name.into(), String::from_utf8_lossy(data).into_owned())),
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
        resources,
        missing,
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
    for (n, why) in missing {
        host.add_missing(&n, &why);
    }
    // The page gathers the package before the run (the `needs` question)
    // and fails the run itself, saying why, when it cannot.
    if let (Some(spec), None) = (&scenario.resources, &resources) {
        return Err(format!(
            "resources {spec}: the page supplied no resource package for the run"
        ));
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
    // The browser build has no JIT: a scenario's `engine jit` header runs
    // on the interpreter, and the run says so.
    let engine = runner::engine_for(None, &scenario);
    let (driver, engine) = runner::open_driver(
        &scenario,
        &model,
        &image,
        boot.as_deref(),
        resources.as_deref(),
        font,
        engine,
        &mut host,
    )?;
    Ok(Prepared {
        scenario,
        model,
        image: image_label.into(),
        driver,
        engine,
        host: Box::new(host),
        // The page keeps its fonts and final screens itself.
        font_file: None,
        final_png: None,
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
/// - `needs` `{"bundle", "extra": {path: text}|null, "path", "image": "<the
///   run's image spec>"|null}`: the files the run of the scenario at `path`
///   reads that the page must gather, as the CLI finds them in its firmware
///   cache or beside the scenario ([`needs`]); `extra` the includes it
///   gathered so far.
/// - `bootloader` `{"model": id, "note": "<the release's listing note>"}`:
///   the file `bootloader auto` means, as a path in Trezor's data tree
///   ([`crate::firmware::sources::trezor_bootloader_auto`]), or for one
///   wltemu makes `{"derived": {file, version, installer, on}}`
///   ([`crate::json::bootloader_auto`]).
///
/// The reply is `{"ok": ...}` or `{"error": "..."}`.
pub fn call(request: &[u8]) -> String {
    let r = json::parse(request).and_then(|req| match req.get("call").str().unwrap_or("") {
        "list" => Bundle::from_value(req.get("bundle")).map(|b| listings_json(&b.list())),
        "needs" => {
            let b = Bundle::from_value(req.get("bundle"))?;
            let extra = match req.get("extra") {
                Value::Null => Bundle::new(),
                v => Bundle::from_value(v)?,
            };
            needs(
                &b,
                &extra,
                req.get("path").str().unwrap_or(""),
                req.get("image").str(),
            )
        }
        "bootloader" => json::bootloader_auto(
            req.get("model").str().unwrap_or(""),
            req.get("note").str().unwrap_or(""),
        ),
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

/// The files a run of the scenario at `path` in `bundle` reads that a front
/// end with no firmware cache and no file system must gather first, as a
/// JSON array; `extra` holds the `include`d texts it gathered already (by
/// path in the bundle), `image` is the run's image spec (the scenario's
/// `image` when `None`, an upload when empty). The CLI reads the same files
/// from beside the scenario or its firmware cache. Each is `{"name": as the
/// scenario names it, "use", "line": n|null, "key": what the page stores a
/// chosen file under}`:
///
/// - `include`: a text the bundle does not hold ([`Bundle::load_gathering`];
///   `"path"` its path in the bundle, which is also its key, and
///   `"stored"`: whether `extra` held it). Listed first: until they are
///   gathered, the steps and headers in them are unknown, and without a
///   model so far the list stops there.
/// - `image`, `bootloader`, `resources`: a header's file (an `image` that is
///   not `fw:`, a `bootloader` that is not `none`, `direct`, `auto` or
///   `fw:`).
/// - `upload`, `card`, `camera`, `ckcc`, `btc`: what the steps read
///   ([`script::reads`], their `$` variables expanded where known before the
///   run; one known only when the step runs is listed with `"dynamic":
///   true`, and cannot be gathered). A name the bundle holds beside the
///   scenario is left out: the run reads it from there.
///
/// Keys other than an include's are `<model>/<name>`. What the page may
/// fetch a file from: `"published": {"version", "factory"}` for
/// `fw:VERSION` (the model's published image, as the CLI's cache resolves
/// it), or `"file", "url", "sha256"` for `resources auto`
/// ([`crate::firmware::sources::resources_auto`], the CLI's rule) and a
/// OneKey's `bootloader auto` with a published image
/// ([`crate::firmware::sources::onekey_bootloader_auto`]). Other names are
/// files only the user can choose.
pub fn needs(
    bundle: &Bundle,
    extra: &Bundle,
    path: &str,
    image: Option<&str>,
) -> Result<String, String> {
    use crate::drive::library::{dir_of, join};
    use crate::firmware::sources;
    let g = bundle.load_gathering(path, extra)?;
    let s = &g.scenario;
    let mut o = String::from("[");
    let sep = |o: &mut String| {
        if o.len() > 1 {
            o.push(',');
        }
    };
    let mut lacking = false;
    for (name, p, stored) in &g.includes {
        sep(&mut o);
        o.push_str("{\"name\":");
        json::string(&mut o, name);
        o.push_str(",\"use\":\"include\",\"line\":null,\"key\":");
        json::string(&mut o, p);
        o.push_str(",\"path\":");
        json::string(&mut o, p);
        o.push_str(&format!(",\"stored\":{stored}}}"));
        lacking |= !stored;
    }
    let model = match s.model.as_deref() {
        Some(m) => m,
        None if lacking => {
            o.push(']');
            return Ok(o);
        }
        None => return Err("no model: the scenario has no `model <id>`".into()),
    };
    let m = crate::catalog::model(model).ok_or_else(|| format!("{model}: unknown model"))?;
    let entry = |o: &mut String, name: &str, use_: &str, line: Option<usize>, key: &str| {
        sep(o);
        o.push_str("{\"name\":");
        json::string(o, name);
        o.push_str(",\"use\":");
        json::string(o, use_);
        match line {
            Some(l) => o.push_str(&format!(",\"line\":{l}")),
            None => o.push_str(",\"line\":null"),
        }
        o.push_str(",\"key\":");
        json::string(o, &format!("{model}/{key}"));
    };
    let published = |o: &mut String, name: &str| {
        if let Some((v, factory)) = sources::fw_spec(name) {
            o.push_str(",\"published\":{\"version\":");
            json::string(o, v);
            o.push_str(&format!(",\"factory\":{factory}}}"));
        }
    };
    // A header's file named by a path (the CLI reads it beside the scenario).
    let run_image = match image {
        Some("") => None,
        Some(i) => Some(i),
        None => s.image.as_deref(),
    };
    if let Some(spec) = run_image.filter(|i| sources::fw_spec(i).is_none()) {
        entry(&mut o, spec, "image", None, spec);
        o.push('}');
    }
    if let Some(spec) = s.bootloader.as_deref()
        && !matches!(spec, "none" | "direct" | "auto")
        && sources::fw_spec(spec).is_none()
    {
        entry(&mut o, spec, "bootloader", None, spec);
        o.push('}');
    }
    if let Some(spec) = s.resources.as_deref() {
        if spec == "auto" {
            let image = image.or(s.image.as_deref());
            let (version, _) = image
                .and_then(sources::fw_spec)
                .ok_or("`resources auto` needs a published image (`image fw:...`)")?;
            let p = sources::resources_auto(m, version)?;
            entry(&mut o, spec, "resources", None, &p.file);
            o.push_str(",\"file\":");
            json::string(&mut o, &p.file);
            o.push_str(",\"url\":");
            json::string(&mut o, &p.url);
            o.push_str(",\"sha256\":");
            match p.sha256 {
                Some(h) => json::string(&mut o, h),
                None => o.push_str("null"),
            }
        } else {
            entry(&mut o, spec, "resources", None, spec);
        }
        o.push('}');
    }
    // `bootloader auto` on a OneKey: a pinned file, as the CLI fetches it
    // (the page's own rules cover Trezor's and KeepKey's).
    if s.bootloader.as_deref() == Some("auto")
        && m.vendor == crate::catalog::Vendor::OneKey
        && image
            .or(s.image.as_deref())
            .and_then(sources::fw_spec)
            .is_some()
    {
        let (p, _) = sources::onekey_bootloader_auto(m)?;
        entry(&mut o, "auto", "bootloader", None, &p.file);
        o.push_str(",\"file\":");
        json::string(&mut o, &p.file);
        o.push_str(",\"url\":");
        json::string(&mut o, &p.url);
        o.push_str(",\"sha256\":");
        match p.sha256 {
            Some(h) => json::string(&mut o, h),
            None => o.push_str("null"),
        }
        o.push('}');
    }
    let dir = dir_of(path);
    for r in script::reads(s) {
        let beside = join(dir, &r.name);
        if r.known
            && beside
                .as_deref()
                .is_some_and(|p| bundle.get(p).is_some() || extra.get(p).is_some())
        {
            continue;
        }
        entry(&mut o, &r.name, r.step, Some(r.line), &r.name);
        if r.known {
            published(&mut o, &r.name);
        } else {
            o.push_str(",\"dynamic\":true");
        }
        o.push('}');
    }
    o.push(']');
    Ok(o)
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
        // One wltemu makes (the page runs `wltemu_derive_bootloader`).
        let r = call(
            br#"{"call":"bootloader","model":"trezor-t3t1","note":"bootloader 2.1.8 (as 2.8.3 names; 2.1.6 is not published; installed by wltemu)"}"#,
        );
        assert_eq!(
            r,
            r#"{"ok":{"derived":{"file":"bootloader-t3t1-2.1.8.bin","version":"2.1.8","installer":"2.8.3","on":"2.1.9"}}}"#
        );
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

    /// The files a run needs the page to gather: `trezor upload` names
    /// (each once, a `$` name left for the step), the `resources` package
    /// by the CLI's rule for the run's image version.
    #[test]
    fn needs_lists_uploads_and_resources() {
        let t = |s: &str, image: Option<&str>| {
            let mut b = Bundle::new();
            b.insert("x.wlt", s);
            needs(&b, &Bundle::new(), "x.wlt", image).unwrap_or_else(|e| format!("error: {e}"))
        };
        assert_eq!(
            t(
                "model trezor-t1b1\ntrezor upload fw:1.14.3\ntrezor upload fw:1.14.3\ntrezor upload x.bin\ntrezor upload $F\n",
                None
            ),
            r#"[{"name":"fw:1.14.3","use":"upload","line":2,"key":"trezor-t1b1/fw:1.14.3","published":{"version":"1.14.3","factory":false}},{"name":"x.bin","use":"upload","line":4,"key":"trezor-t1b1/x.bin"},{"name":"$F","use":"upload","line":5,"key":"trezor-t1b1/$F","dynamic":true}]"#
        );
        let touch = "model onekey-touch\nimage fw:4.12.0\nresources auto\nrun 1s\n";
        let r = t(touch, None);
        assert!(
            r.starts_with(r#"[{"name":"auto","use":"resources","line":null,"key":"onekey-touch/touch-res-4.12.0.zip","file":"touch-res-4.12.0.zip","url":"https://web.onekey-asset.com/"#),
            "{r}"
        );
        assert!(r.contains(r#""sha256":"0a8647cd"#), "{r}");
        // The run's image overrides the scenario's; an upload has no version.
        assert!(t(touch, Some("fw:4.13.0")).contains(r#""sha256":null"#));
        assert!(
            t("model onekey-touch\nresources auto\n", None).contains("needs a published image")
        );
        assert!(
            t("model trezor-t1b1\nimage fw:1.0\nresources auto\n", None)
                .contains("no `resources auto` rule")
        );
        assert_eq!(
            t("model onekey-touch\nresources res.zip\n", None),
            r#"[{"name":"res.zip","use":"resources","line":null,"key":"onekey-touch/res.zip"}]"#
        );
        assert_eq!(t("model trezor-t1b1\nrun 1s\n", None), "[]");
        // A OneKey's `bootloader auto`, for a published image only.
        let boot = "model onekey-touch\nimage fw:4.12.0\nbootloader auto\n";
        let r = t(boot, None);
        assert!(
            r.starts_with(r#"[{"name":"auto","use":"bootloader","line":null,"key":"onekey-touch/bootloader.2.5.2-Stable-0310-0fd4e6b.signed.bin""#),
            "{r}"
        );
        assert!(
            r.contains("https://gh-release.tibane.net/OneKeyHQ/firmware/touch/v4.10.0/"),
            "{r}"
        );
        assert_eq!(t(boot, Some("")), "[]");
        assert_eq!(
            t("model trezor-t2t1\nimage fw:2.8.0\nbootloader auto\n", None),
            "[]"
        );
        let r = call(
            br#"{"call":"needs","bundle":{"a/x.wlt":"model trezor-t1b1\ntrezor upload fw:2\n"},"path":"a/x.wlt","image":null}"#,
        );
        assert!(r.starts_with(r#"{"ok":[{"name":"fw:2""#), "{r}");
    }

    /// Includes the bundle lacks come first (and alone while the model is
    /// unknown); then headers' files named by paths, and every file a step
    /// reads, variables expanded as the CLI's run expands them; a file
    /// bundled beside the scenario is not asked for.
    #[test]
    fn needs_lists_includes_headers_and_step_files() {
        let mut b = Bundle::new();
        b.insert(
            "c/x.wlt",
            "include private.inc\nimage my.bin\nbootloader boot.bin\n\
             env DIR cards\nenv CARD $DIR/a.img\ncard insert $CARD\ncard insert blank\n\
             card put t.psbt ../shared/u.psbt\ncard put b.7z ckcc:backup\ncamera seed.png\n\
             camera qr $NOPE\nckcc sign-psbt bundled.psbt\nckcc enroll ms.txt\nckcc restore\n\
             ckcc restore b.7z flag 1\nckcc msck ms.txt\ncapture W screen\ncamera $W.png\n\
             btc multisig-address ${DIR}/ms2.txt 0/0 bc1q\n",
        );
        b.insert("c/bundled.psbt", "cHNidP8B");
        let none = Bundle::new();
        assert_eq!(
            needs(&b, &none, "c/x.wlt", None).unwrap(),
            r#"[{"name":"private.inc","use":"include","line":null,"key":"c/private.inc","path":"c/private.inc","stored":false}]"#
        );
        let mut extra = Bundle::new();
        extra.insert("c/private.inc", "model coldcard-mk4\nrun 1s\n");
        let r = needs(&b, &extra, "c/x.wlt", None).unwrap();
        let v = json::parse(r.as_bytes()).unwrap();
        let Value::Arr(items) = v else { panic!("{r}") };
        let got: Vec<(String, String, String)> = items
            .iter()
            .map(|i| {
                (
                    i.get("use").str().unwrap().to_string(),
                    i.get("name").str().unwrap().to_string(),
                    i.get("key").str().unwrap().to_string(),
                )
            })
            .collect();
        let want: Vec<(String, String, String)> = [
            ("include", "private.inc", "c/private.inc"),
            ("image", "my.bin", "coldcard-mk4/my.bin"),
            ("bootloader", "boot.bin", "coldcard-mk4/boot.bin"),
            ("card", "cards/a.img", "coldcard-mk4/cards/a.img"),
            ("card", "../shared/u.psbt", "coldcard-mk4/../shared/u.psbt"),
            ("camera", "seed.png", "coldcard-mk4/seed.png"),
            ("ckcc", "ms.txt", "coldcard-mk4/ms.txt"),
            ("ckcc", "b.7z", "coldcard-mk4/b.7z"),
            ("camera", "$W.png", "coldcard-mk4/$W.png"),
            ("btc", "cards/ms2.txt", "coldcard-mk4/cards/ms2.txt"),
        ]
        .iter()
        .map(|(a, b, c)| (a.to_string(), b.to_string(), c.to_string()))
        .collect();
        assert_eq!(got, want, "{r}");
        assert!(r.contains(r#""stored":true"#), "{r}");
        assert!(
            r.contains(r#"{"name":"$W.png","use":"camera","line":18,"key":"coldcard-mk4/$W.png","dynamic":true}"#),
            "{r}"
        );
        assert!(
            r.contains(r#"{"name":"cards/a.img","use":"card","line":6,"#),
            "{r}"
        );
        // The run's image: an upload names none, `fw:` is the published one.
        let r = needs(&b, &extra, "c/x.wlt", Some("")).unwrap();
        assert!(!r.contains(r#""use":"image""#), "{r}");
        let r = needs(&b, &extra, "c/x.wlt", Some("fw:5.4.0")).unwrap();
        assert!(!r.contains(r#""use":"image""#), "{r}");
        let r = needs(&b, &extra, "c/x.wlt", Some("other.bin")).unwrap();
        assert!(r.contains(r#""name":"other.bin","use":"image""#), "{r}");
        // An include outside the bundle, and no model at all, are errors.
        b.insert("c/y.wlt", "include ../../z.inc\n");
        assert!(needs(&b, &none, "c/y.wlt", None).is_err());
        b.insert("c/z.wlt", "run 1s\n");
        assert!(
            needs(&b, &none, "c/z.wlt", None)
                .unwrap_err()
                .contains("no model")
        );
        // Through the page's call, with the gathered includes as `extra`.
        let r = call(
            br#"{"call":"needs","bundle":{"a/x.wlt":"include p.inc\n"},"extra":{"a/p.inc":"model trezor-t1b1\ncamera $F\nenv F pic.png\nenv F pic.png\ncamera $F\n"},"path":"a/x.wlt","image":null}"#,
        );
        assert_eq!(
            r,
            r#"{"ok":[{"name":"p.inc","use":"include","line":null,"key":"a/p.inc","path":"a/p.inc","stored":true},{"name":"$F","use":"camera","line":1,"key":"trezor-t1b1/$F","dynamic":true},{"name":"pic.png","use":"camera","line":1,"key":"trezor-t1b1/pic.png"}]}"#
        );
    }

    /// The repository's scenarios as the page bundles them (web/vite.config.js:
    /// `.wlt`, `.inc`, `.psbt`, `.txt`): the text files beside them are
    /// read from the bundle, not asked for; no include is missing.
    #[test]
    fn repository_scenarios_need_no_bundled_file() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("scenarios");
        let mut b = Bundle::new();
        fn walk(root: &std::path::Path, dir: &std::path::Path, b: &mut Bundle) {
            for e in std::fs::read_dir(dir).unwrap().flatten() {
                let p = e.path();
                let ext = p.extension().and_then(|x| x.to_str()).unwrap_or("");
                if p.is_dir() {
                    walk(root, &p, b);
                } else if ["wlt", "inc", "psbt", "txt"].contains(&ext) {
                    let rel = p.strip_prefix(root).unwrap().to_string_lossy();
                    b.insert(
                        &rel.replace('\\', "/"),
                        &std::fs::read_to_string(&p).unwrap(),
                    );
                }
            }
        }
        walk(&root, &root, &mut b);
        let none = Bundle::new();
        let mut checked = 0;
        for l in b.list() {
            // `resources auto` on an upload has no release: not this test's.
            let Ok(r) = needs(&b, &none, &l.path, Some("")) else {
                continue;
            };
            assert!(!r.contains(r#""use":"include""#), "{}: {r}", l.path);
            for f in ["unsigned.psbt", "multisig.psbt", "multisig.txt"] {
                assert!(!r.contains(&format!("\"name\":\"{f}\"")), "{}: {r}", l.path);
            }
            checked += 1;
        }
        assert!(checked > 50, "{checked}");
        let r = needs(&b, &none, "coldcard-mk3/usb-multisig.wlt", Some("")).unwrap();
        assert_eq!(r, "[]");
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
        let mut b = Bundle::new();
        b.insert("t/r.wlt", "model onekey-touch\nresources auto\nrun 1s\n");
        let st = Staged {
            bundle: b,
            image: Some(alloc::vec![0; 16]),
            ..Staged::default()
        };
        let e = prepare(st, "t/r.wlt", "", None, None).unwrap_err();
        assert!(e.contains("supplied no resource package"), "{e}");
    }
}
