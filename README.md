# wltemu

A hardware-level emulator for cryptocurrency hardware wallets, built on
[rsemu](https://github.com/rsemu/rsemu).

Each wallet is emulated as its circuit board: the MCU core and peripherals, the
secure element(s), the display controller, buttons, keypad or touch panel, USB
and the rest. **Unmodified vendor firmware**, current and past versions, runs
as machine code, the way it runs on the device, so it can be evaluated,
compared across versions, and driven by scripts.

- **Coldcard**: Mk3, Mk4, Mk5, Q, with stock firmware and [CatCard](../coldcard/catcard)
- **Trezor**: Model One, Model T, Safe 3, Safe 5, Safe 7
- **OneKey**: Classic, Classic 1S, Touch, Pro
- **Ledger**: Nano S, on images the user loads: wltemu provides no Ledger
  or ST image ([`docs/wallets/ledger.md`](docs/wallets/ledger.md))

It runs natively (`wltemu` CLI, a local web UI served by `wltemu serve`) and in
the browser at <https://rsemu.github.io/wltemu/>.

> **Status: scaffold.** The model catalog and the firmware image parsers work.
> No wallet boots yet. See [`docs/PLAN.md`](docs/PLAN.md).

```sh
cargo run -- models                        # every model, its chips and status
cargo run -- inspect some-firmware.dfu     # identify and take apart an image
cargo run -- fw list coldcard-mk3          # published firmware, signature-checked
cargo run --release -- script scenarios/coldcard-mk3-boot.wlt   # drive a wallet
```

Automation (firmware fetcher, scenarios, the version matrix):
[`docs/automation.md`](docs/automation.md).

Native builds can run the Cortex-M3/M4/M7 boards on rsemu's JIT, which
reaches the same state byte for byte and is 1.5 to 2.5 times faster on most
of them: `cargo build --release --features jit`, then `wltemu --engine jit
...` (docs/automation.md, *Engines*).

The web UI: see [`web/README.md`](web/README.md).

## Documents

| | |
|---|---|
| [`docs/PLAN.md`](docs/PLAN.md) | goals, architecture, front ends, automation, phases |
| [`docs/firmware.md`](docs/firmware.md) | where every family's firmware comes from, and its format |
| [`docs/wallets/`](docs/wallets) | per-family hardware notes, rsemu work, open questions |
| [`CLAUDE.md`](CLAUDE.md) | the rules: provenance first, then architecture |

wltemu never ships vendor firmware. It fetches published images at run time or
loads the user's own.

## Licence

MIT, © Karpelès Lab Inc. The firmware it runs is under its vendors' own terms.
