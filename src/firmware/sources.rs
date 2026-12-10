//! Where published firmware lives, and how its file names read.
//!
//! The same sources and trust model as
//! [catcard-mgr](https://github.com/TibaneLabs/catcard-mgr):
//!
//! - Coldcard: the file list and SHA-256s are Coinkite's `signatures.txt`,
//!   clearsigned by Coinkite's release key (pinned); the archive and GitHub
//!   only deliver bytes.
//! - GitHub releases (CatCard, OneKey): the list and each asset's SHA-256 come
//!   from GitHub's releases API; the bytes come through `gh-release.tibane.net`,
//!   a caching proxy that adds the CORS headers GitHub's file host leaves out.
//!   The proxy is not trusted: a file that does not match the digest is refused.
//! - Trezor: the `trezor/data` GitHub repository (raw and LFS hosts), with
//!   data.trezor.io as the fallback; no checksum is published.
//!
//! docs/firmware.md has the details.

use alloc::format;
use alloc::string::String;

/// The Coldcard archive's GitHub repository.
pub const COLDCARD_ARCHIVE_REPO: &str = "TibaneLabs/coldcard-firmware-archive";

/// Coinkite's clearsigned SHA-256 list of every release, as the archive
/// mirrors it. Only its signed text is trusted, never the archive.
pub const COLDCARD_SIGNATURES_URL: &str =
    "https://raw.githubusercontent.com/TibaneLabs/coldcard-firmware-archive/main/signatures.txt";

/// The fingerprint of Coinkite's release-signing key (Peter D. Gray), which
/// signs `signatures.txt`.
pub const COINKITE_KEY_FINGERPRINT: &str = "4589779adfc14f3327534ea8a3a31bad5a2a5b10";

/// The CORS proxy for GitHub release assets.
pub const GH_RELEASE_PROXY: &str = "https://gh-release.tibane.net";

/// Download URL for one archived image. The archive stores images in Git LFS,
/// so `raw.githubusercontent.com` would answer with the LFS pointer: the
/// `media.githubusercontent.com` host serves the object itself.
pub fn coldcard_image_url(dir: &str, file: &str) -> String {
    format!("https://media.githubusercontent.com/media/{COLDCARD_ARCHIVE_REPO}/main/{dir}/{file}")
}

/// Trezor's own GitHub repository `trezor/data`, raw files: the same tree as
/// data.trezor.io (manifests identical, checked 2026-12-05).
pub const TREZOR_GH_RAW: &str = "https://raw.githubusercontent.com/trezor/data/master";

/// `trezor/data` through GitHub's LFS host, which serves the images
/// themselves (byte-identical to data.trezor.io's).
pub const TREZOR_GH_MEDIA: &str = "https://media.githubusercontent.com/media/trezor/data/master";

/// Trezor's release manifest for one model slug (`t1b1`, `t2t1`, ...).
pub fn trezor_releases_url(slug: &str) -> String {
    format!("https://data.trezor.io/firmware/{slug}/releases.json")
}

/// Where a Trezor release manifest is read, in order: the `trezor/data`
/// GitHub repository first, data.trezor.io as the fallback (docs/firmware.md,
/// *Trezor fallback*; the web UI's order too).
pub fn trezor_releases_urls(slug: &str) -> [String; 2] {
    [
        format!("{TREZOR_GH_RAW}/firmware/{slug}/releases.json"),
        trezor_releases_url(slug),
    ]
}

/// Where a file of Trezor's data tree (`firmware/t1b1/trezor-t1b1-1.14.3.bin`,
/// `bootloader/t2t1/...`) is downloaded, in order: GitHub's LFS host first,
/// data.trezor.io as the fallback.
pub fn trezor_data_urls(path: &str) -> [String; 2] {
    let path = path.trim_start_matches("data/");
    [
        format!("{TREZOR_GH_MEDIA}/{path}"),
        format!("https://data.trezor.io/{path}"),
    ]
}

/// A manifest entry's `url` field (`data/firmware/...`) as a full URL.
pub fn trezor_image_url(manifest_url: &str) -> String {
    format!(
        "https://data.trezor.io/{}",
        manifest_url.trim_start_matches("data/")
    )
}

/// A published Trezor bootloader (`version` as `1.12.1`). Exists for the
/// Model One's 1.8.0, 1.10.0, 1.11.0 and 1.12.1; its double SHA-256 is the
/// manifest's `bootloader_hash` (docs/firmware.md).
pub fn trezor_bootloader_url(slug: &str, version: &str) -> String {
    format!(
        "https://data.trezor.io/{}",
        trezor_bootloader_path(slug, version)
    )
}

/// [`trezor_bootloader_url`]'s path in Trezor's data tree
/// (`bootloader/<slug>/bootloader-<slug>-<version>.bin`), the same in
/// data.trezor.io and in its mirror, the `trezor/data` GitHub repository.
pub fn trezor_bootloader_path(slug: &str, version: &str) -> String {
    format!("bootloader/{slug}/bootloader-{slug}-{version}.bin")
}

/// A scenario's or the page's `fw:<version>[:factory]`: the version, and
/// whether the factory image is meant. `None` when `spec` is not `fw:`.
pub fn fw_spec(spec: &str) -> Option<(&str, bool)> {
    let v = spec.strip_prefix("fw:")?;
    Some(match v.strip_suffix(":factory") {
        Some(v) => (v, true),
        None => (v, false),
    })
}

/// The bootloader version a release listing's note names: the first word
/// after `bootloader ` (`unverified; bootloader 2.1.16 (as 2.6.0 names)`
/// names 2.1.16). What `bootloader auto` fetches.
pub fn note_bootloader(note: &str) -> Option<&str> {
    note.split("bootloader ")
        .nth(1)
        .and_then(|v| v.split_whitespace().next())
        .filter(|v| v.chars().next().is_some_and(|c| c.is_ascii_digit()))
}

/// `bootloader auto` for a published Trezor release: the bootloader file
/// (its path in Trezor's data tree, [`trezor_bootloader_path`]) for the
/// release whose listing note is `note`, on the model with internal name
/// `internal` (`T2T1`).
pub fn trezor_bootloader_auto(internal: &str, note: &str) -> Result<String, String> {
    let v = note_bootloader(note).ok_or("the release manifest names no bootloader")?;
    Ok(trezor_bootloader_path(&internal.to_ascii_lowercase(), v))
}

