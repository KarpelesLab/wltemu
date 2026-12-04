# Firmware sources

wltemu never ships a vendor image (CLAUDE.md). It fetches published images at
run time or loads what the user supplies, and caches them in `fw/` (gitignored).
Everything below was checked on 2026-12-05.

| family | listing | download | browser CORS | format |
|---|---|---|---|---|
| Coldcard | GitHub contents API: `api.github.com/repos/TibaneLabs/coldcard-firmware-archive/contents/<dir>` (60 req/h unauthenticated) | `media.githubusercontent.com/media/TibaneLabs/coldcard-firmware-archive/main/<dir>/<file>` — the archive is in **Git LFS**, so `raw.githubusercontent.com` returns the pointer, not the image | `*` on both | DfuSe |
| Trezor | `data.trezor.io/firmware/<slug>/releases.json` | `data.trezor.io/firmware/<slug>/trezor-<slug>-<ver>.bin` (the manifest's `url`) | `*` | `TRZR` / `TRZF` / `TRZV`+`TRZF` |
| OneKey | GitHub releases API: `api.github.com/repos/OneKeyHQ/<repo>/releases` | `github.com/OneKeyHQ/<repo>/releases/download/<tag>/<asset>` | **none** on the download redirect: upload, or via `wltemu serve` | `TRZF` (Classic line), `OKTV`+`TC2F` (Pro) |
| CatCard | `../coldcard/catcard/out/` (local build) | — | — | DfuSe |

## Coldcard

Archive directories: `mk/` (Mk3/4/5 stable, v3.0.6 – v5.6.x), `q1/` (Q stable,
v0.0.3Q –), `edge-mk/`, `edge-q1/` (experimental). File names:
`<UTC build timestamp>-v<version>[-<board>]-coldcard[-factory].dfu`
(`firmware::sources::parse_coldcard_name`). Untagged files are the Mk2/Mk3
builds; `-mk4` runs on Mk4 and Mk5. Every release `.dfu` has two elements, the
application and the factory bootloader at `0x08000000` — so the real bootloader
runs (`../coldcard/coldcard-emu/README.md`). `signatures.txt` in the archive
carries Coinkite's SHA-256 for each file; the fetcher verifies it.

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

## Open questions

- Trezor boardloader/bootloader images from a first-party source.
- OneKey firmware licence (the GitHub API reports "Other"; no `LICENSE` at the
  root of `firmware-pro`).
- OneKey Classic / Touch hardware revisions and which images each accepts.
