//! `wltemu fw list|fetch`: the native firmware fetcher and its cache.
//!
//! Same sources and trust model as the web UI (`web/src/firmware/index.js`,
//! docs/firmware.md): every list carries a SHA-256 per file from a source we
//! trust, and every download is checked against it before the emulator sees
//! a byte. The hosts that deliver the bytes are not trusted.
//!
//! - Coldcard: Coinkite's `signatures.txt`, its clearsigned PGP signature
//!   checked against the pinned key ([`super::pgp`]) on **every** read, cached
//!   or not; only the signed text is used.
//! - GitHub releases (CatCard, OneKey): the API's per-asset `digest` (an asset
//!   without one, from before mid-2025, is unverified: first-seen); bytes
//!   through the gh-release proxy.
//! - Trezor: `releases.json`, from Trezor's `trezor/data` GitHub repository
//!   first and data.trezor.io as the fallback (lists and images); no checksum
//!   is published, so these images are **unverified**. The first download's SHA-256 is recorded beside it, so a
//!   cached copy that changes is still caught.
//!
//! Cache layout, under `$XDG_CACHE_HOME/wltemu/fw` (or `~/.cache/wltemu/fw`,
//! or `--cache DIR`):
//!
//! ```text
//! lists/<name>             raw lists, refreshed after an hour; a stale copy
//!                          is used (with a warning) when the network fails
//! files/<source>/<file>    images; SHA-256-checked on every read
//! files/<source>/<file>.sha256   only for unverified sources (first seen)
//! ```

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use purecrypto::hash::sha256;
use wltemu::catalog::{self, FirmwareSource, Model};
use wltemu::firmware::sources;
use wltemu::serve::firmware::{Fetched, Listed, Published};

use super::pgp;
use wltemu::http;
use wltemu::json as jsonv;

const LIST_MAX_AGE: Duration = Duration::from_secs(3600);

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// One published image.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// Short source id: `coinkite`, `catcard`, `onekey`, `trezor`.
    pub source: String,
    /// The version (`3.0.6`, `5.4.5`, `1.14.3`).
    pub version: String,
    /// A Coldcard `-factory` image (carries the bootloader).
    pub factory: bool,
    /// File name.
    pub file: String,
    /// Release date, `YYYY-MM-DD`, or empty.
    pub date: String,
    /// Where the bytes come from.
    pub url: String,
    /// The same file elsewhere, tried in order when `url` fails.
    pub mirrors: Vec<String>,
    /// The SHA-256 from a trusted list, or `None` (unverified).
    pub sha256: Option<String>,
    /// `edge`, `btc`, `pre`, `bootloader 1.8.0`...
    pub note: String,
}

impl Entry {
    /// `3.0.6`, `5.4.5 (factory)`.
    pub fn label(&self) -> String {
        if self.factory {
            format!("{} (factory)", self.version)
        } else {
            self.version.clone()
        }
    }
}

/// The firmware cache.
#[derive(Debug, Clone)]
pub struct Cache {
    pub root: PathBuf,
}

impl Cache {
    /// `--cache DIR`, else `$XDG_CACHE_HOME/wltemu/fw`, else
    /// `~/.cache/wltemu/fw`.
    pub fn new(over: Option<&str>) -> Cache {
        let root = match over {
            Some(p) => PathBuf::from(p),
            None => std::env::var_os("XDG_CACHE_HOME")
                .filter(|v| !v.is_empty())
                .map(PathBuf::from)
                .or_else(|| std::env::var_os("HOME").map(|h| Path::new(&h).join(".cache")))
                .unwrap_or_else(|| PathBuf::from(".cache"))
                .join("wltemu")
                .join("fw"),
        };
        Cache { root }
    }

    /// A list, from the cache when fresh, else the network, else a stale
    /// cached copy.
    fn list(
        &self,
        name: &str,
        urls: &[String],
        headers: &[(&str, &str)],
        warn: &mut Vec<String>,
    ) -> Result<Vec<u8>, String> {
        let path = self.root.join("lists").join(name);
        let age = std::fs::metadata(&path)
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| SystemTime::now().duration_since(t).ok());
        if age.is_some_and(|a| a < LIST_MAX_AGE)
            && let Ok(b) = std::fs::read(&path)
        {
            return Ok(b);
        }
        match http::get_any(urls, headers) {
            Ok((b, _)) => {
                write_atomic(&path, &b)?;
                Ok(b)
            }
            Err(e) => match std::fs::read(&path) {
                Ok(b) => {
                    warn.push(format!("{e}; using the cached copy of {name}"));
                    Ok(b)
                }
                Err(_) => Err(e),
            },
        }
    }

    fn file_path(&self, e: &Entry) -> PathBuf {
        self.root.join("files").join(&e.source).join(&e.file)
    }
}

fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let dir = path.parent().ok_or("bad cache path")?;
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    // Unique per writer: `wltemu serve` fetches on several threads at once.
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let tmp = path.with_extension(format!("tmp{}-{n}", std::process::id()));
    std::fs::write(&tmp, bytes).map_err(|e| format!("{}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, path).map_err(|e| format!("{}: {e}", path.display()))
}

/// Board tags in Coinkite file names that run on a model (as the web UI).
fn coldcard_boards(model: &Model) -> &'static [&'static str] {
    match model.internal {
        "mk3" => &["", "mk3"],
        "mk4" => &["mk4", "mk"],
        "mk5" => &["mk"],
        "q1" => &["q1"],
        _ => &[],
    }
}

fn coldcard_list(
    cache: &Cache,
    model: &Model,
    warn: &mut Vec<String>,
) -> Result<Vec<Entry>, String> {
    let key = pgp::read_public_key(pgp::COINKITE_KEY)?;
    if key.fingerprint != sources::COINKITE_KEY_FINGERPRINT {
        return Err("the pinned Coinkite key does not match its fingerprint".into());
    }
    let name = "coldcard-signatures.txt";
    let url = [sources::COLDCARD_SIGNATURES_URL.to_string()];
    let raw = cache.list(name, &url, &[], warn)?;
    let text = match pgp::verify_clearsigned(&String::from_utf8_lossy(&raw), &key) {
        Ok(t) => t,
        Err(_) => {
            // A cached copy that no longer verifies is dropped and fetched
            // again, once; a fresh copy that fails is refused.
            let _ = std::fs::remove_file(cache.root.join("lists").join(name));
            let raw = cache.list(name, &url, &[], warn)?;
            pgp::verify_clearsigned(&String::from_utf8_lossy(&raw), &key).map_err(|e| {
                format!("Coinkite's signed list failed its check, nothing from it is offered: {e}")
            })?
        }
    };
    let boards = coldcard_boards(model);
    let mut out = Vec::new();
    for line in text.lines() {
        let mut w = line.split_whitespace();
        let (Some(sha), Some(file)) = (w.next(), w.next()) else {
            continue;
        };
        let file = file.trim_start_matches('*');
        if sha.len() != 64 || !sha.bytes().all(|b| b.is_ascii_hexdigit()) {
            continue;
        }
        let Some(n) = sources::parse_coldcard_name(file) else {
            continue;
        };
        if !boards.contains(&n.board) {
            continue;
        }
        let edge = n.version.ends_with('X');
        let line_dir = if n.board == "q1" { "q1" } else { "mk" };
        let dir = if edge {
            format!("edge-{line_dir}")
        } else {
            line_dir.to_string()
        };
        out.push(Entry {
            source: "coinkite".into(),
            version: n.version.into(),
            factory: n.factory,
            file: file.into(),
            date: n.timestamp.get(..10).unwrap_or("").into(),
            url: sources::coldcard_image_url(&dir, file),
            mirrors: Vec::new(),
            sha256: Some(sha.to_ascii_lowercase()),
            note: if edge { "edge".into() } else { String::new() },
        });
    }
    // Newest release first, its `-factory` build before the plain one that
    // needs it (`sources::coldcard_order`, as the page orders its own list).
    let files: Vec<&str> = out.iter().map(|e| e.file.as_str()).collect();
    let order = sources::coldcard_order(&files);
    let mut slots: Vec<Option<Entry>> = out.into_iter().map(Some).collect();
    Ok(order.into_iter().filter_map(|i| slots[i].take()).collect())
}