/// Bootloaders a Trezor manifest names that Trezor does not publish
/// (docs/firmware.md, *Model T, Safe 5 and Safe 3 rev. B bootloaders*), by
/// model slug. A release naming one runs on the bootloader of the nearest
/// earlier release, as a device does that was updated to it from that
/// release (or, with no earlier release, of the nearest later one, as on a
/// device downgraded to it); from 2.6 the firmware carries the bootloader it
/// names and installs it at its first start over the one it finds
/// (docs/wallets/trezor.md, *Firmware that installs its own bootloader*).
pub const TREZOR_UNPUBLISHED_BOOTLOADERS: &[(&str, &str)] = &[
    ("t2t1", "2.0.0"),
    ("t2t1", "2.1.6"),
    ("t2b1", "2.1.8"),
    ("t3b1", "2.1.8"),
    ("t3t1", "2.1.6"),
    ("t3t1", "2.1.8"),
    ("t3t1", "2.1.9"),
    ("t3t1", "2.1.10"),
    ("t3w1", "2.1.14"),
    ("t3w1", "2.1.15"),
    ("t3w1", "2.1.17"),
];

/// Unpublished bootloaders wltemu produces itself, by model slug: the
/// bootloader `version` that the firmware release `installer` installs at
/// its first start over the bootloader `on` (published, or itself one of
/// these, listed before), read back out of the emulated flash; or, with
/// `on` empty, the one `installer` carries, inflated from its image
/// (docs/wallets/trezor.md, *Firmware that installs its own bootloader*).
/// `bootloader auto` takes them as if published (the CLI, `wltemu serve`
/// and the browser build make each once and keep it, the CLI in its
/// firmware cache, the page in the browser's; never in the repository). On
/// the Safe 5, none of 2.1.6 – 2.1.10 is published and 2.11.0's 2.1.16
/// stops a SysTick that 2.7.2 – 2.8.3 never start, so a release runs on
/// the bootloader it names, as on a device updated to it: 2.8.7 installs
/// 2.1.9 over 2.1.16, 2.8.3 its 2.1.8 over that 2.1.9, 2.8.9 its 2.1.10 over
/// 2.1.16. 2.7.2 – 2.8.1 name 2.1.6, which none of them installs over 2.1.8
/// – 2.1.16: its monotonic version (1, the header's byte at +29) is below
/// theirs (2), and those bootloaders refuse these releases too ("Cannot
/// downgrade to this version", "Firmware downgrade protection"), so a
/// device that runs them is on the 2.1.6 they carry. The Safe 3 rev. B's
/// first releases, 2.8.3 – 2.8.9, carry one and the same 2.1.8, which each
/// writes at its first start: a device that runs one of them is on it,
/// whatever its factory wrote before. The web page keeps a copy of this
/// list (`web/src/firmware/index.js`; `tests/trezor_web_lists.rs` fails
/// when the two differ).
pub const TREZOR_DERIVED_BOOTLOADERS: &[DerivedBootloader] = &[
    DerivedBootloader {
        slug: "t3t1",
        version: "2.1.6",
        installer: "2.7.2",
        on: "",
    },
    DerivedBootloader {
        slug: "t3t1",
        version: "2.1.9",
        installer: "2.8.7",
        on: "2.1.16",
    },
    DerivedBootloader {
        slug: "t3t1",
        version: "2.1.8",
        installer: "2.8.3",
        on: "2.1.9",
    },
    DerivedBootloader {
        slug: "t3t1",
        version: "2.1.10",
        installer: "2.8.9",
        on: "2.1.16",
    },
    DerivedBootloader {
        slug: "t3b1",
        version: "2.1.8",
        installer: "2.8.3",
        on: "",
    },
];

/// One of [`TREZOR_DERIVED_BOOTLOADERS`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DerivedBootloader {
    /// The model's slug (`t3t1`).
    pub slug: &'static str,
    /// The bootloader produced.
    pub version: &'static str,
    /// The firmware release that installs it.
    pub installer: &'static str,
    /// The bootloader it is installed over (published, or one of these);
    /// empty when it is the one `installer` carries, inflated.
    pub on: &'static str,
}

/// The entry of [`TREZOR_DERIVED_BOOTLOADERS`] for bootloader `version` of
/// the model `slug`, if wltemu produces that one.
pub fn trezor_derived_bootloader(slug: &str, version: &str) -> Option<&'static DerivedBootloader> {
    TREZOR_DERIVED_BOOTLOADERS
        .iter()
        .find(|d| d.slug == slug && d.version == version)
}

/// One release of Trezor's manifest (`releases.json`), with the bootloader
/// it runs on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrezorRelease {
    /// `2.13.1`.
    pub version: String,
    /// The manifest's `url` (`data/firmware/...`).
    pub url: String,
    /// The bootloader version it names, or for a release naming none (on
    /// the Model T, 2.1.1 to 2.5.3) the one the nearest later release
    /// names; for one naming an unpublished bootloader
    /// ([`TREZOR_UNPUBLISHED_BOOTLOADERS`]), the one the nearest earlier
    /// release names, or with none the nearest later; empty when there is
    /// none.
    pub bootloader: String,
    /// The release `bootloader` was borrowed from, if it was.
    pub bootloader_from: Option<String>,
    /// `bootloader` is not published: wltemu produces it
    /// ([`TREZOR_DERIVED_BOOTLOADERS`]).
    pub derived: bool,
    /// The unpublished bootloader the release names, when `bootloader` is
    /// borrowed in its place.
    pub unpublished: Option<String>,
}

impl TrezorRelease {
    /// The listing note: `bootloader 2.1.16` or `bootloader 2.1.16 (as 2.6.0
    /// names)`, which [`note_bootloader`] reads back.
    pub fn note(&self) -> String {
        let by = if self.derived {
            "; installed by wltemu"
        } else {
            ""
        };
        match (&self.bootloader_from, &self.unpublished) {
            _ if self.bootloader.is_empty() => String::from("bootloader ?"),
            (None, _) if self.derived => format!(
                "bootloader {} (not published; installed by wltemu)",
                self.bootloader
            ),
            (Some(from), Some(named)) => format!(
                "bootloader {} (as {from} names; {named} is not published{by})",
                self.bootloader
            ),
            (Some(from), None) => format!("bootloader {} (as {from} names)", self.bootloader),
            (None, _) => format!("bootloader {}", self.bootloader),
        }
    }
}

