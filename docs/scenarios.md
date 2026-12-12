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
| Trezor Model One (T1B1) | **runs** (native, all 39 releases) | **runs** (native, 1.6.0 – 1.15.0) | **runs** (native, 1.6.0 – 1.15.0) | **runs** (native: transaction 1.6.0 – 1.15.0, message on all 39) | — no host tools since 2026-12-06: wltemu speaks the wire protocol, checks with BIP-39/32/script verification from outscript, offline. Before 1.6.0 no native segwit (the scenarios' BIP-84 steps). rsemu 0.0.31, 2026-12-10: 174 of 195 in one matrix run (as on 0.0.30), the 21 others the pre-1.6.0 segwit gaps |
| Trezor Safe 3 rev. A (T2B1) | **runs** (native, every release, 2.6.3 – 2.13.1; rsemu 0.0.32 with the OPTIGA reset by its pin: 105 of 105 on 21 releases in one matrix run, as on 0.0.31; again 105 of 105 on 2026-12-10 with the stand-in entering the bootloader with FAULTMASK set) | **runs** (native: the carousel keyboard; every release) | **runs** (native; every release) | **runs** (native: transaction and message; every release) | — every release runs all five: the published-bootloader ones on rsemu 0.0.28 (2.6.3 – 2.8.0 since #182), 2.8.7 – 2.10.0 since 2026-12-09 (rsemu 0.0.29) on 2.8.0's bootloader 2.1.4, over which each installs the unpublished 2.1.8 it carries, as on a device updated from 2.8.0; `bootloader-update.wlt` updates 2.12.5 to 2.13.1 through the bootloader, and 2.13.1 installs its 2.1.18 |
| Trezor Model T (T2T1) | **runs** (native, 2.0.5 – 2.13.1, all 50 releases) | **runs** (native: the device's multi-tap keyboard; 50) | **runs** (native; 50) | **runs** (native: transaction and message; 50) | — all five on all 50 releases: on rsemu 0.0.32 (2026-12-10, the stand-in entering the bootloader with `FAULTMASK` set) 250 of 250 in one matrix run, as on rsemu 0.0.31; direct boot (no bootloader) now reaches the home screen on 2.0.5 – 2.5.3; on rsemu 0.0.30 206 of 250 in one matrix run, the 44 others unread glyphs of a font that had lost its later learning, all passing once re-learned and re-run; before, the 44 with a published bootloader in one matrix run (rsemu 0.0.28; 220 of 220 in one matrix run, 2026-12-08; on 0.0.29 all five pass on 2.1.8, 2.6.4, 2.9.4 and 2.13.1, and 2.9.4's sign-btc runs with no wait before CONFIRM since rsemu#206, 42 of 42 across that tap's timing); 2.0.5 – 2.0.9 and 2.8.1 name unpublished bootloaders and borrow one (`bootloader auto`): all five pass on each (2.0.5 – 2.0.7 since 2026-12-09: their recovery asks the word count at once, which the restore now reads, and their total leaves out the fee; docs/wallets/trezor.md) |
| Trezor Safe 5 (T3T1) | **runs** (native, every release: 2.7.2 – 2.13.1, 21; rsemu 0.0.32, 2026-12-10: 104 of 105 in one matrix run, all on `bootloader auto`, the other one a glyph the font lacked, passing once learned) | **runs** (native: the multi-tap keyboard; 21) | **runs** (native; 21) | **runs** (native: transaction and message; 21) | every release on the bootloader it names, `bootloader auto` making the unpublished ones in the emulator (2.1.9 installed by 2.8.7 over 2.1.16, 2.1.8 by 2.8.3 over that, 2.1.10 by 2.8.9 over 2.1.16; kept in the firmware cache, never in the repository); 2.7.2 – 2.8.1 on the 2.1.6 they carry, inflated from 2.7.2's image (a device on any later bootloader refuses them: their monotonic version); the boardloader stand-in leaves SysTick running (2.1.9 waits on it) and enters the bootloader with `FAULTMASK` set; the restore and onboarding tap only after the device's `ButtonRequest` (a tap before the terms were up was lost, depending on timing); 2.9.0 crashes on its first boot (the release's own bug: a stale Non-secure flash-operation type after its OTP write, polled through an alias its MPU no longer maps) and runs once replugged, as a person would (`first-boot.inc`; docs/wallets/trezor.md); `bootloader-downgrade.wlt` (since 2026-12-11) has 2.1.9 take an uploaded 2.8.3 ("DOWNGRADE FW", a tap it takes only seconds after showing it), which then installs its 2.1.8 |
| Trezor Safe 3 rev. B (T3B1) | **runs** (native, every release, 2.8.3 – 2.13.1, 18; rsemu 0.0.32, 2026-12-11: 90 of 90 in one matrix run, 2.9.0 replugged once after its first-boot crash) | **runs** (native: the carousel keyboard; 18) | **runs** (native; 18) | **runs** (native: transaction and message; 18) | 2.8.10 – 2.10.0 on bootloader 2.1.10, the OLED left up by the boardloader stand-in; 2.9.0 crashes on first boot as its release notes say (fixed in 2.9.1); 2.8.3 – 2.8.9 (since 2026-12-11) on the unpublished 2.1.8 they carry, inflated by `bootloader auto`, with the boardloader stand-in leaving SysTick running (2.1.8 waits on a tick it never starts); before, on 2.8.10's 2.1.10, over which they installed it: 2.8.9 since 2026-12-09; 2.8.7 (since 2026-12-09) once the boardloader stand-in left the clock at 160 MHz (2.1.10 and 2.8.7 set none up); 2.8.3 (since 2026-12-09) the same, once the stand-in also left the SRAM unprivileged (TZEN = 1 resets the GTZC's SRAM blocks privileged-only; 2.8.3, 2.1.8 and 2.1.10 never program the GTZC, and 2.8.3's unprivileged thread mode otherwise read zeros from its own stack: "INTERNAL ERROR (UF)"); `bootloader-update.wlt` updates 2.12.5 to 2.13.1 through the bootloader, and 2.13.1 installs its 2.1.18 (a first start that can run out of the firmware's own kernel stack, depending on timing: seed 2) |
| Trezor Safe 7 (T3W1) | — | — | — | — | a bring-up board on rsemu 0.0.32's `stm32u5g9-tz`: bootloader 2.1.16 runs its start-up (the RTC on the LSE that the boardloader stand-in leaves, the 32 MHz HSE, rsemu#238) and stops on the nPM1300 PMIC rsemu lacks ([rsemu#239](https://github.com/rsemu/rsemu/issues/239)): it takes a cold start for "no power" and restarts into its off path for good. No screen, no USB; display, touch, BLE, haptics, wireless charging and the secure elements' buses not wired. 2.1.14, 2.1.15 and 2.1.17 are not published; `bootloader auto` borrows 2.1.16 (docs/wallets/trezor.md, *Safe 7*) |
| Coldcard Mk3 | **runs** (on the device, every fetchable release 3.0.6 - 4.2.0) | **runs** (on the device: the Seed Word Nest Menu) | **runs** (on the device: the passphrase editor, "TREZOR") | **runs** (a PSBT from the microSD card, and over USB: native ckcc, `usb.wlt`, with a message, a finalized transaction and the passphrase too; a backup over USB decrypted with the words read off the screen, `usb-backup.wlt`; a 2-of-3 multisig enrolled, its address checked and a PSBT spending from it signed, the device's partial signature verified with a second cosigner's, `usb-multisig.wlt`) | — on rsemu 0.0.32 (2026-12-10) all eight pass on the fifteen fetchable releases, as on 0.0.31 and 0.0.30, 3.0.6 - 4.2.0 with 4.0.1 and 4.0.2 (`wltemu matrix --versions all`, 120/120). 3.0.6 reads its board strap MARK2 (PA10) to tell a Mk1 (touch pad, TSC) from a Mk2/Mk3 (membrane); the board ties it low as a Mk3 does, so 3.0.6 scans the membrane. The Mk3 presses keys as its 3.0.6 driver needs (100 ms, 200 ms apart, then the screen left still 800 ms: `Wallet::key_timing`). 4.0.1/4.0.2 failed their SPI NOR self-test on rsemu 0.0.29's L4 DMA re-arm (rsemu#218), fixed in 0.0.30; 4.1.0, 5.0.1, 5.0.3 are not in the archive. Each starts from a blank unit: self-test, bagged over USB, PIN, then `checkpoint mk3-abandon` (scenarios/coldcard-mk3/README.md) |
| Coldcard Mk4 / Mk5 | **runs** (Mk4, the fifteen factory images that leave the factory, 5.1.1 - 5.2.2 and 5.4.4 - 5.6.3: 12 words (with 50 dice rolls from 5.6.1), read off the OLED, valid BIP-39, the quiz, the fingerprint they derive) | **runs** (the Seed Word Nest Menu; 73C5DA0A) | **runs** (the passphrase editor, "TREZOR"; B4E3F5ED) | **runs** (a PSBT from the microSD card; and over USB on **ckcc's version 3 link**, `usb.wlt`, 5.6.2 and 5.6.3 (older refuse it), and version 1, `usb-v1.wlt`, all fifteen: mypb, mitm, xpub, an address on the OLED, a PSBT signed and verified; and a backup made over USB and **restored over USB** with `rest` on a blank unit, `usb-restore.wlt`, 5.4.4 on) | On rsemu 0.0.32 (2026-12-10; `wltemu matrix --factory --versions all`; no SE1 stop-gap since rsemu#225), 85 of 105 on those fifteen, as on 0.0.29 - 0.0.31; the rest are the releases' own: ckcc v3 refused before 5.6.2, no `rest` before 5.4.4. 5.3.0 - 5.4.3 never leave the factory: their self-test opens its microSD test file by its bare name (from the image's code, fixed in 5.4.4) and stops on ENODEV, as a real unit would. The Mk5 board runs the six `mk` images 5.5.0 - 5.6.3: 38 of 42 (0.0.32 as 0.0.29 - 0.0.31) (v3 refused before 5.6.2), its OLED an `ssd1309` (rsemu#200). `scenarios/coldcard-mk4/README.md` |
| Coldcard Q | **runs** (1.5.3Q: New Seed Words, 12 words with 50 dice rolls, read off the LCD, valid BIP-39, the quiz, the fingerprint they derive) | **runs** (the 12 words scanned with `qr` at the Empty Wallet menu's QR key; 73C5DA0A under View Identity) | **runs** (TREZOR typed on the keyboard; B4E3F5ED) | **runs** (a PSBT from the microSD card: Ready To Sign, "OK TO SEND?", "PSBT Signed"; the signed PSBT and final transaction verified offline) | read with a learned Q font (`scenarios/coldcard-q1/`). On rsemu 0.0.32 (2026-12-10, on rsemu's default quantum: the 20 us STOP-GAP for rsemu#233 is gone) all five pass, from a blank unit: the firmware programs the STM32C011 GPU through its ROM bootloader, the factory self-test passes (GPU, NFC, keyboard, lights, microSD slots A and B, the second behind the board's SD mux) and the unit is bagged ("Bag Me Now", the bag's barcode scanned). The screens are clean: the C011 is behind rsemu's own APB bridge since 0.0.30 (rsemu#217; wltemu's stop-gap is gone). SE1 needs no stop-gap since rsemu#225. Reflash GPU (`reflash-gpu.wlt`, the fifth) passes since rsemu#237 (0.0.32 keeps the C011's FLASH_ACR.EMPTY across a system reset): "Upgraded/reflashed. New version is: 1.3.3". About 5x slower than real time at either quantum: the factory flow and restore take ~25-30 min of host time. A sixth, `file-picker.wlt` (2026-12-12), reads Ready To Sign's file picker with each of three names highlighted (the capitals and digits the menus never highlight); CatCard 7.0.0-beta1 runs on the Q board to a wallet, `coldcard-q1-catcard.wlt` |
| OneKey Classic | **runs** (native, 3.12.0: generated on the device, words read off the OLED, the device's quiz, PIN) | **runs** (native: typed on the device letter by letter) | **runs** (native) | **runs** (native: transaction and message) | — stock bootloader 2.0.0 by `bootloader auto` (pinned SHA-256); `wltemu matrix` over every 3.x release, 3.0.0 to 3.12.0 (twelve; all but 3.11.0 and 3.12.0 without a GitHub digest, byte-identical to OneKey's update host's copies), rsemu 0.0.31, 2026-12-10: **60 of 60**, no stop-gap; the 2.x line (2.3.0-2.11.0) stops at "Unknown bootloader detected", its own check, on bootloader 2.0.0, the only one published (docs/wallets/onekey.md, *Across releases*) |
| OneKey Classic 1S | **runs** (native, 3.21.0: the 12 words made from the SE's random bytes, read off the OLED, the device's quiz, PIN) | **runs** (native: typed on the 1S's letter wheel) | **runs** (native: the seed computed in the SE with `TREZOR`) | **runs** (native: transaction and message, signed by the SE) | — the wallet lives in the SE, behind an ECDH session and an encrypted, MAC'd envelope: `onekey.thd89` is a declared protocol-level stand-in for the SE's encrypted applet (session, envelope, storage, PIN, mnemonic, BIP-39 seed, BIP-32 derivation, ECDSA), with keys the emulator mints; the releases before 3.21.0 open a simpler session (one key, the SE's ECDSA signature as its answer), modelled too. `wltemu matrix --versions all` (rsemu 0.0.31, 2026-12-10): **100 of 100** on every release, 3.7.1 to 3.21.0 (20 images, the Bitcoin-only builds included; 3.14.0, whose bare file is a byte short, and 3.10.0-3.10.2 from their assets with the SE app appended; 3.7.1, 3.9.0, 3.10.x, 3.11.0 without a GitHub digest, byte-identical to OneKey's update host's copies) (`scenarios/onekey-classic1s/`; docs/wallets/onekey.md, *Classic 1S: the SE protocol*) |
| OneKey Touch | **runs** (`onboarding.wlt`: "Create New Wallet" on the device, PIN 1234, the 12 words read off the "Recovery Phrase" page, the device's quiz of 12 "Word #N" answered from them; the addresses it reports over USB checked; 4.0.0 – 4.12.0, 14 releases) | **runs** (`restore.wlt`: "Import Wallet", "abandon x11 about" typed on its keyboard a letter at a time; the vector's BIP-84 and BIP-44 addresses and BIP-84 account key; 14) | **runs** (`passphrase.wlt`: enabled on the device; `PassphraseAck on_device`, `TREZOR` typed on the device's keyboard and confirmed; the passphrase seed's address; 14) | **runs** (`sign-btc.wlt`: "View Transaction" and "Sign Bitcoin Transaction" read off the screen, "Slide to Sign" swiped, the signed transaction verified under Bitcoin Core's script rules; `sign-message.wlt`: address and message read, the signature recovered; 14) | — from a blank board (`scenarios/onekey-touch/`): the stock bootloader 2.5.2 (`bootloader auto`, pinned) runs its factory flow, driven as the factory would (`factory.inc`: touch test, ATECC provisioning, factory tests, Factory Mode on USB: a serial number dated 2022-12 and a stand-in certificate, reboot); the application then mounts the two FAT volumes of its eMMC, OneKey's resource package for the release on the first (`resources auto`, fetched at run time; the factory's layout is a declared stand-in). Shared prefixes `touch-language` (8.7 MiB) and `touch-restored` (13 MiB). `wltemu matrix --versions all` (rsemu 0.0.32, 2026-12-10): 84 of 84 on 4.0.0 – 4.12.0; 3.4.0 (the first UI) stops at its first screen: it reads `/res/lv_font_scs_*` fonts the package OneKey pairs with it lacks. No stop-gap (MDMA and the JPEG codec are rsemu's since 0.0.30, rsemu#216, decoding since 0.0.32, rsemu#234; the home screen's wallpaper is the package's PNG, no codec decode on the way). docs/wallets/onekey.md, *Touch: onboarding*, *Touch: across releases* |
| OneKey Pro | **runs** (`onboarding.wlt`: PIN 1234 set in the SE, "Create New Wallet", the 12 words from the SE's random bytes read off "Recovery Phrase", the device's quiz of three "Word #N" answered from them, the lock screen and the PIN; the BIP-84 and BIP-44 addresses it reports over USB checked; 4.21.0) | **runs** (`restore.wlt`: "Import Wallet", "Recovery Phrase", 12 Words, "abandon x11 about" typed on its keyboard a letter at a time; the vector's BIP-84 and BIP-44 addresses and BIP-84 account key) | **runs** (`passphrase.wlt`: enabled on the device; `PassphraseAck on_device`, `TREZOR` typed on the device's keyboard and confirmed; the passphrase seed's address) | **runs** (`sign-btc.wlt`: the review confirmed on the screen, "Slide to Sign" swiped, the signed transaction verified under Bitcoin Core's script rules; `sign-message.wlt`: "Sign Bitcoin Message" and the message read, the signature recovered) | — from a blank board (`scenarios/onekey-pro/`): the stock bootloader 2.8.4 (`bootloader auto`, GitHub digest) pins its four SEs' keys (`onekey.thd89` variant `pro`, a protocol-level stand-in for OneKey's encrypted applet: the 1S's pre-3.21.0 session and envelope, a key minted per SE, the Pro's SLIP-21 node) and runs Factory Mode on USB (`factory.inc`: serial number, a stand-in certificate into the master SE, reboot); it checks its BLE co-processor (`onekey.ble` variant `pro` on UART4) and starts 4.21.0, which mounts its two FAT volumes with OneKey's resource package (`resources auto`, res-4.19.0) and draws "Language" (`first-screen.wlt`, 7.5 s virtual). Shared prefixes `pro-language` and `pro-restored`. Stand-ins: the application's factory-test and burn-in records (NFC, fingerprint and LED cannot be passed in the emulator); no stop-gap since rsemu 0.0.30 (GPVNDCTL/ULPI #223, MDMA and JPEG #216, UART4 DMA #222 are rsemu's; since 0.0.32 the JPEG wallpapers decode through the codec, MDMA and DMA2D's YCbCr conversion, #234 and #235, where they read "No data" before; the app drawer's icons are PNGs; `wallpaper.wlt` checks the thumbnails' and the chosen lock-screen wallpaper's colours against the package's files). rsemu 0.0.32, 2026-12-10: **7 of 7** on 4.21.0. docs/wallets/onekey.md, *Pro bootloader 2.8.4* to *Pro: USB* |
| Foundation Passport (Founder's Edition) | **runs** (`onboarding.wlt`: Create New Seed; the Backup Code read and typed back for its quiz, the encrypted backup written to a blank card; the 12 words read off the screen, a valid mnemonic whose fingerprint and first address are the device's) | **runs** (`restore.wlt`: "abandon x11 about" on the keypad's predictive word entry; the About page's fingerprint 73C5DA0A and the first receive address, as text and from its QR code) | **runs** (`passphrase.wlt`: TREZOR multi-tap; the fingerprint the device shows, B4E3F5ED, and the passphrase wallet's first address) | **runs** (`sign-psbt.wlt`, from the microSD card: amounts and destination read off the review, the signed PSBT finalized and verified under Bitcoin Core's script rules; `sign-qr.wlt`, over QR: the PSBT as an animated `crypto-psbt` UR in front of the camera, the signed one read off the screen as the device animates it, checked the same way; `sign-qr-single.wlt`, the whole PSBT as one dense UR code held close to the camera) | — v2.4.0 on rsemu 0.0.32, from a blank unit (`scenarios/passport/`, shared prefixes `passport-seed-menu` and `passport-abandon`); direct boot (no bootloader published) with a declared bootloader stand-in (secrets page, the ATECC608A configured and locked). One stop-gap: the SRAMs get a fixed power-on pattern instead of rsemu's zeros ([rsemu#243](https://github.com/rsemu/rsemu/issues/243)), because the firmware's UR decoder reads limits from DTCM it never writes; and the camera scene is cropped to the OVM7690 scaler's input window ([rsemu#245](https://github.com/rsemu/rsemu/issues/245)); all six pass (2026-12-10). About x0.1 of real time: 2 to 6 minutes a scenario from the prefixes, 13 for the restore from power-on (rsemu#219 partly fixed in 0.0.30) |
| Krux (M5StickV) | **runs** (`new-mnemonic-camera.wlt`: New Mnemonic via camera entropy, a `camera noise` scene; the 12 words read off the editor, checked as a mnemonic, against the fingerprint and against the first receive address, as text and QR; `new-mnemonic-dice.wlt`: 50 D6 rolls on the keypad, the words checked against BIP-39 of the SHA-256 of the rolls) | **runs** (`restore-camera.wlt`, v26.11.0: through Kboot, the words as a QR code in front of the camera; fingerprint read off the screen twice and the first BIP-84 address read as text and from its QR code, all checked against the words) | **runs** (`passphrase.wlt`: TREZOR typed on the on-screen keypad with the buttons; the passphrase seed's fingerprint read three times and its first address, text and QR, checked) | **runs** (`sign-psbt.wlt` pMofN, `sign-psbt-ur.wlt` BC-UR, `sign-psbt-bbqr.wlt` BBQr: the PSBT in through the camera in each format, the amounts on the review screens, the signed PSBT read off the screen in the same format and finalized to a transaction whose input verifies) | the real boot chain since rsemu 0.0.28 (#166 fixed); shared prefixes `boot.inc` / `words-abandon.inc` / `load-abandon.inc` (checkpoints `krux-login`, `krux-abandon-card`, `krux-abandon`); re-run on rsemu 0.0.31 (2026-12-10), all seven pass |
| Krux (Maix Amigo) | **runs** (`scenarios/krux-amigo/`, every step a tap on the touch panel: `new-mnemonic-camera.wlt`, the words read off the screen, checked as a mnemonic, against the fingerprint and the first address, text and QR; `new-mnemonic-dice.wlt`, the 50 rolls tapped on the keypad, the words checked against BIP-39 of the SHA-256 of the rolls) | **runs** (`restore-camera.wlt`: the words through the camera, fingerprint on the words screen, the first BIP-84 address read as text and from its QR code) | **runs** (`passphrase.wlt`: TREZOR tapped on the keypad; the passphrase seed's fingerprint and first address, text and QR) | **runs** (`sign-psbt.wlt`, `sign-psbt-ur.wlt`, `sign-psbt-bbqr.wlt`: pMofN, UR and BBQr in, every summary line checked, the signed PSBT read back and finalized) | rsemu 0.0.30's `maix-amigo`, whose panel now draws Krux's layout as on the device (rsemu#212; docs/wallets/krux.md, "The panel's mirror"): addresses read as text and from QR codes; prefixes `krux-amigo-login` / `-abandon-card` / `-abandon`; all seven pass on 0.0.31 (2026-12-10) |
| Specter DIY | **runs** (`onboarding.wlt`: "Generate new key", the twelve words read off the screen with the glyph font, a valid mnemonic whose fingerprint, xpub and first address are the device's over USB; the phrase shown again and as a QR code read back) | **runs** (touch keyboard; checked: fingerprint, xpub, first address over its USB text protocol) | **runs** (`passphrase.wlt`: TREZOR typed on the passphrase keyboard; fingerprint `b4e3f5ed`, xpub and address checked) | **runs** (a PSBT shown to the QR scanner, the signed PSBT read back off the screen's QR code, verified under Bitcoin Core's script rules) | `boot.wlt`, `restore.wlt`, `onboarding.wlt`, `passphrase.wlt` pass on 1.10.5 with rsemu 0.0.31 (2026-12-10), on the interpreter and on the JIT (`--engine jit`, x1.2 to x1.35 faster since rsemu#220; docs/wallets/specter.md): the PIN read off the scrambled keypad (`tap-match`), USB switched on and the device's own reboot, checks against outscript; shared prefixes `setup.inc` (`usb-on`) and `abandon.inc` (`keyed`). No stop-gaps: the software reset is a system reset in rsemu 0.0.30 (rsemu#210) and the QR scanner comes back after the reboot; the first start's flash writes run at datasheet speed (rsemu#175) |
| BitBox02 / Nova | **runs** with the OPTIGA (`bitbox02-optiga`: `onboarding-optiga.wlt`, password and a microSD backup the host reads back); and the ATECC608 model (`onboarding.wlt`, rsemu 0.0.29) | **runs** with the OPTIGA (`restore-optiga.wlt`: 12 words typed on the device's trinary keyboard, fingerprint, xpub and address checked) and the ATECC608 (`restore.wlt`, `sdcard.wlt`: a microSD backup restored); the Nova too (`nova-restore.wlt`) | **runs** with the OPTIGA (`passphrase-optiga.wlt`: enabled over the host protocol, TREZOR typed on the device at unlock; B4E3F5ED, xpub and address checked) | **runs** with the OPTIGA and the ATECC608 (native: `sign-btc-optiga.wlt`/`sign-btc.wlt`, P2WPKH with its previous transaction; `sign-message-optiga.wlt`/`sign-message.wlt`) | firmware 9.29 direct-booted on rsemu's `bitbox02` board (or through the published bootloader 1.0.1 with firmware 4.1.0), driven on its sliders and over a native Noise host (`bitbox` steps). The ATECC608 unit stretches its password with rsemu 0.0.29's `KDF` ([rsemu#194](https://github.com/rsemu/rsemu/issues/194)); the rsemu#207 pauses gone with rsemu 0.0.30; all seventeen scenarios pass on rsemu 0.0.31 (2026-12-10). U2F on the multi edition's second interface, register and authenticate with their signatures checked (`u2f-optiga.wlt`). The Nova boots with its DA14531 as a protocol-level stand-in (the boot ROM takes its image, BitBox's BLE requests answered; no radio), pairs and restores over USB (`nova.wlt`, `nova-restore.wlt`); its SSD1312 with `com-flip` (rsemu 0.0.30, rsemu#208) and the DA14531 on SERCOM0's link (rsemu#204), its bursts held on the link by the SERCOM's RTS/CTS handshaking (rsemu 0.0.31, [rsemu#226](https://github.com/rsemu/rsemu/issues/226); the one-byte pacing stop-gap gone) |
| KeepKey (k1-14) | **runs** (native: every release with boot code, 56) | **runs** (native: the substitution cipher read off the screen per letter from 6.3.0, the scrambled words each step names on 1.0.3-6.2.2, `trezor cipher`/`trezor words`; 56) | **runs** (native, 56) | **runs** (native: transaction and message; up to 5.7.0, with no native segwit, a P2PKH spend) | — 56 releases run all five: 280 of 280 on rsemu 0.0.32 (2026-12-10; docs/wallets/keepkey.md, *Release matrix*: one matrix, the restore shared by `checkpoint restored`; onboarding's pages now held 1.5 s, past the check mark, which 7.4.0 needs), as on 0.0.30 (275) plus the 5.0.0 pre-release's five, its bootloader's "UNOFFICIAL FIRMWARE" question answered on the device (`boot.inc`: the button held until the check mark); 1.0.3-5.0.1 on the published bootloader 1.0.x (v4.0.1), 5.5.0 on 1.1.0; 5.1.0-5.4.1 have no published bootloader that runs them |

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

## Trezor Model T (T2T1): runnable

`scenarios/trezor-t2t1/` (README there: prerequisites, commands, touch and
timing, how to learn the font). Native: wltemu is the host (`trezor`
steps), checks with BIP-39/32, addresses and script verification from the
outscript crate (`btc`), offline. The stock bootloader each release names (`bootloader auto`); the
touch screen driven by taps, swipes and "hold to confirm" (`touch x y
2500ms`); the TFT read with a learned font, part by part (`region`, each
binarised against its own background; letters that touch in the bold
anti-aliased face learned as one glyph).

| scenario | how it is driven | checked by |
|---|---|---|
| onboarding | `ResetDevice`; CREATE WALLET, the backup intro (tapped through until the first page of words), the 12 words read off three swiped pages, HOLD TO CONFIRM, then the backup check: the question ("Select word N of 12") and its three answers read, the right one tapped | `btc mnemonic`, `btc address` against the device's `GetAddress` |
| restore | `RecoveryDevice`; the word count chosen, each "Type word N of 12" read and the word's first four letters typed on the device's multi-tap keyboard (`multitap`), the suggestion taken | the BIP-84/BIP-44 vector addresses and the account key (`btc address`, `btc xpub`) |
| passphrase | `ApplySettings use_passphrase=true` confirmed by touch; `GetAddress`, the passphrase sent from the host (`PassphraseAck`); the device's display of it ("CONFIRM PASSPHRASE: TREZOR") read and confirmed | `btc address ... passphrase TREZOR` |
| sign-message | `SignMessage`; the signing address and the message read and confirmed (held) | `btc message` (public-key recovery against the address) |
| sign-btc | `trezor sign-tx` (the session answers every `TxRequest`); the recipient, the amount, the total and the fee read and confirmed (the last held) | `btc tx` (Bitcoin Core's script rules: BIP-143 sighash, ECDSA; outputs) |
| bootloader-update | `RebootToBootloader` confirmed (RESTART), INSTALL FIRMWARE on the bootloader's menu (its USB starts only then), `trezor upload fw:2.13.1` (the session answers every `FirmwareRequest`), INSTALL on "UPDATE FIRMWARE" | `Features` before (2.13.0, bootloader 2.1.16) and after (2.13.1) |

The Safe 5, the Safe 3 rev. B and the Model One have a `bootloader-update.wlt`
too, entered at power-on (a finger held; the left button; both buttons):
2.13.0 to 2.13.1 (2.12.5 to 2.13.0 on the Safe 3, whose 2.13.1 needs
bootloader 2.1.18), and 1.14.2 to 1.14.3 on the Model One, whose bootloader
takes the image in one piece (docs/wallets/trezor.md, *Bootloader mode*).
The Safe 5 also has a `bootloader-downgrade.wlt`: 2.8.7 to 2.8.3 through
the unpublished bootloader 2.1.9 that `bootloader auto` makes.

Releases before 2.6 have the older UI (other screens, a second tap per
restored word); releases before 2.3 ask on the device where the passphrase
is entered and use a passphrase-state exchange (wire ids 77/78) the
schema lacks; the scenarios follow both (`repeat 1` / `break if not ...`
as an if). Results across releases: docs/wallets/trezor.md, *Model T
scenarios*.

The Model T, Safe 5, Safe 3 (both revisions) and OneKey Classic restores
(`recover-abandon.inc`) end in `checkpoint restored`, as the Model One's
and the KeepKey's do: with a prefix cache (`wltemu matrix` by default) the
scenarios that need the seed resume from the restored state. Across each
wallet's passing releases, the five scenarios took 7 % (Safe 3 rev. B) to
29 % (Model T, Safe 5, OneKey Classic) of the no-cache wall time with the
cache filled, and 34 % to 55 % with it empty (each README has the figures).

## Trezor Safe 5 (T3T1) and Safe 3 rev. A/B (T2B1, T3B1): runnable

`scenarios/trezor-t3t1/`, `scenarios/trezor-t3b1/` and `scenarios/trezor-t2b1/`
(READMEs there; the rev. A's are the rev. B's, renamed: the same UI), the
five scenarios of the Model T, native: wltemu is the host (`trezor` steps;
2.13.1 speaks the plain wire protocol, no THP), each on its stock
bootloader (`bootloader auto`), checked by wltemu's own BIP-39/32, script
verification and secp256k1 (`btc` steps), offline.

- **Safe 5**: touch, as the Model T, with the newer UI: "Tap to continue"
  anywhere, the circle in the middle tapped or held to confirm; the 12
  words one per page; restore on a multi-tap keyboard whose suggestion,
  tapped, completes the word in a green box that takes a second tap.
- **Safe 3**: two buttons: right moves on, both together take the middle
  choice, right held confirms; the words three to a page; the backup check
  and the restore on carousels (the letter carousel starts at a random
  place for each letter and offers only letters that can come next): the
  scenario steps right until the boxed item is the one wanted (`char`
  gives a word's Nth letter).
- **Safe 7**: no board: rsemu has no machine for its STM32U5G9-class MCU
  (rsemu#229; docs/wallets/trezor.md, *Safe 7*).

## Coldcard Mk3 / Mk4 / Mk5 / Q

The Coldcard is used air-gapped as much as over USB, so its scenarios have
two drivers: the **on-device UI** (numpad, or the Q's keyboard) with the
**microSD card** (`card` steps, `wltemu::fat`), and the `ckcc` USB protocol,
spoken by wltemu itself (`ckcc` steps, `wltemu::drive::ckcc`, written from
the clean-room specification `../coldcard/hw-reference/usb-ckcc-protocol.md`;
Coinkite's own `ckcc` CLI can also reach the device over `bridge ckcc`).
`scenarios/coldcard-mk3/` (onboarding, restore, passphrase, sign-psbt)
run on the device and the card alone, checked with the `btc` steps
(fingerprints, BIP-39, the signed PSBT finalized and its transaction
verified); `usb.wlt` does the desktop wallet's half over USB (the
encrypted link, `mitm`, xpub, an address shown, a message and the PSBT
signed after an OK on the device, the passphrase applied), checked the same
way, and `usb-backup.wlt` and `usb-multisig.wlt` the backup (the 7-Zip
archive opened with the words read off the screen) and multisig (enrolment,
an address checked against one derived offline) over USB; its README says
what each proves. `scenarios/coldcard-mk4/` has the same four for the Mk4/Mk5
(v5.6.3 factory image) and `usb.wlt` over ckcc's version 3 link, sharing
`factory.inc` (the self-test with an `nfc tap`, then bagged over USB),
`pin.inc`, `restore-abandon.inc`, `welcome.inc` and `identity.inc`.
`scenarios/coldcard-q1/` has the Q's factory flow, PIN and a restore by
QR scan, read with a Q font. Each README says how far each runs.

| scenario | how it will be driven | needs |
|---|---|---|
| onboarding | on the device: choose a PIN (prefix and suffix, twice), "New Seed Words", the 24 words read off the OLED (or the Q's LCD), the quiz answered from what was read | the board past SE1 provisioning; a font; the PIN screens' anti-phishing words read and confirmed |
| restore | "Import Existing → 24 Words": letters chosen with the numpad (Mk3/4/5, scrolled per position) or typed (Q) | the keypad map (have it) |
| passphrase | on the device (the passphrase menu, `passphrase.wlt`), or `ckcc passphrase TREZOR` confirmed on the device (`usb.wlt`); the new master xpub checked with `btc xpub ... passphrase TREZOR` | as above |
| signing | `unsigned.psbt` (made by `drive::btc::psbt`) from the card (`sign-psbt.wlt`) or over USB (`ckcc sign-psbt`, `usb.wlt`), approved on the device; the signed PSBT finalized and its transaction verified by `btc psbt`; `ckcc msg` for a message, verified by `btc message` | as above |

Runnable today (rsemu 0.0.32, 2026-12-10): the eight Mk3 scenarios on all
fifteen fetchable releases (120/120); the seven Mk4 scenarios on the
fifteen factory images that leave the factory (85/105, the rest the
releases' own: no ckcc v3 before 5.6.2, no `rest` before 5.4.4) and on the
Mk5's six (38/42); the Q's six (onboarding, restore by QR, passphrase,
sign-psbt from the card, Reflash GPU, the file picker read highlighted) on 1.5.3Q; and CatCard 7.0.0-beta1
on the Mk3 board (`scenarios/coldcard-mk3-catcard-usb.wlt`: its own
protocol, the quiz, then ckcc mode; `coldcard-mk3-catcard-pair.wlt`: its
paired encrypted channel, the code read off the OLED;
`coldcard-mk3-catcard-host.wlt`: addresses, an address shown, a message
and a PSBT signed over that channel, each checked against the words;
`coldcard-mk3-catcard-upgrade.wlt`: 7.0.0-alpha5 upgraded to beta1 over
USB and installed by the stock bootloader). Each starts from a blank unit and goes
through the factory self-test (docs/wallets/coldcard.md has the details,
and the matrices' tables are in the scenario READMEs).

## OneKey Classic / Classic 1S / Touch / Pro

OneKey's firmware descends from Trezor's (treated as GPL: never read). The
Classic speaks the Trezor wire protocol on USB, so wltemu's native `trezor`
steps are its host, with the schema learned from a Trezor image (OneKey's
extra `Features` fields show as `#504`...); no OneKey tool is needed.

**OneKey Classic: runnable** (`scenarios/onekey-classic/`, README there):

| scenario | what it proves | independent check |
|---|---|---|
| `onboarding.wlt` | "Create New Wallet" on the device: the 12 generated words read off its phrase pages, its quiz answered, PIN set | a valid BIP-39 mnemonic deriving the BIP-44/BIP-84 addresses the device reports |
| `restore.wlt` | "abandon x11 about" typed on the device; addresses shown and confirmed on the device | the vector's addresses and BIP-84 xpub |
| `passphrase.wlt` | passphrase protection enabled on the device; `TREZOR` from the host, confirmed on the device | the passphrase seed's address |
| `sign-btc.wlt` | `SignTx`, output, amount, total and fee confirmed on the device | BIP-143/ECDSA verification against the spent output; outputs and fee |
| `sign-message.wlt` | `SignMessage`, address and message confirmed on the device | public-key recovery against the address |

**OneKey Classic 1S: runnable** (`scenarios/onekey-classic1s/`, README
there): the same five scenarios, adapted to the 1S's screens (its language
list, its letter-wheel word entry, a last "Do you want to sign this Bitcoin
transaction?"). The 1S's wallet is in its SE, which wltemu answers with a
protocol-level stand-in for OneKey's encrypted applet: everything the
device reports comes from the model's BIP-39/32 and ECDSA, checked by the
same independent `btc` steps. Every release from 3.7.1 to 3.21.0 runs them
(3.14.0 from its asset with the SE app appended, its bare file being a byte
short; 3.10.x likewise, published only so); the releases before 3.21.0
speak an older SE session, which the model speaks too.

The Touch and the Pro run their own set of the same scenarios, on their
touch screens and from a blank board (`scenarios/onekey-touch/`,
`scenarios/onekey-pro/`, READMEs there; the table above).

## Foundation Passport / Krux: the QR-airgapped wallets

Both take seeds and PSBTs through their camera and show results as QR codes
and text. A scenario holds a QR code in front of the lens with `camera qr
<text>` (rendered by `wltemu::drive::qr`, level M, alphanumeric mode when
the text allows it and byte mode otherwise, 640 x 480), an animated
sequence with `qrparts` (BBQr or UR, cut by outscript) and `nth` in a
`repeat`, `camera <file.png>`, `camera noise` or `camera none` (the
board's `Wallet::camera`; the server's `camera` call and wasm's
`wltemu_camera_qr` are the same).

| scenario | Passport (`scenarios/passport/`) | Krux (`scenarios/krux/`) |
|---|---|---|
| onboarding | `onboarding.wlt` (**runs**): Create New Seed (12 words), the Backup Code read and typed back, the backup written to a blank microSD card, the words read off the screen; checks: a valid mnemonic, the About fingerprint and the first address (text and QR) derived from it | `new-mnemonic-camera.wlt` (**runs**): New Mnemonic via camera entropy (`camera noise`), the 12 words read off the screen; checks: a valid mnemonic, its fingerprint on two screens, its first BIP-84 address as text and QR. `new-mnemonic-dice.wlt` (**runs**): 50 D6 rolls typed on the keypad (`repeat $D`), the rolls, Shannon figure and SHA-256 read back; checks: the words are BIP-39 of that hash (fingerprint, first address as text and QR) |
| restore | `restore.wlt` (**runs**): the 12 words on the keypad's predictive entry (each word as its digits); checks: the About fingerprint 73C5DA0A, the first BIP-84 address as text and from its QR code | `restore-camera.wlt` (**runs**): the words as a QR code; checks: the fingerprint on the words screen and in the status bar, the first BIP-84 address as text and from its QR code (`capture A qr`) |
| passphrase | `passphrase.wlt` (**runs**): `TREZOR` multi-tap on the keypad; checks: the fingerprint the device shows (B4E3F5ED), the passphrase wallet's first address as text and QR | `passphrase.wlt` (**runs**): `TREZOR` on the on-screen keypad (B, power, A); checks: the passphrase seed's fingerprint after the passphrase, on the wallet card and in the status bar, its first address as text and QR |
| signing | `sign-psbt.wlt` (**runs**) from the microSD card: the review's amounts and destination read, the signed PSBT read back off the card; check: `btc psbt` finalizes it, the input verifies, the outputs are paid. `sign-qr.wlt` (**runs**): the same over QR, `unsigned.psbt` as an animated `crypto-psbt` UR (`qrparts`), the signed PSBT read off the screen (`capture SIGNED qr parts`). `sign-qr-single.wlt` (**runs**): the PSBT as one version-18 UR code, held close (`camera qr-close`) | `sign-psbt.wlt` (**runs**): `unsigned.psbt` as three pMofN codes, the review screens' amounts and spend address, Sign to QR code, the signed PSBT read off the screen as Krux animates it; check: `btc psbt` finalizes it, the input verifies, the outputs are paid. `sign-psbt-ur.wlt` and `sign-psbt-bbqr.wlt` (**run**): the same with the PSBT in and out as a `crypto-psbt` UR and as BBQr (`qrparts`; `capture SIGNED qr parts` assembles either) |

Runnable today: Krux's seven scenarios (14 to 62 s of virtual time, 4 to
15 minutes each on the interpreter; the dice one 190 s and about 50
minutes on a busy host, less from a prefix state; the font
`krux-m5stickv.glyphs` is learned from the board's own screens,
docs/wallets/krux.md). The same seven run on the Maix Amigo
(`scenarios/krux-amigo/`, `krux-amigo.glyphs`), tapping its touch panel
where the StickV presses buttons; since rsemu 0.0.30 its addresses and
PSBT summary are read as text there too. The Passport's six run from a blank unit (`scenarios/passport/`,
2 to 6 minutes each from the shared prefixes, 13 for the first from power-on; the font
`passport-founders.glyphs` is learned from the board's own screens,
docs/wallets/passport.md, *Scenarios*).

Screens are read back with `capture NAME qr [parts]`
(`wltemu::drive::qr::read_rgba`, docs/automation.md).

## KeepKey (k1-14): runnable

`scenarios/keepkey/` (README there: prerequisites, commands, the font).
Native wire protocol (the Trezor framing, a schema learned from the 7.14.2
image), the one button held to confirm, the 256x64 OLED read with a learned
font; the restore goes through the device's substitution cipher, read off the
screen for every letter (`trezor cipher`), or before 6.3 types the scrambled
words each recovery step names (`trezor words`). All five pass on 56
releases (all but 5.1.0-5.4.1, which no published bootloader runs; the
5.0.0 pre-release's "UNOFFICIAL FIRMWARE" question answered on the
device, `boot.inc`) behind the bootloader each needs (2.1.4, 2.0.0,
1.1.0, and v4.0.1's 1.0.x for 1.0.3-5.0.1; rsemu 0.0.30, docs/wallets/keepkey.md,
*Release matrix*); up to 5.7.0 (no native segwit) sign-btc spends a P2PKH
output and pays a legacy address.
