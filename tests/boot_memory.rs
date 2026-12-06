//! The flash keeps its bootloader across images: `wallet::BootMemory`, the
//! rule the browser build and `wltemu serve` open every image through.

#![cfg(feature = "coldcard")]

use wltemu::wallet::{BootMemory, BootUsed, carries_bootloader};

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

fn bootloader() -> Vec<u8> {
    let mut bl = vec![0xFFu8; 0x104];
    bl[0..4].copy_from_slice(&0x2001_8000u32.to_le_bytes());
    bl[4..8].copy_from_slice(&0x0800_0101u32.to_le_bytes());
    bl[0x100..0x102].copy_from_slice(&[0xfe, 0xe7]);
    bl
}

#[test]
fn an_image_without_a_bootloader_runs_on_the_one_in_flash() {
    let bl = bootloader();
    let release = dfuse(&[(0x0800_8000, &[0x55u8; 64]), (0x0800_0000, &bl)]);
    let app = dfuse(&[(0x0800_8000, &[0u8; 16])]);
    assert!(carries_bootloader("coldcard-mk3", &release));
    assert!(!carries_bootloader("coldcard-mk3", &app));

    let mut flash = BootMemory::default();
    // A fresh device: the application alone gets nowhere.
    let (mut w, used) = flash.open("coldcard-mk3", &app, None).unwrap();
    assert_eq!(used, BootUsed::Image);
    w.run_for(5_000_000).unwrap();
    assert!(!w.diag().contains("pc=0x08000100"), "{}", w.diag());

    // A release brings its bootloader; the application then runs on it.
    let (_, used) = flash.open("coldcard-mk3", &release, None).unwrap();
    assert_eq!(used, BootUsed::Image);
    let (mut w, used) = flash.open("coldcard-mk3", &app, None).unwrap();
    assert_eq!(used, BootUsed::Kept);
    w.run_for(5_000_000).unwrap();
    assert!(w.diag().contains("pc=0x08000100"), "{}", w.diag());

    // Direct boot on request; and another model does not inherit it.
    let (_, used) = flash.open("coldcard-mk3", &app, Some(&[])).unwrap();
    assert_eq!(used, BootUsed::Direct);
    let (_, used) = flash.open("coldcard-mk3", &app, None).unwrap();
    assert_eq!(used, BootUsed::Kept);
    flash.clear();
    let (_, used) = flash.open("coldcard-mk3", &app, None).unwrap();
    assert_eq!(used, BootUsed::Image);
}