/// The releases of the Trezor manifest of the model `slug` (`t2b1`), newest
/// first as it lists them.
pub fn trezor_releases(
    slug: &str,
    manifest: &crate::json::Value,
) -> alloc::vec::Vec<TrezorRelease> {
    let ver = |v: &crate::json::Value| {
        v.arr()
            .iter()
            .filter_map(|n| n.num())
            .map(|n| format!("{}", n as u64))
            .collect::<alloc::vec::Vec<_>>()
            .join(".")
    };
    // Not to be had: neither published nor produced by wltemu.
    let derived = |b: &str| trezor_derived_bootloader(slug, b).is_some();
    let unpublished = |b: &str| {
        TREZOR_UNPUBLISHED_BOOTLOADERS
            .iter()
            .any(|&(s, v)| s == slug && v == b)
            && !derived(b)
    };
    // (version, url, the bootloader it names)
    let listed: alloc::vec::Vec<(String, &str, String)> = manifest
        .arr()
        .iter()
        .filter_map(|r| {
            let url = r.get("url").str()?;
            Some((ver(r.get("version")), url, ver(r.get("bootloader_version"))))
        })
        .collect();
    // The nearest release to the `i`th naming a published bootloader:
    // among the earlier ones (`older`) or the later ones.
    let usable = |i: usize, older: bool| -> Option<(String, String)> {
        let pick = |(v, _, b): &(String, &str, String)| {
            (!b.is_empty() && !unpublished(b)).then(|| (b.clone(), v.clone()))
        };
        if older {
            listed[i + 1..].iter().find_map(pick)
        } else {
            listed[..i].iter().rev().find_map(pick)
        }
    };
    let mut later: Option<(String, String)> = None;
    listed
        .iter()
        .enumerate()
        .map(|(i, (version, url, named))| {
            let mut unpub = None;
            let (bootloader, bootloader_from) = if named.is_empty() {
                match &later {
                    Some((b, from)) => (b.clone(), Some(from.clone())),
                    None => (String::new(), None),
                }
            } else if unpublished(named) {
                unpub = Some(named.clone());
                match usable(i, true).or_else(|| usable(i, false)) {
                    Some((b, from)) => (b, Some(from)),
                    None => (named.clone(), None),
                }
            } else {
                later = Some((named.clone(), version.clone()));
                (named.clone(), None)
            };
            TrezorRelease {
                version: version.clone(),
                url: String::from(*url),
                derived: derived(&bootloader),
                bootloader,
                unpublished: unpub.filter(|_| bootloader_from.is_some()),
                bootloader_from,
            }
        })
        .collect()
}

/// A repository's release list (GitHub API), with each asset's `digest`.
pub fn github_releases_url(repo: &str) -> String {
    format!("https://api.github.com/repos/{repo}/releases?per_page=100")
}

/// The OneKey Classic's stock bootloader is published only inside the
/// `classic-boot` updater of release `classic/v3.0.0` (docs/wallets/onekey.md),
/// an asset GitHub gives no `digest` for. `(repo, tag, asset, sha256)`: the
/// SHA-256 recorded when it was first fetched (2026-12-06) stands in for
/// the missing digest, so `bootloader auto` checks it like any listed image.
pub const ONEKEY_CLASSIC_BOOT: (&str, &str, &str, &str) = (
    "OneKeyHQ/firmware",
    "classic/v3.0.0",
    "classic-boot.2.0.0-0510-6d616dc.signed.bin",
    "37992ee62eb67166ae53255fdd0fde0fdc4c210b2245ae7a66924246cc44a11b",
);

/// The OneKey Touch's last published bootloader, 2.5.2, which OneKey's
/// update service pairs with 4.12.0 (its `config.json`,
/// `touch.firmware-v8[].bootloaderResource`, read 2026-12-08), published in
/// release `touch/v4.10.0` only. `(repo, tag, asset, sha256)`: the SHA-256
/// recorded when it was first fetched (2026-12-08).
pub const ONEKEY_TOUCH_BOOT: (&str, &str, &str, &str) = (
    "OneKeyHQ/firmware",
    "touch/v4.10.0",
    "bootloader.2.5.2-Stable-0310-0fd4e6b.signed.bin",
    "61f5c6025252b137267c3a4f6890349ee94033a480954288d2e9ac873c7cef6b",
);

/// The OneKey Pro's latest bootloader, 2.8.4 (release `bootloader-v2.8.4`
/// of OneKeyHQ/firmware-pro, published 2026-04-29). `(repo, tag, asset,
/// sha256)`: the SHA-256 is GitHub's `digest` for the asset.
pub const ONEKEY_PRO_BOOT: (&str, &str, &str, &str) = (
    "OneKeyHQ/firmware-pro",
    "bootloader-v2.8.4",
    "pro.bootloader.2.8.4-Stable-0420-3542e8c.signed.bin",
    "25b8dbd2657ca46228e72ce8c25bb3097d184a08ecae1bad78cb508fc475e559",
);

/// The OneKey Touch's resource package for a release: the fonts and
/// pictures its application reads off its eMMC (docs/wallets/onekey.md,
/// *Touch: the eMMC*). OneKey's update service names it in its
/// `config.json` (`touch.firmware-v8[].fullResource`, and the older
/// `firmware-v2` / `firmware` entries: read 2026-12-08) and serves it from
/// its asset host, not from GitHub. Most releases from 4.4.0 on have their
/// own, `res-<version>.zip`; 4.0.0 is paired with `res-v1.1.0.zip` and
/// 3.4.0 with `res-v1.0.0-without-font.zip`. The service names none for
/// 4.1.0-4.3.0 and 4.5.x: they get the package of the release before them
/// that has one (what a device updated to them still carries [?]).
/// `(url, sha256)`: the SHA-256 is the one recorded at the first fetch,
/// where there is one (no digest is published).
pub fn onekey_touch_resources(version: &str) -> (String, Option<&'static str>) {
    const COMMON: &str = "https://common.onekey-asset.com/hw/assets";
    let url = match version {
        "3.4.0" => format!("{COMMON}/res-v1.0.0-without-font.zip"),
        "4.0.0" | "4.1.0" | "4.2.0" | "4.3.0" => format!("{COMMON}/res-v1.1.0.zip"),
        "4.5.0" | "4.5.1" => onekey_touch_resources("4.4.0").0,
        _ => format!("https://web.onekey-asset.com/hardware/touch/resource/res-{version}.zip"),
    };
    let sha = match version {
        // 2026-12-08, 59 922 559 bytes, 339 files.
        "4.12.0" => Some("0a8647cdd49dc4e4b2b3d8d8616aed6e2907f4193f494ac0fed581c5ddda1012"),
        _ => None,
    };
    (url, sha)
}

/// The OneKey Pro's resource package for a release, as OneKey's update
/// service pairs them in its `config.json` (`pro.firmware-v8[].fullResource`
/// and the older `firmware-v5`..`v7` entries, read 2026-12-09): 4.21.0 with
/// `res-4.19.0.zip`; 4.9.1, 4.12.0, 4.14.0 and 4.18.0 with their own. Others
/// are taken to have theirs, `res-<version>.zip` [?]. `(url, sha256)`: the
/// SHA-256 recorded at the first fetch, where there is one.
pub fn onekey_pro_resources(version: &str) -> (String, Option<&'static str>) {
    const PRO: &str = "https://web.onekey-asset.com/hardware/pro/resource";
    let package = match version {
        "4.21.0" | "4.19.0" => "4.19.0",
        v => v,
    };
    let sha = match package {
        // 2026-12-09, 83 854 948 bytes, 550 files.
        "4.19.0" => Some("07502dbf9476010e35a16d2c117f873586d6ce5500c93369eeec589e36c39c8d"),
        _ => None,
    };
    (format!("{PRO}/res-{package}.zip"), sha)
}

