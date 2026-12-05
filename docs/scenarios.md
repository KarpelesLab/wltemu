# End-to-end scenarios, per wallet

The proof that the emulator works is real firmware doing real work: a wallet
set up, a known seed restored, a passphrase applied, a transaction and a
message signed, each confirmed on the device's own buttons or touch screen
and each result checked by software that is not the vendor's. This page is
the plan for **every** wallet wltemu emulates: the four scenarios, how each
is driven, what each needs, and what is runnable today.

The building blocks are the same for all (docs/automation.md):

- the scenario format (`.wlt`): presses, taps, typing, screen reading with a
  learned glyph font, waits;
- host steps: `host start|run|wait|send|type`, `expect host ... output`,
  variables (`env`, `capture`), loops, `include`;
- bridges: the emulated USB device offered to the vendor's host tool
  (`bridge udp:0` for trezorlib, `bridge ckcc` for Coinkite's ckcc);
- cards: `card insert|put|get|expect|save` for a microSD image (Coldcard);
- independent verifiers: embit (MIT) for BIP-39/32 and addresses, a small
  secp256k1 of our own for message signatures, Bitcoin Core regtest for
  transactions (`scenarios/trezor-t1b1/tools/`, reusable as they are).

The four scenarios:

1. **Onboarding**: a new wallet; the seed generated on the device, confirmed
   on the device, the backup words read off the display. Check: the words
   are a valid BIP-39 mnemonic that derives the address the device reports.
2. **Restore**: a known mnemonic (BIP-39 vector "abandon ×11 about") entered
   the way the device asks. Check: the published BIP-44/84 vector addresses.
3. **Passphrase**: the restored seed with passphrase `TREZOR`. Check: the
   BIP-39 vector seed for that passphrase derives the address; it differs
   from the empty passphrase's.
4. **Clear signing**: a regtest transaction whose outputs and fee are shown
   and confirmed on the device, and a signed message. Check:
   `testmempoolaccept` (then mined), the witness signature verified against
   the spent key; the message signature recovered and verified.

## Status at a glance

| wallet | onboarding | restore | passphrase | signing | blocked on |
|---|---|---|---|---|---|
| Trezor Model One (T1B1) | **runs** (native) | **runs** (native) | **runs** (native) | **runs** (native: transaction and message) | — no host tools since 2026-12-06: wltemu speaks the wire protocol, checks with its own BIP-39/32/secp256k1 and an RPC node |
| Trezor Model T (T2T1) | **runs** (native, 2.13.1) | **runs** (native: the device's multi-tap keyboard) | next | next | — (regions binarised against their own background; touching letters learned as one glyph) |
| Trezor Safe 3 rev. A (T2B1) | — | — | — | — | no board yet: OPTIGA Trust M model |
| Trezor Safe 3 rev. B / Safe 5 (T3B1, T3T1) | — | — | — | — | no board yet (rsemu 0.0.25 has the TrustZone U585, `stm32u585-tz`, and its DMA2D); OPTIGA |
| Trezor Safe 7 (T3W1) | — | — | — | — | as above, plus TROPIC01, BLE; and THP (trezorlib speaks it) |
| Coldcard Mk3 | draft | draft | draft | draft (card half runs) | the factory flow runs and stock 4.2.0 draws its UI (rsemu 0.0.25); the drafts have not been run yet: factory mode, then the keypad |
| Coldcard Mk4 / Mk5 | — | — | — | — | the factory bootloader's SE1 provisioning stops at a `GenDig` the ATECC model refuses (open); the main firmware after it |
| Coldcard Q | — | — | — | — | as Mk4, plus the GPU (display path) |
| OneKey Classic / Classic 1S | — | — | — | — | Classic stays in its bootloader (open); 1S: rsemu#104 (I2C STOP in EV6) |
| OneKey Touch / Pro | — | — | — | — | nothing drawn yet on rsemu 0.0.25 (DMA2D, LTDC and SDRAM are there now); SDRAM size open |

"—": not runnable yet, the plan below says how it will be driven.

## Trezor Model One (T1B1): runnable

`scenarios/trezor-t1b1/` (README there: prerequisites, commands, how to learn
the font). trezorctl over `bridge udp:0`; the two buttons; the 128×64 OLED
read with a learned font.

| scenario | how it is driven | needs |
|---|---|---|
| onboarding | `trezorctl device setup -t 128`; confirm with `right`; 12 words read from the double-size banner (region `24 31 80 20`), both passes compared | trezorctl, embit, the font |
| restore | `trezorctl device recover` under `script` (a pty: it reads keys from a terminal); for each word the device draws a grid of letter ranges; the scenario reads it, `tools/matrix.py` answers the keypad position (1.14.3 refuses the scrambled-words method: "Advanced recovery must be used") | as above, `script` |
| passphrase | `trezorctl set passphrase on` confirmed on the device; `btc get-address` under `script`, the passphrase typed on the host (the Model One has no on-device entry) | as above |
| signing | a private regtest node (`tools/regtest.py`, its own ports and datadir per run), a coinbase paid to the device's key; `trezorctl btc sign-tx`; the output address, amount and fee confirmed screen by screen; `btc sign-message` confirmed likewise | bitcoind, bitcoin-cli |

Results across releases: docs/wallets/trezor.md, *Scenarios*.

## Trezor Model T (T2T1): next

Same bridge and the same host tool: the board's USB enumerates as the T1's
does (`1209:53c1`, shared host in `wallet/usb.rs`), and trezorctl answers
over UDP with no change (`get-features`, `device setup`). A scenario names
the bootloader with `bootloader auto` (the version releases.json gives,
fetched from data.trezor.io/bootloader/t2t1/). `scenarios/trezor-t2t1/
onboarding.wlt` (draft) already runs on 2.13.1 through wallet creation, the
backup intro, the three word pages (swipes) and "hold to confirm"
(`touch x y 2500ms`), to the "Check wallet backup" quiz. What stops it is
reading: the TFT's fonts are anti-aliased, so dark text on the light answer
buttons breaks into fragments when binarised against the panel's black, and
the page dots join the word lines unless kept out of the region. The next
step is in the glyph matcher (binarise a bar against its own colour, which
needs the frame's luminance kept beside the ink), not in the emulator. What
differs from the T1 on the device side:

| scenario | how it will be driven | needs (beyond the T1's) |
|---|---|---|
| onboarding | `device setup`; taps on "Create wallet", the backup flow ("Hold to confirm" is a long press: `hold` with a touch, then `release`); the 12/24 words shown in pages; swipe up between pages | `swipe` in the driver (a touch that moves); a glyph font for the colour TFT (binarisation works on it; anti-aliased fonts need checking for exactness); the "Done" stall resolved |
| restore | `device recover`: the **device** asks for the word count and then each word on its own touch keyboard (no host matrix): taps on the keyboard's keys by position, the word suggestion confirmed | the keyboard's layout read once from the screen (learned positions) |
| passphrase | `set passphrase on`; the passphrase entered on the device's keyboard, or on the host (`-P`, as on the T1) | as above |
| signing | as the T1: the outputs and fee pages swiped and confirmed with "Hold to confirm" | `hold`/swipe |

## Trezor Safe 3 / 5 / 7

Not built (docs/wallets/trezor.md). Once boards exist: Safe 3 is driven like
the T1 (two buttons, 128×64 OLED, words entered on the device by
scrolling letters); Safe 5 and 7 like the T (touch). Newer firmware on the
Safe family speaks THP (Trezor Host Protocol, encrypted and paired) over the
same transport; trezorlib 0.20 does the host side, so the UDP bridge stays a
cable, but pairing adds a step (a code shown on the device, typed on the
host: a screen read and a `host send`). Each needs the OPTIGA Trust M model,
the Safe 7 TROPIC01 too.

## Coldcard Mk3 / Mk4 / Mk5 / Q

The Coldcard is used air-gapped as much as over USB, so its scenarios have
two drivers: the **on-device UI** (numpad, or the Q's keyboard) with the
**microSD card** (`card` steps, `wltemu::fat`), and the `ckcc` USB protocol
with Coinkite's `ckcc` CLI (MIT, run black-box) over `bridge ckcc` (the
simulator's Unix datagram socket, 64-byte HID reports; the protocol is
specified clean-room in `../coldcard/hw-reference/usb-ckcc-protocol.md`).
Drafts: `scenarios/coldcard-mk3/` (onboarding, restore, passphrase,
sign-psbt), written against the stock menu map; the host steps, verifiers
and regtest tool of `scenarios/trezor-t1b1/tools/` fit them as they are.

| scenario | how it will be driven | needs |
|---|---|---|
| onboarding | on the device: choose a PIN (prefix and suffix, twice), "New Seed Words", the 24 words read off the OLED (or the Q's LCD), the quiz answered from what was read | the board past SE1 provisioning; a font; the PIN screens' anti-phishing words read and confirmed |
| restore | "Import Existing → 24 Words": letters chosen with the numpad (Mk3/4/5, scrolled per position) or typed (Q) | the keypad map (have it) |
| passphrase | on the device (the passphrase menu), or `ckcc pass TREZOR` over `bridge ckcc`, confirmed on the device; check the XFP and xpub (`ckcc xpub`) with embit | as above |
| signing | a PSBT from the regtest node (`tools/regtest.py`, extended to write a PSBT): `ckcc sign` over USB, confirmed on the device; or `card put` it, sign from the menu, `card get *-signed.psbt`; `bitcoin-cli finalizepsbt` + `testmempoolaccept`. `ckcc msg` for a message | as above |

Runnable today: the drafts' card half and the bridge (CatCard on the stock
bootloader answers ckcc); on rsemu 0.0.25 the Mk3's stock UI draws, so
the drafts are next (docs/wallets/coldcard.md). Mk4/Mk5 run the factory
bootloader into SE1 provisioning, where it stops; Q likewise, with its GPU
absent.

## OneKey Classic / Classic 1S / Touch / Pro

OneKey's firmware descends from Trezor's (treated as GPL: never read). The
Classic and 1S are two-button OLED devices like the T1, the Touch and Pro
touch devices like the T. Whether trezorctl speaks to them unchanged over
the UDP bridge (a USB VID/PID check does not apply on UDP) is to be found
out black-box when one boots; OneKey's own host tools are the fallback.

| scenario | how it will be driven | needs |
|---|---|---|
| onboarding | as the T1 / T, per model | a booting application; a font |
| restore | on the device (OneKey enters words on the device) | as above |
| passphrase | on the device or the host | as above |
| signing | trezorctl or OneKey's tool, regtest as for the Trezors | as above, plus the SE (THD89) model's signing path |

Runnable today: none (docs/wallets/onekey.md: the Classic stays in its
bootloader; the 1S and the Pro draw nothing yet on rsemu 0.0.25).
