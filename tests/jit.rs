//! The translated engine (`wallet::Engine::Jit`, the `jit` feature): a run
//! on it is the run on the interpreter — the same state, byte for byte —
//! and a state saved on one engine loads and runs on the other.
//!
//! CI-safe: the board is a synthetic Model One (vendor firmware is never
//! committed) running a hand-assembled program that keeps the lifter busy:
//! a xorshift loop with shifted-register operands, register-offset loads and
//! stores, an unsigned divide, and SysTick interrupts every 10 000 cycles
//! whose handler counts in RAM. A published Model One is used too when
//! `WLTEMU_T1_FW` names one.
//!
//! Without the `jit` feature, only the refusal is tested.

#![allow(dead_code, unused_imports)]

use wltemu::wallet::{Engine, OpenOptions, Wallet, open_opts};

/// The program, at code offset 0x100 (0x08010500), and the SysTick handler
/// at 0x180 (vector 15). Assembled from:
///
/// ```text
/// reset:   ldr r0, =0xE000E010 ; ldr r1, =9999 ; str r1, [r0, #4]
///          movs r1, #0 ; str r1, [r0, #8] ; movs r1, #7 ; str r1, [r0]
///          ldr r0, =0x20000000 ; movs r1, #0 ; ldr r2, =0x12345678
///          movs r4, #0
/// outer:   eor r2, r2, r2, lsl #13 ; eor r2, r2, r2, lsr #17
///          eor r2, r2, r2, lsl #5 ; and r3, r1, #255
///          str r2, [r0, r3, lsl #2] ; ldr r5, [r0, r3, lsl #2]
///          add r4, r4, r5 ; udiv r6, r4, r2 ; add r4, r4, r6
///          str r4, [r0, #0x404] ; adds r1, #1 ; b outer
/// systick: ldr r0, =0x20000400 ; ldr r1, [r0] ; adds r1, #1
///          str r1, [r0] ; bx lr
/// ```
const PROGRAM: &[u8] = &[
    0x10, 0x48, 0x42, 0xf2, 0x0f, 0x71, 0x41, 0x60, 0x00, 0x21, 0x81, 0x60, 0x07, 0x21, 0x01, 0x60,
    0x4f, 0xf0, 0x00, 0x50, 0x00, 0x21, 0x0c, 0x4a, 0x00, 0x24, 0x82, 0xea, 0x42, 0x32, 0x82, 0xea,
    0x52, 0x42, 0x82, 0xea, 0x42, 0x12, 0x01, 0xf0, 0xff, 0x03, 0x40, 0xf8, 0x23, 0x20, 0x50, 0xf8,
    0x23, 0x50, 0x2c, 0x44, 0xb4, 0xfb, 0xf2, 0xf6, 0x34, 0x44, 0xc0, 0xf8, 0x04, 0x44, 0x01, 0x31,
    0xeb, 0xe7, 0x00, 0x00, 0x10, 0xe0, 0x00, 0xe0, 0x78, 0x56, 0x34, 0x12,
];
const HANDLER: &[u8] = &[
    0x02, 0x48, 0x01, 0x68, 0x01, 0x31, 0x01, 0x60, 0x70, 0x47, 0x00, 0x00, 0x00, 0x04, 0x00, 0x20,
];

/// A `TRZF` image (direct boot, as tests/save_state.rs builds one) whose
/// code is [`PROGRAM`] with [`HANDLER`] on SysTick.
fn trzf() -> Vec<u8> {
    let mut code = vec![0u8; 0x190];
    code[0..4].copy_from_slice(&0x2002_0000u32.to_le_bytes());
    code[4..8].copy_from_slice(&0x0801_0501u32.to_le_bytes());
    code[0x3c..0x40].copy_from_slice(&0x0801_0581u32.to_le_bytes());
    code[0x100..0x100 + PROGRAM.len()].copy_from_slice(PROGRAM);
    code[0x180..0x180 + HANDLER.len()].copy_from_slice(HANDLER);
    let mut h = vec![0u8; 1024];
    h[..4].copy_from_slice(b"TRZF");
    h[12..16].copy_from_slice(&(code.len() as u32).to_le_bytes());
    h[16..20].copy_from_slice(&[1, 99, 0, 0]);
    h[24..28].copy_from_slice(b"T1B1");
    h.extend_from_slice(&code);
    h
}

