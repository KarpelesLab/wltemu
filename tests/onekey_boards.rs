//! The OneKey boards: they compose, realize and run.
//!
//! Vendor firmware is never committed (CLAUDE.md), so the CI tests boot
//! synthetic images shaped like the releases (docs/wallets/onekey.md). Real
//! releases can be pointed at with environment variables:
//!
//! | variable | file |
//! |---|---|
//! | `WLTEMU_ONEKEY_CLASSIC1S` | `classic1s.*.signed.bin` (it carries its bootloader) |
//! | `WLTEMU_ONEKEY_CLASSIC` + `WLTEMU_ONEKEY_CLASSIC_BOOT` | `classic.*.signed.bin` + `classic-boot.*.signed.bin` |
//! | `WLTEMU_ONEKEY_PRO` + `WLTEMU_ONEKEY_PRO_BOOT` | `pro.*.signed.bin` + `pro.bootloader.*.signed.bin` |

#![cfg(feature = "onekey")]

use wltemu::wallet::onekey::OneKey;
use wltemu::wallet::{InputEvent, Wallet, open, open_with};

/// A Thumb `b .` (branch to itself).
const SPIN: [u8; 2] = [0xfe, 0xe7];

/// A vector table: initial SP, then `n` handlers all pointing at `handler`.
fn vectors(sp: u32, handler: u32, n: usize) -> Vec<u8> {
    let mut v = sp.to_le_bytes().to_vec();
    for _ in 0..n {
        v.extend_from_slice(&(handler | 1).to_le_bytes());
    }
    v
}

/// A `TRZF` release file: 1 KiB header (code length at +12, model tag at
/// +24), then `code`.
fn trzf(tag: &[u8; 4], code: &[u8]) -> Vec<u8> {
    let mut f = vec![0u8; 1024];
    f[..4].copy_from_slice(b"TRZF");
    f[12..16].copy_from_slice(&(code.len() as u32).to_le_bytes());
    f[24..28].copy_from_slice(tag);
    f.extend_from_slice(code);
    f
}

#[test]
fn classic1s_runs_the_bootloader_its_image_carries() {
    // The application: its vector table at 0x08010400, a spin at +0x200.
    let mut code = vectors(0x2003_0000, 0x0801_0600, 16);
    code.resize(0x200, 0);
    code.extend_from_slice(&SPIN);
    code.resize(0x400, 0);
    // The bootloader it carries for 0x08000000: a spin at 0x08000100.
    let mut boot = vectors(0x2002_fff8, 0x0800_0100, 16);
    boot.resize(0x100, 0);
    boot.extend_from_slice(&SPIN);
    boot.resize(0x1_0000, 0);
    code.extend_from_slice(&boot);
    let img = trzf(b"C2B2", &code);

    let mut w = open("onekey-classic1s", &img).expect("board builds");
    w.run_for(2_000_000).expect("runs");
    let f = w.frame();
    assert_eq!((f.width, f.height), (128, 64));
    assert!(w.diag().contains("pc=0x08000100"), "{}", w.diag());
    w.input(InputEvent::Button {
        index: 0,
        down: true,
    });
    w.run_for(1_000_000).expect("runs with a button held");
}

#[test]
fn a_classic1s_image_is_not_a_classic_one() {
    let img = trzf(b"C2B2", &[0u8; 64]);
    assert!(open("onekey-classic", &img).is_err());
    let img = trzf(b"T1B1", &[0u8; 64]);
    assert!(open("onekey-classic1s", &img).is_err());
}

#[test]
fn classic_direct_boots_its_application() {
    let mut code = vectors(0x2002_0000, 0x0801_0600, 16);
    code.resize(0x200, 0);
    code.extend_from_slice(&SPIN);
    let img = trzf(b"T1B1", &code);
    let mut w = OneKey::open("onekey-classic", &img).expect("board builds");
    w.run_for(2_000_000).expect("runs");
    assert!(w.diag().contains("pc=0x08010600"), "{}", w.diag());
    // The declared stand-in for the bootloader: the RNG is on.
    assert_eq!(w.peek32(0x4002_3834).map(|v| v & (1 << 6)), Some(1 << 6));
}

