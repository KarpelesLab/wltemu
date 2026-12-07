# Ledger Nano S

**Provenance:** Ledger's firmware is closed and the ST31H320's boot ROM and
system area are ST's. wltemu provides none of them and takes nothing from
them: no image, ROM or dump is fetched, listed, embedded or committed, and
none is a source for anything here. The board runs whatever images its user
loads into it, as a programmer would.

The chip models are rsemu's (`machine-stm32f042`, `machine-st31h320`),
written from clean-room hardware notes, ST's reference manuals and
measurements on ST31H320 silicon with probe programs of our own; the parts
of the ST31 nobody can read are behavioural stand-ins with no vendor code in
them (rsemu's `docs/platforms/st31h320.md`).

## Board

`machines/ledger-nanos.machine`, `src/wallet/ledger.rs`, `tests/ledger.rs`.
Catalog id `ledger-nanos`.

A whole `.machine` rather than a `.board` fragment: two chips, so it
instantiates rsemu's `stm32f042` and `st31h320` chip templates and wires
them.

| fact | source | confidence |
|---|---|---|
| MCU STM32F042K6 (Cortex-M0, 32 KiB flash, 6 KiB SRAM, crystal-less USB FS) | the board trace (`ledger_nano_s_re`, a KiCad reconstruction of the PCB) | high |
| SE ST31H320 (SC000, 320 KiB flash, 10 KiB RAM), ISO 7816 to the MCU | the board trace | high |
| SE link: USART1 in Smartcard mode, PA9 I/O, PA8 the SE clock (USART1_CK), PA10 the SE's RST | the board trace | high |
| SE clock 12 MHz | a logic capture of a working unit: 11.96–12.05 MHz | high (measured) |
| After the PPS the link runs at 4 clocks per ETU | the same capture | high (measured) |
| Display 128×32 SSD1306-class OLED on GPIOA: PA5 clock, PA7 data, PA0 D/C, PA1 CS#, PA2 RES# | the board trace; SSD1306 datasheet §8.1.3 (4-wire SPI) | high |
| The OLED module's glass is mounted rotated | the module is the common 128×32 one (rsemu's SSD1306 notes, `mount = "rotated"`) | medium |
| Buttons: S1 on PB7, S2 on PA15, each closing to ground | the board trace | high |
| USB: the F042's USB FS device (PA11/PA12) | the board trace | high |
| The F042 has no TRNG; the SE's is the only one | RM0091 (no RNG on the F0x2) | high |

## What the user loads

One image per memory, in any order, as one file or several concatenated
(the web page concatenates the files dropped together; the CLI takes one
file, so `cat` them); each is recognised by its shape
(`wallet::ledger::Parts`):

| memory | size | needed | recognised by |
|---|---|---|---|
| the MCU's flash, `0x0800_0000` | 32 KiB | yes | a vector table: SP in SRAM, reset into the 32 KiB of flash |
| the SE's user flash, `0x0010_0000` | up to 320 KiB | yes | what is left over; shorter only when last |
| the ST31's readable boot ROM, `0x0000_0000`–`0x37FF` | 14 KiB | no | reset vector `0x0004_2081` (the ROM's, measured on silicon) |
| the ST31's system area, `0x0080_0000`–`0x6FFF` | 28 KiB | no | product ID `00 DE` at offset 7 (the traceability block, measured on silicon) |

Without the ROM and system-area images, rsemu's stand-ins apply: a vector
table with the documented reset and NMI entries, and synthesised
traceability data (the serial from the machine seed) with the flash-service
slots serviced in Rust. Each image is programmed as given.

`--seed` / `OpenOptions::seed` is the machine seed: the SE's TRNG stream,
its hidden EDES keys and the stand-in serial number, and the MCU's UID.

## Status

**Runs.** With a user's images loaded (`tests/ledger.rs`, `WLTEMU_NANOS`),
the MCU releases the SE, the ISO 7816 session starts, the firmware's
first screen reaches the OLED and both buttons together move it on, on
rsemu's ROM and system-area stand-ins alone as well as with the optional
images given.

**Recovery mode**: the right button held through boot (released after
about 4 s) starts the MCU's recovery mode, which comes up on USB as
`2c97:0001`, configured, one HID interface with interrupt endpoints `0x82`
IN and `0x02` OUT (`tests/ledger.rs`, `right_held_through_boot_comes_up_on_usb`).
That needs rsemu's SETUP fix (rsemu 070e1e25, after 0.0.29): on 0.0.29 the
device's `SET_ADDRESS` stalls, because its control endpoint's reception
buffer is left at zero between control transfers and the model refused a
`SETUP` that did not fit it. The first screen is not on USB, as on the
device.

On the CI's synthetic images both chips run and a save state forks identically.

Save states: the machine (both chips, the link, the SE's flash as the
firmware rewrote it) and the USB host model.

Not modelled here (rsemu lists the chip-level gaps in its platform pages):
the battery-less power path (USB is the only supply, so a power cycle is a
replug); USB beyond enumeration has not been exercised.

## Open questions

- USB traffic: recovery mode enumerates, but nothing has been sent over
  its HID interface yet.