/// A file a rule names by itself (no listing to find it in): the name it
/// is cached under, where it is published, and the SHA-256 pinned for it,
/// if one is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PinnedFile {
    /// The cache's file name (`touch-res-4.12.0.zip`).
    pub file: String,
    /// Where it is published.
    pub url: String,
    /// The SHA-256 recorded for it, hex.
    pub sha256: Option<&'static str>,
}

/// A scenario's `resources auto` on `model`, running its published release
/// `version`: the resource package the vendor publishes for that release
/// ([`onekey_touch_resources`], [`onekey_pro_resources`]). The rule `wltemu
/// script`, `wltemu serve` and the browser build all follow; an error for a
/// model that takes none.
pub fn resources_auto(model: &crate::catalog::Model, version: &str) -> Result<PinnedFile, String> {
    let (url, sha256) = match (model.vendor, model.internal) {
        (crate::catalog::Vendor::OneKey, "touch") => onekey_touch_resources(version),
        (crate::catalog::Vendor::OneKey, "pro") => onekey_pro_resources(version),
        _ => {
            return Err(format!(
                "{}: no `resources auto` rule for this model (only the OneKey Touch and Pro have resources)",
                model.id
            ));
        }
    };
    // Cached under the package's own name: releases that share one share
    // the file (`touch-res-4.12.0.zip`, `touch-res-v1.1.0.zip`,
    // `pro-res-4.19.0.zip`).
    let name = url.rsplit('/').next().unwrap_or("res.zip");
    Ok(PinnedFile {
        file: format!("{}-{name}", model.internal),
        url,
        sha256,
    })
}

/// A scenario's `bootloader auto` on a OneKey: the Classic's stock
/// bootloader ([`ONEKEY_CLASSIC_BOOT`]) or the Touch's last published one
/// ([`ONEKEY_TOUCH_BOOT`]) or the Pro's latest ([`ONEKEY_PRO_BOOT`]),
/// through [`GH_RELEASE_PROXY`], with the version it is; an error for a
/// OneKey with no rule (the 1S's image carries its own). The rule `wltemu script`,
/// `wltemu serve` and the browser build all follow.
pub fn onekey_bootloader_auto(
    model: &crate::catalog::Model,
) -> Result<(PinnedFile, &'static str), String> {
    let ((repo, tag, asset, sha), version) = match model.internal {
        "classic" => (ONEKEY_CLASSIC_BOOT, "2.0.0"),
        "touch" => (ONEKEY_TOUCH_BOOT, "2.5.2"),
        "pro" => (ONEKEY_PRO_BOOT, "2.8.4"),
        _ => {
            return Err(format!(
                "{}: no `bootloader auto` rule for this model",
                model.id
            ));
        }
    };
    Ok((
        PinnedFile {
            file: asset.into(),
            url: github_asset_url(repo, tag, asset),
            sha256: Some(sha),
        },
        version,
    ))
}

/// One release asset, through [`GH_RELEASE_PROXY`]. Check it against the
/// release list's digest before use.
pub fn github_asset_url(repo: &str, tag: &str, asset: &str) -> String {
    format!("{GH_RELEASE_PROXY}/{repo}/{tag}/{asset}")
}

/// Whether a release asset called `name` is one a
/// [`crate::catalog::FirmwareSource::GithubReleases`] `prefix` offers, and if
/// so the part of the name that is not the pattern (the flavour, as
/// `bitcoin-games` in `catcard-mk3-bitcoin-games-7.0.0.dfu`). A pattern
/// without `*` is a prefix; with one, the asset must start with what comes
/// before it and end with what comes after (`v*-founders-passport.bin`,
/// whose asset names start with the version).
pub fn asset_flavour<'a>(pattern: &str, name: &'a str) -> Option<&'a str> {
    match pattern.split_once('*') {
        None => name.strip_prefix(pattern),
        Some((head, tail)) => name
            .strip_prefix(head)
            .and_then(|r| r.strip_suffix(tail))
            .map(|_| ""),
    }
}

/// Which of a GitHub release's assets (by name and size) are MCU firmware
/// to offer, where a release also publishes secure-element apps (OneKey's
/// `thd89_app_*`, encrypted: never offered). OneKey's 1S releases publish
/// the MCU image bare and again with the SE app appended (`<stem>_thd89_…`
/// or `<stem>.thd89_…`; 3.10.x only the latter). The image's own header
/// bounds its MCU part, which is all a loader reads, so a combined file
/// stands for the bare one: it is offered where there is no bare one, or
/// where the bare one is not the combined one less an SE app of the same
/// release (1S 3.14.0's bare file is one byte short; docs/wallets/onekey.md,
/// *Classic 1S: across releases*). Otherwise the bare one is offered and
/// the combined one is not.
pub fn mcu_assets(assets: &[(&str, u64)]) -> alloc::vec::Vec<bool> {
    let se: alloc::vec::Vec<u64> = assets
        .iter()
        .filter(|(n, _)| n.starts_with("thd89_app"))
        .map(|&(_, s)| s)
        .collect();
    let combined_of = |bare: &str| {
        let stem = bare.trim_end_matches(".bin").trim_end_matches(".signed");
        assets.iter().position(|(c, _)| {
            c.contains("thd89")
                && c.strip_prefix(stem)
                    .is_some_and(|r| r.starts_with(['_', '.']))
        })
    };
    // A bare asset that is not its combined one less an SE app gives way.
    let mut offer: alloc::vec::Vec<bool> =
        assets.iter().map(|(n, _)| !n.contains("thd89")).collect();
    for (i, &(name, size)) in assets.iter().enumerate() {
        if name.contains("thd89") {
            continue;
        }
        if let Some(c) = combined_of(name)
            && !se.iter().any(|&s| size + s == assets[c].1)
        {
            offer[i] = false;
            offer[c] = true;
        }
    }
    for (i, &(name, _)) in assets.iter().enumerate() {
        let is_combined = name.contains("thd89") && !name.starts_with("thd89_app");
        let has_bare = assets
            .iter()
            .any(|(b, _)| !b.contains("thd89") && combined_of(b) == Some(i));
        if is_combined && !has_bare {
            offer[i] = true;
        }
    }
    offer
}

/// One asset straight from GitHub's release download host (which redirects
/// to its file store): the fallback when the proxy fails. Checked like the
/// proxy's bytes.
pub fn github_download_url(repo: &str, tag: &str, asset: &str) -> String {
    format!("https://github.com/{repo}/releases/download/{tag}/{asset}")
}

/// The KeepKey DIY repository (`keepkey/keepkey-diy`, MIT), at the commit
/// whose files [`KEEPKEY_BOOT`] pins: KeepKey's own release build of
/// bootloader 2.1.4 with its bootstrap and variants.
pub const KEEPKEY_DIY_COMMIT: &str = "aa76a9e0a68e1fc727eabd4560df74cfaba40083";

