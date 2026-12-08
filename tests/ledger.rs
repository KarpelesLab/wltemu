//! The Ledger Nano S board: it builds, both chips run, the MCU releases the
//! SE from reset, and a save state forks identically.
//!
//! wltemu provides no Ledger or ST image, so the CI tests
//! boot synthetic images: an MCU programme of our own that raises the SE's
//! RST, and an SE user flash that is a `b .` where rsemu's stand-in boot
//! enters it. Images the user has can be pointed at: `WLTEMU_NANOS` is a
//! list of files (separated as `PATH` is), concatenated and given as the
//! image: the MCU flash and the SE user flash, and optionally the ST31 boot
//! ROM and system area (docs/wallets/ledger.md).

#![cfg(feature = "ledger")]

use wltemu::wallet::{InputEvent, OpenOptions, open, open_opts};

const MODEL: &str = "ledger-nanos";

/// The MCU's flash: a vector table (SP at the top of the 6 KiB SRAM, reset
/// at 0x0800_0101), and at 0x100 (ARMv6-M, DDI 0419E §A6.7; RM0091 §6.4.6,
/// §8.4.1, §8.4.7 for the registers):
///
/// ```text
///   0x100  ldr r0, =RCC_AHBENR (0x4002_1014) ; 4806
///   0x102  ldr r1, [r0]                       ; 6801
///   0x104  ldr r2, =IOPAEN (1 << 17)          ; 4A06
///   0x106  orrs r1, r2                        ; 4311
///   0x108  str r1, [r0]                       ; 6001
///   0x10a  ldr r0, =GPIOA_MODER (0x4800_0000) ; 4806
///   0x10c  ldr r1, [r0]                       ; 6801
///   0x10e  ldr r2, =MODER10 output (1 << 20)  ; 4A06
///   0x110  orrs r1, r2                        ; 4311
///   0x112  str r1, [r0]                       ; 6001
///   0x114  ldr r0, =GPIOA_BSRR (0x4800_0018)  ; 4805
///   0x116  ldr r1, =BS10 (1 << 10)            ; 4906
///   0x118  str r1, [r0]                       ; 6001
///   0x11a  b .                                ; E7FE
///   0x11c  literals
/// ```
fn mcu() -> Vec<u8> {
    const CODE: [u16; 14] = [
        0x4806, 0x6801, 0x4a06, 0x4311, 0x6001, 0x4806, 0x6801, 0x4a06, 0x4311, 0x6001, 0x4805,
        0x4906, 0x6001, 0xe7fe,
    ];
    const LITERALS: [u32; 6] = [
        0x4002_1014,
        0x0002_0000,
        0x4800_0000,
        0x0010_0000,
        0x4800_0018,
        0x0000_0400,
    ];
    let mut b = vec![0xffu8; 32 * 1024];
    b[0..4].copy_from_slice(&0x2000_1800u32.to_le_bytes());
    b[4..8].copy_from_slice(&0x0800_0101u32.to_le_bytes());
    for (i, h) in CODE.iter().enumerate() {
        b[0x100 + 2 * i..0x102 + 2 * i].copy_from_slice(&h.to_le_bytes());
    }
    for (i, w) in LITERALS.iter().enumerate() {
        b[0x11c + 4 * i..0x120 + 4 * i].copy_from_slice(&w.to_le_bytes());
    }
    b
}

/// The SE's user flash: erased, and a `b .` at 0x0010_0100, where the
/// stand-in boot enters user code.
fn se_flash() -> Vec<u8> {
    let mut b = vec![0xffu8; 320 * 1024];
    b[0x100..0x102].copy_from_slice(&[0xfe, 0xe7]);
    b
}

fn image() -> Vec<u8> {
    [se_flash(), mcu()].concat()
}

