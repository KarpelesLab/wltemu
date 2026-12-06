//! The Trezor Model T board: it composes, realizes, boots through the
//! direct-boot stub, and takes touch input.
//!
//! Vendor firmware is never committed (CLAUDE.md), so the CI test boots a
//! synthetic image: a `TRZV` vendor header and a `TRZF` firmware header around
//! a vector table and a loop. A published image can be pointed at with
//! `WLTEMU_T2T1_BIN` (any release from `data.trezor.io/firmware/t2t1/`), and
//! a stock bootloader to run it through with `WLTEMU_T2T1_BOOTLOADER`
//! (`data.trezor.io/bootloader/t2t1/bootloader-t2t1-<v>.bin`).

#![cfg(feature = "trezor")]

use wltemu::wallet::{InputEvent, open, open_with};

/// A minimal Model T image: vendor header of `vlen` bytes, a 1024-byte
/// firmware header, then `code`.
fn image(code: &[u8]) -> Vec<u8> {
    let vlen = 0x200usize;
    let mut f = vec![0u8; vlen + 1024];
    f[..4].copy_from_slice(b"TRZV");
    f[4..8].copy_from_slice(&(vlen as u32).to_le_bytes());
    let h = &mut f[vlen..];
    h[..4].copy_from_slice(b"TRZF");
    h[12..16].copy_from_slice(&(code.len() as u32).to_le_bytes());
    h[16..20].copy_from_slice(&[2, 99, 0, 0]);
    h[24..28].copy_from_slice(b"T2T1");
    f.extend_from_slice(code);
    f
}

#[test]
fn the_stub_hands_over_to_the_firmware_reset_vector() {
    // The vector table lands at 0x08040000 + 0x200 + 0x400 = 0x08040600:
    // SP at the top of SRAM1, the reset handler a `b .` at 0x08040640, and
    // every exception (SysTick is running at hand-off) a `bx lr` at 0x08040642.
    let mut code = vec![0u8; 0x44];
    code[0..4].copy_from_slice(&0x2001_c000u32.to_le_bytes());
    code[4..8].copy_from_slice(&0x0804_0641u32.to_le_bytes());
    for v in 2..16 {
        code[v * 4..v * 4 + 4].copy_from_slice(&0x0804_0643u32.to_le_bytes());
    }
    code[0x40..0x44].copy_from_slice(&[0xfe, 0xe7, 0x70, 0x47]);
    let mut w = open("trezor-t2t1", &image(&code)).expect("board builds");
    w.run_for(2_000_000).expect("runs");
    let d = w.diag();
    assert!(d.contains("pc=0x08040640"), "{d}");
    assert!(d.contains("vtor=0x08040600"), "{d}");
    let f = w.frame();
    assert_eq!((f.width, f.height), (240, 240));
    w.input(InputEvent::Touch {
        x: 120,
        y: 120,
        down: true,
    });
    w.run_for(1_000_000).expect("runs with a finger down");
    // One meter, the MCU's RNG.
    assert_eq!(w.entropy().len(), 1);
}

#[test]
fn a_bootloader_that_is_not_a_model_t_one_is_refused() {
    let code = vec![0u8; 16];
    assert!(open_with("trezor-t2t1", &image(&code), Some(b"TRZR\0\0\0\0")).is_err());
}

#[test]
fn a_model_one_image_is_refused() {
    let mut f = vec![0u8; 256 + 4];
    f[..4].copy_from_slice(b"TRZR");
    f[4] = 4;
    assert!(open("trezor-t2t1", &f).is_err());
}

/// A published release boots to its first screen. Runs only when
/// `WLTEMU_T2T1_BIN` names one.
#[test]
fn a_release_draws_its_home_screen() {
    let Some(path) = std::env::var_os("WLTEMU_T2T1_BIN") else {
        return;
    };
    let img = std::fs::read(path).unwrap();
    let bl = std::env::var_os("WLTEMU_T2T1_BOOTLOADER").map(|p| std::fs::read(p).unwrap());
    let mut w = open_with("trezor-t2t1", &img, bl.as_deref()).unwrap();
    for _ in 0..if bl.is_some() { 60 } else { 20 } {
        w.run_for(100_000_000).unwrap();
    }
    let f = w.frame();
    assert!(
        f.rgba.chunks(4).any(|p| p[0] > 128),
        "the screen is still blank: {}",
        w.diag()
    );
    assert!(
        w.entropy()[0].delivered > 0,
        "the firmware never drew on the RNG"
    );
}

/// One Trezor wire message as the USB packets carry it: `?##`, the type and
/// the length big-endian, the payload, then `?` and more payload per packet.
fn packet(ty: u16, payload: &[u8]) -> Vec<u8> {
    let mut msg = b"##".to_vec();
    msg.extend_from_slice(&ty.to_be_bytes());
    msg.extend_from_slice(&(payload.len() as u32).to_be_bytes());
    msg.extend_from_slice(payload);
    let mut out = Vec::new();
    for chunk in msg.chunks(63) {
        out.push(b'?');
        out.extend_from_slice(chunk);
        out.resize(out.len().next_multiple_of(64), 0);
    }
    out
}

/// Run until the device sends a message, and return its type.
fn reply(w: &mut dyn wltemu::wallet::Wallet, max_ms: u64) -> Option<u16> {
    let mut got = Vec::new();
    for _ in 0..max_ms / 10 {
        w.run_for(10_000_000).unwrap();
        got.extend_from_slice(&w.usb_take());
        if got.len() >= 64 && got.starts_with(b"?##") {
            return Some(u16::from_be_bytes([got[3], got[4]]));
        }
    }
    None
}

