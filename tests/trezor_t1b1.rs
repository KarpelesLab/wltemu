//! The Trezor Model One board: it composes, realizes and runs.
//!
//! Vendor firmware is never committed (CLAUDE.md), so the CI tests boot
//! synthetic images: a `TRZF` image whose code is a vector table and a loop
//! (direct boot, since it carries no bootloader), and the same image behind a
//! synthetic bootloader. A published image can be pointed at with
//! `WLTEMU_T1_FW` (any `trezor-t1b1-*.bin` from data.trezor.io; 1.6.1 and
//! later carry their bootloader, earlier ones need `WLTEMU_T1_BOOT` naming a
//! bootloader file or an image that carries one).

#![cfg(feature = "trezor")]

use wltemu::wallet::{InputEvent, open, open_with};

/// A `TRZF` image (the shape `src/firmware/trezor.rs` parses) whose code is
/// a Cortex-M vector table, SP at the top of SRAM, reset handler a `b .` at
/// code + 0x100. The code lands at 0x0801_0400.
fn trzf() -> Vec<u8> {
    let mut code = vec![0u8; 0x104];
    code[0..4].copy_from_slice(&0x2002_0000u32.to_le_bytes());
    code[4..8].copy_from_slice(&0x0801_0501u32.to_le_bytes());
    code[0x100..0x102].copy_from_slice(&[0xfe, 0xe7]);
    let mut h = vec![0u8; 1024];
    h[..4].copy_from_slice(b"TRZF");
    h[12..16].copy_from_slice(&(code.len() as u32).to_le_bytes());
    h[16..20].copy_from_slice(&[1, 99, 0, 0]);
    h[24..28].copy_from_slice(b"T1B1");
    h.extend_from_slice(&code);
    h
}

/// A 32 KiB "bootloader": the vector table shape the board recognises, and a
/// `b .` at 0x0800_0200.
fn bootloader() -> Vec<u8> {
    let mut b = vec![0xffu8; 32 * 1024];
    b[0..4].copy_from_slice(&0x2001_fff8u32.to_le_bytes());
    for v in 1..7 {
        b[4 * v..4 * v + 4].copy_from_slice(&0x0800_0201u32.to_le_bytes());
    }
    b[0x200..0x202].copy_from_slice(&[0xfe, 0xe7]);
    b
}

#[test]
fn direct_boot_enters_a_synthetic_firmware() {
    let mut w = open("trezor-t1b1", &trzf()).expect("board builds");
    w.run_for(5_000_000).expect("runs");
    let f = w.frame();
    assert_eq!((f.width, f.height), (128, 64));
    let d = w.diag();
    assert!(d.contains("pc=0x08010500"), "{d}");
    assert!(d.contains("boot=DIRECT"), "{d}");
    for index in 0..2 {
        w.input(InputEvent::Button { index, down: true });
        w.run_for(1_000_000).expect("runs with a button held");
        w.input(InputEvent::Button { index, down: false });
    }
    assert_eq!(w.entropy().len(), 1, "one TRNG: the MCU's");
}

#[test]
fn a_supplied_bootloader_runs_from_reset() {
    let mut w = open_with("trezor-t1b1", &trzf(), Some(&bootloader())).expect("board builds");
    w.run_for(2_000_000).expect("runs");
    let d = w.diag();
    assert!(d.contains("pc=0x08000200"), "{d}");
    assert!(d.contains("boot=stock"), "{d}");
}

#[test]
fn other_models_images_are_refused() {
    let mut img = trzf();
    img[24..28].copy_from_slice(b"T2T1");
    assert!(open("trezor-t1b1", &img).is_err());
}

/// A published image reaches its first screen through its stock bootloader,
/// and the host enumerates it over USB. Runs only when `WLTEMU_T1_FW` names
/// a `trezor-t1b1-*.bin` (and `WLTEMU_T1_BOOT` a bootloader for one that
/// carries none).
#[test]
fn a_stock_image_draws_and_enumerates() {
    let Some(path) = std::env::var_os("WLTEMU_T1_FW") else {
        return;
    };
    let img = std::fs::read(path).unwrap();
    let boot = std::env::var_os("WLTEMU_T1_BOOT").map(|p| std::fs::read(p).unwrap());
    let mut w = open_with("trezor-t1b1", &img, boot.as_deref()).unwrap();
    let mut usb = false;
    for _ in 0..50 {
        w.run_for(100_000_000).unwrap();
        if w.diag().contains("configured") {
            usb = true;
            break;
        }
    }
    let f = w.frame();
    assert!(
        f.rgba.chunks(4).any(|p| p[0] > 128),
        "the screen is still blank: {}",
        w.diag()
    );
    assert!(usb, "USB did not enumerate: {}", w.diag());
}