/// One file of the KeepKey boot code `bootloader auto` assembles.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeepKeyBootFile {
    /// Where it is downloaded.
    pub url: &'static str,
    /// The name it is cached under.
    pub file: &'static str,
    /// Its SHA-256. For the DIY files, the repository's own
    /// `build_bl2.1.4_release.sha256`; for the `bl_v2.0.0` updater (whose
    /// release carries no digest), the first download's, pinned here.
    pub sha256: &'static str,
}

/// The boot code for a KeepKey firmware release: bootloader 2.1.4 (with the
/// bootstrap and variant built with it) for 7.3 and later, bootloader 2.0.0
/// (the one `bl_v2.0.0/blupdater.bin` carries, behind the same bootstrap and
/// variant) for 6.1 to 7.2, which refuse 2.1.4 ("Unknown bootloader");
/// bootloader 1.1.0 (the one `bl_v1.1.0/blupdater.bin` carries) behind the
/// 1.x bootstrap `v4.0.1` published (`bootstrap_main.bin`), and no variant,
/// for 5.5 to 6.0, which refuse 2.x ("Unknown bootloader") and which 1.0.x
/// asks to update (5.5.0 "Hotpatch failed"); the bootloader 1.0.x `v4.0.1`
/// published (`bootloader_main.bin`) behind the same bootstrap for 1.0 to
/// 5.0. `None` for 5.1 to 5.4, which no published bootloader runs
/// (docs/wallets/keepkey.md, *Firmware before 6.1*). Concatenated in this
/// order they are what `wallet::open_with` takes.
pub fn keepkey_boot(version: &str) -> Option<&'static [KeepKeyBootFile]> {
    const BOOTSTRAP: KeepKeyBootFile = KeepKeyBootFile {
        url: "https://raw.githubusercontent.com/keepkey/keepkey-diy/aa76a9e0a68e1fc727eabd4560df74cfaba40083/build_bl2.1.4_release/bootstrap.bin",
        file: "keepkey-bootstrap-bl2.1.4.bin",
        sha256: "8e9b26d3f238a4c75835aaacf5b74e0a4bb8040bf9026b2c274b0f844180f768",
    };
    const VARIANT: KeepKeyBootFile = KeepKeyBootFile {
        url: "https://raw.githubusercontent.com/keepkey/keepkey-diy/aa76a9e0a68e1fc727eabd4560df74cfaba40083/build_bl2.1.4_release/variant.keepkey.bin",
        file: "keepkey-variant-keepkey.bin",
        sha256: "b03f72ec9be230ca779e2f9d9cab24b49358d72234f99acc054293f52bb69b4c",
    };
    const BL_2_1_4: KeepKeyBootFile = KeepKeyBootFile {
        url: "https://raw.githubusercontent.com/keepkey/keepkey-diy/aa76a9e0a68e1fc727eabd4560df74cfaba40083/build_bl2.1.4_release/bootloader.bin",
        file: "keepkey-bootloader-2.1.4.bin",
        sha256: "645c93cf5dd0fb06c4974ff29029a572ca1be93268eb7d16b47817242586c596",
    };
    const BL_2_0_0: KeepKeyBootFile = KeepKeyBootFile {
        url: "https://github.com/keepkey/keepkey-firmware/releases/download/bl_v2.0.0/blupdater.bin",
        file: "keepkey-blupdater-2.0.0.bin",
        sha256: "d4e420756648d45ef804410f2a9e373c23bb88b0cf725ae04b6dcc68f0b9ed04",
    };
    // Neither release carries a digest: pinned at the first download.
    const BOOTSTRAP_1: KeepKeyBootFile = KeepKeyBootFile {
        url: "https://github.com/keepkey/keepkey-firmware/releases/download/v4.0.1/bootstrap_main.bin",
        file: "keepkey-bootstrap-main-4.0.1.bin",
        sha256: "410d29e9c13394c118021243534da53abfbbc39640626a5b93506d08b931afcb",
    };
    const BL_1_0: KeepKeyBootFile = KeepKeyBootFile {
        url: "https://github.com/keepkey/keepkey-firmware/releases/download/v4.0.1/bootloader_main.bin",
        file: "keepkey-bootloader-main-4.0.1.bin",
        sha256: "275220c15246e988ef407540483cabb96e73b91e961edefd3a912a6435a07637",
    };
    const BL_1_1_0: KeepKeyBootFile = KeepKeyBootFile {
        url: "https://github.com/keepkey/keepkey-firmware/releases/download/bl_v1.1.0/blupdater.bin",
        file: "keepkey-blupdater-1.1.0.bin",
        sha256: "d7ce979601d2473fac7fbe35093edecf04fe9a1ef2fb8f8e94f1c6f762d9ae88",
    };
    let v: alloc::vec::Vec<u32> = version
        .trim_start_matches('v')
        .split('.')
        .map(|p| p.parse().unwrap_or(0))
        .collect();
    let (major, minor) = (v.first().copied()?, v.get(1).copied().unwrap_or(0));
    match (major, minor) {
        (8.., _) | (7, 3..) => Some(&[BOOTSTRAP, BL_2_1_4, VARIANT]),
        (7, _) | (6, 1..) => Some(&[BOOTSTRAP, BL_2_0_0, VARIANT]),
        (6, 0) | (5, 5..) => Some(&[BOOTSTRAP_1, BL_1_1_0]),
        (5, 1..) => None,
        (1..=5, _) => Some(&[BOOTSTRAP_1, BL_1_0]),
        _ => None,
    }
}

/// One firmware image of KeepKey's GitHub releases.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeepKeyRelease {
    /// The release tag (`v7.14.2`).
    pub tag: String,
    /// The version (`7.14.2`).
    pub version: String,
    /// The asset's name on GitHub (`firmware.keepkey.bin`).
    pub asset: String,
    /// A name unique across releases, for the cache and the listing:
    /// `keepkey-7.14.2.bin`, `keepkey-7.14.3-btc.bin`.
    pub file: String,
    /// `YYYY-MM-DD`.
    pub date: String,
    /// GitHub's SHA-256 of the asset, where it lists one (2026 releases on).
    pub digest: Option<String>,
    /// The bitcoin-only build.
    pub btc: bool,
    /// A pre-release.
    pub pre: bool,
}

