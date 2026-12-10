//! The Trezor Safe 3 rev. B (T3B1) and Safe 5 (T3T1) boards: they compose on
//! rsemu's TrustZone-enabled STM32U585, realize, and the stub enters an image
//! Secure.
//!
//! Vendor firmware is never committed (CLAUDE.md), so the CI tests boot a
//! synthetic image: a `TRZV` vendor header and a `TRZF` firmware header around
//! a vector table and a loop. A published image can be pointed at with
//! `WLTEMU_T3T1_BIN` / `WLTEMU_T3B1_BIN` (`data.trezor.io/firmware/<slug>/`),
//! and a stock bootloader with `WLTEMU_T3T1_BOOTLOADER` /
//! `WLTEMU_T3B1_BOOTLOADER` (`data.trezor.io/bootloader/<slug>/`). Those
//! check only as far as the emulation gets (docs/wallets/trezor.md).

#![cfg(feature = "trezor")]

use wltemu::wallet::trezor::t3::{Boot, SafeU5};
use wltemu::wallet::{InputEvent, Wallet, open, open_with};

/// A minimal image for `tag`: a 0x200-byte vendor header, a 1024-byte
/// firmware header, then `code`.
fn image(tag: &[u8; 4], code: &[u8]) -> Vec<u8> {
    let vlen = 0x200usize;
    let mut f = vec![0u8; vlen + 1024];
    f[..4].copy_from_slice(b"TRZV");
    f[4..8].copy_from_slice(&(vlen as u32).to_le_bytes());
    let h = &mut f[vlen..];
    h[..4].copy_from_slice(b"TRZF");
    h[12..16].copy_from_slice(&(code.len() as u32).to_le_bytes());
    h[16..20].copy_from_slice(&[2, 99, 0, 0]);
    h[24..28].copy_from_slice(tag);
    f.extend_from_slice(code);
    f
}

/// The vector table lands at 0x0C050000 + 0x200 + 0x400 = 0x0C050600 (the
/// flash's Secure alias): SP in Secure SRAM1, the reset handler a `b .` at
/// 0x0C050640, every exception a `bx lr` at 0x0C050642.
fn looping() -> Vec<u8> {
    let mut code = vec![0u8; 0x44];
    code[0..4].copy_from_slice(&0x3001_0000u32.to_le_bytes());
    code[4..8].copy_from_slice(&0x0c05_0641u32.to_le_bytes());
    for v in 2..16 {
        code[v * 4..v * 4 + 4].copy_from_slice(&0x0c05_0643u32.to_le_bytes());
    }
    code[0x40..0x44].copy_from_slice(&[0xfe, 0xe7, 0x70, 0x47]);
    code
}

#[test]
fn the_safe_5_hands_over_to_the_firmware_secure() {
    let mut w = open("trezor-t3t1", &image(b"T3T1", &looping())).expect("board builds");
    w.run_for(2_000_000).expect("runs");
    let d = w.diag();
    assert!(d.contains("pc=0x0c050640"), "{d}");
    assert!(d.contains("vtor=0x0c050600"), "{d}");
    assert!(d.contains("boot=direct"), "{d}");
    let f = w.frame();
    assert_eq!((f.width, f.height), (240, 240));
    w.input(InputEvent::Touch {
        x: 120,
        y: 120,
        down: true,
    });
    w.run_for(1_000_000).expect("runs with a finger down");
    // Two meters: the MCU's RNG and the OPTIGA's.
    assert_eq!(w.entropy().len(), 2);
}

#[test]
fn the_safe_3_hands_over_to_the_firmware_secure() {
    let w = SafeU5::open("trezor-t3b1", &image(b"T3B1", &looping()), None);
    let mut w = w.expect("board builds");
    w.run_for(2_000_000).expect("runs");
    let d = w.diag();
    assert!(d.contains("pc=0x0c050640"), "{d}");
    assert_eq!(w.boot(), &Boot::Direct);
    // The stub (SECBOOTADD0) is past the secret area, in the Secure alias,
    // and the secret area is erased, as the factory leaves it.
    assert_eq!(w.peek32(0x0c00_4004), Some(0x0c00_4009));
    assert_eq!(w.peek32(0x0c00_0030), Some(0xffff_ffff));
    let f = w.frame();
    assert_eq!((f.width, f.height), (128, 64));
    // The boardloader stand-in leaves the OLED's SPI1 set up (what 2.8.10 –
    // 2.10.0 expect): clocked, configured, idle, and PG5/PG8 driven high.
    assert_eq!(w.peek32(0x4602_0ca4).map(|v| v & (1 << 12)), Some(1 << 12));
    assert_eq!(w.peek32(0x5001_3008), Some(0x3007_0007));
    assert_eq!(w.peek32(0x5001_300c), Some(0x2042_0000));
    assert_eq!(w.peek32(0x5001_3000), Some(0));
    assert_eq!(w.peek32(0x5202_1814).map(|v| v & 0x120), Some(0x120));
}