/// The rsemu#163 stop-gap: a SysTick reload programmed for the HCLK/8
/// reference (CLKSOURCE = 0) is scaled to the core clock it counts here; one
/// programmed for the core clock is left alone.
#[test]
fn a_systick_on_the_reference_clock_counts_milliseconds() {
    // ldr r0, =0xE000E010; ldr r1, =14999; str r1, [r0, #4] (RVR);
    // movs r1, #CSR; str r1, [r0] (CSR); b .
    let program = |csr: u8| {
        let mut p = vec![
            0x02, 0x48, 0x03, 0x49, 0x41, 0x60, csr, 0x21, 0x01, 0x60, 0xfe, 0xe7,
        ];
        p.extend_from_slice(&0xE000_E010u32.to_le_bytes());
        p.extend_from_slice(&14_999u32.to_le_bytes());
        p
    };
    for (csr, rvr) in [(0x01, 119_999), (0x05, 14_999)] {
        let mut code = vectors(0x2002_0000, 0x0801_0600, 16);
        code.resize(0x200, 0);
        code.extend_from_slice(&program(csr));
        let img = trzf(b"T1B1", &code);
        let mut w = OneKey::open("onekey-classic", &img).expect("board builds");
        w.run_for(3_000_000).expect("runs");
        assert_eq!(w.cpu().with_sys(|s| s.syst_rvr), rvr, "CSR = {csr:#x}");
        // It stays put: scaled once, not again.
        w.run_for(3_000_000).expect("runs");
        assert_eq!(w.cpu().with_sys(|s| s.syst_rvr), rvr, "CSR = {csr:#x}");
    }
}

#[test]
fn h7_boards_direct_boot_their_application() {
    // `OKTV` vendor header (length 0x600), then `TC2F`/`OKTF`, then code whose
    // full vector table is at +0xC00 (code +0x200).
    for (id, magic) in [("onekey-pro", b"TC2F"), ("onekey-touch", b"OKTF")] {
        let mut code = vec![0u8; 0x200];
        code.extend_from_slice(&vectors(0x2002_0000, 0x0806_0e00, 16));
        code.resize(0x400, 0);
        code.extend_from_slice(&SPIN);
        let mut f = vec![0u8; 0x600];
        f[..4].copy_from_slice(b"OKTV");
        f[4..8].copy_from_slice(&0x600u32.to_le_bytes());
        let mut h = vec![0u8; 1024];
        h[..4].copy_from_slice(magic);
        h[12..16].copy_from_slice(&(code.len() as u32).to_le_bytes());
        f.extend_from_slice(&h);
        f.extend_from_slice(&code);
        let mut w = open(id, &f).expect("board builds");
        w.run_for(2_000_000).expect("runs");
        assert!(w.diag().contains("pc=0x08060e00"), "{id}: {}", w.diag());
        assert_eq!((w.frame().width, w.frame().height), (480, 800));
    }
}

fn lit(w: &dyn Wallet) -> usize {
    w.frame().rgba.chunks(4).filter(|p| p[0] > 128).count()
}

/// The stock Classic bootloader (from the `classic-boot` updater) draws its
/// first screen.
#[test]
fn a_stock_classic_bootloader_draws_its_first_screen() {
    let (Some(app), Some(boot)) = (
        std::env::var_os("WLTEMU_ONEKEY_CLASSIC"),
        std::env::var_os("WLTEMU_ONEKEY_CLASSIC_BOOT"),
    ) else {
        return;
    };
    let (app, boot) = (std::fs::read(app).unwrap(), std::fs::read(boot).unwrap());
    let mut w = OneKey::open_with_bootloader("onekey-classic", &app, &boot).unwrap();
    w.run_for(1_500_000_000).unwrap();
    assert!(lit(&w) > 200, "the screen is still blank: {}", w.diag());
}

/// The stock Classic chain hands over to the application, which asks its SE
/// (the `onekey.thd89` model) for its version first.
#[test]
fn a_stock_classic_application_talks_to_its_se() {
    let (Some(app), Some(boot)) = (
        std::env::var_os("WLTEMU_ONEKEY_CLASSIC"),
        std::env::var_os("WLTEMU_ONEKEY_CLASSIC_BOOT"),
    ) else {
        return;
    };
    let (app, boot) = (std::fs::read(app).unwrap(), std::fs::read(boot).unwrap());
    // The Wallet path takes the updater too (a scenario's `bootloader`).
    assert!(open_with("onekey-classic", &app, Some(&boot)).is_ok());
    let mut w = OneKey::open_with_bootloader("onekey-classic", &app, &boot).unwrap();
    w.run_for(8_000_000_000).unwrap();
    let log = w.se_log();
    assert!(
        log.iter().any(|l| l.starts_with("W 10: 00 05 00 f7")),
        "{log:?} {}",
        w.diag()
    );
}

