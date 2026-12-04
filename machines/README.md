# Machine descriptions

One rsemu `.machine` file per wallet board, built on the rsemu MCU machine for
its chip, plus the board's own wiring: straps, keypad matrix, display and SE on
their buses, flash images. The wallet-only device classes they name are
registered by `src/wallet/<family>.rs` through rsemu's `Bindings` and
`ClassTable`.

None exist yet; the first is `coldcard-mk4.machine` (docs/PLAN.md §9, phase 2).