#[test]
fn a_bootloader_for_the_other_model_is_refused() {
    let mut bl = vec![0u8; 0x500];
    bl[..4].copy_from_slice(b"TRZB");
    bl[4..8].copy_from_slice(&0x400u32.to_le_bytes());
    bl[24..28].copy_from_slice(b"T3B1");
    let img = image(b"T3T1", &looping());
    assert!(open_with("trezor-t3t1", &img, Some(&bl)).is_err());
    bl[24..28].copy_from_slice(b"T3T1");
    let mut w = open_with("trezor-t3t1", &img, Some(&bl)).expect("its own is taken");
    w.run_for(1_000_000).expect("runs");
    assert!(w.diag().contains("vtor=0x0c010400"), "{}", w.diag());
}

#[test]
fn an_image_for_another_model_is_refused() {
    assert!(open("trezor-t3t1", &image(b"T3B1", &looping())).is_err());
    assert!(open("trezor-t3b1", &image(b"T2T1", &looping())).is_err());
}

/// What a published release gets to (docs/wallets/trezor.md): it runs, draws
/// on the RNG and puts something on the screen. Runs only
/// when the model's `WLTEMU_<MODEL>_BIN` names one.
fn a_release_runs(id: &str, env: &str, screen: bool) {
    let Some(path) = std::env::var_os(format!("WLTEMU_{env}_BIN")) else {
        return;
    };
    let img = std::fs::read(path).unwrap();
    let bl =
        std::env::var_os(format!("WLTEMU_{env}_BOOTLOADER")).map(|p| std::fs::read(p).unwrap());
    let mut w = open_with(id, &img, bl.as_deref()).unwrap();
    for _ in 0..30 {
        w.run_for(100_000_000).unwrap();
    }
    assert!(
        w.entropy()[0].delivered > 0,
        "the image never drew on the RNG: {}",
        w.diag()
    );
    if screen {
        let f = w.frame();
        assert!(
            f.rgba.chunks(4).any(|p| p[0] > 128 || p[2] > 128),
            "the screen is still blank: {}",
            w.diag()
        );
    }
}

#[test]
fn a_safe_5_release_runs() {
    a_release_runs("trezor-t3t1", "T3T1", true);
}

#[test]
fn a_safe_3_release_runs() {
    a_release_runs("trezor-t3b1", "T3B1", true);
}

/// The bootloader in flash reads back as the file it came from: its `TRZB`
/// header's length (+4) plus its code's (+12), how `bootloader auto` keeps
/// one a release installed (`t3::installed_bootloader`).
#[test]
fn the_bootloader_in_flash_reads_back_whole() {
    let mut bl = vec![0u8; 0x500];
    bl[..4].copy_from_slice(b"TRZB");
    bl[4..8].copy_from_slice(&0x400u32.to_le_bytes());
    bl[12..16].copy_from_slice(&0x100u32.to_le_bytes());
    bl[16..19].copy_from_slice(&[2, 1, 99]);
    bl[24..28].copy_from_slice(b"T3T1");
    for (i, b) in bl[0x400..].iter_mut().enumerate() {
        *b = i as u8;
    }
    let w = SafeU5::open("trezor-t3t1", &image(b"T3T1", &looping()), Some(&bl)).unwrap();
    assert_eq!(w.bootloader_in_flash().as_deref(), Some(&bl[..]));
    let w = SafeU5::open("trezor-t3t1", &image(b"T3T1", &looping()), None).unwrap();
    assert_eq!(w.bootloader_in_flash(), None);
}

