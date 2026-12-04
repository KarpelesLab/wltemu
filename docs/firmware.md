# Firmware sources

wltemu never ships a vendor image (CLAUDE.md). It fetches published images at
run time or loads what the user supplies, and caches them in `fw/` (gitignored).

The sources and the trust model are the ones
[catcard-mgr](https://github.com/TibaneLabs/catcard-mgr) already uses: **every
list carries a SHA-256 per file from a source we trust, and every download is
checked against it before the emulator sees a byte.** The hosts that deliver
the bytes are not trusted. Checked on 2026-12-05.

| family | list (trusted) | bytes from | checksum |
|---|---|---|---|
| Coldcard | Coinkite's `signatures.txt`, clearsigned by Coinkite's release key (pinned: `4589 779A DFC1 4F33 2753 4EA8 A3A3 1BAD 5A2A 5B10`), read from `raw.githubusercontent.com/TibaneLabs/coldcard-firmware-archive/main/signatures.txt` | `media.githubusercontent.com/media/TibaneLabs/coldcard-firmware-archive/main/<dir>/<file>` (Git LFS: `raw.*` would return the pointer) | SHA-256 from the signed text |
| CatCard | GitHub releases API, `TibaneLabs/catcard` | `gh-release.tibane.net/<repo>/<tag>/<asset>` | the asset's `digest` in the API |
| OneKey | GitHub releases API, `OneKeyHQ/firmware`, `firmware-classic1s`, `firmware-pro` | `gh-release.tibane.net/...` | the asset's `digest` |
| Trezor | `data.trezor.io/firmware/<slug>/releases.json` | `data.trezor.io/firmware/<slug>/trezor-<slug>-<ver>.bin` | none published: shown as **unverified** |

**Trezor fallback.** Trezor's own GitHub repository `trezor/data` carries the
same `firmware/<slug>/releases.json` (identical for all six models, checked
2026-12-05) and the same files in Git LFS
(`media.githubusercontent.com/media/trezor/data/master/firmware/...`,
byte-identical). The web UI uses it as the **primary** source for both the
list and the download, with `data.trezor.io` as the fallback: some Chrome
setups refuse the request to `data.trezor.io` (not reproduced; cause
unknown), and GitHub's LFS host is the path the Coldcard archive already
relies on.

GitHub's release file host sends no CORS headers, so a page cannot read it;
`gh-release.tibane.net` is a caching proxy that adds them. The archive's LFS
host and `data.trezor.io` send `Access-Control-Allow-Origin: *` themselves.

In the browser: `web/src/firmware/` (`pgp.ts` and `coinkite-key.ts` are
catcard-mgr's, unchanged). In Rust: `src/firmware/sources.rs` has the URLs, and
the native fetcher (`wltemu fw`, `src/bin/wltemu/fw.rs`, docs/automation.md)
does the same checks, with `pgp.ts` ported to Rust (`src/bin/wltemu/pgp.rs`).

## Coldcard

Archive directories: `mk/` (Mk3/4/5 stable, v3.0.6 – v5.6.x), `q1/` (Q stable,
v0.0.3Q –), `edge-mk/`, `edge-q1/` (experimental). File names:
`<UTC build timestamp>-v<version>[-<board>]-coldcard[-factory].dfu`
(`firmware::sources::parse_coldcard_name`). Untagged files are the Mk2/Mk3
builds (newer files also say `mk3`); `mk4` runs on Mk4, `mk` on Mk4 and Mk5.

**Which images carry the bootloader** (seen in the images, 2026-12-05): a Mk3
release `.dfu` has two elements, the application at `0x08008000` and the
bootloader at `0x08000000`. From Mk4 on, the plain release has the
application only (`0x08020000`); the bootloader is in the **`-factory`**
image. So a Mk4/Mk5/Q board boots the real bootloader from a factory image of
the same line, and can then be given any plain release as an update — which
is also how the device itself is upgraded.

## Trezor

Slugs and version ranges in the manifests: `t1b1` (38 versions, 1.3.6 →),
`t2t1` (50, 2.0.5 →), `t2b1` (21, 2.6.3 →), `t3b1` (18, 2.8.3 →), `t3t1` (21,
2.7.2 →), `t3w1` (14, 2.9.3 →). Each manifest entry gives `version`,
`bootloader_version`, `min_bootloader_version`, `fingerprint` and the URL; the
fetcher checks the fingerprint where the manifest gives one.

The header layouts in `src/firmware/trezor.rs` were established from the
images themselves; the firmware's source and documentation are GPL-3.0 and are
not read.

For the Model One (`t1b1`) the manifest's `fingerprint` of a `TRZR` image is
the SHA-256 of the file after its 256-byte header (checked on 1.3.6, 1.6.1,
1.7.2, 1.7.3 and 1.8.0); how it is computed for a `TRZF` image is not
established yet.

### Model One bootloaders (found 2026-12-05)

Two first-party sources, both on `data.trezor.io`:

1. **Published bootloader files**: `https://data.trezor.io/bootloader/t1b1/bootloader-t1b1-<version>.bin`
   (the same bytes are also at `bootloader/1/bootloader-<version>.bin`).
   Present for **1.8.0, 1.10.0, 1.11.0, 1.12.1**, 32,768 bytes each; no
   other version answered (1.2.0–1.6.1, 1.9.0, 1.12.0, 1.13.0 tried; there is
   no directory listing or bootloader manifest). Found by trying the path
   pattern of the firmware files.
   **Verified**: each file's double SHA-256, `SHA-256(SHA-256(file))`, equals
   the `bootloader_hash` that `firmware/t1b1/releases.json` gives for the
   releases shipping that `bootloader_version`:

   | bootloader | `bootloader_hash` (= SHA-256²) | SHA-256 of the file |
   |---|---|---|
   | 1.8.0 | `f7fa165b…6391d8` | `056425dc…702fc7` |
   | 1.10.0 | `7447a417…f4d62a5c` | `8db5ab6e…f57dc63b` |
   | 1.11.0 | `fa12a44f…9af9e8e2` | `0283ec8c…e08ef788` |
   | 1.12.1 | `94f1c90d…49d1edd0` | `2c41be8c…10986f70` |

2. **Inside the firmware images.** Every Model One release from **1.6.1** on
   carries the bootloader it ships with, verbatim (it installs it on the
   device). Releases 1.8.0–1.14.3 contain the published file above, byte for
   byte, for exactly the `bootloader_version` the manifest lists. Releases
   1.6.1–1.7.3 contain bootloaders that are not published separately, each
   naming itself as the manifest says (`Loader 1.4.0` in 1.6.1, `1.5.0` in
   1.6.2, `1.5.1` in 1.6.3, `1.6.0` in 1.7.1/1.7.2, `1.6.1` in 1.7.3); their
   provenance is the signed release image, whose `fingerprint` checks against
   the manifest. 1.3.6–1.6.0 carry none.

   wltemu finds the blob by its vector table (an initial SP of `0x2001_FFF8`
   or `0x2002_0000` followed by six Thumb handler addresses inside the first
   32 KiB of flash; it sits at an unaligned offset) and takes 32 KiB from
   there (`src/wallet/trezor/t1.rs`, `bootloader_in`). This is reading the
   image's structure, not disassembling it.

So a Model One image of 1.6.1 or later boots through its own stock
bootloader with no extra download; earlier ones take a bootloader from
another release (1.4.0, carried by 1.6.1, is the oldest available) or boot
directly (docs/wallets/trezor.md). The Model T and later: not investigated
here (the update images carry neither boardloader nor bootloader); see
`docs/PLAN.md` §5.2.

## OneKey

| model | repo | asset prefix | tags |
|---|---|---|---|
| Classic | `OneKeyHQ/firmware` | `classic.` | `classic/vX.Y.Z` |
| Touch | `OneKeyHQ/firmware` | `touch.` | `touch/vX.Y.Z` |
| Classic 1S | `OneKeyHQ/firmware-classic1s` | `classic1s.` | `vX.Y.Z[-btc]` |
| Pro | `OneKeyHQ/firmware-pro` | `pro.` | `vX.Y.Z[-btc]` |

`-btc` tags are Bitcoin-only builds. Releases also carry the secure element's
application (`thd89_app_*.enc*.bin`), encrypted. The image header's version
field reads `2.99.99` in every release seen, so the version comes from the
asset name.

## CatCard

`TibaneLabs/catcard` releases: `catcard-{mk3,mk4-mk5,q1}[-bitcoin][-games]-<version>.dfu`,
one element at the application base, no bootloader (it is installed through
the stock bootloader). Listed in the UI on every Coldcard model after
Coinkite's own.

## Open questions

- Trezor boardloader/bootloader images from a first-party source: found for
  the Model One (above); open for the Model T and later.
- The Model One bootloaders shipped with 1.3.6–1.6.0 (1.2.x/1.3.x).
- How the `fingerprint` of a `TRZF` Trezor image is computed.
- OneKey firmware licence (the GitHub API reports "Other"; no `LICENSE` at the
  root of `firmware-pro`).
- OneKey Classic / Touch hardware revisions and which images each accepts.
