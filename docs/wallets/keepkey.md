# KeepKey

**Provenance:** the KeepKey firmware (`keepkey/keepkey-firmware`) is
LGPL-3.0 and derives from Trezor's GPL-3.0 code. Its source, its `.proto`
files and its documentation are never read (CLAUDE.md), nor is anything of
Trezor's. Sources here: KeepKey's own hardware material (the DIY guide,
`keepkey/keepkey-diy`, MIT, hardware and flashing instructions only), the
product page, a published teardown, the datasheets, and black-box
observation of the published images running on rsemu.

## Board

`machines/keepkey-k1-14.board`, `src/wallet/keepkey.rs`,
`src/firmware/keepkey.rs`, `tests/keepkey.rs`. Catalog id `keepkey-k1-14`.

| fact | source | confidence |
|---|---|---|
| MCU STM32F205RGT6 (Cortex-M3, 1 MiB) | teardown ([AussieHash, "KeepKey under the hood"](https://medium.com/@AussieHash/keepkey-under-the-hood-3beac31e1064)); the images run on rsemu's F205; the firmware is linked at `0x0806_0000` and runs to ~600 KiB past it, which needs the 1 MiB part (DS6329 Table 2) | high |
| Display 256×64, SSD1322 controller, 8080 parallel | KeepKey ([product page](https://www.keepkey.com/product), [DIY guide](https://github.com/keepkey/keepkey-diy) *Display Options*: "256x64 Resolution, SSD1322 Controller, 8080 Parallel Connection Support") | high |
| Display pins: D0-D7 = PA0-PA7, RD# = PA8, WR# = PA9, D/C = PB1, RES# = PB5, CS# = PA10 | DIY guide, *Assembly / Display*; confirmed: the stock bootloader sets PA0-PA10 and PB1/PB5 as outputs (`GPIOA_MODER = 0xAA95_5555`, `GPIOB_MODER = 0x0000_0685`) and strobes CS# low, WR# low-high around each byte, D/C low for commands; with this wiring the SSD1322 model draws every screen correctly | high |
| One button on PB7, a switch to ground with a pull-up on the board | DIY guide, *Button* ("Connect to STM32 pin B7"; the firmware enables no internal pull, so the board has one); confirmed: `GPIOB_PUPDR` leaves PB7 floating, and a press (PB7 low) confirms a held-button dialog | high |
| USB OTG FS (PA11/PA12, AF10), enumerates as `2B24:0002` | `GPIOA_MODER` / observed enumeration | high |
| Flash map: bootstrap `0x0800_0000`, variant `0x0801_0000`, bootloader `0x0802_0000` (256 KiB), firmware `0x0806_0000` (its 256-byte header first) | DIY guide, *Debug Build and Flash*; confirmed by every published image's reset vector (`0x0806_0xxx`) and the bootloader's (`0x0802_xxxx`) | high |
| Storage in flash sectors 1-3 (`0x0800_4000`-`0x0800_FFFF`) | the firmware writes its first record at `0x0800_8000` on first boot | medium (observed) |
| The SSD1322 module is the usual one, die and tail along the lower edge (`COM0`'s row at the bottom, dual COM pads, rsemu's `com0-at`/`com-layout` defaults) | the firmware programs `A0h 14h 11h` (COM scan `COM[N-1]`→`COM0`, dual COM line mode), which on that module puts RAM row 0 at the top (SSD1322 Rev 1.2 Figures 10-5 and 10-7); every stock screen then reads upright with no board-side correction (rsemu 0.0.28, rsemu#178) | high (observed) |
| OTP (RM0033 §2.3.3, `0x1FFF7800`): block 0 holds `0x08012015`, block 1 the model name (`K1-14AM`, zero-padded to 32 bytes), both locked | the firmware (6.x, 7.x) compares block 0 with that word and, when it differs, takes the board for one on the production line: it fills the panel white inside a one-pixel border (a display test; `main` at `0x0806040e` in 7.14.2) and its `Ping` handler (`0x08068924`) writes the word and the model it is sent (one of `K1-14AM`, `K1-14WL-S`/`-FOX`/`-KA`/`-BP`/`-DA`) to blocks 0 and 1 and locks them; the `bl_v1.1.0` and `bl_v2.0.0` updaters carry the same word beside `0x1FFF7800`. So a device as sold has them; the board programs both through the debug port before the core runs (`provision_otp`), and `Features.model` reads `K1-14AM` | high (observed); the model name of a retail unit [?] |
| Bootloader 2.x sets RDP level 2 and write-protects sectors 0, 5, 6 | `FLASH_OPTCR = 0xFF9E_CCFC` after it ran | high (observed) |

Save states: the machine and the USB host model, a control transfer in flight included (`save_board`; tests/save_state.rs forks a synthetic board and, with `WLTEMU_KK_FW`/`WLTEMU_KK_BOOT`, 7.14.2 up on USB and at every millisecond of its enumeration).

Not modelled: VBUS sensing (the OTG core takes the session as valid: a
cable always in), the display's supply rails.

## Firmware and boot

Releases: GitHub releases of `keepkey/keepkey-firmware`, the `v*` tags
(`firmware.keepkey.bin`; `keepkey_main.bin` before 5.4; `keepkey.bin` in
4.0.3). Only 2026 releases carry a GitHub digest; the rest are listed
**unverified** (docs/firmware.md, *KeepKey*). `src/firmware/keepkey.rs` has
the `KPKY` header as observed.

The release images carry no bootstrap, variant or bootloader. Where the
boot code comes from:

| piece | published by KeepKey as | notes |
|---|---|---|
| bootloader 2.1.4 | `keepkey-diy/build_bl2.1.4_release/bootloader.bin`; also carried verbatim by the `v7.3.2` release's `blupdater.bin` (at file offset `0x3204`) | byte-identical; double SHA-256 `fe98454e…02cf3eb` is the hash the 7.x firmware reports for it in `Features.bootloader_hash` |
| bootloader 2.0.0 | carried by `bl_v2.0.0/blupdater.bin` (offset `0x2EDF`) | |
| bootloader 1.1.0 | carried by `bl_v1.1.0/blupdater.bin` (offset `0x2738`, 175,872 bytes: the updater's literal pool holds the length `0x2AF00`, the destination `0x0802_0000` and the blob's end, where its SHA-256 follows) | runs 5.5 to 6.0 (`kk::carried_len` finds the length) |
| bootloader 1.0.x | `v4.0.1/bootloader_main.bin` (152,264 bytes; firmware before 5.1 shows the "SALT" logo on it, a white label) | runs 1.0.3 to 5.0.1 (*Firmware before 6.1*) |
| bootstrap | `keepkey-diy/build_bl2.1.4_release/bootstrap.bin` (816 bytes); `v4.0.1/bootstrap_main.bin` (552 bytes) | |
| variant (logo, name) | `keepkey-diy/build_bl2.1.4_release/variant.keepkey.bin` (`KKWL`) | the firmware shows the same screens without it |

`wltemu::wallet::open_with` takes the boot code as one blob: any of those
files concatenated, in any order (`BootParts::split`). A missing bootstrap
is replaced by a stand-in of ours that enters the bootloader's vector table
(lower fidelity, said in `diag`); a bootloader is required.

Observed boot (firmware 7.14.2 on bootloader 2.1.4): the bootloader checks
the firmware's signatures (~3 s of virtual time, nothing on screen), the
firmware runs from ~3.0 s, initialises its storage, and at ~4.8 s draws its
first screen. USB is configured by then.

Bootloader / firmware pairing: firmware that predates a bootloader refuses
it with "Unknown bootloader. Contact support." (6.0.4 on 2.0.0 and 2.1.4;
6.7.0, 7.0.3, 7.1.8 and 7.2.1 on 2.1.4; 5.1 to 5.4 on 1.1.0), as the
device does. 6.1.0 to 7.2.1 run on 2.0.0, 7.3.2 and later on 2.1.4, 5.5.0
to 6.0.4 on 1.1.0, 1.0.3 to 5.0.1 on 1.0.x (`bootloader auto` picks each).

### Firmware before 6.1

Tried on both 1.x bootloaders (boot, `Initialize`, `Features`), behind
`v4.0.1/bootstrap_main.bin`; on rsemu 0.0.30 (2026-12-10):

| firmware | bootloader 1.1.0 | bootloader 1.0.x (`v4.0.1`) |
|---|---|---|
| 5.6.1 - 6.0.4 | **runs**: home screen, `Features` | "Please update your bootloader." |
| 5.5.0 | **runs** | "Hotpatch failed. Contact support." |
| 5.1.0 - 5.4.1 | "Unknown bootloader. Contact support." | "Hotpatch failed. Contact support." |
| 5.0.0 (pre-release) | "BOOT ABORTED" | "UNOFFICIAL FIRMWARE" (asks to continue; held, it boots and **runs**) |
| 1.0.3 - 5.0.1 | | **runs** (the "SALT" logo at start, then the same screens) |

Up to rsemu 0.0.29 the rows marked *runs* for 1.0.3-5.0.1 and 5.5.0 drew
their logo and answered nothing on USB; on 0.0.30 they enumerate
(`2B24:0001`) and answer, and onboarding and restore pass on 1.0.3,
4.0.3, 5.0.1 and 5.5.0 (*Release matrix*). The cause was not traced
further; rsemu 0.0.30 changed the USB OTG control endpoint (a SETUP is
taken whatever buffer the endpoint allocated), which is the likely one.
`bootloader auto` now gives 5.5.0 bootloader 1.1.0 and 1.0.3 to 5.0.1
bootloader 1.0.x.

Which bootloaders a firmware accepts is a table in the image: the double
SHA-256 of the 256 KiB bootloader sectors (the bootloader, `0xFF` to the
end) sits beside the strings "Hotpatch failed. Contact support." and
"Unknown bootloader. Contact support." (found by hashing the published
bootloaders and searching the images for the digests, not by reading
code). 5.1.0 to 5.4.1 hold `v4.0.1`'s and others that match no
published file; 5.5.0 and later add 1.1.0's; 7.x 2.0.0's and 2.1.4's.
The `binaries.tar.bz2` of the v5.1.0 release also holds a KeepKey-branded
1.0.x build (`bin/release/keepkey/bootloader_main.bin`, 169,768 bytes, and
a 736-byte bootstrap): 1.0.3 to 5.0.1 run on it with the KeepKey logo, and
5.1-5.4 call it "Unknown bootloader" (its digest is in no table, so it is
not a build that shipped). `bootloader auto` keeps to the single published
`v4.0.1` files (no `tar.bz2` reader in wltemu).

"Hotpatch failed" (5.1-5.5 on `v4.0.1`'s 1.0.x) is not a flash write the
emulated part refuses. On 5.4.1, the firmware hashes the bootloader
sectors (about 0.2 s, from ~1.72 s), clears `FLASH_SR` (its `EOP` from the
bootloader's last write) and shows the message within about a
millisecond; `FLASH_CR` reads `0x8000_0000` (locked, no `PSIZE`) at every
20 µs sample through it, so no erase or program sequence was started.
The same bootloader lets 4.0.3 unlock and program its storage
(`ApplySettings`: `CR` left `0x8000_0200`, `EOP` set), so the interface is
not latched by a wrong key. The bootloader itself sets read protection
level 2 and write-protects sectors 0, 5 and 6 on its first start
(`OPTCR` `0x0FFF_AAED` to `0xFF9E_CCFC`), which a device with it has as
well; whether the hotpatch gives up because of that protection was not
established (that would mean reading the firmware's code). So 5.1.0-5.4.1
stay without boot code: no bootloader KeepKey published as a file runs
them.

The web page's firmware panel lists the same releases and fetches the same
boot code (`web/src/firmware`, `keepkeyBootFiles`, pinned digests), in the
browser or through `wltemu serve` (`firmwareFetch` with `bootloader`).

Holding the button through reset enters the bootloader's update mode
("FIRMWARE UPDATE MODE", its version and the device serial).

## Wire protocol

Framing as Trezor's (`?##`, u16 type, u32 length, 64-byte reports), so the
host session is `drive::trezor::Session` with a KeepKey schema,
`src/drive/keepkey/schema.rs`, generated by `tools/keepkey-schema/` from the
7.14.2 image's message map and nanopb field tables
(`tools/keepkey-schema/FORMAT.md`). Scenarios open it with `trezor start`.

### Driving it

Observed on 7.14.2, all through the native session:

- A confirmation is a **held** press: the dialog's corner icon fills as a
  circle while the button is down (about a second), then the device acts.
  The scenarios hold 1.2 s.
- `ResetDevice` asks `EntropyRequest` at once, then shows a backup intro
  and the words in pages of four or five, numbered (`1.essence 2.sport`),
  each confirmed (`ButtonRequest` `ConfirmWord`); no second pass. Then
  `Success "Device reset"`.
- `RecoveryDevice` (after one confirmation) asks one `CharacterRequest`
  {`word_pos`, `character_pos`} per character and draws a fresh
  substitution cipher for each (the alphabet over a scrambled one); the host
  answers `CharacterAck` with the cipher letter. With `enforce_wordlist`,
  four letters name a word; then a space, and `done` after the last word.
  `Success "Device recovered"`.
- `GetAddress` with `show_display` draws the address with a QR code; a
  legacy address in a bold face, a bech32 one in the body font.
- With passphrase protection, the device shows the passphrase the host sent
  and asks to confirm it.
- `SignMessage` shows the message with its spaces as `\x20`.
- `SignTx` (P2WPKH) asks no previous transaction; it confirms the external
  output ("Send 0.0009 BTC to" and the address), then the total and the fee.

Scenarios: `scenarios/keepkey/` (all five pass on 7.14.2).

Older releases differ (observed across the matrix below): 5.x wants the
confirmation held about 3 s; 5.6-6.4 show all twelve backup words on one
page across the panel (6.0 shows it twice, the second time under a check
mark), 6.5 on pages of four or five; 6.1 has no backup intro; before 6.3
`RecoveryDevice` asks for scrambled words typed on the host ("DEVICE
RECOVERY STEP 1/24, Enter the word ...", the decoys among them), not the
cipher; 6.3 and 6.4 ask no confirmation of the passphrase; 6.7 to 7.2 and
7.14.0/7.14.1 draw the transaction's amount and address in their own
face; 7.9.x and 7.10.0 draw marks under part of a signed message, 7.14.x
show its spaces as `\x20` and scroll its second line in.

### Scrambled-word recovery (1.0.3 to 6.2.2)

Observed on 6.2.2 (and run on every release from 1.0.3 to 6.2.2 but 5.1-5.4), with
`RecoveryDevice word_count=12 enforce_wordlist=true`:

- One intro to confirm ("When entering your recovery seed, enter the words
  in the order that the device asks for them, not in the "normal" order.").
- Then `WordRequest` (wire 46, no fields) 24 times, twice the word count:
  each step, titled "DEVICE RECOVERY STEP n/24", names the word to type,
  either a decoy outright (`Enter the word "nose".`) or a word of the seed
  by its place (`Enter the 12th word of your recovery sentence.`). Each of
  the twelve places came once, in a scrambled order, the twelve decoys
  between them (wordlist words). The device sends the next `WordRequest`
  before it draws that step.
- The host answers `WordAck` (wire 47, the word as a string in field 1;
  not in 7.14.2's message map, so the schema adds it from 6.2.2's,
  tools/keepkey-schema/FORMAT.md, *Retired messages*). A word other than
  the one named, decoy or not, ends the recovery at once with
  `Failure DataError "Wrong word retyped"`.
- After the 24th, `Success`; `Features` then reports `initialized`.

`trezor words` (or `trezor cipher`: each answers either request) reads
the step's body (`drive::keepkey::WORD_PROMPT`) and answers. 5.6.1 and
5.7.0 have no native segwit: asked for a `SPENDWITNESS` address at
`m/84'/0'/0'/0/0` they draw and answer the P2PKH address of that path
(`1JaUQDVNRdhfNsVncGkXedaPSM5Gc54Hso` for "abandon x11 about", checked by
`btc address ... script p2pkh`). Nor do they take a bech32 address in a
transaction: a `TxAck` whose output is `bc1q...` (42 characters) is
answered `Failure UnexpectedMessage "Could not parse protocol buffer
message"`, and the device stays on "PREPARING TRANSACTION..." (what
`sign-btc.wlt`'s P2WPKH spend met there). So on those two `sign-btc.wlt`
spends a P2PKH output (`m/44'/0'/0'/0/0`, `1LqBGSKu...`, change on
`m/44'/0'/0'/1/0`) and pays `1BvBMSEYstWetqTFn5Au4m4GFg7xJaNVN2`; the
device draws "Send 0.0009 BTC to" and the address, then the total and fee,
as later releases do, and the signature verifies under the legacy sighash
(`btc tx`). The scenario picks the plan by the address the device draws
for the BIP-84 path (`GetAddress ... show_display=true`), as `restore.wlt`
does.

## Release matrix

Goal: every scenario on every KeepKey release a published bootloader runs
(`wltemu matrix --scenario X.wlt --model keepkey-k1-14 --versions all`),
the scenarios tolerant of what each release draws differently rather than
pinned to one. Run 2026-12-10 on rsemu 0.0.30, all five scenarios in one
`wltemu matrix --scenario onboarding.wlt,restore.wlt,... --versions all
--jobs 3` with the default prefix cache (61 releases listed; `bootloader
auto` has boot code for 56 of them: all but 5.1.0 - 5.4.1):

| releases | onboarding | restore | passphrase | sign-btc | sign-message |
|---|---|---|---|---|---|
| 7.3.2 - 7.14.3 (15, bootloader 2.1.4) | pass | pass | pass | pass | pass |
| 6.5.1 - 7.2.1 (11, bootloader 2.0.0) | pass | pass | pass | pass | pass |
| 6.3.0, 6.4.0 (bootloader 2.0.0) | pass | pass | pass | pass | pass |
| 6.1.0 - 6.2.2 (4, bootloader 2.0.0) | pass | pass (scrambled words) | pass | pass | pass |
| 5.8.0 - 6.0.4 (10, bootloader 1.1.0) | pass | pass (scrambled words) | pass | pass | pass |
| 5.5.0 - 5.7.0 (3, bootloader 1.1.0) | pass | pass (scrambled words; BIP-84 asked, P2PKH answered) | pass | pass (P2PKH spend: no native segwit) | pass |
| 1.0.3 - 5.0.1 (10 but the 5.0.0 pre-release, bootloader 1.0.x `v4.0.1`) | pass | pass (as 5.5.0) | pass | pass (P2PKH spend) | pass |
| 5.0.0 (pre-release, bootloader 1.0.x `v4.0.1`) | pass (the unofficial-firmware question answered, below) | pass (as 5.5.0) | pass | pass (P2PKH spend) | pass |
| 5.1.0 - 5.4.1 (5) | no boot code (*Firmware before 6.1*) | | | | |

So all 55 releases with boot code and a signed image run all five: 275
of 275 runs pass (7534 s of wall time at `--jobs 3` on a loaded shared
host); the 30 others were 5.0.0's five, stopped at its unofficial-firmware
question, and 5.1.0 to 5.4.1's twenty-five, refused for want of a
bootloader.

**5.0.0 since 2026-12-10, rsemu 0.0.31.** The pre-release is not signed
with KeepKey's release keys, so bootloader 1.0.x asks "UNOFFICIAL FIRMWARE
/ Do you want to continue booting?" (at ~2.3 s) before it starts it. That
is the device's own flow, so the scenarios answer it as a person does:
`boot.inc` (shared by `onboarding.wlt` and `recover-abandon.inc`) holds
the button while the question is up; the corner icon fills over about
2.5 s and turns into a check mark, and the firmware starts once the
button is let go (a 1.2 s hold is not taken: the icon empties again). The
`Initialize` sent before is answered by the firmware. With that, 5.0.0
runs all five: `wltemu matrix ... --versions 5.0.0,5.0.1,6.2.2,7.14.3
--jobs 2` passes 20 of 20 on rsemu 0.0.31 (663 s; the other three
releases checked for the shared `boot.inc`). So 56 releases run all
five, 280 runs (the other 55 last run as a whole on 0.0.30, above). Onboarding and restore ran on every release, and passphrase,
sign-btc and sign-message resumed from the restore's prefix state.
1.0.3 to 5.7.0 recover by scrambled words, answer the BIP-84 path with
its P2PKH address and sign a P2PKH spend paying a legacy address
(*Scrambled-word recovery* above: no native segwit, no bech32 in a
transaction); every later release the P2WPKH one. 5.11.0's dark second
before an address (*Investigated*) is waited out by waiting for the
address itself.

**Re-run on rsemu 0.0.32** (2026-12-10): the whole matrix again, all
five scenarios on the 61 releases listed (`--versions all --jobs 3`, 6656
s on a loaded shared host, the restore shared by the prefix cache): **279
of the 280 runs** on the 56 releases with boot code pass, the 25 of 5.1.0
- 5.4.1 are refused for want of a bootloader as before. The one failure
was 7.4.0's onboarding, and it was the scenario's: its backup pages were
held for 1.2 s, which brings up the check mark in the corner, and on
7.4.0 a release that soon is not taken as a confirmation (the page stays,
check mark and all, at every later hold of 1.2 s; held 1.5 s it goes on;
7.3.2 and 7.5.0 took 1.2 s). A person lets go once the check mark shows,
so `onboarding.wlt` now holds its intro and backup pages 1.5 s. With that,
onboarding passes on all 56 (`--scenario onboarding.wlt --versions all
--jobs 2`, 2020 s), so **280 of 280**: every release with boot code runs
all five on 0.0.32.

**Why 1.2 s passed on 0.0.30 and not on 0.0.32: an rsemu change in
0.0.31, filed as [rsemu#244](https://github.com/rsemu/rsemu/issues/244)**
(2026-12-10). 7.4.0's button is edge-driven (from the image's code:
EXTI9_5 on PB7, whose handler reads `GPIOB_IDR` bit 7 and calls a press
or a release callback; the UI's timers tick on TIM4 every 1 ms). A probe
held the button on the backup intro at 8550 ms and released it after `d`,
with old wltemu trees built on 0.0.30 and 0.0.31: the frames up to the
release are bit-identical on all three releases (the check mark is drawn
between 1150 and 1200 ms), and

| release after `d` | 0.0.30 | 0.0.31 | 0.0.32 |
|---|---|---|---|
| 1150 - 1199.0 ms | goes on | | goes on |
| 1199.0005 - 1200.0 ms (13 values) | goes on (6 values) | stuck (1200) | **stuck**: check mark up, the release never acted on |
| 1200.001 ms and later (to 1450) | goes on | | goes on |

So since 0.0.31 every release in the one TIM4 period before `press +
1200 ms` behaves as one instant, as if the edge were placed on the timer's
tick at the end of it (where the firmware's state races it) instead of
where it was posted; 0.0.30 went on at every point tried (1195.5 to 1204.5
ms in 1 ms steps too). On a unit the EXTI handler runs microseconds after
the edge, long before a tick 0.8 ms later, so a release at 1199.2 ms
cannot differ from one at 1199.0: an emulation artefact, not the device.
The scenario's 1.2 s release fell in that window exactly. Holding 1.5 s
stays (a person lets go after the check mark, and it is outside the
window); bisecting within 0.0.31 (266d4ec0 `st.tim` quiet between
events, e5ad1ec1 wire-edge placement, 59b607af runs handed back caught
up) is the issue's.

The glyph font was learned again for this run (rsemu 0.0.30), as the
scenarios' README says: the `Ping` screens, the cipher rows, the bold
BIP-44 address, the quotes of a scrambled-word step, 7.1.8's
transaction face and 5.6.1's bold legacy address on the transaction
screen.

What is left: 5.1.0 - 5.4.1 (no bootloader KeepKey published as a file
runs them).

## Open questions

- The retail model name "K1-14AM" is from the white-label release tag
  (`wl_k114wlfox_v2`) and the strings in the image (`K1-14WL-*`), not a
  board photo; it is the name the board now writes to OTP block 1.
- **Firmware 5.1 to 5.4** (*Firmware before 6.1* above): which
  bootloaders their tables' other digests are (KeepKey's shipped 1.0.x
  builds, never published as files, by every sign), and whether "Hotpatch
  failed" on `v4.0.1`'s 1.0.x is what a device with it shows (the
  bootloader write-protects its own sectors and sets RDP level 2, as
  observed; the firmware starts no flash operation before it gives up).

## Investigated: the first screen, the backup pages, the dark second

Both looked like display or core bugs; neither is. Found by watching the
firmware's canvas (a 256 x 64 byte-per-pixel buffer at `0x2000EF80` in
7.14.2) and single-stepping the writes into it, against the disassembly of
the published image. rsemu's SSD1322 shows what the firmware sends.

- **The white first screen** every release drew until the host spoke was
  the firmware's own display test for a board whose OTP block 0 is blank:
  `main` calls a check of `0x1FFF7800` against `0x08012015` and, when it
  differs, fills the canvas with `0xFF` inside a one-pixel border
  (`draw_box(canvas, 0xFF, 1, 1, 256, 64)`, `0x08060c10`). A device leaves
  the factory with that word set (*Board*, OTP), so the board now
  programs it; the first screen is then the home screen ("WELCOME
  keepkey.com/get-started" before setup).
- **Backup pages** (6.5 and later): the backup flow sets a display flag
  (`0x0806c57e`, the byte after the canvas), and while it is set the
  refresh routine (`0x08083898`) overwrites the left half of every row
  with the complement of its right half (`canvas[x - 128] = ~canvas[x]`)
  before sending the frame. So one half shows the words and the other its
  complement, and every row lights the same number of pixels whatever the
  words are: a countermeasure against reading the seed off the display's
  supply current, by our reading (the firmware says nothing of its
  purpose). Firmware behaviour; a device shows it too. 6.1-6.4 show all
  twelve words on one page across the panel, with no complement.
- **The dark second before an address** (5.11.0, `GetAddress
  show_display`; 2026-12-08, rsemu 0.0.28): the panel stays dark about
  1.0 s, against a few milliseconds on rsemu 0.0.27. PC sampled every 5 ms
  (`diag`) sits the whole second in one loop inside the SVC handler
  (IPSR 11): `0x0809933a`, which polls `FLASH_SR.BSY` (`0x40023C0C`, bit
  16), called from the firmware's sector erase (`0x0809942c`: `CR.SER`,
  `SNB`, `PSIZE` x32, `STRT`; RM0033 §2.3.6), all from the image's code.
  The caller is the storage commit (`0x0806ccea`), which erases the
  storage sector it leaves and the one it moves to (sectors 1-3, 16 KiB
  each, by the image's sector table at `0x080b5b50`). With the erase time
  forced to 10 ms and then 100 ms (an `erase-time` edit of the board, not
  kept) the dark gap became about 4 x that: four 16 KiB erases per
  address shown (two commits, if each erases two). rsemu 0.0.27
  erased a sector in 64 ticks; 0.0.28 (rsemu `ca5cdf07`, `dev-stm32-flash`)
  times an F2/F4 erase at the datasheet's typical `tERASE16KB`, 250 ms at
  x32 (DS6329's table, which the F4 datasheets share). So 4 x 250 ms is
  what a real KeepKey's flash takes for the same erases (typical; the
  datasheet's maximum is longer): an accuracy fix in rsemu, not a bug,
  and nothing to file. The scenarios wait for the address (*Release
  matrix*). Why 5.11.0 commits its storage twice to show an address was
  not looked into; the other releases' gaps fit inside the scenarios' 800
  ms settle (not measured one by one).
