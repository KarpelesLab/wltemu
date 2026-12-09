# Rules for wltemu

Read this before writing code. `docs/PLAN.md` is the *what* and the order;
this file is the *how*. wltemu is built on rsemu, and **rsemu's own
`CLAUDE.md` applies here in full** (provenance, `no_std`, determinism,
concurrency, device construction, type conventions). What follows adds to it.

## Provenance — first, always

wltemu is MIT. The firmware it runs mostly is not, and several of those
licences would contaminate this crate if their *source* were read while
writing it. Running the firmware is the whole point and is fine. Reading its
source is not.

| what | licence | rule |
|---|---|---|
| Trezor firmware (`trezor/trezor-firmware`, incl. its `docs/`) | GPL-3.0 | **never read**. Learn formats black-box from published images (see `src/firmware/trezor.rs` for how) |
| OneKey firmware (`OneKeyHQ/*`) | GPL-3.0 (LGPL-3.0 for `legacy`): Trezor's monorepo `LICENSE.md` verbatim; the BLE repos carry no licence (docs/wallets/onekey.md, *Licence*) | **never read** |
| Coinkite Coldcard firmware (`Coldcard/firmware`, `../coldcard/work/`) | MIT + Commons Clause | **never read** (the clean-room policy of `../coldcard/coldcard-emu/CLEANROOM.md`). Use `../coldcard/hw-reference/` and `../coldcard/coldcard-emu/docs/`, which are the extracted specification |
| CatCard (`../coldcard/catcard`) | MIT, ours | readable; it is a firmware we run, not a source we copy from |
| QEMU, Unicorn, any other emulator under a copyleft licence | GPL etc. | never read (rsemu's rule) |
| Datasheets, reference manuals, application notes, SVD files, teardown photos, FCC filings | — | **the** sources. Cite them |
| Published firmware *binaries* (release images, bootloaders) | the vendor's | **may be run, inspected and disassembled** (decided 2026-12-07): reading the machine code of a published image is black-box work, not reading source. Mark a fact learned that way "from the image's code" in the wallet's doc. Never commit the image or copied code from it |

If something is missing from the hardware specs, write the question into the
wallet's `docs/wallets/*.md` under *Open questions*. Do not go and look in
firmware source.

Hardware facts carry a confidence marker, as in `src/catalog.rs`: a trailing
`[?]` is unconfirmed. Resolve it from a datasheet, BOM or board before a device
model depends on it, and drop the marker in the same commit that cites the
source.

## Never commit firmware

No vendor image, bootloader, dump or extracted blob enters this repository,
including test fixtures. Firmware is fetched at run time from the sources in
`docs/firmware.md` (or supplied by the user) and cached outside the tree
(`fw/` is gitignored). Tests that need a real image skip unless the image is
present, and CI fetches them into its cache.

Per-device secrets (pairing secrets, attestation keys, SE contents) are
**minted by the emulator**, never copied from a real device.

## Where code goes

- **Generic chips go upstream into rsemu**: an MCU family, a display
  controller, a secure element anyone can buy (ATECC608, DS28C36B, OPTIGA
  Trust M, TROPIC01), a NFC tag. wltemu depends on a released rsemu, so land
  it there, release, then bump the version here.
- **Board glue lives here**: the `.machine` description of a wallet in
  `machines/`, its pin straps and wiring, keypad matrices, the device face,
  and any part that only a wallet uses (a vendor-specific co-processor
  protocol, a protocol-level model of an SE whose application is encrypted).
- One feature per wallet family. `src/lib.rs` stays declarations only.

## One code path for every front end

The CLI, the local WebSocket server, the browser build and the automation
driver all go through `wallet::Wallet`. No front end gets a private shortcut
into a board. If the web UI needs something, it becomes a `Wallet` method (and
a `wasm.rs` export, and a server message) — and then a test script can use it
too.

Time is virtual and owned by rsemu's scheduler. No wall clock below the front
ends; every input enters through the record/replay seam. A session recorded
in the browser must replay bit-identically under `cargo test`.

## Accuracy is the product

- A shortcut that makes firmware *run* but not *behave like the device* is a
  bug, not progress. When a high-level shortcut is unavoidable (an SE whose
  application we cannot run), it is named as such in the catalog and docs.
- Every device model cites the datasheet section it implements, and lists
  what it does not model.
- Tests compare against the real device wherever a capture exists
  (`docs/PLAN.md` §6).

## Commits

Commit and push to `master` as work lands, in small reviewable steps.
`cargo fmt`, `cargo clippy --all-targets` clean, `cargo test`, and the
`--no-default-features` and wasm builds must pass before each commit.