fn github_list(
    cache: &Cache,
    label: &str,
    repo: &str,
    prefix: &str,
    warn: &mut Vec<String>,
) -> Result<Vec<Entry>, String> {
    let name = format!("github-{}.json", repo.replace('/', "-"));
    let raw = cache.list(
        &name,
        &[sources::github_releases_url(repo)],
        &[("Accept", "application/vnd.github+json")],
        warn,
    )?;
    let rel = jsonv::parse(&raw)?;
    let mut out = Vec::new();
    for r in rel.arr() {
        if r.get("draft").truthy() {
            continue;
        }
        let tag = r.get("tag_name").str().unwrap_or("");
        let version = tag
            .rsplit('/')
            .next()
            .unwrap_or(tag)
            .trim_start_matches('v')
            .trim_end_matches("-btc")
            .to_string();
        let assets = r.get("assets").arr();
        // Encrypted SE apps are not MCU firmware; an image published with
        // one appended stands for its bare image only where that is missing
        // or damaged (`sources::mcu_assets`).
        let sized: Vec<(&str, u64)> = assets
            .iter()
            .map(|a| {
                let n = a.get("name").str().unwrap_or("");
                (n, a.get("size").num().unwrap_or(0.0) as u64)
            })
            .collect();
        let offer = sources::mcu_assets(&sized);
        for (a, _) in assets.iter().zip(offer).filter(|(_, o)| *o) {
            let an = a.get("name").str().unwrap_or("");
            let digest = a
                .get("digest")
                .str()
                .and_then(|d| d.strip_prefix("sha256:"))
                .filter(|d| d.len() == 64);
            // GitHub gives a digest from mid-2025 on; an older asset is
            // offered unverified, its first-seen SHA-256 pinned (as for
            // Trezor and KeepKey).
            let Some(flavour) = sources::asset_flavour(prefix, an) else {
                continue;
            };
            let flavour = flavour.trim_end_matches(".dfu").trim_end_matches(".bin");
            let has = |w: &str| flavour.split('-').any(|p| p == w);
            let mut notes = Vec::new();
            if digest.is_none() {
                notes.push("unverified");
            }
            if has("bitcoin") || an.contains("-btc-") || tag.ends_with("-btc") {
                notes.push("btc");
            }
            if has("games") {
                notes.push("games");
            }
            if r.get("prerelease").truthy() {
                notes.push("pre");
            }
            out.push(Entry {
                source: label.to_ascii_lowercase(),
                version: version.clone(),
                factory: false,
                file: an.into(),
                date: r
                    .get("published_at")
                    .str()
                    .unwrap_or("")
                    .get(..10)
                    .unwrap_or("")
                    .into(),
                url: sources::github_asset_url(repo, tag, an),
                mirrors: Vec::new(),
                sha256: digest.map(|d| d.to_ascii_lowercase()),
                note: notes.join(" "),
            });
        }
    }
    Ok(out)
}

fn trezor_list(cache: &Cache, slug: &str, warn: &mut Vec<String>) -> Result<Vec<Entry>, String> {
    let raw = cache.list(
        &format!("trezor-{slug}.json"),
        &sources::trezor_releases_urls(slug),
        &[],
        warn,
    )?;
    let rel = jsonv::parse(&raw)?;
    // A release that names no bootloader (on the Model T, 2.1.1 to 2.5.3)
    // gets the one the nearest later release names, one that names an
    // unpublished one the nearest earlier (or later) release's (the
    // library's rule, the page's too). `bootloader auto` reads it back from
    // the note.
    Ok(sources::trezor_releases(slug, &rel)
        .into_iter()
        .map(|r| {
            // GitHub's LFS host first, data.trezor.io as the fallback.
            let [url, mirror] = sources::trezor_data_urls(&r.url);
            Entry {
                source: "trezor".into(),
                file: r.url.rsplit('/').next().unwrap_or(&r.url).into(),
                date: String::new(),
                url,
                mirrors: vec![mirror],
                sha256: None,
                note: format!("unverified; {}", r.note()),
                factory: false,
                version: r.version,
            }
        })
        .collect())
}

/// KeepKey's GitHub releases ([`sources::keepkey_release_entries`]): the
/// list from the API, the bytes through the proxy with GitHub itself as the
/// mirror; GitHub's digest where the asset has one, else unverified
/// (first-seen SHA-256, as for Trezor).
fn keepkey_list(cache: &Cache, repo: &str, warn: &mut Vec<String>) -> Result<Vec<Entry>, String> {
    let name = format!("github-{}.json", repo.replace('/', "-"));
    let raw = cache.list(
        &name,
        &[sources::github_releases_url(repo)],
        &[("Accept", "application/vnd.github+json")],
        warn,
    )?;
    let rel = jsonv::parse(&raw)?;
    Ok(sources::keepkey_release_entries(&rel)
        .into_iter()
        .map(|r| {
            let mut note = Vec::new();
            if r.digest.is_none() {
                note.push("unverified");
            }
            if r.btc {
                note.push("btc");
            }
            if r.pre {
                note.push("pre");
            }
            Entry {
                source: "keepkey".into(),
                url: sources::github_asset_url(repo, &r.tag, &r.asset),
                mirrors: vec![sources::github_download_url(repo, &r.tag, &r.asset)],
                file: r.file,
                version: r.version,
                factory: false,
                date: r.date,
                sha256: r.digest,
                note: note.join(" "),
            }
        })
        .collect())
}