/// The stock Classic application takes its keys: `ok` (PC2) walks the
/// onboarding to the "Create New Wallet / Import Wallet" menu, `down` (PC5)
/// moves its selection (which needs the SysTick stop-gap: the firmware's
/// long-press timer swallowed the press when its millisecond ran fast).
#[test]
fn a_stock_classic_takes_its_keys() {
    let (Some(app), Some(boot)) = (
        std::env::var_os("WLTEMU_ONEKEY_CLASSIC"),
        std::env::var_os("WLTEMU_ONEKEY_CLASSIC_BOOT"),
    ) else {
        return;
    };
    let (app, boot) = (std::fs::read(app).unwrap(), std::fs::read(boot).unwrap());
    let mut w = OneKey::open_with_bootloader("onekey-classic", &app, &boot).unwrap();
    w.run_for(12_000_000_000).unwrap();
    let press = |w: &mut OneKey, key: &str| {
        w.press_line(key, true);
        w.run_for(150_000_000).unwrap();
        w.press_line(key, false);
        w.run_for(700_000_000).unwrap();
    };
    for _ in 0..3 {
        press(&mut w, "ok");
    }
    let menu = w.frame().rgba.to_vec();
    press(&mut w, "down");
    assert_ne!(w.frame().rgba, &menu[..], "down did not move the selection");
    press(&mut w, "up");
    assert_eq!(w.frame().rgba, &menu[..], "up did not move it back");
}

/// The Classic 1S application walks its SE handshake on the model and then
/// asks the co-processor for its version (whose answer is open).
#[test]
fn a_stock_classic1s_application_reaches_its_coprocessor() {
    let Some(path) = std::env::var_os("WLTEMU_ONEKEY_CLASSIC1S") else {
        return;
    };
    let mut w = OneKey::open("onekey-classic1s", &std::fs::read(path).unwrap()).unwrap();
    w.run_for(8_000_000_000).unwrap();
    let se = w.se_log();
    assert!(
        se.iter().any(|l| l.starts_with("W 10: 00 05 00 f5 00 06")),
        "{se:?}"
    );
    assert!(w.ble_log().iter().any(|l| l == "06 01 01"), "{}", w.diag());
}

/// A stock Classic 1S release runs the bootloader it carries.
#[test]
fn a_stock_classic1s_bootloader_runs() {
    let Some(path) = std::env::var_os("WLTEMU_ONEKEY_CLASSIC1S") else {
        return;
    };
    let mut w = OneKey::open("onekey-classic1s", &std::fs::read(path).unwrap()).unwrap();
    w.run_for(1_000_000_000).unwrap();
    // It reaches the secure element (I2C1, 7-bit address 0x10).
    assert!(
        w.se_log().iter().any(|l| l.starts_with("W 10")),
        "{}",
        w.diag()
    );
}

/// A stock Pro bootloader runs through its first touch of the display
/// pipeline (DMA2D at 0x52001000, rsemu 0.0.25) without a bus fault. It draws
/// nothing yet (docs/wallets/onekey.md).
#[test]
fn a_stock_pro_bootloader_runs() {
    let (Some(app), Some(boot)) = (
        std::env::var_os("WLTEMU_ONEKEY_PRO"),
        std::env::var_os("WLTEMU_ONEKEY_PRO_BOOT"),
    ) else {
        return;
    };
    let (app, boot) = (std::fs::read(app).unwrap(), std::fs::read(boot).unwrap());
    let mut w = OneKey::open_with_bootloader("onekey-pro", &app, &boot).unwrap();
    w.run_for(300_000_000).unwrap();
    assert!(w.diag().contains("bus-faults=0"), "{}", w.diag());
}

/// A board's state (the SE and co-processor models included) survives a
/// save and a load into a fresh board built from the same image.
#[test]
fn a_classic1s_board_saves_and_restores() {
    let mut code = vectors(0x2003_0000, 0x0801_0600, 16);
    code.resize(0x200, 0);
    code.extend_from_slice(&SPIN);
    code.resize(0x400, 0);
    let mut boot = vectors(0x2002_fff8, 0x0800_0100, 16);
    boot.resize(0x100, 0);
    boot.extend_from_slice(&SPIN);
    boot.resize(0x1_0000, 0);
    code.extend_from_slice(&boot);
    let img = trzf(b"C2B2", &code);

    let mut a = OneKey::open("onekey-classic1s", &img).unwrap();
    a.run_for(1_000_000).unwrap();
    let state = a.save_state().unwrap();
    let mut b = OneKey::open("onekey-classic1s", &img).unwrap();
    b.load_state(&state).unwrap();
    assert_eq!(a.diag(), b.diag());
    assert_eq!(b.save_state().unwrap(), state);
}
