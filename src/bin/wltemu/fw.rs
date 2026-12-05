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
//! - GitHub releases (CatCard, OneKey): the API's per-asset `digest`; bytes
//!   through the gh-release proxy.
//! - Trezor: `releases.json`; no checksum is published, so these images are
//!   **unverified**. The first download's SHA-256 is recorded beside it, so a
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
        url: &str,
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
        match http::get(url, headers) {
            Ok(b) => {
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
    let tmp = path.with_extension(format!("tmp{}", std::process::id()));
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
    let raw = cache.list(name, sources::COLDCARD_SIGNATURES_URL, &[], warn)?;
    let text = match pgp::verify_clearsigned(&String::from_utf8_lossy(&raw), &key) {
        Ok(t) => t,
        Err(_) => {
            // A cached copy that no longer verifies is dropped and fetched
            // again, once; a fresh copy that fails is refused.
            let _ = std::fs::remove_file(cache.root.join("lists").join(name));
            let raw = cache.list(name, sources::COLDCARD_SIGNATURES_URL, &[], warn)?;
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
            sha256: Some(sha.to_ascii_lowercase()),
            note: if edge { "edge".into() } else { String::new() },
        });
    }
    out.sort_by(|a, b| b.file.cmp(&a.file));
    Ok(out)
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
        &sources::github_releases_url(repo),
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
        for a in r.get("assets").arr() {
            let an = a.get("name").str().unwrap_or("");
            let digest = a
                .get("digest")
                .str()
                .and_then(|d| d.strip_prefix("sha256:"))
                .filter(|d| d.len() == 64);
            // No digest, no offer: it could not be checked. Encrypted SE
            // apps are not MCU firmware.
            let Some(digest) = digest else { continue };
            if !an.starts_with(prefix) || an.contains("thd89") {
                continue;
            }
            let flavour = an[prefix.len()..]
                .trim_end_matches(".dfu")
                .trim_end_matches(".bin");
            let has = |w: &str| flavour.split('-').any(|p| p == w);
            let mut notes = Vec::new();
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
                sha256: Some(digest.to_ascii_lowercase()),
                note: notes.join(" "),
            });
        }
    }
    Ok(out)
}

fn trezor_list(cache: &Cache, slug: &str, warn: &mut Vec<String>) -> Result<Vec<Entry>, String> {
    let raw = cache.list(
        &format!("trezor-{slug}.json"),
        &sources::trezor_releases_url(slug),
        &[],
        warn,
    )?;
    let rel = jsonv::parse(&raw)?;
    let ver = |v: &jsonv::Value| {
        v.arr()
            .iter()
            .filter_map(|n| n.num())
            .map(|n| format!("{}", n as u64))
            .collect::<Vec<_>>()
            .join(".")
    };
    // A release that names no bootloader (on the Model T, 2.1.1 to 2.5.3)
    // gets the one the nearest later release names: the list is newest
    // first. `bootloader auto` takes the note's first word after
    // "bootloader".
    let mut later: Option<(String, String)> = None;
    Ok(rel
        .arr()
        .iter()
        .filter_map(|r| {
            let url = r.get("url").str()?;
            let version = ver(r.get("version"));
            let named = ver(r.get("bootloader_version"));
            let boot = if named.is_empty() {
                match &later {
                    Some((b, from)) => format!("{b} (as {from} names)"),
                    None => String::new(),
                }
            } else {
                later = Some((named.clone(), version.clone()));
                named
            };
            Some(Entry {
                source: "trezor".into(),
                version,
                factory: false,
                file: url.rsplit('/').next().unwrap_or(url).into(),
                date: String::new(),
                url: sources::trezor_image_url(url),
                sha256: None,
                note: format!("unverified; bootloader {boot}"),
            })
        })
        .collect())
}

/// Every image the model's sources list, vendor first. Sources that fail are
/// reported in `warn`; an error only if every source failed.
pub fn list(cache: &Cache, model: &Model, warn: &mut Vec<String>) -> Result<Vec<Entry>, String> {
    let mut out = Vec::new();
    let mut errors = Vec::new();
    for src in model.firmware {
        let r = match *src {
            FirmwareSource::ColdcardArchive { .. } => coldcard_list(cache, model, warn),
            FirmwareSource::GithubReleases {
                label,
                repo,
                prefix,
            } => github_list(cache, label, repo, prefix, warn),
            FirmwareSource::TrezorData { slug } => trezor_list(cache, slug, warn),
        };
        match r {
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
            entries.iter().filter(ok_src).find(|e| {
                e.version.trim_start_matches('v') == want.trim_start_matches('v')
                    && e.factory == factory
            })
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
    let b = http::get(&e.url, &[])?;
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
                println!(
                    "{:<9} {:<18} {:<10} {:<10} {:<58} {}",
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
            Ok(())
        }
        _ => Err("usage:\n  wltemu fw list <model> [--source S] [--cache DIR]\n  wltemu fw fetch <model> <version|file> [--factory] [--source S] [--cache DIR]".into()),
    };
    for w in warn {
        eprintln!("warning: {w}");
    }
    r
}

#[cfg(test)]
mod tests {
    use super::*;

    fn e(src: &str, v: &str, factory: bool, file: &str) -> Entry {
        Entry {
            source: src.into(),
            version: v.into(),
            factory,
            file: file.into(),
            date: String::new(),
            url: String::new(),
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