/// The firmware images a `keepkey/keepkey-firmware` release list (GitHub
/// API) offers, newest first: each `v<x.y.z>` tag's main firmware asset,
/// under each name it has had (`firmware.keepkey.bin` from 5.4,
/// `keepkey_main.bin` before, `keepkey.bin` once, in 4.0.3), and the
/// bitcoin-only build. Bootloader (`bl_*`), white-label (`wl_*`) and other
/// tags carry no firmware and are skipped, as are unsigned and salt builds
/// (docs/firmware.md, *KeepKey*).
pub fn keepkey_release_entries(list: &crate::json::Value) -> alloc::vec::Vec<KeepKeyRelease> {
    const NAMES: &[(&str, bool)] = &[
        ("firmware.keepkey.bin", false),
        ("keepkey_main.bin", false),
        ("keepkey.bin", false),
        ("firmware.keepkey.bitcoin-only.bin", true),
    ];
    let mut out = alloc::vec::Vec::new();
    for r in list.arr() {
        if r.get("draft").truthy() {
            continue;
        }
        let tag = r.get("tag_name").str().unwrap_or("");
        let Some(version) = tag.strip_prefix('v') else {
            continue;
        };
        if !version
            .split('.')
            .all(|p| !p.is_empty() && p.bytes().all(|c| c.is_ascii_digit()))
        {
            continue;
        }
        for a in r.get("assets").arr() {
            let name = a.get("name").str().unwrap_or("");
            let Some(&(_, btc)) = NAMES.iter().find(|(n, _)| *n == name) else {
                continue;
            };
            let digest = a
                .get("digest")
                .str()
                .and_then(|d| d.strip_prefix("sha256:"))
                .filter(|d| d.len() == 64)
                .map(|d| d.to_ascii_lowercase());
            out.push(KeepKeyRelease {
                tag: tag.into(),
                version: version.into(),
                asset: name.into(),
                file: if btc {
                    format!("keepkey-{version}-btc.bin")
                } else {
                    format!("keepkey-{version}.bin")
                },
                date: r
                    .get("published_at")
                    .str()
                    .unwrap_or("")
                    .get(..10)
                    .unwrap_or("")
                    .into(),
                digest,
                btc,
                pre: r.get("prerelease").truthy(),
            });
        }
    }
    out
}

/// The pieces of a Coinkite release file name:
/// `<UTC timestamp>-v<version>[-<board>]-coldcard[-factory].dfu`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ColdcardFileName<'a> {
    /// Build timestamp, `YYYY-MM-DDTHHMM`.
    pub timestamp: &'a str,
    /// Version without the leading `v` (`5.4.5`, `1.4.1Q`, `6.6.1X`).
    pub version: &'a str,
    /// Board tag (`mk4`, `q1`), or empty for the untagged Mk2/Mk3 builds.
    pub board: &'a str,
    /// A `-factory` image, which also programs the bootloader.
    pub factory: bool,
}

/// Split a Coinkite release file name. `None` if it does not have that shape.
pub fn parse_coldcard_name(name: &str) -> Option<ColdcardFileName<'_>> {
    let stem = name.strip_suffix(".dfu")?;
    let (stem, factory) = match stem.strip_suffix("-factory") {
        Some(s) => (s, true),
        None => (stem, false),
    };
    let stem = stem.strip_suffix("-coldcard")?;
    // The timestamp is the first 15 bytes: 2019-12-19T1623
    let timestamp = stem.get(..15)?;
    let rest = stem.get(15..)?.strip_prefix("-v")?;
    let (version, board) = match rest.split_once('-') {
        Some((v, b)) => (v, b),
        None => (rest, ""),
    };
    Some(ColdcardFileName {
        timestamp,
        version,
        board,
        factory,
    })
}

/// Whether a Coinkite release file is a plain build that carries the
/// application only and so cannot boot on its own: the Mk4/Mk5 (`mk4`,
/// `mk`) and Q (`q1`) lines publish their bootloader in the `-factory`
/// build of a release only (src/wallet/coldcard.rs refuses a plain one with
/// no bootloader in flash; once a factory image has left one there, a plain
/// one boots on it, as on a device). The Mk2/Mk3 builds carry no bootloader
/// and need none. `false` for a name of another shape.
pub fn coldcard_needs_factory(file: &str) -> bool {
    parse_coldcard_name(file).is_some_and(|n| !n.factory && matches!(n.board, "mk4" | "mk" | "q1"))
}