/// The bootloader a release carries, inflated: a raw DEFLATE stream in the
/// image whose address the image holds as a literal
/// (`t3::carried_bootloader`). Here one stored block (RFC 1951 §3.2.4).
#[test]
fn the_bootloader_a_release_carries_inflates() {
    let mut bl = vec![0u8; 0x500];
    bl[..4].copy_from_slice(b"TRZB");
    bl[4..8].copy_from_slice(&0x400u32.to_le_bytes());
    bl[12..16].copy_from_slice(&0x100u32.to_le_bytes());
    bl[16..19].copy_from_slice(&[2, 1, 6]);
    bl[24..28].copy_from_slice(b"T3T1");
    let mut img = image(b"T3T1", &looping());
    img.resize(img.len().next_multiple_of(4), 0);
    let at = img.len() + 4;
    img.extend_from_slice(&(0x0c05_0000 + at as u32).to_le_bytes());
    let n = bl.len() as u16;
    img.push(0x01);
    img.extend_from_slice(&n.to_le_bytes());
    img.extend_from_slice(&(!n).to_le_bytes());
    img.extend_from_slice(&bl);
    let got = wltemu::wallet::trezor::t3::carried_bootloader("trezor-t3t1", &img);
    assert_eq!(got.as_deref(), Some(&bl[..]));
    // Another model's, or no literal pointing at it: none.
    assert_eq!(
        wltemu::wallet::trezor::t3::carried_bootloader("trezor-t3b1", &img),
        None
    );
    img[at - 4..at].fill(0);
    assert_eq!(
        wltemu::wallet::trezor::t3::carried_bootloader("trezor-t3t1", &img),
        None
    );
}

/// Safe 5 2.7.2 – 2.8.1 carry bootloader 2.1.6, monotonic version 1 (its
/// header's byte at +29), below the 2 of every later one
/// (`WLTEMU_T3T1_CARRIER`: the 2.7.2 image).
#[test]
fn safe_5_2_7_2_carries_bootloader_2_1_6() {
    let Some(p) = std::env::var_os("WLTEMU_T3T1_CARRIER") else {
        return;
    };
    let img = std::fs::read(p).unwrap();
    let bl = wltemu::wallet::trezor::t3::carried_bootloader("trezor-t3t1", &img).unwrap();
    assert_eq!(&bl[16..19], &[2, 1, 6]);
    assert_eq!(bl[29], 1);
}

/// Safe 3 rev. B 2.8.3 – 2.8.9 carry one and the same bootloader 2.1.8,
/// monotonic version 2 as 2.1.10's (`WLTEMU_T3B1_CARRIER`: one of those
/// images).
#[test]
fn safe_3_rev_b_2_8_3_carries_bootloader_2_1_8() {
    let Some(p) = std::env::var_os("WLTEMU_T3B1_CARRIER") else {
        return;
    };
    let img = std::fs::read(p).unwrap();
    let bl = wltemu::wallet::trezor::t3::carried_bootloader("trezor-t3b1", &img).unwrap();
    assert_eq!(&bl[16..19], &[2, 1, 8]);
    assert_eq!(&bl[24..28], b"T3B1");
    assert_eq!(bl[29], 2);
}

/// A release that installs its own bootloader leaves it to be read back
/// (`WLTEMU_T3T1_INSTALLER`: e.g. 2.8.9, with `WLTEMU_T3T1_BOOTLOADER`
/// 2.1.16, over which it installs 2.1.10). Run it with `--release` until
/// rsemu#242 is fixed: in a build with overflow checks the GPDMA's burst
/// counter panics on 2.8.9's first linear transfer of 256 beats.
#[test]
fn a_safe_5_release_installs_its_bootloader() {
    let (Some(inst), Some(base)) = (
        std::env::var_os("WLTEMU_T3T1_INSTALLER"),
        std::env::var_os("WLTEMU_T3T1_BOOTLOADER"),
    ) else {
        return;
    };
    let inst = std::fs::read(inst).unwrap();
    let base = std::fs::read(base).unwrap();
    let got = wltemu::wallet::trezor::t3::installed_bootloader("trezor-t3t1", &inst, &base, 10_000)
        .unwrap();
    assert!(got.starts_with(b"TRZB") && &got[24..28] == b"T3T1");
    assert_ne!(got, base);
}