/// The USB host and the touch screen drive a release's UI: `Initialize`
/// gets `Features`, `ResetDevice` puts up its confirmation (a
/// `ButtonRequest`), and a tap on its cancel button (bottom left) answers
/// `Failure`. Runs only when `WLTEMU_T2T1_BIN` and `WLTEMU_T2T1_BOOTLOADER`
/// name a release and its bootloader.
#[test]
fn a_release_is_driven_over_usb_and_touch() {
    let (Some(fw), Some(bl)) = (
        std::env::var_os("WLTEMU_T2T1_BIN"),
        std::env::var_os("WLTEMU_T2T1_BOOTLOADER"),
    ) else {
        return;
    };
    let img = std::fs::read(fw).unwrap();
    let bl = std::fs::read(bl).unwrap();
    let mut w = open_with("trezor-t2t1", &img, Some(&bl)).unwrap();
    w.run_for(7_000_000_000).unwrap();
    w.usb_send(&packet(0, &[])); // Initialize
    assert_eq!(reply(w.as_mut(), 3000), Some(17), "Features: {}", w.diag());
    w.usb_send(&packet(14, &[])); // ResetDevice
    assert_eq!(reply(w.as_mut(), 3000), Some(26), "ButtonRequest");
    w.usb_send(&packet(27, &[])); // ButtonAck
    w.run_for(1_000_000_000).unwrap();
    for down in [true, false] {
        w.input(InputEvent::Touch {
            x: 25,
            y: 212,
            down,
        });
        w.run_for(100_000_000).unwrap();
    }
    assert_eq!(reply(w.as_mut(), 3000), Some(3), "Failure (cancelled)");
}

// ---- the Safe 3 rev. A (T2B1): the Model T's F4 and flash layout, the
// Safe 3's face ----------------------------------------------------------

/// [`image`] retagged for the Safe 3 rev. A.
fn image_t2b1(code: &[u8]) -> Vec<u8> {
    let mut f = image(code);
    f[0x200 + 24..0x200 + 28].copy_from_slice(b"T2B1");
    f
}

/// A vector table at 0x08040600 with its SP in CCM RAM, as the published
/// images have it, a `b .` at 0x08040640, every exception a `bx lr`.
fn looping_f4() -> Vec<u8> {
    let mut code = vec![0u8; 0x44];
    code[0..4].copy_from_slice(&0x1000_2800u32.to_le_bytes());
    code[4..8].copy_from_slice(&0x0804_0641u32.to_le_bytes());
    for v in 2..16 {
        code[v * 4..v * 4 + 4].copy_from_slice(&0x0804_0643u32.to_le_bytes());
    }
    code[0x40..0x44].copy_from_slice(&[0xfe, 0xe7, 0x70, 0x47]);
    code
}

#[test]
fn the_safe_3_rev_a_hands_over_to_the_firmware() {
    let mut w = open("trezor-t2b1", &image_t2b1(&looping_f4())).expect("board builds");
    w.run_for(2_000_000).expect("runs");
    let d = w.diag();
    assert!(d.contains("pc=0x08040640"), "{d}");
    assert!(d.contains("vtor=0x08040600"), "{d}");
    assert!(d.contains("boot=direct"), "{d}");
    let f = w.frame();
    assert_eq!((f.width, f.height), (128, 64));
    w.input(InputEvent::Button {
        index: 1,
        down: true,
    });
    w.run_for(1_000_000).expect("runs with a button down");
    // Two meters: the MCU's RNG and the OPTIGA's.
    assert_eq!(w.entropy().len(), 2);
}

#[test]
fn the_safe_3_rev_a_takes_only_its_own_bootloader() {
    let mut bl = vec![0u8; 0x500];
    bl[..4].copy_from_slice(b"TRZB");
    bl[4..8].copy_from_slice(&0x400u32.to_le_bytes());
    bl[24..28].copy_from_slice(b"T2T1");
    let img = image_t2b1(&looping_f4());
    assert!(open_with("trezor-t2b1", &img, Some(&bl)).is_err());
    bl[24..28].copy_from_slice(b"T2B1");
    let mut w = open_with("trezor-t2b1", &img, Some(&bl)).expect("its own is taken");
    w.run_for(1_000_000).expect("runs");
    assert!(w.diag().contains("vtor=0x08020400"), "{}", w.diag());
    // And a Model T image is not a Safe 3's.
    assert!(open("trezor-t2b1", &image(&looping_f4())).is_err());
}

/// A published Safe 3 rev. A release on its bootloader reaches its lock
/// screen and USB, and answers `Initialize`. Runs only when
/// `WLTEMU_T2B1_BIN` and `WLTEMU_T2B1_BOOTLOADER` name them.
#[test]
fn a_safe_3_rev_a_release_runs() {
    let (Some(fw), Some(bl)) = (
        std::env::var_os("WLTEMU_T2B1_BIN"),
        std::env::var_os("WLTEMU_T2B1_BOOTLOADER"),
    ) else {
        return;
    };
    let img = std::fs::read(fw).unwrap();
    let bl = std::fs::read(bl).unwrap();
    let mut w = open_with("trezor-t2b1", &img, Some(&bl)).unwrap();
    for _ in 0..60 {
        w.run_for(100_000_000).unwrap();
    }
    let f = w.frame();
    assert!(
        f.rgba.chunks(4).any(|p| p[0] > 128),
        "the screen is still blank: {}",
        w.diag()
    );
    assert!(w.usb_ready(), "USB is not configured: {}", w.diag());
    w.usb_send(&packet(0, &[])); // Initialize
    assert_eq!(reply(w.as_mut(), 3000), Some(17), "Features: {}", w.diag());
}