/// The images one of the model's sources (an entry of its catalog
/// `firmware`) lists.
pub fn list_source(
    cache: &Cache,
    model: &Model,
    src: &FirmwareSource,
    warn: &mut Vec<String>,
) -> Result<Vec<Entry>, String> {
    match *src {
        FirmwareSource::ColdcardArchive { .. } => coldcard_list(cache, model, warn),
        FirmwareSource::GithubReleases {
            label,
            repo,
            prefix,
        } => github_list(cache, label, repo, prefix, warn),
        FirmwareSource::TrezorData { slug } => trezor_list(cache, slug, warn),
        FirmwareSource::KeepKeyReleases { repo } => keepkey_list(cache, repo, warn),
    }
}

/// Every image the model's sources list, vendor first. Sources that fail are
/// reported in `warn`; an error only if every source failed.
pub fn list(cache: &Cache, model: &Model, warn: &mut Vec<String>) -> Result<Vec<Entry>, String> {
    let mut out = Vec::new();
    let mut errors = Vec::new();
    for src in model.firmware {
        match list_source(cache, model, src, warn) {
            Ok(v) => out.extend(v),
            Err(e) => errors.push(e),
        }
    }
    if out.is_empty() && !errors.is_empty() {
        return Err(errors.join("; "));
    }
    warn.extend(errors);
    Ok(out)
}

/// The entry `want` names: a file name, or a version (the vendor's own image
/// first; `factory` picks the `-factory` image; `source` narrows the source).
pub fn find<'a>(
    entries: &'a [Entry],
    want: &str,
    factory: bool,
    source: Option<&str>,
) -> Option<&'a Entry> {
    let ok_src = |e: &&Entry| source.is_none_or(|s| e.source.eq_ignore_ascii_case(s));
    entries
        .iter()
        .filter(ok_src)
        .find(|e| e.file == want)
        .or_else(|| {
            let same = |e: &&Entry| {
                e.version.trim_start_matches('v') == want.trim_start_matches('v')
                    && e.factory == factory
            };
            // A version names the release's full build: a Bitcoin-only one
            // (OneKey lists `pro.4.21.0-Stable-btc-…` first) only when it is
            // the one there is; it is asked for by its file name.
            let plain = |e: &&Entry| !e.note.split(' ').any(|n| n == "btc");
            entries
                .iter()
                .filter(ok_src)
                .filter(same)
                .find(plain)
                .or_else(|| entries.iter().filter(ok_src).find(same))
        })
}

/// The image's bytes: from the cache (checked), or downloaded (checked) and
/// cached.
pub fn fetch(cache: &Cache, e: &Entry) -> Result<(PathBuf, Vec<u8>), String> {
    let path = cache.file_path(e);
    let side = path.with_file_name(format!("{}.sha256", e.file));
    let expected = match &e.sha256 {
        Some(s) => Some(s.clone()),
        None => std::fs::read_to_string(&side)
            .ok()
            .map(|s| s.trim().to_string()),
    };
    if let Ok(b) = std::fs::read(&path) {
        let got = hex(&sha256(&b));
        match &expected {
            Some(x) if *x == got => return Ok((path, b)),
            Some(x) => {
                // Not what the list says: never use it; fetch again.
                eprintln!(
                    "{}: cached copy has SHA-256 {got}, expected {x}; discarding it",
                    path.display()
                );
                let _ = std::fs::remove_file(&path);
            }
            None => {}
        }
    }
    let urls: Vec<String> = std::iter::once(e.url.clone())
        .chain(e.mirrors.iter().cloned())
        .collect();
    let (b, from) = http::get_any(&urls, &[])?;
    if from > 0 {
        eprintln!("{}: fetched from the mirror {}", e.file, urls[from]);
    }
    let got = hex(&sha256(&b));
    if let Some(x) = &e.sha256
        && *x != got
    {
        return Err(format!(
            "{}: SHA-256 {got} does not match the list's {x}; refused",
            e.file
        ));
    }
    write_atomic(&path, &b)?;
    if e.sha256.is_none() {
        write_atomic(&side, format!("{got}\n").as_bytes())?;
    }
    Ok((path, b))
}