/// The order a Coinkite listing is offered in, as indices into `files`:
/// newest release first (a release being one version of one board, dated
/// by its newest build), and within a release the `-factory` build before
/// the plain one, which needs it first ([`coldcard_needs_factory`]). The
/// CLI's `fw list`, the server's `firmwareList` and the page's own list
/// (web/src/firmware/index.js `coldcardOrder`, the same rule) all use it.
/// Names of another shape go last, by name, newest first.
pub fn coldcard_order(files: &[&str]) -> alloc::vec::Vec<usize> {
    let parsed: alloc::vec::Vec<Option<ColdcardFileName<'_>>> =
        files.iter().map(|f| parse_coldcard_name(f)).collect();
    // A release's date: the newest timestamp among its builds.
    let release: alloc::vec::Vec<&str> = parsed
        .iter()
        .map(|n| match n {
            Some(n) => parsed
                .iter()
                .flatten()
                .filter(|m| m.version == n.version && m.board == n.board)
                .map(|m| m.timestamp)
                .max()
                .unwrap_or(n.timestamp),
            None => "",
        })
        .collect();
    let mut idx: alloc::vec::Vec<usize> = (0..files.len()).collect();
    idx.sort_by(|&a, &b| match (&parsed[a], &parsed[b]) {
        (Some(x), Some(y)) => release[b]
            .cmp(release[a])
            .then_with(|| y.version.cmp(x.version))
            .then_with(|| x.board.cmp(y.board))
            .then_with(|| y.factory.cmp(&x.factory))
            .then_with(|| files[b].cmp(files[a])),
        (Some(_), None) => core::cmp::Ordering::Less,
        (None, Some(_)) => core::cmp::Ordering::Greater,
        (None, None) => files[b].cmp(files[a]),
    });
    idx
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn coldcard_listing_offers_the_factory_build_first() {
        let files = [
            "2026-09-30T2025-v5.6.3-mk-coldcard.dfu",
            "2026-09-30T2026-v5.6.3-mk-coldcard-factory.dfu",
            "2026-09-03T1541-v5.6.2-mk-coldcard-factory.dfu",
            "2026-09-03T1542-v5.6.2-mk-coldcard.dfu",
            "2025-01-01T0000-v5.4.0-mk4-coldcard.dfu",
            "2019-12-19T1623-v3.0.6-coldcard.dfu",
            "notes.txt",
        ];
        let order: alloc::vec::Vec<&str> =
            coldcard_order(&files).iter().map(|&i| files[i]).collect();
        assert_eq!(
            order,
            [
                "2026-09-30T2026-v5.6.3-mk-coldcard-factory.dfu",
                "2026-09-30T2025-v5.6.3-mk-coldcard.dfu",
                "2026-09-03T1541-v5.6.2-mk-coldcard-factory.dfu",
                "2026-09-03T1542-v5.6.2-mk-coldcard.dfu",
                "2025-01-01T0000-v5.4.0-mk4-coldcard.dfu",
                "2019-12-19T1623-v3.0.6-coldcard.dfu",
                "notes.txt",
            ]
        );
        assert!(coldcard_needs_factory(files[0]));
        assert!(!coldcard_needs_factory(files[1]));
        assert!(coldcard_needs_factory(
            "2025-01-01T0000-v1.3.0Q-q1-coldcard.dfu"
        ));
        assert!(coldcard_needs_factory(files[4]));
        assert!(!coldcard_needs_factory(files[5]));
        assert!(!coldcard_needs_factory(
            "2020-01-01T0000-v4.0.0-mk3-coldcard.dfu"
        ));
        assert!(!coldcard_needs_factory("notes.txt"));
    }

    #[test]
    fn coldcard_names() {
        let n = parse_coldcard_name("2025-11-03T1527-v5.4.5-mk4-coldcard-factory.dfu").unwrap();
        assert_eq!((n.version, n.board, n.factory), ("5.4.5", "mk4", true));
        let n = parse_coldcard_name("2019-12-19T1623-v3.0.6-coldcard.dfu").unwrap();
        assert_eq!(
            (n.timestamp, n.version, n.board, n.factory),
            ("2019-12-19T1623", "3.0.6", "", false)
        );
        assert!(parse_coldcard_name("README.md").is_none());
    }

    #[test]
    fn bootloader_auto() {
        let m = crate::json::parse(
            br#"[{"version":[2,6,0],"bootloader_version":[2,1,0],"url":"data/firmware/t2t1/trezor-t2t1-2.6.0.bin"},
                 {"version":[2,5,3],"url":"data/firmware/t2t1/trezor-t2t1-2.5.3.bin"},
                 {"version":[2,0,5],"bootloader_version":[2,0,2],"url":"data/firmware/t2t1/trezor-t2t1-2.0.5.bin"},
                 {"version":[1,0,0]}]"#,
        )
        .unwrap();
        let r = trezor_releases("t2t1", &m);
        assert_eq!(r.len(), 3);
        assert_eq!(r[0].note(), "bootloader 2.1.0");
        assert_eq!(r[1].note(), "bootloader 2.1.0 (as 2.6.0 names)");
        assert_eq!(r[2].bootloader, "2.0.2");
        for x in &r {
            assert_eq!(
                note_bootloader(&format!("unverified; {}", x.note())),
                Some(x.bootloader.as_str())
            );
        }
        assert_eq!(
            trezor_bootloader_auto("T2T1", &r[1].note()).unwrap(),
            "bootloader/t2t1/bootloader-t2t1-2.1.0.bin"
        );
        assert!(trezor_bootloader_auto("T2T1", "bootloader ?").is_err());
        // An unpublished bootloader: the nearest earlier release's, else the
        // nearest later one's.
        let m = crate::json::parse(
            br#"[{"version":[2,11,0],"bootloader_version":[2,1,16],"url":"a"},
                 {"version":[2,8,7],"bootloader_version":[2,1,8],"url":"b"},
                 {"version":[2,8,0],"bootloader_version":[2,1,4],"url":"c"}]"#,
        )
        .unwrap();
        let r = trezor_releases("t2b1", &m);
        assert_eq!(
            r[1].note(),
            "bootloader 2.1.4 (as 2.8.0 names; 2.1.8 is not published)"
        );
        assert_eq!(note_bootloader(&r[1].note()), Some("2.1.4"));
        let m2 = crate::json::parse(
            br#"[{"version":[2,11,0],"bootloader_version":[2,1,16],"url":"a"},
                 {"version":[2,8,7],"bootloader_version":[2,1,8],"url":"b"}]"#,
        )
        .unwrap();
        assert_eq!(trezor_releases("t2b1", &m2)[1].bootloader, "2.1.16");
        // A run of unpublished ones (the Safe 5's 2.1.6–2.1.10) is passed
        // over to the nearest release naming one to be had: published, or
        // produced by wltemu (2.1.10).
        let m3 = crate::json::parse(
            br#"[{"version":[2,11,0],"bootloader_version":[2,1,16],"url":"a"},
                 {"version":[2,10,0],"bootloader_version":[2,1,10],"url":"b"},
                 {"version":[2,8,1],"bootloader_version":[2,1,6],"url":"c"}]"#,
        )
        .unwrap();
        // On the Safe 5 wltemu produces 2.1.10 (installed by 2.8.9): it is
        // taken as if published.
        let r3 = trezor_releases("t3t1", &m3);
        assert_eq!(
            r3[1].note(),
            "bootloader 2.1.10 (not published; installed by wltemu)"
        );
        // 2.1.6 too: the one 2.7.2 – 2.8.1 carry, inflated.
        assert_eq!(
            r3[2].note(),
            "bootloader 2.1.6 (not published; installed by wltemu)"
        );
        assert_eq!(note_bootloader(&r3[2].note()), Some("2.1.6"));
        assert!(r3[2].derived && !r3[0].derived);
        // The Safe 3 rev. B's 2.1.8, carried by 2.8.3 – 2.8.9: made too.
        let m5 = crate::json::parse(
            br#"[{"version":[2,8,10],"bootloader_version":[2,1,10],"url":"a"},
                 {"version":[2,8,9],"bootloader_version":[2,1,8],"url":"b"}]"#,
        )
        .unwrap();
        assert_eq!(
            trezor_releases("t3b1", &m5)[1].note(),
            "bootloader 2.1.8 (not published; installed by wltemu)"
        );
        // One that wltemu does not make is passed over to the nearest
        // release naming one to be had (the Safe 3 rev. A's 2.1.8, above).
        assert_eq!(
            trezor_releases("t2b1", &m5)[1].note(),
            "bootloader 2.1.10 (as 2.8.10 names; 2.1.8 is not published)"
        );
        // The Safe 7: 2.1.17 (2.12.0 on) borrows 2.11.1's 2.1.16; 2.1.14 and
        // 2.1.15 (2.9.3 – 2.10.0) have no earlier release naming a published
        // one, so they borrow 2.11.0's.
        let m4 = crate::json::parse(
            br#"[{"version":[2,13,1],"bootloader_version":[2,1,17],"url":"a"},
                 {"version":[2,11,1],"bootloader_version":[2,1,16],"url":"b"},
                 {"version":[2,11,0],"bootloader_version":[2,1,16],"url":"c"},
                 {"version":[2,10,0],"bootloader_version":[2,1,15],"url":"d"},
                 {"version":[2,9,3],"bootloader_version":[2,1,14],"url":"e"}]"#,
        )
        .unwrap();
        let r4 = trezor_releases("t3w1", &m4);
        assert_eq!(
            r4[0].note(),
            "bootloader 2.1.16 (as 2.11.1 names; 2.1.17 is not published)"
        );
        assert_eq!(
            r4[4].note(),
            "bootloader 2.1.16 (as 2.11.0 names; 2.1.14 is not published)"
        );
        assert_eq!(r4[3].bootloader, "2.1.16");
        // Elsewhere 2.1.8 is published, and named as it is (on the Model T,
        // 2.1.6 is not).
        assert_eq!(trezor_releases("t2t1", &m)[1].note(), "bootloader 2.1.8");
        assert_eq!(fw_spec("fw:1.14.3"), Some(("1.14.3", false)));
        assert_eq!(fw_spec("fw:5.4.5:factory"), Some(("5.4.5", true)));
        assert_eq!(fw_spec("x.bin"), None);
    }

    #[test]
    fn asset_patterns() {
        assert_eq!(
            asset_flavour("catcard-mk3-", "catcard-mk3-bitcoin-7.0.0.dfu"),
            Some("bitcoin-7.0.0.dfu")
        );
        assert_eq!(asset_flavour("pro.", "touch.4.0.bin"), None);
        let pp = "v*-founders-passport.bin";
        assert_eq!(asset_flavour(pp, "v2.4.0-founders-passport.bin"), Some(""));
        assert_eq!(asset_flavour(pp, "v2.4.0-passport.bin"), None);
        assert_eq!(asset_flavour(pp, "v2.4.0-founders-passport.bin.sig"), None);
        assert_eq!(asset_flavour("krux-v*.zip", "krux-v26.11.0.zip"), Some(""));
        assert_eq!(asset_flavour("krux-v*.zip", "krux-v24.11.1.zip.sig"), None);
    }

    /// OneKey 1S releases, by the sizes GitHub lists for them.
    #[test]
    fn onekey_combined_assets() {
        // 3.15.0: the bare image is sound, the combined one is not offered.
        let r = [
            ("classic1s.3.15.0-Stable-c9ddd18.signed.bin", 1_509_896),
            (
                "classic1s.3.15.0-Stable-c9ddd18_thd89_app_PROD_20250813_1.1.7_353c593_0x10.signed.bin",
                1_666_568,
            ),
            (
                "thd89_app_PROD_20250813_1.1.7_353c593_0x10.align.signed.enc.bin",
                156_672,
            ),
        ];
        assert_eq!(mcu_assets(&r), [true, false, false]);
        // 3.14.0: the bare image is one byte short; the combined one stands.
        let r = [
            ("classic1s.3.14.0-Stable-01d2929.signed.bin", 1_491_287),
            (
                "classic1s.3.14.0-Stable-01d2929_thd89_app_PROD_20250813_1.1.7_353c593_0x10.signed.bin",
                1_647_960,
            ),
            (
                "thd89_app_PROD_20250813_1.1.7_353c593_0x10.align.signed.enc.bin",
                156_672,
            ),
        ];
        assert_eq!(mcu_assets(&r), [false, true, false]);
        // 3.16.0 joins with a dot.
        let r = [
            ("classic1s.3.16.0-Stable-be46692.signed.bin", 1_510_672),
            (
                "classic1s.3.16.0-Stable-be46692.thd89_app_PROD_20250813_1.1.7_353c593_0x10.signed.bin",
                1_667_344,
            ),
            (
                "thd89_app_PROD_20250813_1.1.7_353c593_0x10.align.signed.enc.bin",
                156_672,
            ),
        ];
        assert_eq!(mcu_assets(&r), [true, false, false]);
        // 3.10.2: only the combined one.
        let r = [(
            "classic1s.3.10.2-Stable-0102-2519c34_thd89_0x10_app-1.1.4-0911-dc9ad61_aligned.signed.bin",
            1_534_040,
        )];
        assert_eq!(mcu_assets(&r), [true]);
        // No SE app at all: everything else as before.
        assert_eq!(mcu_assets(&[("pro.4.21.0.bin", 9)]), [true]);
    }

    #[test]
    fn keepkey_releases() {
        let m = crate::json::parse(
            br#"[{"tag_name":"v7.14.3","published_at":"2026-10-16T00:00:00Z","assets":[
                   {"name":"firmware.keepkey.bitcoin-only.bin","digest":"sha256:74B6B2D03E38A00000000000000000000000000000000000000000000000000A"},
                   {"name":"HASHES.txt","digest":"sha256:00"}]},
                 {"tag_name":"emulator-dylib-latest","assets":[{"name":"libkkemu.dylib"}]},
                 {"tag_name":"bl_v2.0.0","assets":[{"name":"blupdater.bin"}]},
                 {"tag_name":"v7.10.0","published_at":"2025-02-12T00:00:00Z","assets":[{"name":"firmware.keepkey.bin","digest":null}]},
                 {"tag_name":"v4.0.1","assets":[{"name":"bootloader_main.bin"},{"name":"keepkey_main.bin"}]},
                 {"tag_name":"v3.1.0","assets":[{"name":"keepkey_main_unsigned.bin"}]}]"#,
        )
        .unwrap();
        let r = keepkey_release_entries(&m);
        let files: alloc::vec::Vec<_> = r.iter().map(|e| e.file.as_str()).collect();
        assert_eq!(
            files,
            [
                "keepkey-7.14.3-btc.bin",
                "keepkey-7.10.0.bin",
                "keepkey-4.0.1.bin"
            ]
        );
        assert!(r[0].btc && r[0].digest.as_deref().is_some_and(|d| d.ends_with('a')));
        assert_eq!(r[1].date, "2025-02-12");
        assert_eq!(r[1].digest, None);
        assert_eq!(r[2].asset, "keepkey_main.bin");
        let bl = |v: &str| keepkey_boot(v).map(|f| f[1].file);
        assert_eq!(bl("6.0.4"), Some("keepkey-blupdater-1.1.0.bin"));
        assert_eq!(bl("5.6.1"), Some("keepkey-blupdater-1.1.0.bin"));
        assert_eq!(bl("5.4.1"), None);
        assert_eq!(bl("5.1.0"), None);
        assert_eq!(bl("5.0.1"), Some("keepkey-bootloader-main-4.0.1.bin"));
        assert_eq!(bl("1.0.3"), Some("keepkey-bootloader-main-4.0.1.bin"));
        assert_eq!(bl("7.14.2"), Some("keepkey-bootloader-2.1.4.bin"));
        assert_eq!(bl("7.3.2"), Some("keepkey-bootloader-2.1.4.bin"));
        assert_eq!(bl("7.2.1"), Some("keepkey-blupdater-2.0.0.bin"));
        assert_eq!(bl("6.1.0"), Some("keepkey-blupdater-2.0.0.bin"));
        assert_eq!(bl("5.5.0"), Some("keepkey-blupdater-1.1.0.bin"));
    }

    #[test]
    fn urls() {
        assert_eq!(
            trezor_image_url("data/firmware/t1b1/trezor-t1b1-1.14.3.bin"),
            "https://data.trezor.io/firmware/t1b1/trezor-t1b1-1.14.3.bin"
        );
        let [gh, td] = trezor_data_urls("data/firmware/t1b1/trezor-t1b1-1.14.3.bin");
        assert_eq!(
            gh,
            "https://media.githubusercontent.com/media/trezor/data/master/firmware/t1b1/trezor-t1b1-1.14.3.bin"
        );
        assert_eq!(
            td,
            trezor_image_url("data/firmware/t1b1/trezor-t1b1-1.14.3.bin")
        );
        assert_eq!(
            trezor_releases_urls("t2t1")[0],
            "https://raw.githubusercontent.com/trezor/data/master/firmware/t2t1/releases.json"
        );
    }
}
