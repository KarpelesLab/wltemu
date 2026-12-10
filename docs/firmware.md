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
| Foundation Passport | GitHub releases API, `Foundation-Devices/passport2`, assets `v*-founders-passport.bin` | `gh-release.tibane.net/...` | the asset's `digest`: v2.3.8 and later (2025-07 on); older assets have none and are not offered (each release's `-sha256` file and `.sig` are not used yet) |
| Krux | GitHub releases API, `selfcustody/krux`, assets `krux-v*.zip` (one zip, every board) | `gh-release.tibane.net/...` | the asset's `digest`: v25.09.0 and later; older zips have none and are not offered (their `SHA256SUMS.sig` / `.zip.sig`, Krux's key, is not checked yet) |

A source's asset `prefix` is a prefix, or a pattern with one `*`
(`v*-founders-passport.bin`: Passport's asset names start with the version;
`firmware::sources::asset_flavour`, and the page's copy of it).
| Trezor | `data.trezor.io/firmware/<slug>/releases.json` | `data.trezor.io/firmware/<slug>/trezor-<slug>-<ver>.bin` | none published: shown as **unverified** |
| Specter DIY | GitHub releases API, `cryptoadvance/specter-diy`, `initial_firmware_v*.bin` | `gh-release.tibane.net/...` | the asset's `digest` (only releases the API gives one for: 1.10.3, 1.10.5 as of 2026-12-06) |
| BitBox02 / Nova | GitHub releases API, `BitBoxSwiss/bitbox02-firmware` (`firmware-bitbox02[nova]-*`, `firmware.v*`, `firmware-btc.v*`) | `gh-release.tibane.net/...` | the asset's `digest` (9.23.0 and later carry one) |
| KeepKey | GitHub releases API, `keepkey/keepkey-firmware` (`v*` tags) | `gh-release.tibane.net/...`, GitHub's download host as the fallback | the asset's `digest` (2026 releases on); before that none: **unverified** |

**Trezor fallback.** Trezor's own GitHub repository `trezor/data` carries the
same `firmware/<slug>/releases.json` (identical for all six models, checked
2026-12-05) and the same files in Git LFS
(`media.githubusercontent.com/media/trezor/data/master/firmware/...`,
byte-identical). The web UI and the native fetcher both use it as the
**primary** source for the list, the images and `bootloader auto`, with
`data.trezor.io` as the fallback (`firmware::sources::trezor_releases_urls`,
`trezor_data_urls`): some Chrome setups refuse the request to
`data.trezor.io` (not reproduced; cause unknown), and GitHub's LFS host is
the path the Coldcard archive already relies on.

GitHub's release file host sends no CORS headers, so a page cannot read it;
`gh-release.tibane.net` is a caching proxy that adds them. The archive's LFS
host and `data.trezor.io` send `Access-Control-Allow-Origin: *` themselves.

In the browser: `web/src/firmware/` (`pgp.ts` and `coinkite-key.ts` are
catcard-mgr's, unchanged). In Rust: `src/firmware/sources.rs` has the URLs, and
the native fetcher (`wltemu fw`, `src/bin/wltemu/fw.rs`, docs/automation.md)
does the same checks, with `pgp.ts` ported to Rust (`src/bin/wltemu/pgp.rs`).
Its HTTPS is [rsurl](https://crates.io/crates/rsurl) (`src/http.rs`, under
the `cli` feature): `https://` only, redirects included, up to five, and
the proxy from the environment (`https_proxy`, `no_proxy`, curl's rules).

**Through `wltemu serve`.** A page connected to a local server does not
fetch firmware itself: its firmware panel asks the server
(`firmwareList {model}`, `firmwareFetch {model, source, file, bootloader?}`,
then `open {model, staged: true}`; `src/serve/firmware.rs`), which lists
and downloads with the same fetcher, cache (`--cache DIR`) and checks as
`wltemu fw`, and boots the image where it is: the bytes never pass through
the browser. Only files the model's catalog sources list can be named, by
their listed file name. A server without it (the library's `Config` with no
`firmware`) answers with an error, and the page falls back to fetching in
the browser, as it does on GitHub Pages.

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

The lists steer to that order (`firmware::sources::coldcard_order` and
`coldcard_needs_factory`; the page's own list follows the same rule in
`web/src/firmware/index.js`): `wltemu fw list`, the server's `firmwareList`
and the page all put a release's `(factory)` build before its plain one,
and mark a plain Mk4/Mk5/Q build "needs factory image first" (`needsFactory`
in `firmwareList`, "needs a factory image first" in `fw list`; an edge build has no factory build of its own, so any factory image of its line goes first).
A page link `?version=<v>` follows the list: a plain Mk4/Mk5/Q build that has
a factory build of its release opens that factory build (the log says so),
over the server's list or the page's own; one with none (an edge build) opens
as asked, with a warning. Scenarios' `fw:<v>` stay exact (`fw:<v>:factory`
for the factory build), as on the command line.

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
directly (docs/wallets/trezor.md).

### Model T, Safe 5 and Safe 3 rev. B bootloaders (found 2026-12-05)

`trezor/trezor-firmware` has no GitHub release assets (the releases API
returns an empty list). The Model One path pattern works for the later models
too, for the `bootloader_version` values their manifests name:
`https://data.trezor.io/bootloader/<slug>/bootloader-<slug>-<version>.bin`.

| slug | answered | 404 |
|---|---|---|
| `t2t1` | 2.0.2, 2.0.3, 2.1.0, 2.1.4, 2.1.8, 2.1.16 | 2.0.0, 2.1.6 |
| `t3t1` | 2.1.16 | 2.1.6, 2.1.8, 2.1.9, 2.1.10 |
| `t3b1` | 2.1.10, 2.1.16, 2.1.18 | 2.1.8 |
| `t3w1` | 2.1.16 | 2.1.14, 2.1.15, 2.1.17 |

A release whose bootloader is in the 404 column still runs: every firmware
from 2.6 carries its bootloader and installs it at its first start over the
one it finds (docs/wallets/trezor.md, *Firmware that installs its own
bootloader*). So for each bootloader in the 404 column (and the Safe 3 rev.
A's 2.1.8; `TREZOR_UNPUBLISHED_BOOTLOADERS` in `src/firmware/sources.rs`,
and the page's copy) `bootloader auto` takes the bootloader the nearest
earlier release names (`t2b1` 2.8.7–2.10.0: 2.8.0's 2.1.4, as on a device
updated from 2.8.0; `t2t1` 2.8.1: 2.7.2's 2.1.4; `t3w1` 2.12.0–2.13.1: 2.11.1's 2.1.16), or with none the nearest
later one's (`t3w1` 2.9.3–2.10.0: 2.11.0's 2.1.16; `t2t1` 2.0.5–2.0.9,
which carry no bootloader and so keep it: 2.0.10's 2.0.2); the listing's
note says so (`bootloader 2.1.4 (as 2.8.0 names; 2.1.8 is not
published)`).

The Safe 5's and the Safe 3 rev. B's 2.1.8 are **made by wltemu** instead
(`TREZOR_DERIVED_BOOTLOADERS`, since 2026-12-10; the rev. B's since
2026-12-11, before which 2.8.3–2.8.9 ran on 2.8.10's 2.1.10 and installed
their 2.1.8 over it): none of 2.1.6–2.1.10 is published, and 2.11.0's 2.1.16
stops a SysTick that 2.7.2–2.8.3 never start. `bootloader auto` inflates
the 2.1.6 that 2.7.2 carries (a raw DEFLATE stream in its image,
`t3::carried_bootloader`), and runs the release that installs each other
one (2.8.7 → 2.1.9 over 2.1.16, 2.8.3 → 2.1.8 over that 2.1.9, 2.8.9 →
2.1.10 over 2.1.16) in the emulator, reading the bootloader back out of
its flash. It keeps each in the cache (`files/trezor/derived/`, never in
the repository) and then treats it as published: 2.7.2–2.8.1 run on
2.1.6, 2.8.7 on 2.1.9, 2.8.3 on 2.1.8, 2.8.9–2.10.0 on 2.1.10 (`bootloader
2.1.6 (not published; installed by wltemu)`). The rev. B's 2.8.3, 2.8.7
and 2.8.9 carry one and the same 2.1.8 (SHA-256 `7d18d81e…`, the bytes
2.8.3 writes over 2.1.10, and 2.8.10's carried 2.1.10 is the published
file byte for byte), which `bootloader auto` inflates from 2.8.3's image.
The CLI, `wltemu matrix`,
`wltemu serve` and the browser build all do this; the page runs the same
library code in a worker and keeps the result in the browser's Cache
Storage (docs/wallets/trezor.md, *Firmware that installs its own
bootloader*).

Each starts with a `TRZB` header: its length at +4 (0x400; the vector table
follows), the version at +16 and, from 2.1.x, the model tag at +24 (`T2T1`).
**Not verified against a manifest hash**: the `t2t1`, `t3t1` and `t3b1`
manifests carry no `bootloader_hash` field. Their provenance is the
first-party host and the path pattern the Model One files verify on.

No boardloader is published for any model, and no image carries one (the
bootloader a Safe 5 or Safe 3 rev. B release carries is a DEFLATE stream,
above; the boardloader is in none). So a Model T runs its stock bootloader behind a
boardloader stand-in of ours, or boots the firmware directly
(docs/wallets/trezor.md, *Model T*).

A Model T firmware image is not programmed contiguously: the first 768 KiB
go at `0x08040000` and the rest at `0x08120000` (flash bank 2), as the
image's own pointers show (`src/wallet/trezor/t2.rs`). Safe 5 and Safe 3
rev. B images run from `0x0C050000` (the STM32U5's secure flash alias): 1416
pointers land on string starts at that base in Safe 5 2.13.1, at most 143 at
any other. Their bootloaders go at `0x0C010000` (vectors after the 0x400-byte
`TRZB` header), established the same way (docs/wallets/trezor.md, *Safe 5
and Safe 3 rev. B*).

## OneKey

| model | repo | asset prefix | tags |
|---|---|---|---|
| Classic | `OneKeyHQ/firmware` | `classic.` | `classic/vX.Y.Z` |
| Touch | `OneKeyHQ/firmware` | `touch.` | `touch/vX.Y.Z` |
| Classic 1S | `OneKeyHQ/firmware-classic1s` | `classic1s.` | `vX.Y.Z[-btc]` |
| Pro | `OneKeyHQ/firmware-pro` | `pro.` | `vX.Y.Z[-btc]` |

`-btc` tags are Bitcoin-only builds. Releases also carry the secure element's
application (`thd89_app_*.enc*.bin`), encrypted.

**Touch bootloader and resources.** The Touch's bootloaders are separate
assets of a few releases; OneKey's update service (its `config.json`,
`touch.firmware-v8[]`, read 2026-12-08) pairs 4.12.0 with bootloader 2.5.2
(`bootloaderResource`), the last published, in `touch/v4.10.0`: that is
`bootloader auto` on the Touch (`sources::ONEKEY_TOUCH_BOOT`, SHA-256
pinned). The same entry names the release's **resource package**
(`fullResource`, `res-<version>.zip`: fonts and pictures the application
reads off its eMMC; docs/wallets/onekey.md, *Touch: the eMMC*), served from
`web.onekey-asset.com/hardware/touch/resource/`, not GitHub: `resources
auto` fetches it into the cache as `files/onekey/touch-<package>.zip`,
checked against a SHA-256 pinned for 4.12.0 (no digest is published;
another version is checked against the first-seen one). The release
entries of the same file go back to 4.4.0 (`res-4.4.0.zip`; 4.6.0, 4.9.0
and 4.9.1 have theirs on the host too); its older entries pair 4.0.0 with
`common.onekey-asset.com/hw/assets/res-v1.1.0.zip` and 3.4.0 with
`res-v1.0.0-without-font.zip`. No package is named for 4.1.0-4.3.0 and
4.5.x: they get the one of the release before them that has one (4.0.0's,
4.4.0's), as a device updated to them would still carry [?]
(`sources::onekey_touch_resources`). The image header's version
field reads `2.99.99` in every release seen, so the version comes from the
asset name. The Touch's releases before 4.11.0 carry no GitHub digest:
they are listed **unverified**, their first-seen SHA-256 pinned, as
Trezor's.

## KeepKey

`keepkey/keepkey-firmware` releases (checked 2026-12-06): firmware under the
`v<x.y.z>` tags as `firmware.keepkey.bin` (5.4 on), `keepkey_main.bin`
(1.0.3 to 5.3), `keepkey.bin` (4.0.3), plus a bitcoin-only build in 7.14.3
(`firmware.keepkey.bitcoin-only.bin`). Tags `bl_v*` carry bootloader
updaters (`blupdater.bin`), `wl_*` white-label variants, and one
`emulator-dylib-latest` an emulator library (not used). Only the 2026
releases' assets have a GitHub `digest`; earlier ones are listed
**unverified** and pinned at their first download, as Trezor's. 7.14.x
releases also publish `HASHES.txt` (the SHA-256 of the file and of its
payload after the 256-byte header). Listed under unique cache names,
`keepkey-<version>[-btc].bin` (`firmware::sources::keepkey_release_entries`).

**Boot code** (`bootloader auto`, `wltemu fw fetch ... --bootloader`;
`firmware::sources::keepkey_boot`): no release image carries the bootstrap,
variant or bootloader. KeepKey publishes its release build of bootloader
2.1.4 with its bootstrap and variants in `keepkey/keepkey-diy`
(`build_bl2.1.4_release/`, MIT), each with a SHA-256 in that directory's
`build_bl2.1.4_release.sha256`; wltemu fetches them from a pinned commit
and checks those digests. That `bootloader.bin` is byte for byte the
bootloader `v7.3.2/blupdater.bin` carries. Bootloader 2.0.0 comes from
`bl_v2.0.0/blupdater.bin` (no digest published; pinned at first download),
which carries it. Firmware 7.3 and later gets 2.1.4, 6.1 to 7.2 (which refuse 2.1.4) 2.0.0;
5.5 to 6.0 (which refuse 2.x) get bootloader 1.1.0 from `bl_v1.1.0/blupdater.bin`
(175,872 bytes inside it) behind the 1.x bootstrap `v4.0.1/bootstrap_main.bin`,
and no variant (both pinned at first download); 1.0 to 5.0 the bootloader
1.0.x `v4.0.1/bootloader_main.bin` behind the same bootstrap (pinned at first
download). 5.1 to 5.4 have no `auto`: no published bootloader runs them
(docs/wallets/keepkey.md, *Firmware before 6.1*). The web page lists
and fetches the same, with the same digests (`web/src/firmware`,
`keepkeyBootFiles`).

## Ledger

None. wltemu lists, fetches and caches no Ledger or ST image; the Nano S
board runs the images its user loads (docs/wallets/ledger.md).

## CatCard

`TibaneLabs/catcard` releases: `catcard-{mk3,mk4-mk5,q1}[-bitcoin][-games]-<version>.dfu`,
one element at the application base, no bootloader (it is installed through
the stock bootloader). Listed in the UI on every Coldcard model after
Coinkite's own. `fw:<version>` is the plain build (every chain, no games);
the others are named by their file. A scenario runs one on a stock
bootloader taken from a Coinkite release with `bootloader fw:<version>`
(`scenarios/coldcard-mk3-catcard-*.wlt`: `image fw:7.0.0-beta1`,
`bootloader fw:3.0.6`).

## Open questions

- Trezor boardloader/bootloader images from a first-party source: found for
  the Model One and, bootloaders only, the Model T, Safe 5 and Safe 3 rev. B
  (above). No boardloader for any model; no hash to check the later models'
  bootloaders against.
- The Model One bootloaders shipped with 1.3.6–1.6.0 (1.2.x/1.3.x).
- How the `fingerprint` of a `TRZF` Trezor image is computed.
- OneKey firmware licence (the GitHub API reports "Other"; no `LICENSE` at the
  root of `firmware-pro`).
- OneKey Classic / Touch hardware revisions and which images each accepts.
