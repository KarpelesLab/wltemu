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
//! | `WLTEMU_ONEKEY_TOUCH` + `WLTEMU_ONEKEY_TOUCH_BOOT` | `touch.*.signed.bin` + the Touch's `bootloader.*.signed.bin` |
//! | `WLTEMU_ONEKEY_TOUCH_RES` (with the two above) | the Touch's resource package, `res-<version>.zip` (docs/wallets/onekey.md, *Touch: the eMMC*) |

#![cfg(feature = "onekey")]

use wltemu::drive::trezor::{Reassembly, frame};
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

/// A SysTick reload the firmware programs is left as written, for the HCLK/8
/// reference (CLKSOURCE = 0) as for the core clock: since rsemu 0.0.28 the
/// machine applies the reference divider itself (rsemu#163), and the board
/// no longer rescales it.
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
    for (csr, rvr) in [(0x01, 14_999), (0x05, 14_999)] {
        let mut code = vectors(0x2002_0000, 0x0801_0600, 16);
        code.resize(0x200, 0);
        code.extend_from_slice(&program(csr));
        let img = trzf(b"T1B1", &code);
        let mut w = OneKey::open("onekey-classic", &img).expect("board builds");
        w.run_for(3_000_000).expect("runs");
        assert_eq!(w.cpu().with_sys(|s| s.syst_rvr), rvr, "CSR = {csr:#x}");
        // It stays put.
        w.run_for(3_000_000).expect("runs");
        assert_eq!(w.cpu().with_sys(|s| s.syst_rvr), rvr, "CSR = {csr:#x}");
    }
}