fn on(engine: Engine, img: &[u8]) -> Box<dyn Wallet> {
    let opts = OpenOptions {
        engine,
        ..OpenOptions::default()
    };
    open_opts("trezor-t1b1", img, opts).expect("board builds")
}

/// The diagnostics line without the engine's own statistics (` jit=...`).
fn diag(w: &dyn Wallet) -> String {
    let d = w.diag();
    match d.find(" jit=") {
        Some(i) => d[..i].into(),
        None => d,
    }
}

#[cfg(not(feature = "jit"))]
#[test]
fn the_jit_is_refused_without_the_feature() {
    let img = trzf();
    let opts = OpenOptions {
        engine: Engine::Jit,
        ..OpenOptions::default()
    };
    let e = open_opts("trezor-t1b1", &img, opts)
        .unwrap_err()
        .to_string();
    assert!(e.contains("`jit` feature"), "{e}");
    assert!(!Engine::Jit.native());
}

#[cfg(feature = "jit")]
mod jit {
    use super::*;

    const MS: u64 = 1_000_000;

    #[test]
    fn a_run_is_the_same_on_both_engines() {
        let img = trzf();
        let mut a = on(Engine::Interp, &img);
        let mut b = on(Engine::Jit, &img);
        for step in [1, 2, 7, 13, 30] {
            a.run_for(step * MS).unwrap();
            b.run_for(step * MS).unwrap();
            assert_eq!(diag(b.as_ref()), diag(a.as_ref()), "diag");
            assert!(
                b.save_state().unwrap() == a.save_state().unwrap(),
                "the whole state after {step} ms more"
            );
        }
        if Engine::Jit.native() {
            // The blocks ran as host code; the interpreter's diag has no
            // statistics.
            let d = b.diag();
            assert!(d.contains(" jit=lifted:"), "{d}");
            assert!(!d.contains("compiled:0 "), "{d}");
            assert!(!a.diag().contains(" jit="));
        }
    }

    #[test]
    fn a_state_crosses_engines() {
        let img = trzf();
        let mut straight = on(Engine::Interp, &img);
        straight.run_for(40 * MS).unwrap();
        let end = straight.save_state().unwrap();

        // Saved on the interpreter, run on the JIT; and the other way.
        for (first, second) in [(Engine::Interp, Engine::Jit), (Engine::Jit, Engine::Interp)] {
            let mut x = on(first, &img);
            x.run_for(15 * MS).unwrap();
            let mid = x.save_state().unwrap();
            let mut y = on(second, &img);
            y.run_for(3 * MS).unwrap();
            y.load_state(&mid).expect("loads");
            y.run_for(25 * MS).unwrap();
            assert!(
                y.save_state().unwrap() == end,
                "{first} then {second}: the whole state"
            );
        }
    }

    #[test]
    fn boards_without_an_armv7m_core_refuse_it() {
        let opts = OpenOptions {
            engine: Engine::Jit,
            ..OpenOptions::default()
        };
        // The refusal comes before the image is looked at.
        for model in ["trezor-t3t1", "ledger-nanos", "krux-m5stickv"] {
            let e = open_opts(model, b"", opts).unwrap_err().to_string();
            assert!(e.contains("ARMv7-M"), "{model}: {e}");
        }
    }

    /// A published Model One (`WLTEMU_T1_FW`): three seconds of its boot,
    /// to its home screen and its USB configured, on both engines.
    #[test]
    fn a_stock_model_one_is_the_same_on_both_engines() {
        let Some(path) = std::env::var_os("WLTEMU_T1_FW") else {
            return;
        };
        let img = std::fs::read(path).unwrap();
        let mut a = on(Engine::Interp, &img);
        let mut b = on(Engine::Jit, &img);
        a.run_for(3_000 * MS).unwrap();
        b.run_for(3_000 * MS).unwrap();
        assert_eq!(diag(b.as_ref()), diag(a.as_ref()));
        assert!(b.save_state().unwrap() == a.save_state().unwrap());
    }
}