/// `bootloader auto` for a published Trezor image: the stock bootloader the
/// release's manifest names ([`sources::trezor_bootloader_auto`], the rule
/// the browser build follows too), from Trezor's data tree (GitHub first,
/// data.trezor.io as the fallback), cached and checked like an image
/// (first-seen SHA-256: Trezor publishes no checksum for it).
pub fn bootloader_auto(
    cache: &Cache,
    model: &Model,
    image: &Entry,
) -> Result<(Entry, Vec<u8>), String> {
    if model.vendor == catalog::Vendor::OneKey {
        return onekey_bootloader_auto(cache, model);
    }
    if model.vendor == catalog::Vendor::KeepKey {
        return keepkey_boot_auto(cache, image);
    }
    let path = sources::trezor_bootloader_auto(model.internal, &image.note)
        .map_err(|why| format!("{}: {why}", image.label()))?;
    let v = sources::note_bootloader(&image.note).unwrap_or_default();
    let slug = model.internal.to_ascii_lowercase();
    if let Some(d) = sources::trezor_derived_bootloader(&slug, v) {
        return derived_bootloader(cache, model, d);
    }
    let [url, mirror] = sources::trezor_data_urls(&path);
    let e = Entry {
        source: "trezor".into(),
        version: v.into(),
        factory: false,
        file: path.rsplit('/').next().unwrap_or(&path).to_string(),
        date: String::new(),
        url,
        mirrors: vec![mirror],
        sha256: None,
        note: String::new(),
    };
    let (_, b) = fetch(cache, &e)?;
    Ok((e, b))
}

/// A bootloader Trezor does not publish, as wltemu produces it
/// ([`sources::TREZOR_DERIVED_BOOTLOADERS`]): the firmware release
/// `d.installer` run on the published bootloader `d.on` until it has
/// installed the one it carries, read back out of the emulated flash
/// ([`wltemu::wallet::trezor::t3::installed_bootloader`]). Kept in the
/// firmware cache (`files/trezor/derived/`, never in the repository) with
/// its first-seen SHA-256 beside it, like a download; the install is run
/// again when the file is missing or does not match it.
pub fn derived_bootloader(
    cache: &Cache,
    model: &Model,
    d: &sources::DerivedBootloader,
) -> Result<(Entry, Vec<u8>), String> {
    let file = format!("bootloader-{}-{}.bin", d.slug, d.version);
    let e = Entry {
        source: "trezor/derived".into(),
        version: d.version.into(),
        factory: false,
        file: file.clone(),
        date: String::new(),
        url: String::new(),
        mirrors: Vec::new(),
        sha256: None,
        note: if d.on.is_empty() {
            format!(
                "carried by {} {}, inflated from its image",
                model.id, d.installer
            )
        } else {
            format!(
                "installed by {} {} over bootloader {}, read back from the emulated flash",
                model.id, d.installer, d.on
            )
        },
    };
    let path = cache.file_path(&e);
    let side = path.with_file_name(format!("{file}.sha256"));
    if let (Ok(b), Ok(want)) = (std::fs::read(&path), std::fs::read_to_string(&side))
        && hex(&sha256(&b)) == want.trim()
    {
        return Ok((e, b));
    }
    let mut warn = Vec::new();
    let v = list(cache, model, &mut warn)?;
    let inst = find(&v, d.installer, false, None)
        .ok_or_else(|| format!("{}: no published image {}", model.id, d.installer))?;
    let (_, inst_bytes) = fetch(cache, inst)?;
    // The bootloader it installs over: none for one the release carries;
    // published, or produced the same way (the table lists those first,
    // so this ends).
    let on_bytes = match sources::trezor_derived_bootloader(d.slug, d.on) {
        _ if d.on.is_empty() => Vec::new(),
        Some(under) => derived_bootloader(cache, model, under)?.1,
        None => {
            let [url, mirror] =
                sources::trezor_data_urls(&sources::trezor_bootloader_path(d.slug, d.on));
            let on = Entry {
                source: "trezor".into(),
                version: d.on.into(),
                factory: false,
                file: format!("bootloader-{}-{}.bin", d.slug, d.on),
                date: String::new(),
                url,
                mirrors: vec![mirror],
                sha256: None,
                note: String::new(),
            };
            fetch(cache, &on)?.1
        }
    };
    if d.on.is_empty() {
        eprintln!(
            "{file}: not published; inflating the one {} {} carries",
            model.id, d.installer
        );
    } else {
        eprintln!(
            "{file}: not published; running {} {} on bootloader {} to install it",
            model.id, d.installer, d.on
        );
    }
    let b = wltemu::wallet::trezor::t3::derived_bootloader(model.id, d, &inst_bytes, &on_bytes)
        .map_err(|why| format!("{file}: {} {}: {why}", model.id, d.installer))?;
    write_atomic(&path, &b)?;
    write_atomic(&side, format!("{}\n", hex(&sha256(&b))).as_bytes())?;
    eprintln!("{file}: {} bytes, kept in {}", b.len(), path.display());
    Ok((e, b))
}

