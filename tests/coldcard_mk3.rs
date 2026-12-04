//! The Coldcard Mk3 board: it composes, realizes and runs.
//!
//! Vendor firmware is never committed (CLAUDE.md), so the CI test boots a
//! synthetic image: a DfuSe file whose application element holds a vector
//! table and a loop. A stock image can be pointed at with `WLTEMU_MK3_DFU`.

#![cfg(feature = "coldcard")]

use wltemu::wallet::{InputEvent, open};

/// A DfuSe file with these elements in one target (ST UM0391, as the
/// parser's own tests build it).
fn dfuse(elements: &[(u32, &[u8])]) -> Vec<u8> {
    let mut el = Vec::new();
    for (address, data) in elements {
        el.extend_from_slice(&address.to_le_bytes());
        el.extend_from_slice(&(data.len() as u32).to_le_bytes());
        el.extend_from_slice(data);
    }
    let mut t = b"Target".to_vec();
    t.push(0);
    t.extend_from_slice(&0u32.to_le_bytes());
    t.extend_from_slice(&[0u8; 255]);
    t.extend_from_slice(&(el.len() as u32).to_le_bytes());
    t.extend_from_slice(&(elements.len() as u32).to_le_bytes());
    t.extend_from_slice(&el);
    let mut f = b"DfuSe\x01".to_vec();
    f.extend_from_slice(&((11 + t.len()) as u32).to_le_bytes());
    f.push(1);
    f.extend_from_slice(&t);
    f.extend_from_slice(&[0, 0, 0x11, 0xdf, 0x83, 0x04, 0x1a, 0x01]);
    f.extend_from_slice(b"UFD\x10");
    let mut crc = 0xFFFF_FFFFu32;
    for &b in &f {
        crc ^= u32::from(b);
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0xEDB8_8320 & (crc & 1).wrapping_neg());
        }
    }
    f.extend_from_slice(&crc.to_le_bytes());
    f
}

#[test]
fn the_board_builds_and_runs_a_synthetic_image() {
    // Flash is blank but for the app element; the core boots from 0x08000000,
    // so put a vector table there too: SP at the top of SRAM1, reset handler a
    // `b .` at 0x08000100.
    let mut boot = vec![0xFFu8; 0x104];
    boot[0..4].copy_from_slice(&0x2001_8000u32.to_le_bytes());
    boot[4..8].copy_from_slice(&0x0800_0101u32.to_le_bytes());
    boot[0x100..0x102].copy_from_slice(&[0xfe, 0xe7]);
    // A Coldcard release's shape: the application, then the bootloader.
    let img = dfuse(&[(0x0800_8000, &[0u8; 16]), (0x0800_0000, &boot)]);
    let mut w = open("coldcard-mk3", &img).expect("board builds");
    w.run_for(5_000_000).expect("runs");
    let f = w.frame();
    assert_eq!((f.width, f.height), (128, 64));
    w.input(InputEvent::Button {
        index: 0,
        down: true,
    });
    w.run_for(1_000_000).expect("runs with a key held");
    assert!(w.diag().contains("pc=0x08000100"), "{}", w.diag());
}

/// A stock Mk3 release boots its real bootloader to its first screen. Runs
/// only when `WLTEMU_MK3_DFU` names a release `.dfu`.
#[test]
fn a_stock_mk3_bootloader_draws_its_first_screen() {
    let Some(path) = std::env::var_os("WLTEMU_MK3_DFU") else {
        return;
    };
    let img = std::fs::read(path).unwrap();
    let mut w = open("coldcard-mk3", &img).unwrap();
    for _ in 0..30 {
        w.run_for(100_000_000).unwrap();
    }
    let f = w.frame();
    assert!(
        f.rgba.chunks(4).any(|p| p[0] > 128),
        "the screen is still blank: {}",
        w.diag()
    );
}
