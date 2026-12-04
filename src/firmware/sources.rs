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
//! - Trezor: `data.trezor.io` answers browsers directly.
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

/// Trezor's release manifest for one model slug (`t1b1`, `t2t1`, ...).
pub fn trezor_releases_url(slug: &str) -> String {
    format!("https://data.trezor.io/firmware/{slug}/releases.json")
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
    format!("https://data.trezor.io/bootloader/{slug}/bootloader-{slug}-{version}.bin")
}

/// A repository's release list (GitHub API), with each asset's `digest`.
pub fn github_releases_url(repo: &str) -> String {
    format!("https://api.github.com/repos/{repo}/releases?per_page=100")
}

/// One release asset, through [`GH_RELEASE_PROXY`]. Check it against the
/// release list's digest before use.
pub fn github_asset_url(repo: &str, tag: &str, asset: &str) -> String {
    format!("{GH_RELEASE_PROXY}/{repo}/{tag}/{asset}")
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

#[cfg(test)]
mod tests {
    use super::*;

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
    fn urls() {
        assert_eq!(
            trezor_image_url("data/firmware/t1b1/trezor-t1b1-1.14.3.bin"),
            "https://data.trezor.io/firmware/t1b1/trezor-t1b1-1.14.3.bin"
        );
    }
}