/// `bootloader auto` on a OneKey: the Classic's stock bootloader, from the
/// one updater that carries it ([`sources::ONEKEY_CLASSIC_BOOT`]), or the
/// Touch's last published one ([`sources::ONEKEY_TOUCH_BOOT`]), each checked
/// against its pinned SHA-256. The 1S's image carries its own; the Pro's
/// bootloaders have no rule yet.
fn onekey_bootloader_auto(cache: &Cache, model: &Model) -> Result<(Entry, Vec<u8>), String> {
    let (p, version) = sources::onekey_bootloader_auto(model)?;
    let e = Entry {
        source: "onekey".into(),
        version: version.into(),
        factory: false,
        file: p.file,
        date: String::new(),
        url: p.url,
        mirrors: Vec::new(),
        sha256: p.sha256.map(String::from),
        note: String::new(),
    };
    let (_, b) = fetch(cache, &e)?;
    Ok((e, b))
}

/// `resources auto`: the OneKey Touch's resource package for the image's
/// version ([`sources::onekey_touch_resources`]), fetched from OneKey's
/// asset host and cached like an image (checked against the pinned SHA-256
/// where there is one, otherwise the first-seen one).
pub fn resources_auto(
    cache: &Cache,
    model: &Model,
    image: &Entry,
) -> Result<(Entry, Vec<u8>), String> {
    let p = sources::resources_auto(model, &image.version)?;
    let e = Entry {
        source: "onekey".into(),
        version: image.version.clone(),
        factory: false,
        file: p.file,
        date: String::new(),
        url: p.url,
        mirrors: Vec::new(),
        sha256: p.sha256.map(String::from),
        note: String::new(),
    };
    let (_, b) = fetch(cache, &e)?;
    Ok((e, b))
}

/// `bootloader auto` for a KeepKey release: its bootstrap, bootloader and
/// variant ([`sources::keepkey_boot`]), each fetched, SHA-256-checked
/// against the pinned digest and cached like an image, then concatenated
/// (what `wallet::open_with` takes for a KeepKey).
fn keepkey_boot_auto(cache: &Cache, image: &Entry) -> Result<(Entry, Vec<u8>), String> {
    let files = sources::keepkey_boot(&image.version).ok_or_else(|| {
        format!(
            "{}: no published bootloader known to run it (KeepKey 5.1 to 5.4; docs/wallets/keepkey.md, *Firmware before 6.1*)",
            image.label()
        )
    })?;
    let mut all = Vec::new();
    let mut names = Vec::new();
    for f in files {
        let e = Entry {
            source: "keepkey".into(),
            version: String::new(),
            factory: false,
            file: f.file.into(),
            date: String::new(),
            url: f.url.into(),
            mirrors: Vec::new(),
            sha256: Some(f.sha256.into()),
            note: String::new(),
        };
        let (_, b) = fetch(cache, &e)?;
        all.extend_from_slice(&b);
        names.push(f.file);
    }
    let e = Entry {
        source: "keepkey".into(),
        version: String::new(),
        factory: false,
        file: names.join("+"),
        date: String::new(),
        url: String::new(),
        mirrors: Vec::new(),
        sha256: None,
        note: String::new(),
    };
    Ok((e, all))
}

/// `wltemu serve`'s published firmware ([`wltemu::serve::firmware`]): this
/// fetcher and its cache, exactly as `wltemu fw` uses them.
impl wltemu::serve::Firmware for Cache {
    fn list(&self, model: &'static Model, source: usize) -> Result<Listed, String> {
        let src = model.firmware.get(source).ok_or("no such source")?;
        let mut warnings = Vec::new();
        let versions = list_source(self, model, src, &mut warnings)?
            .into_iter()
            .map(|e| Published {
                needs_factory: sources::coldcard_needs_factory(&e.file),
                label: e.label(),
                file: e.file,
                date: e.date,
                // `sha256: null` already says it is unverified (the page
                // marks it so); the note keeps the rest.
                note: page_note(&e.note),
                sha256: e.sha256,
            })
            .collect();
        Ok(Listed { versions, warnings })
    }

