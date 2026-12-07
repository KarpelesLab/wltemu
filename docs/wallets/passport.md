# Foundation Passport (Founder's Edition)

Catalog id `passport-founders`; board `machines/passport-founders.board` on
rsemu's `stm32h753`; glue `src/wallet/passport.rs`; image format
`src/firmware/passport.rs`.

## Provenance

The firmware (`Foundation-Devices/passport2`) derives from Coldcard's (MIT +
Commons Clause) and is partly GPL: **never read** (CLAUDE.md). The hardware
is Foundation's own published design, `Foundation-Devices/passport-electronics`
(schematics, ODB++ netlist, BOMs), which is the source of every pin below,
with the parts' data sheets. Facts the repository does not state carry `[?]`.
What the firmware does was observed black-box: register reads of the running
board and its debug console.

## Hardware

From the main board rev. E1 ("Passport v1": schematic print
`SCH_FD-JL-PCB-MB_E1.PDF`, the netlist for pin numbers, the production BOM
for what is fitted) and camera board C1. That E1 is the board that shipped
as the Founder's Edition is inferred `[?]`: the repository never names it.

| part | wiring | in the model |
|---|---|---|
| STM32H753VIT6, LQFP100 | 8 MHz ceramic resonator; **no LSE** (PC14/PC15 open) | rsemu `stm32h753` |
| Sharp memory LCD, LS018B7DH02 `[?]` (230 x 303) | SPI1: SCLK PA5, SI PA7, SCS PA15 (active high, the inverter U19 not fitted); EXTCOMIN PA8 (TIM1_CH1; EXTMODE tied high); DISP PE15; frontlight enable PB8 (TIM4_CH3) | `sharp.memlcd` on SPI1's bus, selected by the SPI's NSS (black-box: PA15 is AF, `CFG2.SSOE`, `SSIOP`), `bit-order = msb`; frontlight not modelled |
| ATECC608A | single wire on PA0 (4.7 k pull-up); its GPIO drives the red/blue LEDs | `atmel.atecc` (608A, blank) on the `se` SWI link, UART4 its host end `[?]` (the schematic groups PA0 under USART; black-box: the firmware has not reached it yet) |
| ADP5587 keypad controller | I2C2 (PB10, PB11), INT PB12, reset PE2 (ANDed with NRST); address 0x34 (data sheet, `-R7`) | `adi.adp5587`; every key a switch from one ADP5587 pin to ground (two `keypad.matrix`, 16 + 2 keys) |
| OVM7690 camera | DCMI: D0-D7 PC6 PC7 PE0 PE1 PE4 PD3 PE5 PE6, PIXCLK PA6, HSYNC PA4, VSYNC PB7; SCCB on I2C1 (PB6, PB9); PWDN PE7; XCLK a 24 MHz oscillator on the camera board | `camera.sensor` (`ovm7690`) on I2C1, the MCU file's DCMI |
| MX25V1635F, 16 Mbit SPI NOR | SPI4: NSS PE11, SCK PE12, MISO PE13, MOSI PE14 | `flash.spinor` on SPI4's wired link, selected by PE11 (black-box: a GPIO, `SSM`) |
| microSD | SDMMC1 (D0-D3 PC8-PC11, CK PC12, CMD PD2); card detect PE3, 10 k pull-up | `sd.card`; `cd` on PE3, low with a card `[?]` |
| power | push-button load switch (XC6192) with PWR_SHDN on PB2; 2 x AAA; no PMIC or fuel gauge; supply monitor on PC4/PC5 (ADC) | not modelled |
| avalanche noise source | two channels on PC0/PC1 (ADC), enables PD8-PD10 | not modelled (reads as the ADC's default) |
| light sensor, board revision | PC2_C (ADC3_INP0); revision ladder PC3_C = 1.4 V | not modelled |

No USB (PA9-PA12 open). SWD on PA13/PA14. The debug console is **USART2**
(PA2/PA3, open on the board): the firmware prints its clock tree, its heap
and Python tracebacks there; `Passport::uart_log` keeps it.

Keys, in catalog order, with the ADP5587 pin each closes to ground: `1` C7,
`2` R6, `3` C6, `4` C9, `5` C4, `6` C5, `7` C2, `8` C3, `9` C1, `0` R0, `up`
R7, `down` R4, `left` R5, `right` R3, `back` C8, `select` R2, `fn` C0,
`power` R1 (through D1; the power key also drives the load switch). The
navigation keys' and the bottom-right key's labels are inferred from their
positions `[?]`.

## Firmware and boot

Releases: GitHub `Foundation-Devices/passport2`, assets
`v<version>-founders-passport.bin` (the catalog pattern
`v*-founders-passport.bin`; `v<version>-passport.bin` is the later
"Passport" / Batch 2 board). Each asset has a GitHub digest.

The image: a 2 KiB header (`SSAP` magic, build time and date, version, code
length, signatures), then the code, linked at `0x08020800`
(`src/firmware/passport.rs` has the layout and how it was established).

**Direct boot (lower fidelity).** No bootloader image is published. The image
is programmed at `0x08020000` and the core starts with VTOR at `0x08020800`,
as if a bootloader had verified and started it. Not done: the signature
check, the bootloader's screens, the secure element's provisioning, anything
else the bootloader leaves behind (open question).

## Status

v2.4.0 on rsemu 0.0.28: the board init prints its clocks on USART2
(480/480/240/120/120 MHz: so UART4's kernel clock for the SE is 120 MHz),
MicroPython starts `main.py`, the SPI NOR reads now complete
([rsemu#169](https://github.com/KarpelesLab/rsemu/issues/169), fixed), the
firmware probes the keypad controller (`keypad: using rev A keypad
controller address`) and prints its banner. At about 2.1 s of virtual time
it takes a UsageFault (CFSR `0x00010000`, UNDEFINSTR) on its first
double-precision instruction, `vadd.f64` at `0x0802a2e2` (from the image's
code): the STM32H753's Cortex-M7 has the FPv5 **double-precision** FPU,
and rsemu models the single-precision one only
(**[rsemu#187](https://github.com/KarpelesLab/rsemu/issues/187)**). The
firmware's fault handler dumps its registers and stack on USART2 and
stops. Nothing is drawn yet. About x0.004 of real time on the interpreter.

Verified by `tests/passport.rs` (synthetic image in CI; a release with
`WLTEMU_PASSPORT_BIN`, which prints the UART log) and
`tests/save_state.rs` (save states, section `passport-founders/1`, fork
identically on the synthetic image and on v2.4.0 during boot).

## Open questions

- The LCD part (LS018B7DH02 fits the pinout, the 5 V supply and rsemu's
  model) and which board revision shipped as the Founder's Edition.
- What the bootloader leaves for the firmware (secure-element pairing
  secret, flash contents): to be seen once the firmware reaches the SE.
- Whether the SE wire is UART4 half-duplex or bit-banged.
- Key labels of the navigation cluster and the bottom-right key.
- Card-detect polarity.