#[test]
fn both_chips_run_on_the_stand_ins() {
    let mut w = open(MODEL, &image()).expect("board builds");
    w.run_for(20_000_000).expect("runs");
    let f = w.frame();
    assert_eq!((f.width, f.height), (128, 32));
    let d = w.diag();
    assert!(d.contains("mcu pc=0x0800011a"), "{d}");
    // RST went high, the stand-in boot ran and entered the user flash.
    assert!(d.contains("se pc=0x00100100"), "{d}");
    assert!(d.contains("ST31 ROM: stand-in"), "{d}");
    assert!(d.contains("system area: stand-in"), "{d}");
    w.input(InputEvent::Button {
        index: 1,
        down: true,
    });
    w.run_for(1_000_000).expect("runs with a button held");
    assert_eq!(w.entropy().len(), 1, "one TRNG: the SE's");
}

#[test]
fn the_parts_may_come_as_image_and_boot_code() {
    let w = open_opts(
        MODEL,
        &se_flash(),
        OpenOptions {
            boot: Some(&mcu()),
            seed: Some(7),
            resources: None,
            ..Default::default()
        },
    );
    assert!(w.is_ok(), "{:?}", w.err());
    let e = open(MODEL, &se_flash()).expect_err("no MCU flash");
    assert!(e.to_string().contains("MCU"), "{e}");
}

#[test]
fn a_save_state_forks_identically() {
    let mut a = open(MODEL, &image()).unwrap();
    a.run_for(5_000_000).unwrap();
    let state = a.save_state().unwrap();
    let mut b = open(MODEL, &image()).unwrap();
    b.load_state(&state).unwrap();
    a.run_for(5_000_000).unwrap();
    b.run_for(5_000_000).unwrap();
    assert_eq!(a.save_state().unwrap(), b.save_state().unwrap());
    // Another image's state is refused.
    let mut other = se_flash();
    other[0x200] = 0;
    let mut c = open(MODEL, &[other, mcu()].concat()).unwrap();
    assert!(c.load_state(&state).is_err());
}

/// The user's images (`WLTEMU_NANOS`): the firmware draws its first screen,
/// and both buttons together move it on.
#[test]
fn user_images_reach_the_first_screen() {
    let Some(list) = std::env::var_os("WLTEMU_NANOS") else {
        eprintln!("skipped: set WLTEMU_NANOS to the images to load");
        return;
    };
    let mut bytes = Vec::new();
    for path in std::env::split_paths(&list) {
        bytes.extend(std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display())));
    }
    let mut w = open(MODEL, &bytes).expect("board builds");
    w.run_for(2_000_000_000).expect("runs 2 s");
    let f = w.frame();
    let bg = &f.rgba[..4];
    let lit = f.rgba.chunks(4).filter(|p| p != &bg).count();
    assert!(
        lit > 50,
        "the panel shows something ({lit} pixels lit): {}",
        w.diag()
    );
    let before = f.rgba.to_vec();
    for down in [true, false] {
        for index in [0, 1] {
            w.input(InputEvent::Button { index, down });
        }
        w.run_for(300_000_000).expect("runs");
    }
    w.run_for(700_000_000).expect("runs");
    assert_ne!(
        w.frame().rgba,
        &before[..],
        "both buttons change the screen: {}",
        w.diag()
    );
}

/// The user's images (`WLTEMU_NANOS`): the right button held through boot
/// starts recovery mode, which comes up on USB (the first screen does not).
/// Needs rsemu's SETUP fix (rsemu 070e1e25, after 0.0.29): before it, the
/// device's SET_ADDRESS stalls.
#[test]
fn right_held_through_boot_comes_up_on_usb() {
    let Some(list) = std::env::var_os("WLTEMU_NANOS") else {
        eprintln!("skipped: set WLTEMU_NANOS to the images to load");
        return;
    };
    let mut bytes = Vec::new();
    for path in std::env::split_paths(&list) {
        bytes.extend(std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display())));
    }
    let mut w = open(MODEL, &bytes).expect("board builds");
    w.input(InputEvent::Button {
        index: 1,
        down: true,
    });
    w.run_for(4_000_000_000).expect("runs with right held");
    assert!(
        !w.usb_ready(),
        "not on USB while the button is held: {}",
        w.diag()
    );
    w.input(InputEvent::Button {
        index: 1,
        down: false,
    });
    w.run_for(2_000_000_000).expect("runs");
    assert!(w.usb_ready(), "{}", w.diag());
    assert!(w.diag().contains("2c97:0001"), "{}", w.diag());
}