    fn fetch(
        &self,
        model: &'static Model,
        source: usize,
        file: &str,
        bootloader: bool,
    ) -> Result<Fetched, String> {
        let src = model.firmware.get(source).ok_or("no such source")?;
        let mut warn = Vec::new();
        let list = list_source(self, model, src, &mut warn)?;
        // Only a listed file: the name never becomes a path or URL of its own.
        let e = list
            .iter()
            .find(|e| e.file == file)
            .ok_or_else(|| format!("{}: {file:?} is not listed", model.id))?;
        let (_, bytes) = fetch(self, e)?;
        let (boot, boot_verified) = if bootloader {
            let (b, bb) = bootloader_auto(self, model, e)?;
            // A KeepKey's parts are each pinned (its entry, their
            // concatenation, has no digest of its own).
            let pinned = b.sha256.is_some() || model.vendor == catalog::Vendor::KeepKey;
            (Some((b.file, bb)), pinned)
        } else {
            (None, false)
        };
        Ok(Fetched {
            label: e.label(),
            file: e.file.clone(),
            sha256: hex(&sha256(&bytes)),
            verified: e.sha256.is_some(),
            note: page_note(&e.note),
            bytes,
            boot,
            boot_verified,
        })
    }
}

/// A listing note as the page shows it beside the version: without the
/// `unverified` the CLI's list prints (`unverified; bootloader 1.12.2`,
/// `unverified btc`), and its words joined as the page's own lists join
/// them (`btc · pre`).
fn page_note(note: &str) -> String {
    let rest = note.strip_prefix("unverified").unwrap_or(note);
    let rest = rest.trim_start_matches([';', ' ']);
    if rest.starts_with("bootloader") {
        rest.into()
    } else {
        rest.split_whitespace().collect::<Vec<_>>().join(" · ")
    }
}

fn model_arg(id: &str) -> Result<&'static Model, String> {
    catalog::model(id).ok_or_else(|| format!("{id}: unknown model (see `wltemu models`)"))
}

/// Pull `--name value` out of `args`.
pub fn take_opt(args: &mut Vec<String>, name: &str) -> Option<String> {
    let i = args.iter().position(|a| a == name)?;
    if i + 1 >= args.len() {
        args.remove(i);
        return None;
    }
    args.remove(i);
    Some(args.remove(i))
}

/// Pull a `--flag` out of `args`.
pub fn take_flag(args: &mut Vec<String>, name: &str) -> bool {
    match args.iter().position(|a| a == name) {
        Some(i) => {
            args.remove(i);
            true
        }
        None => false,
    }
}

