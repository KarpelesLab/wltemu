//! The KeepKey board: it composes, realizes and runs.
//!
//! Vendor firmware is never committed (CLAUDE.md), so the CI tests boot
//! synthetic images: a `KPKY` image whose code is a vector table and a loop,
//! behind a synthetic 256 KiB bootloader that loops too. Published images
//! can be pointed at: `WLTEMU_KK_FW` (a `firmware.keepkey.bin` of
//! `keepkey/keepkey-firmware`) and `WLTEMU_KK_BOOT` (the boot code: the
//! bootstrap, bootloader and variant files concatenated, or the `.boot` file
//! `wltemu fw fetch keepkey-k1-14 <version> --bootloader` saves).

#![cfg(feature = "keepkey")]

use wltemu::wallet::{InputEvent, open, open_with};

const MODEL: &str = "keepkey-k1-14";

/// A `KPKY` image whose code is a vector table, SP at the top of SRAM,
/// reset handler a `b .` at code + 0x100 (0x0806_0200).
fn kpky() -> Vec<u8> {
    let mut code = vec![0u8; 0x104];
    code[0..4].copy_from_slice(&0x2002_0000u32.to_le_bytes());
    code[4..8].copy_from_slice(&0x0806_0201u32.to_le_bytes());
    code[0x100..0x102].copy_from_slice(&[0xfe, 0xe7]);
    let mut h = vec![0u8; 256];
    h[..4].copy_from_slice(b"KPKY");
    h[4..8].copy_from_slice(&(code.len() as u32).to_le_bytes());
    h[8..12].copy_from_slice(&[1, 2, 3, 1]);
    h.extend_from_slice(&code);
    h
}

/// A 256 KiB "bootloader": the vector table shape the board recognises, a
/// `b .` at 0x0802_0200, and a version string.
fn bootloader() -> Vec<u8> {
    let mut b = vec![0xffu8; 256 * 1024];
    b[0..4].copy_from_slice(&0x2001_fee8u32.to_le_bytes());
    for v in 1..7 {
        b[4 * v..4 * v + 4].copy_from_slice(&0x0802_0201u32.to_le_bytes());
    }
    b[0x200..0x202].copy_from_slice(&[0xfe, 0xe7]);
    b[0x300..0x30d].copy_from_slice(b"VERSION9.8.7\0");
    b
}

#[test]
fn the_stand_in_bootstrap_enters_a_supplied_bootloader() {
    let mut w = open_with(MODEL, &kpky(), Some(&bootloader())).expect("board builds");
    w.run_for(5_000_000).expect("runs");
    let f = w.frame();
    assert_eq!((f.width, f.height), (256, 64));
    let d = w.diag();
    assert!(d.contains("pc=0x08020200"), "{d}");
    assert!(d.contains("bootloader 9.8.7"), "{d}");
    assert!(d.contains("STAND-IN"), "{d}");
    w.input(InputEvent::Button {
        index: 0,
        down: true,
    });
    w.run_for(1_000_000).expect("runs with the button held");
    assert_eq!(w.entropy().len(), 1, "one TRNG: the MCU's");
}

#[test]
fn no_bootloader_is_refused() {
    assert!(open(MODEL, &kpky()).is_err());
}

#[test]
fn other_images_are_refused() {
    let mut trzr = vec![0u8; 256 + 4];
    trzr[..4].copy_from_slice(b"TRZR");
    trzr[4] = 4;
    assert!(open_with(MODEL, &trzr, Some(&bootloader())).is_err());
}

/// A published image boots through the stock bootstrap and bootloader,
/// draws, enumerates and answers `Initialize` with its `Features`. Runs only
/// when `WLTEMU_KK_FW` and `WLTEMU_KK_BOOT` name the files.
#[test]
fn a_stock_image_draws_enumerates_and_answers() {
    let (Some(fw), Some(boot)) = (
        std::env::var_os("WLTEMU_KK_FW"),
        std::env::var_os("WLTEMU_KK_BOOT"),
    ) else {
        return;
    };
    let img = std::fs::read(fw).unwrap();
    let boot = std::fs::read(boot).unwrap();
    let mut w = open_with(MODEL, &img, Some(&boot)).unwrap();
    let mut usb = false;
    for _ in 0..100 {
        w.run_for(100_000_000).unwrap();
        if w.usb_ready() {
            usb = true;
            break;
        }
    }
    assert!(usb, "USB did not enumerate: {}", w.diag());
    // Initialize, framed as `?##`, id 0, length 0.
    let mut init = vec![0u8; 64];
    init[..3].copy_from_slice(b"?##");
    w.usb_send(&init);
    let mut got = Vec::new();
    for _ in 0..50 {
        w.run_for(100_000_000).unwrap();
        got.extend_from_slice(&w.usb_take());
        if got.len() >= 64 {
            break;
        }
    }
    assert!(got.starts_with(b"?##\x00\x11"), "no Features: {got:02x?}");
    assert!(
        got.windows(11).any(|x| x == b"keepkey.com"),
        "vendor missing"
    );
    let f = w.frame();
    assert!(f.rgba.chunks(4).any(|p| p[0] > 128), "the screen is blank");
}