/// Without a bootloader, the H7 boards' boardloader stand-in jumps straight
/// to the application; the image's first 1.5 MiB is in the MCU's flash and
/// the rest is not (it goes to the QUADSPI NOR).
#[test]
fn h7_boards_direct_boot_their_application() {
    // `OKTV` vendor header (length 0x600), then `TC2F`/`OKTF`, then code whose
    // full vector table is at +0xC00 (code +0x200), as long as a release.
    for (id, magic) in [("onekey-pro", b"TC2F"), ("onekey-touch", b"OKTF")] {
        let mut code = vec![0u8; 0x200];
        code.extend_from_slice(&vectors(0x2002_0000, 0x0806_0e00, 16));
        code.resize(0x400, 0);
        code.extend_from_slice(&SPIN);
        code.resize(0x20_0000, 0xAB);
        let mut f = vec![0u8; 0x600];
        f[..4].copy_from_slice(b"OKTV");
        f[4..8].copy_from_slice(&0x600u32.to_le_bytes());
        let mut h = vec![0u8; 1024];
        h[..4].copy_from_slice(magic);
        h[12..16].copy_from_slice(&(code.len() as u32).to_le_bytes());
        f.extend_from_slice(&h);
        f.extend_from_slice(&code);
        let mut w = OneKey::open(id, &f).expect("board builds");
        // The stand-in at the boardloader's place, Thumb reset at +9.
        assert_eq!(w.peek32(0x0800_0004), Some(0x0800_0009));
        assert_eq!(w.peek32(0x081D_FFFC), Some(0xABAB_ABAB));
        assert_eq!(w.peek32(0x081E_0000), Some(0xFFFF_FFFF));
        // The stand-in's clock and panel set-up, then the jump (the Pro's
        // board, with its SEs, co-processor and camera, takes ~8 ms).
        w.run_for(12_000_000).expect("runs");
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

/// The Classic 1S application draws its logo, walks its SE handshake on the
/// model and then its co-processor's: the version (the answer reaches its
/// receive ring whole by DMA since rsemu 0.0.29, rsemu#189), the public key
/// it pins in its flash OTP on first boot, the key's lock, a signature over
/// its challenge that it checks against that key, and the hardware version.
/// Then it opens its SE session (`00 84` a challenge, `00 FA 01 00 60` the
/// key agreement, whose confirmation it checks) and talks to the SE's
/// application through the envelope, every answer's MAC checked: it reads
/// and initialises its settings in the SE's storage (`E3`/`E4`, the
/// language at 0x20) and asks whether a PIN is set (`E5 00 00`)
/// (docs/wallets/onekey.md, *Classic 1S: the SE protocol*).
#[test]
fn a_stock_classic1s_application_opens_its_se_session() {
    let Some(path) = std::env::var_os("WLTEMU_ONEKEY_CLASSIC1S") else {
        return;
    };
    let mut w = OneKey::open("onekey-classic1s", &std::fs::read(path).unwrap()).unwrap();
    w.run_for(3_000_000_000).unwrap();
    assert!(lit(&w) > 100, "its logo: {}", w.diag());
    let (mut se, mut ble, mut app) = (Vec::new(), Vec::new(), Vec::new());
    for _ in 0..9 {
        w.run_for(1_000_000_000).unwrap();
        se.extend(w.se_log());
        ble.extend(w.ble_log());
        app.extend(w.ses().iter().flat_map(|s| s.take_trace()));
    }
    assert!(
        se.iter().any(|l| l.starts_with("W 10: 00 05 00 f5 00 06")
            || l.starts_with("W 10: 00 06 00 f5 00 05 01 02")),
        "{se:?}"
    );
    // (3.20.0 and 3.21.0 also ask `0f 01 01`; 3.7.1 does not.)
    for req in ["06 01 01", "0b 00", "0b 01"] {
        assert!(ble.iter().any(|l| l == req), "{req}: {ble:?}");
    }
    assert!(ble.iter().any(|l| l.starts_with("0c ")), "{ble:?}");
    // Past the co-processor: the SE session's challenge, the key agreement.
    assert!(
        se.iter().any(|l| l.starts_with("W 10: 00 07 00 84")),
        "{se:?}"
    );
    assert!(
        se.iter()
            .any(|l| l.starts_with("W 10: 00 65 00 fa 01 00 60")
                || l.starts_with("W 10: 00 65 00 fa 00 00 60")),
        "{se:?}"
    );
    // Through the envelope, each answered `90 00`.
    let seen = |cmd: &[u8]| {
        app.iter()
            .any(|(c, a)| c.starts_with(cmd) && a.starts_with(&[0x90, 0x00]))
    };
    assert!(seen(&[0xE3, 0x00, 0x00]), "{app:02x?}");
    assert!(seen(&[0xE4, 0x00, 0x00, 0x00, 0x20]), "{app:02x?}");
    assert!(seen(&[0xE5, 0x00, 0x00]), "{app:02x?}");
    assert!(w.diag().contains("bus-faults=0"), "{}", w.diag());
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

/// A stock Pro bootloader, on the boardloader stand-in, with the image's
/// tail on the eMMC: it restarts the DSI host, sets up its GT911, mounts the
/// eMMC, reads each of its four SEs' ECDH key (wltemu's `onekey.thd89`,
/// variant `pro`) and pins it in its flash OTP (blocks 16-23), and, with no
/// serial number or certificate yet, draws "Factory Mode" and waits on USB,
/// without a fault (docs/wallets/onekey.md, *Pro bootloader 2.8.4*).
#[test]
fn a_stock_pro_bootloader_pins_its_ses_and_reaches_factory_mode() {
    let (Some(app), Some(boot)) = (
        std::env::var_os("WLTEMU_ONEKEY_PRO"),
        std::env::var_os("WLTEMU_ONEKEY_PRO_BOOT"),
    ) else {
        return;
    };
    let (app, boot) = (std::fs::read(app).unwrap(), std::fs::read(boot).unwrap());
    let mut w = OneKey::open_with_bootloader("onekey-pro", &app, &boot).unwrap();
    // The screen comes up 2 s in.
    w.run_for(3_000_000_000).unwrap();
    assert!(w.diag().contains("bus-faults=0"), "{}", w.diag());
    assert_eq!(w.cpu().with_sys(|s| s.cfsr), 0, "no fault");
    assert_eq!(w.peek32(0x5000_0004), Some(1), "DSI_CR.EN");
    let pc = w.cpu().pc();
    assert!((0x0802_0400..0x0806_0000).contains(&pc), "{pc:#x}");
    // Its screen: white text and the logo on black.
    assert!(lit(&w) > 3_000, "its screen is drawn: {}", lit(&w));
    // The four SEs' keys pinned: OTP blocks 16-23 (32 bytes each from
    // 0x081E0000 + 32 x (block + 1)), X then Y of each.
    for block in 16..24u32 {
        let at = 0x081E_0000 + 32 * (block + 1);
        assert_ne!(w.peek32(at), Some(0xFFFF_FFFF), "OTP block {block}");
    }
    assert!(
        w.diag().contains("usb=1209:4f4a configured"),
        "{}",
        w.diag()
    );
}

/// A stock Touch bootloader, on the boardloader stand-in with its
/// application's tail in the QUADSPI NOR, records its first boot in the
/// flash sector past the image and draws its colour bars (red, green and
/// blue thirds); a tap on its CST3xx moves it to a checkerboard, a factory
/// touch test, whose red squares it waits to be tapped. Then it provisions
/// its ATECC on PD13 (slot 0's lock goes through since rsemu 0.0.29,
/// rsemu#195), runs its factory tests (two of them wait for a tap on
/// *Yes*), and shows "Factory Mode" on USB: the OTG_HS on its ULPI PHY
/// attaches (rsemu#199) and it answers `Initialize` with its factory
/// `Features` and takes a serial number (docs/wallets/onekey.md, *Touch*).
///
/// With the resource package too (`WLTEMU_ONEKEY_TOUCH_RES`), on the eMMC
/// as the factory leaves it, it takes a certificate and reboots into the
/// application, which mounts both FAT volumes, reads its fonts off the
/// first and draws its first screen ("Language", a list of grey rows) with
/// no fault (*Touch: the eMMC*).
#[test]
fn a_stock_touch_bootloader_runs_its_touch_test() {
    let (Some(app), Some(boot)) = (
        std::env::var_os("WLTEMU_ONEKEY_TOUCH"),
        std::env::var_os("WLTEMU_ONEKEY_TOUCH_BOOT"),
    ) else {
        return;
    };
    let (app, boot) = (std::fs::read(app).unwrap(), std::fs::read(boot).unwrap());
    let res = std::env::var_os("WLTEMU_ONEKEY_TOUCH_RES").map(|p| std::fs::read(p).unwrap());
    let mut w = match &res {
        Some(r) => OneKey::open_with_resources("onekey-touch", &app, &boot, r).unwrap(),
        None => OneKey::open_with_bootloader("onekey-touch", &app, &boot).unwrap(),
    };
    assert_eq!(w.peek32(0x081E_01E0), Some(0xFFFF_FFFF));
    w.run_for(1_500_000_000).unwrap();
    assert!(w.diag().contains("bus-faults=0"), "{}", w.diag());
    assert_ne!(w.peek32(0x081E_01E0), Some(0xFFFF_FFFF), "the record");
    let px = |w: &OneKey, x: usize, y: usize| {
        let f = w.frame();
        let i = (y * usize::from(f.width) + x) * 4;
        (f.rgba[i], f.rgba[i + 1], f.rgba[i + 2])
    };
    assert_eq!(px(&w, 240, 100), (0xFF, 0, 0), "red");
    assert_eq!(px(&w, 240, 400), (0, 0xFF, 0), "green");
    assert_eq!(px(&w, 240, 700), (0, 0, 0xFF), "blue");
    let tap = |w: &mut OneKey, x: u16, y: u16| {
        w.input(InputEvent::Touch { x, y, down: true });
        w.run_for(100_000_000).unwrap();
        w.input(InputEvent::Touch { x, y, down: false });
        w.run_for(200_000_000).unwrap();
    };
    tap(&mut w, 240, 400);
    w.run_for(500_000_000).unwrap();
    // 80-pixel squares, red where row + column is even.
    assert_eq!(px(&w, 40, 40), (0xFF, 0, 0), "the checkerboard");
    assert_eq!(px(&w, 120, 40), (0, 0, 0), "the checkerboard");
    for r in 0..10u16 {
        for c in 0..6u16 {
            if (r + c) % 2 == 0 {
                tap(&mut w, 40 + 80 * c, 40 + 80 * r);
            }
        }
    }
    w.run_for(1_000_000_000).unwrap();
    assert_ne!(px(&w, 40, 40), (0xFF, 0, 0), "past the touch test");
    // The ATECC provisioned, "SE test done" and the others, then "BEEP
    // test" and "MOTOR test", each waiting for *Yes*.
    w.run_for(8_000_000_000).unwrap();
    for _ in 0..4 {
        tap(&mut w, 384, 672);
        w.run_for(700_000_000).unwrap();
    }
    w.run_for(2_000_000_000).unwrap();
    assert!(w.diag().contains("configured"), "{}", w.diag());
    // Factory Mode, on the Trezor wire framing.
    let mut rx = Reassembly::default();
    let mut ask = |w: &mut OneKey, id: u16, payload: &[u8]| {
        w.usb_send(&frame(id, payload));
        for _ in 0..2000 {
            w.run_for(1_000_000).unwrap();
            if let Some(m) = rx.feed(&w.usb_take()).pop() {
                return m;
            }
        }
        panic!("no answer to {id}: {}", w.diag());
    };
    let (id, features) = ask(&mut w, 0, &[]);
    assert_eq!(id, 17, "Features");
    let has = |b: &[u8], n: &[u8]| b.windows(n.len()).any(|x| x == n);
    assert!(has(&features, b"onekey.so") && has(&features, b"factory"));
    // Seven characters and a date of manufacture: the application tells
    // the board revision by it (the touch controller on I2C1 from
    // 2022-09-10 on), the bootloader whether to run its burn-in test
    // (from 2023-02-01 on; its JPEG decoding is not modelled yet).
    let mut serial = vec![0x0a, 20];
    serial.extend_from_slice(b"WLTEMU-20221201-0001");
    let (id, ok) = ask(&mut w, 10001, &serial);
    assert_eq!(id, 2, "Success");
    assert!(has(&ok, b"Set applied"));
    // OTP block 12 holds it now.
    assert_eq!(w.peek32(0x081E_01A0), Some(u32::from_le_bytes(*b"WLTE")));
    if res.is_none() {
        return;
    }
    // A stand-in certificate (OneKey's is signed by its CA [?]).
    let mut cert = vec![0x0a, 0xac, 0x02];
    cert.extend((0..300u32).map(|i| i as u8));
    let (id, ok) = ask(&mut w, 10006, &cert);
    assert_eq!(id, 2, "Success");
    assert!(has(&ok, b"Write certificate success"));
    w.usb_send(&frame(30000, &[0x08, 0x00]));
    w.run_for(8_000_000_000).unwrap();
    assert!(w.diag().contains("bus-faults=0"), "{}", w.diag());
    assert!(w.diag().contains("1209:53c1 configured"), "{}", w.diag());
    // The firmware wrote to its eMMC.
    assert!(w.emmc().unwrap().held().1 > 0);
    // "Language": rows of the list in grey, the background black.
    assert_eq!(px(&w, 240, 330), (49, 48, 49), "a row of the list");
    assert_eq!(px(&w, 240, 250), (0, 0, 0), "the background");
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