/// `wltemu fw ...`
pub fn main(mut args: Vec<String>) -> Result<(), String> {
    let cache = Cache::new(take_opt(&mut args, "--cache").as_deref());
    let factory = take_flag(&mut args, "--factory");
    let with_boot = take_flag(&mut args, "--bootloader");
    let source = take_opt(&mut args, "--source");
    let mut warn = Vec::new();
    let r = match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["list", model] => {
            let m = model_arg(model)?;
            let v = list(&cache, m, &mut warn)?;
            for e in v
                .iter()
                .filter(|e| source.as_deref().is_none_or(|s| e.source.eq_ignore_ascii_case(s)))
            {
                // A plain Mk4/Mk5/Q build boots only on the bootloader its
                // release's `--factory` build (or another factory image) leaves in flash.
                let needs = if sources::coldcard_needs_factory(&e.file) {
                    if e.note.is_empty() { "needs a factory image first" } else { "; needs a factory image first" }
                } else {
                    ""
                };
                println!(
                    "{:<9} {:<18} {:<10} {:<10} {:<58} {}{needs}",
                    e.source,
                    e.label(),
                    e.date,
                    if e.sha256.is_some() { "verified" } else { "UNVERIFIED" },
                    e.file,
                    e.note
                );
            }
            Ok(())
        }
        ["fetch", model, version] => {
            let m = model_arg(model)?;
            let v = list(&cache, m, &mut warn)?;
            let e = find(&v, version, factory, source.as_deref()).ok_or_else(|| {
                format!("{model}: no image {version:?}{} (see `wltemu fw list {model}`)", if factory { " (factory)" } else { "" })
            })?;
            let (path, b) = fetch(&cache, e)?;
            eprintln!(
                "{} {} bytes, SHA-256 {} {}",
                e.file,
                b.len(),
                hex(&sha256(&b)),
                if e.sha256.is_some() { "(matches the trusted list)" } else { "(UNVERIFIED: no published checksum)" }
            );
            println!("{}", path.display());
            if with_boot {
                // The boot code `bootloader auto` would use, saved beside
                // the image, for `WLTEMU_BOOTLOADER` and tests.
                let (b, bytes) = bootloader_auto(&cache, m, e)?;
                let out = path.with_file_name(format!("{}.boot", e.file));
                write_atomic(&out, &bytes)?;
                eprintln!("boot code: {} ({} bytes)", b.file, bytes.len());
                println!("{}", out.display());
            }
            Ok(())
        }
        ["installed-bootloader", model, version, on, out] => {
            // A bring-up aid: the bootloader the Safe 5 / Safe 3 rev. B
            // release `version` installs over the bootloader file `on`, as
            // `bootloader auto` produces the ones in
            // `TREZOR_DERIVED_BOOTLOADERS`. Written to `out`, which must be
            // outside the repository (it is the vendor's code).
            let m = model_arg(model)?;
            let v = list(&cache, m, &mut warn)?;
            let e = find(&v, version, false, None)
                .ok_or_else(|| format!("{model}: no image {version:?}"))?;
            let (_, b) = fetch(&cache, e)?;
            let on = std::fs::read(on).map_err(|e| format!("{on}: {e}"))?;
            let bl = wltemu::wallet::trezor::t3::installed_bootloader(m.id, &b, &on, 10_000)
                .map_err(|e| e.to_string())?;
            write_atomic(Path::new(out), &bl)?;
            eprintln!("{out}: {} bytes, version {}.{}.{}", bl.len(), bl[16], bl[17], bl[18]);
            Ok(())
        }
        _ => Err("usage:\n  wltemu fw list <model> [--source S] [--cache DIR]\n  wltemu fw fetch <model> <version|file> [--factory] [--bootloader] [--source S] [--cache DIR]\n  wltemu fw installed-bootloader <model> <version> <bootloader file> <out>".into()),
    };
    for w in warn {
        eprintln!("warning: {w}");
    }
    r
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_page_note_leaves_unverified_out() {
        assert_eq!(
            page_note("unverified; bootloader 1.12.2"),
            "bootloader 1.12.2"
        );
        assert_eq!(page_note("unverified btc pre"), "btc · pre");
        assert_eq!(page_note("btc"), "btc");
        assert_eq!(page_note("unverified"), "");
        assert_eq!(page_note(""), "");
    }

    fn e(src: &str, v: &str, factory: bool, file: &str) -> Entry {
        Entry {
            source: src.into(),
            version: v.into(),
            factory,
            file: file.into(),
            date: String::new(),
            url: String::new(),
            mirrors: Vec::new(),
            sha256: None,
            note: String::new(),
        }
    }

    #[test]
    fn finds() {
        let v = [
            e("coinkite", "5.4.5", true, "a-factory.dfu"),
            e("coinkite", "5.4.5", false, "a.dfu"),
            e("catcard", "5.4.5", false, "cat.dfu"),
        ];
        assert_eq!(find(&v, "5.4.5", false, None).unwrap().file, "a.dfu");
        assert_eq!(
            find(&v, "v5.4.5", true, None).unwrap().file,
            "a-factory.dfu"
        );
        assert_eq!(
            find(&v, "5.4.5", false, Some("catcard")).unwrap().file,
            "cat.dfu"
        );
        assert_eq!(find(&v, "cat.dfu", false, None).unwrap().source, "catcard");
        assert!(find(&v, "1.0", false, None).is_none());
    }

    #[test]
    fn cache_checks_every_read() {
        let dir = std::env::temp_dir().join(format!("wltemu-fw-test-{}", std::process::id()));
        let cache = Cache::new(Some(dir.to_str().unwrap()));
        let mut ent = e("test", "1", false, "x.bin");
        ent.url = "https://127.0.0.1:1/x.bin".into(); // unreachable: no network in tests
        let body = b"firmware bytes";
        ent.sha256 = Some(hex(&sha256(body)));
        write_atomic(&cache.file_path(&ent), body).unwrap();
        assert_eq!(fetch(&cache, &ent).unwrap().1, body);
        // Tampered: discarded, and the refetch fails (no network).
        std::fs::write(cache.file_path(&ent), b"evil").unwrap();
        assert!(fetch(&cache, &ent).is_err());
        assert!(!cache.file_path(&ent).exists());
        // Unverified source: the recorded first-seen hash is checked.
        let mut un = e("test", "2", false, "y.bin");
        un.url = ent.url.clone();
        write_atomic(&cache.file_path(&un), b"y").unwrap();
        let side = cache.file_path(&un).with_file_name("y.bin.sha256");
        write_atomic(&side, format!("{}\n", hex(&sha256(b"y"))).as_bytes()).unwrap();
        assert_eq!(fetch(&cache, &un).unwrap().1, b"y");
        std::fs::write(cache.file_path(&un), b"z").unwrap();
        assert!(fetch(&cache, &un).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
