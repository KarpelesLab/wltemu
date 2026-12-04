//! Where published firmware lives, and how its file names read.
//!
//! The Coldcard archive (via `media.githubusercontent.com`) and
//! `data.trezor.io` were checked to answer browser requests from any origin
//! (`Access-Control-Allow-Origin: *`), so the web UI fetches those images
//! directly. GitHub release assets (OneKey) are not: there the browser build
//! takes an upload, and the local server fetches on its behalf
//! (docs/firmware.md).

use alloc::format;
use alloc::string::String;

/// The Coldcard archive's GitHub repository.
pub const COLDCARD_ARCHIVE_REPO: &str = "TibaneLabs/coldcard-firmware-archive";

/// Listing of one archive directory (GitHub contents API; 60 requests/hour
/// unauthenticated, so the UI caches it).
pub fn coldcard_listing_url(dir: &str) -> String {
    format!("https://api.github.com/repos/{COLDCARD_ARCHIVE_REPO}/contents/{dir}")
}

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

/// A repository's release list (GitHub API). Readable from a browser; the
/// asset downloads it points at are not (no CORS on the redirect).
pub fn github_releases_url(repo: &str) -> String {
    format!("https://api.github.com/repos/{repo}/releases?per_page=100")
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
