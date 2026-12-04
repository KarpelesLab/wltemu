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

Update images do not contain the boardloader or bootloader. How a Trezor boots
in wltemu is open: see `docs/PLAN.md` §5.2.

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

- Trezor boardloader/bootloader images from a first-party source.
- OneKey firmware licence (the GitHub API reports "Other"; no `LICENSE` at the
  root of `firmware-pro`).
- OneKey Classic / Touch hardware revisions and which images each accepts.
