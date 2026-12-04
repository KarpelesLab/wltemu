# OneKey

OneKey publishes its firmware source, but **its licence is not yet
established**: the GitHub API reports "Other", and the Classic line derives
from Trezor's GPL-3.0 code. Until someone records the licence finding here,
treat the source as GPL: do not read it (CLAUDE.md). The images are learned
black-box, as Trezor's are.

## Boards

Every hardware fact is `[?]`.

| model | MCU | SE | display | input | firmware |
|---|---|---|---|---|---|
| Classic | STM32F205-class | SE | 128×64 OLED | 4 buttons | `OneKeyHQ/firmware`, `classic.*` |
| Classic 1S | STM32F205-class | THD89 | 128×64 OLED | 4 buttons, BLE | `OneKeyHQ/firmware-classic1s` |
| Touch | STM32H7-class (Cortex-M7) | SE | 480×800 touch | touch, BLE | `OneKeyHQ/firmware`, `touch.*` |
| Pro | STM32H7-class | THD89 (×n) | 480×800 touch | touch, BLE, fingerprint, battery | `OneKeyHQ/firmware-pro` |

## Image format

- Classic 1S: `TRZF`, 1024-byte header, model tag `C2B2`, code length matches.
- Pro: `OKTV` vendor header (length at +4, `0x600` seen) then `TC2F`, laid out
  as Trezor's `TRZV` + `TRZF`; no model tag.
- Header version reads `2.99.99` in every image seen; the release version is in
  the asset name.

## Secure element

Releases include the SE application (`thd89_app_*.enc*.bin`), encrypted. It
cannot run as code in the emulator, so the THD89 is a **protocol-level** model:
the MCU-side protocol is established by observation of the firmware driving it,
and its responses are synthesised. That is a declared fidelity limit.

## rsemu work

- STM32H7 family with a Cortex-M7 (caches, TCM, AXI SRAM, MDMA, LTDC/DSI).
- STM32F205 shared with the Trezor Model One.

## Open questions

- Licence.
- Classic vs Classic 1S hardware differences; which board each image targets.
- Every `[?]`.
