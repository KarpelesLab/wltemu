//! The BitBox02 board: it composes, realizes, and starts an application
//! directly or through a bootloader.
//!
//! Vendor firmware is never committed (CLAUDE.md), so the CI test boots a
//! synthetic application. A published `firmware*.signed.bin` can be pointed
//! at with `WLTEMU_BITBOX02_BIN`, and a bootloader with
//! `WLTEMU_BITBOX02_BOOTLOADER` (`bootloader_1.0.1_btconly.bin`).

#![cfg(feature = "bitbox")]

use wltemu::wallet::{InputEvent, open, open_with};

/// An application linked at `0x10000`: stack in SRAM, every vector a `b .`
/// at `0x10040`, behind a 588-byte signing header of filler.
fn signed_image() -> Vec<u8> {
    let mut app = vec![0u8; 0x44];
    app[0..4].copy_from_slice(&0x2001_0000u32.to_le_bytes());
    for v in 1..16 {
        app[v * 4..v * 4 + 4].copy_from_slice(&0x0001_0041u32.to_le_bytes());
    }
    app[0x40..0x42].copy_from_slice(&[0xfe, 0xe7]);
    let mut f = vec![0x5au8; 588];
    f.extend_from_slice(&app);
    f
}

#[test]
fn direct_boot_enters_the_application() {
    let mut w = open("bitbox02", &signed_image()).expect("board builds");
    w.run_for(2_000_000).expect("runs");
    let d = w.diag();
    assert!(d.contains("pc=0x00010040"), "{d}");
    assert!(d.contains("boot=direct"), "{d}");
    let f = w.frame();
    assert_eq!((f.width, f.height), (128, 64));
    // The MCU's TRNG and the secure chip.
    assert_eq!(w.entropy().len(), 2);
}

#[test]
fn a_bootloader_goes_at_zero() {
    // A "bootloader" that is the same loop: its reset vector at 0x40.
    let mut bl = vec![0u8; 0x44];
    bl[0..4].copy_from_slice(&0x2001_0000u32.to_le_bytes());
    for v in 1..16 {
        bl[v * 4..v * 4 + 4].copy_from_slice(&0x0000_0041u32.to_le_bytes());
    }
    bl[0x40..0x42].copy_from_slice(&[0xfe, 0xe7]);
    let mut w = open_with("bitbox02", &signed_image(), Some(&bl)).expect("board builds");
    w.run_for(2_000_000).expect("runs");
    let d = w.diag();
    assert!(d.contains("pc=0x00000040"), "{d}");
    assert!(d.contains("boot=bootloader"), "{d}");
}

#[test]
fn a_published_image_runs() {
    let Some(path) = std::env::var_os("WLTEMU_BITBOX02_BIN") else {
        eprintln!("WLTEMU_BITBOX02_BIN not set: skipped");
        return;
    };
    let bytes = std::fs::read(path).expect("image");
    let bl = std::env::var_os("WLTEMU_BITBOX02_BOOTLOADER")
        .map(|p| std::fs::read(p).expect("bootloader"));
    let mut w = open_with("bitbox02", &bytes, bl.as_deref()).expect("board builds");
    w.run_for(2_000_000_000).expect("runs");
    let d = w.diag();
    assert!(d.contains("bus-faults=0"), "{d}");
    if bl.is_some() {
        return;
    }
    // Direct boot on a factory-installed unit reaches the UI: the first
    // start's orientation screen is lit, and a tap on the lower slider
    // moves it on (9.29: "See the BitBoxApp").
    let lit =
        |w: &dyn wltemu::wallet::Wallet| w.frame().rgba.chunks(4).filter(|p| p[0] > 128).count();
    assert!(lit(&*w) > 100, "the orientation screen: {}", w.diag());
    let before = w.frame().rgba.to_vec();
    w.input(InputEvent::Touch {
        x: 64,
        y: 60,
        down: true,
    });
    w.run_for(300_000_000).unwrap();
    w.input(InputEvent::Touch {
        x: 64,
        y: 60,
        down: false,
    });
    w.run_for(1_500_000_000).unwrap();
    assert_ne!(w.frame().rgba, &before[..], "the tap moved the UI on");
}

/// The front ends' `inspect` (the web UI asks it before opening an image)
/// knows a signed application.
#[test]
fn inspect_reports_an_application() {
    let r = wltemu::json::image_report(&signed_image());
    assert_eq!(r, "{\"format\":\"bitbox02\",\"signed\":true,\"appLen\":68}");
}
