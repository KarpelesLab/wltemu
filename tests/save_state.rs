//! Save states (`wallet::state`, docs/automation.md "Save states"): a wallet
//! saved, loaded into another wallet of the same image, and run on, is the
//! wallet that ran straight through — same screen, same diagnostics line,
//! same rsemu state — and a state is refused where it does not belong.
//!
//! The CI boards are synthetic (vendor firmware is never committed); a
//! published Trezor Model One image is used when `WLTEMU_T1_FW` names one
//! (e.g. `~/.cache/wltemu/fw/files/trezor/trezor-t1b1-1.14.3.bin`).

// The boards these tests build depend on the features enabled; with only
// some of them, part of what is imported here goes unused.
#![allow(unused_imports, dead_code)]

use wltemu::drive::{Driver, frame_hash};
use wltemu::wallet::{InputEvent, Wallet, open, open_opts};

/// Run `a` for `before` ns, save; load the state into `b` (a fresh wallet of
/// the same image) and into `a` again after it ran on; then run all for
/// `after` ns and compare screens and diagnostics with a straight run.
fn forks_identically(
    mk: &dyn Fn() -> Box<dyn Wallet>,
    before: u64,
    after: u64,
    inputs: bool,
) -> String {
    let mut straight = mk();
    let mut a = mk();
    let press = |w: &mut Box<dyn Wallet>| {
        if inputs {
            w.input(InputEvent::Button {
                index: 0,
                down: true,
            });
        }
    };
    press(&mut straight);
    press(&mut a);
    straight.run_for(before).unwrap();
    a.run_for(before).unwrap();
    let state = a.save_state().expect("saves");
    // Saving does not disturb the wallet.
    assert_eq!(
        a.save_state().unwrap(),
        state,
        "a second save is the same bytes"
    );

    // A fresh wallet, loaded.
    let mut b = mk();
    b.run_for(3_000_000).unwrap();
    b.load_state(&state).expect("loads");
    assert_eq!(
        frame_hash(&b.frame()),
        frame_hash(&a.frame()),
        "the screen comes back"
    );

    // The same wallet, rewound after running on.
    a.run_for(after / 2).unwrap();
    a.load_state(&state).expect("loads into itself");

    for w in [&mut straight, &mut a, &mut b] {
        if inputs {
            w.input(InputEvent::Button {
                index: 0,
                down: false,
            });
        }
        w.run_for(after).unwrap();
    }
    let (h, d) = (frame_hash(&straight.frame()), straight.diag());
    for (name, w) in [("a fresh wallet", &b), ("the wallet rewound", &a)] {
        assert_eq!(frame_hash(&w.frame()), h, "{name}: screen");
        assert_eq!(w.diag(), d, "{name}: diag");
    }
    assert_eq!(
        b.save_state().unwrap(),
        straight.save_state().unwrap(),
        "the whole state"
    );
    d
}

/// Save a wallet at every millisecond its USB host spends enumerating the
/// device (control transfers in flight, rsemu's `ControlTransfer::save`);
/// load the states of the first 12 of those instants and of every 25th
/// after into a fresh wallet each and run it to `after` ns past the
/// enumeration: each must be the wallet that ran straight through, its
/// whole state included. Returns how many instants were forked.
fn forks_during_enumeration(mk: &dyn Fn() -> Box<dyn Wallet>, limit: u64, after: u64) -> usize {
    const MS: u64 = 1_000_000;
    let mut straight = mk();
    let mut states = Vec::new();
    let (mut t, mut seen) = (0, 0u32);
    loop {
        straight.run_for(MS).unwrap();
        t += MS;
        let d = straight.diag();
        if d.contains("configured") {
            break;
        }
        assert!(t < limit, "never configured: {d}");
        if !d.contains("usb=detached") {
            let s = straight.save_state().expect("a save mid-enumeration");
            assert_eq!(
                straight.save_state().unwrap(),
                s,
                "a second save is the same bytes"
            );
            seen += 1;
            if seen <= 12 || seen % 25 == 0 {
                states.push((t, s));
            }
        }
    }
    assert!(!states.is_empty(), "never saw the enumeration");
    let end = t + after;
    straight.run_for(after).unwrap();
    let (h, d, whole) = (
        frame_hash(&straight.frame()),
        straight.diag(),
        straight.save_state().unwrap(),
    );
    assert!(d.contains("configured"), "{d}");
    for (at, s) in &states {
        let mut w = mk();
        w.load_state(s).expect("loads");
        w.run_for(end - at).unwrap();
        assert_eq!(w.diag(), d, "saved at {at} ns: diag");
        assert_eq!(frame_hash(&w.frame()), h, "saved at {at} ns: screen");
        assert!(
            w.save_state().unwrap() == whole,
            "saved at {at} ns: the whole state"
        );
    }
    states.len()
}

#[cfg(feature = "trezor")]
mod trezor {
    use super::*;

    /// tests/trezor_t1b1.rs's synthetic `TRZF` image (direct boot).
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

    #[test]
    fn a_synthetic_model_one_forks_identically() {
        let img = trzf();
        forks_identically(
            &|| open("trezor-t1b1", &img).unwrap(),
            20_000_000,
            20_000_000,
            true,
        );
    }

    #[test]
    fn a_state_is_refused_where_it_does_not_belong() {
        let img = trzf();
        let w = open("trezor-t1b1", &img).unwrap();
        let state = w.save_state().unwrap();

        // Another image.
        let mut other = img.clone();
        other[0x400 + 0x102] = 1; // after the loop: same shape, other bytes
        let mut o = open("trezor-t1b1", &other).unwrap();
        let e = o.load_state(&state).unwrap_err().to_string();
        assert!(e.contains("another firmware image"), "{e}");

        // Another seed is another wallet.
        let opts = wltemu::wallet::OpenOptions {
            boot: None,
            seed: Some(5),
            resources: None,
            ..Default::default()
        };
        let mut s = open_opts("trezor-t1b1", &img, opts).unwrap();
        let e = s.load_state(&state).unwrap_err().to_string();
        assert!(e.contains("seed 5"), "{e}");

        // Not a state at all, or a truncated one: refused, the wallet runs on.
        let mut w = open("trezor-t1b1", &img).unwrap();
        assert!(w.load_state(b"hello").is_err());
        assert!(w.load_state(&state[..state.len() - 9]).is_err());
        w.run_for(1_000_000).unwrap();
    }

    #[test]
    fn a_model_one_state_is_refused_by_a_coldcard() {
        let img = trzf();
        let state = open("trezor-t1b1", &img).unwrap().save_state().unwrap();
        let info = wltemu::wallet::state::StateFile::decode(&state).unwrap();
        assert_eq!(info.identity.model, "trezor-t1b1");
        let mut other = info.clone();
        other.identity.model = "coldcard-mk4".into();
        let e = other
            .check(&wltemu::wallet::state::Identity::new(
                "trezor-t1b1",
                &img,
                None,
                None,
            ))
            .unwrap_err()
            .to_string();
        assert!(e.contains("coldcard-mk4"), "{e}");
    }

    /// The driver's state carries its virtual clock.
    #[test]
    fn the_driver_clock_comes_back() {
        let img = trzf();
        let mut d = Driver::new(open("trezor-t1b1", &img).unwrap());
        d.run(7_000_000).unwrap();
        let state = d.save_state().unwrap();
        let mut e = Driver::new(open("trezor-t1b1", &img).unwrap());
        e.load_state(&state).unwrap();
        assert_eq!(e.now_ns(), 7_000_000);
        // A bare wallet loads a driver's state too (the driver's section is
        // the driver's).
        open("trezor-t1b1", &img)
            .unwrap()
            .load_state(&state)
            .unwrap();
    }

    /// A scenario forks from a shared prefix: `snapshot`, go one way,
    /// `restore`, go another; the clock and the screen come back.
    #[test]
    fn a_scenario_snapshots_and_restores() {
        use wltemu::drive::script::{self, MemoryHost};
        let img = trzf();
        let s = script::parse(
            "run 10ms\nsnapshot start\nrun 30ms\npress left\nrestore start\nrun 20ms\n",
        )
        .unwrap();
        let mut d = Driver::new(open("trezor-t1b1", &img).unwrap());
        let mut host = MemoryHost::default();
        let o = script::run(&s, &mut d, &mut host);
        assert!(o.passed(), "{:#?}", o.steps);
        assert_eq!(
            o.virtual_ns, 30_000_000,
            "10 ms, then 20 ms after the restore"
        );
        let mut straight = Driver::new(open("trezor-t1b1", &img).unwrap());
        straight.run(30_000_000).unwrap();
        assert_eq!(o.final_hash, straight.frame_hash());
        assert_eq!(d.wallet().diag(), straight.wallet().diag());

        let s = script::parse("restore nowhere\n").unwrap();
        let o = script::run(&s, &mut d, &mut host);
        let e = o.failure().unwrap().error.clone().unwrap();
        assert!(e.contains("no snapshot"), "{e}");
    }

    /// A published Model One: booted until its USB is configured, saved,
    /// loaded into a fresh wallet, and run on with a button press, against
    /// a straight run.
    #[test]
    fn a_stock_model_one_forks_identically() {
        let Some(path) = std::env::var_os("WLTEMU_T1_FW") else {
            return;
        };
        let img = std::fs::read(path).unwrap();
        let boot = std::env::var_os("WLTEMU_T1_BOOT").map(|p| std::fs::read(p).unwrap());
        let mk = || wltemu::wallet::open_with("trezor-t1b1", &img, boot.as_deref()).unwrap();
        // Saved while its USB is configured: the host side comes back too.
        let d = forks_identically(&mk, 4_000_000_000, 400_000_000, false);
        assert!(d.contains("configured"), "{d}");
        forks_identically(&mk, 2_000_000_000, 300_000_000, true);

        // While the host enumerates the device, a save is taken at any
        // instant, a control transfer in flight included, and forks
        // identically.
        let n = forks_during_enumeration(&mk, 6_000_000_000, 200_000_000);
        eprintln!("model one: forked at {n} instants of the enumeration");
    }

    /// A published Model T (`WLTEMU_T2T1_BIN`, on `WLTEMU_T2T1_BOOTLOADER`
    /// if given): the touch board, saved on its way to the home screen.
    #[test]
    fn a_stock_model_t_forks_identically() {
        let Some(path) = std::env::var_os("WLTEMU_T2T1_BIN") else {
            return;
        };
        let img = std::fs::read(path).unwrap();
        let bl = std::env::var_os("WLTEMU_T2T1_BOOTLOADER").map(|p| std::fs::read(p).unwrap());
        let mk = || wltemu::wallet::open_with("trezor-t2t1", &img, bl.as_deref()).unwrap();
        forks_identically(&mk, 2_500_000_000, 500_000_000, false);
    }

    /// A published Safe 3 rev. A (`WLTEMU_T2B1_BIN` on
    /// `WLTEMU_T2B1_BOOTLOADER`): the buttons and the OPTIGA, saved once
    /// its USB is configured.
    #[test]
    fn a_stock_safe_3_rev_a_forks_identically() {
        let (Some(fw), Some(bl)) = (
            std::env::var_os("WLTEMU_T2B1_BIN"),
            std::env::var_os("WLTEMU_T2B1_BOOTLOADER"),
        ) else {
            return;
        };
        let img = std::fs::read(fw).unwrap();
        let bl = std::fs::read(bl).unwrap();
        let mk = || wltemu::wallet::open_with("trezor-t2b1", &img, Some(&bl)).unwrap();
        let d = forks_identically(&mk, 7_000_000_000, 500_000_000, false);
        assert!(d.contains("configured"), "{d}");
    }
}

#[cfg(feature = "coldcard")]
mod coldcard {
    use super::*;

    /// A DfuSe file with these elements in one target (ST UM0391), as
    /// tests/coldcard_mk3.rs builds it.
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

    /// A synthetic Mk3 release whose bootloader counts in r0 forever
    /// (`adds r0, #1; b .-2` at 0x08000100), with a card in its slot.
    #[test]
    fn a_synthetic_mk3_forks_identically() {
        let mut boot = vec![0xFFu8; 0x104];
        boot[0..4].copy_from_slice(&0x2001_8000u32.to_le_bytes());
        boot[4..8].copy_from_slice(&0x0800_0101u32.to_le_bytes());
        boot[0x100..0x104].copy_from_slice(&[0x01, 0x30, 0xfd, 0xe7]);
        let img = dfuse(&[(0x0800_8000, &[0u8; 16]), (0x0800_0000, &boot)]);
        let mk = || {
            let mut w = open("coldcard-mk3", &img).unwrap();
            w.insert_card(0, &[0x5a; 4096]).unwrap();
            w
        };
        let d = forks_identically(&mk, 10_000_000, 10_000_000, true);
        assert!(d.contains("sd=card"), "{d}");
        // The card's bytes are in the state: one loaded into a wallet with
        // an empty slot has the card back.
        let mut w = mk();
        w.run_for(1_000_000).unwrap();
        let state = w.save_state().unwrap();
        let mut e = open("coldcard-mk3", &img).unwrap();
        e.load_state(&state).unwrap();
        assert_eq!(e.card(0).unwrap()[..4096], [0x5a; 4096]);
    }

    /// A published Mk3 release (`WLTEMU_MK3_DFU`) on its own bootloader,
    /// saved part way through its boot.
    #[test]
    fn a_stock_mk3_forks_identically() {
        let Some(path) = std::env::var_os("WLTEMU_MK3_DFU") else {
            return;
        };
        let img = std::fs::read(path).unwrap();
        let mk = || open("coldcard-mk3", &img).unwrap();
        forks_identically(&mk, 1_000_000_000, 300_000_000, false);
    }
}

#[cfg(feature = "onekey")]
mod onekey {
    use super::*;

    /// tests/onekey_boards.rs's direct-boot Classic: a `TRZF` file whose
    /// application counts in r0 (`adds r0, #1; b .-2`).
    #[test]
    fn a_synthetic_classic_forks_identically() {
        let mut code = 0x2002_0000u32.to_le_bytes().to_vec();
        for _ in 0..16 {
            code.extend_from_slice(&0x0801_0601u32.to_le_bytes());
        }
        code.resize(0x200, 0);
        code.extend_from_slice(&[0x01, 0x30, 0xfd, 0xe7]);
        let mut img = vec![0u8; 1024];
        img[..4].copy_from_slice(b"TRZF");
        img[12..16].copy_from_slice(&(code.len() as u32).to_le_bytes());
        img[24..28].copy_from_slice(b"T1B1");
        img.extend_from_slice(&code);
        forks_identically(
            &|| open("onekey-classic", &img).unwrap(),
            10_000_000,
            10_000_000,
            true,
        );
    }

    /// A published Classic 1S (`WLTEMU_ONEKEY_CLASSIC1S`), saved while its
    /// application talks to its SE and co-processor models.
    #[test]
    fn a_stock_classic1s_forks_identically() {
        let Some(path) = std::env::var_os("WLTEMU_ONEKEY_CLASSIC1S") else {
            return;
        };
        let img = std::fs::read(path).unwrap();
        forks_identically(
            &|| open("onekey-classic1s", &img).unwrap(),
            3_000_000_000,
            500_000_000,
            false,
        );
    }
}

#[cfg(feature = "keepkey")]
mod keepkey {
    use super::*;
    use wltemu::wallet::open_with;

    /// tests/keepkey.rs's synthetic `KPKY` image and 256 KiB bootloader,
    /// behind the board's bootstrap stand-in.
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

    fn bootloader() -> Vec<u8> {
        let mut b = vec![0xffu8; 256 * 1024];
        b[0..4].copy_from_slice(&0x2001_fee8u32.to_le_bytes());
        for v in 1..7 {
            b[4 * v..4 * v + 4].copy_from_slice(&0x0802_0201u32.to_le_bytes());
        }
        b[0x200..0x202].copy_from_slice(&[0xfe, 0xe7]);
        b
    }

    #[test]
    fn a_synthetic_keepkey_forks_identically() {
        let (img, bl) = (kpky(), bootloader());
        forks_identically(
            &|| open_with("keepkey-k1-14", &img, Some(&bl)).unwrap(),
            20_000_000,
            20_000_000,
            true,
        );
    }

    /// A published image (`WLTEMU_KK_FW`, `WLTEMU_KK_BOOT`, as in
    /// tests/keepkey.rs), saved once it is up on USB, forks identically.
    #[test]
    fn a_stock_keepkey_forks_identically() {
        let (Some(fw), Some(boot)) = (
            std::env::var_os("WLTEMU_KK_FW"),
            std::env::var_os("WLTEMU_KK_BOOT"),
        ) else {
            return;
        };
        let (img, bl) = (std::fs::read(fw).unwrap(), std::fs::read(boot).unwrap());
        let d = forks_identically(
            &|| open_with("keepkey-k1-14", &img, Some(&bl)).unwrap(),
            5_500_000_000,
            1_000_000_000,
            false,
        );
        assert!(d.contains("configured"), "{d}");
        let n = forks_during_enumeration(
            &|| open_with("keepkey-k1-14", &img, Some(&bl)).unwrap(),
            8_000_000_000,
            200_000_000,
        );
        eprintln!("keepkey: forked at {n} instants of the enumeration");
    }
}

#[cfg(feature = "specter")]
mod specter {
    use super::*;

    /// tests/specter.rs's synthetic image: a vector table and a `b .`.
    fn image() -> Vec<u8> {
        let mut f = vec![0u8; 0x44];
        f[0..4].copy_from_slice(&0x2005_0000u32.to_le_bytes());
        for v in 1..16 {
            f[v * 4..v * 4 + 4].copy_from_slice(&0x0800_0041u32.to_le_bytes());
        }
        f[0x40..0x42].copy_from_slice(&[0xfe, 0xe7]);
        f
    }

    /// With a finger on the panel and codes queued in front of the
    /// scanner, so their state is in the fork too.
    fn held(img: &[u8]) -> Box<dyn Wallet> {
        let mut w = open("specter-diy", img).unwrap();
        w.input(InputEvent::Touch {
            x: 100,
            y: 700,
            down: true,
        });
        for code in [&b"first"[..], b"second", b"third"] {
            w.show_code(code).unwrap();
        }
        w
    }

    #[test]
    fn a_synthetic_specter_forks_identically() {
        let img = image();
        let d = forks_identically(&|| held(&img), 20_000_000, 20_000_000, false);
        assert!(d.contains("qr-reads="), "{d}");
        // Another image is refused.
        let state = open("specter-diy", &img).unwrap().save_state().unwrap();
        let mut other = img.clone();
        other[0x42] = 1;
        let e = open("specter-diy", &other)
            .unwrap()
            .load_state(&state)
            .unwrap_err()
            .to_string();
        assert!(e.contains("another firmware image"), "{e}");
    }

    /// A published `initial_firmware` (`WLTEMU_SPECTER_BIN`): saved in its
    /// bootloader, at the first boot's read-protection screen.
    #[test]
    fn a_stock_specter_forks_identically() {
        let Some(path) = std::env::var_os("WLTEMU_SPECTER_BIN") else {
            return;
        };
        let img = std::fs::read(path).unwrap();
        forks_identically(
            &|| open("specter-diy", &img).unwrap(),
            400_000_000,
            200_000_000,
            false,
        );
    }
}

#[cfg(feature = "bitbox")]
mod bitbox {
    use super::*;

    /// tests/bitbox.rs's synthetic signed application.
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
    fn a_synthetic_bitbox02_forks_identically() {
        let img = signed_image();
        let d = forks_identically(
            &|| open("bitbox02", &img).unwrap(),
            20_000_000,
            20_000_000,
            false,
        );
        assert!(d.contains("boot=direct"), "{d}");
    }

    /// A published `firmware*.signed.bin` (`WLTEMU_BITBOX02_BIN`, on
    /// `WLTEMU_BITBOX02_BOOTLOADER` if given).
    #[test]
    fn a_stock_bitbox02_forks_identically() {
        let Some(path) = std::env::var_os("WLTEMU_BITBOX02_BIN") else {
            return;
        };
        let img = std::fs::read(path).unwrap();
        let bl = std::env::var_os("WLTEMU_BITBOX02_BOOTLOADER").map(|p| std::fs::read(p).unwrap());
        forks_identically(
            &|| wltemu::wallet::open_with("bitbox02", &img, bl.as_deref()).unwrap(),
            500_000_000,
            200_000_000,
            false,
        );
    }

    /// The Nova board, its DA14531 stand-in's boot ROM with an `STX` on the
    /// line the synthetic application never reads.
    #[test]
    fn a_synthetic_nova_forks_identically() {
        let img = signed_image();
        forks_identically(
            &|| open("bitbox02-nova", &img).unwrap(),
            25_000_000,
            20_000_000,
            false,
        );
    }

    /// A published Nova `firmware*.signed.bin` (`WLTEMU_BITBOX02_NOVA_BIN`),
    /// saved while it loads the DA14531's image and talks to it.
    #[test]
    fn a_stock_nova_forks_identically() {
        let Some(path) = std::env::var_os("WLTEMU_BITBOX02_NOVA_BIN") else {
            return;
        };
        let img = std::fs::read(path).unwrap();
        let d = forks_identically(
            &|| open("bitbox02-nova", &img).unwrap(),
            1_500_000_000,
            1_500_000_000,
            false,
        );
        assert!(d.contains("da14531 App"), "{d}");
    }
}

#[cfg(feature = "passport")]
mod passport {
    use super::*;

    /// tests/passport.rs's synthetic image: an `SSAP` header around a vector
    /// table and a `b .`.
    fn image() -> Vec<u8> {
        let mut f = vec![0u8; 0x800];
        f[..4].copy_from_slice(b"SSAP");
        f[8..20].copy_from_slice(b"Dec 06, 2026");
        f[0x16..0x1b].copy_from_slice(b"0.0.1");
        let mut code = vec![0u8; 0x44];
        code[0..4].copy_from_slice(&0x2408_0000u32.to_le_bytes());
        code[4..8].copy_from_slice(&0x0802_0841u32.to_le_bytes());
        code[0x40..0x42].copy_from_slice(&[0xfe, 0xe7]);
        f[0x1e..0x22].copy_from_slice(&(code.len() as u32).to_le_bytes());
        f.extend_from_slice(&code);
        f
    }

    #[test]
    fn a_synthetic_passport_forks_identically() {
        let img = image();
        let d = forks_identically(
            &|| open("passport-founders", &img).unwrap(),
            5_000_000,
            5_000_000,
            true,
        );
        assert!(d.contains("pc=0x08020840"), "{d}");
    }

    /// A published image (`WLTEMU_PASSPORT_BIN`), saved while it boots.
    #[test]
    fn a_stock_passport_forks_identically() {
        let Some(path) = std::env::var_os("WLTEMU_PASSPORT_BIN") else {
            return;
        };
        let img = std::fs::read(path).unwrap();
        forks_identically(
            &|| open("passport-founders", &img).unwrap(),
            100_000_000,
            50_000_000,
            false,
        );
    }
}

#[cfg(feature = "krux")]
mod krux {
    use super::*;

    /// A stored-only zip of `files` (as tests/krux.rs builds kfpkgs).
    fn zip(files: &[(&str, &[u8])]) -> Vec<u8> {
        fn crc32(data: &[u8]) -> u32 {
            let mut crc = 0xFFFF_FFFFu32;
            for &b in data {
                crc ^= u32::from(b);
                for _ in 0..8 {
                    crc = (crc >> 1) ^ (0xEDB8_8320 & (crc & 1).wrapping_neg());
                }
            }
            !crc
        }
        let (mut out, mut dir) = (Vec::new(), Vec::new());
        for (name, data) in files {
            let at = out.len() as u32;
            let crc = crc32(data);
            let len = (data.len() as u32).to_le_bytes();
            out.extend_from_slice(b"PK\x03\x04\x14\0\0\0\0\0\0\0\0\0");
            out.extend_from_slice(&crc.to_le_bytes());
            out.extend_from_slice(&len);
            out.extend_from_slice(&len);
            out.extend_from_slice(&(name.len() as u16).to_le_bytes());
            out.extend_from_slice(&[0, 0]);
            out.extend_from_slice(name.as_bytes());
            out.extend_from_slice(data);
            dir.extend_from_slice(b"PK\x01\x02\x14\0\x14\0\0\0\0\0\0\0\0\0");
            dir.extend_from_slice(&crc.to_le_bytes());
            dir.extend_from_slice(&len);
            dir.extend_from_slice(&len);
            dir.extend_from_slice(&(name.len() as u16).to_le_bytes());
            dir.extend_from_slice(&[0; 12]);
            dir.extend_from_slice(&at.to_le_bytes());
            dir.extend_from_slice(name.as_bytes());
        }
        let cd = out.len() as u32;
        out.extend_from_slice(&dir);
        out.extend_from_slice(b"PK\x05\x06\0\0\0\0");
        out.extend_from_slice(&(files.len() as u16).to_le_bytes());
        out.extend_from_slice(&(files.len() as u16).to_le_bytes());
        out.extend_from_slice(&(dir.len() as u32).to_le_bytes());
        out.extend_from_slice(&cd.to_le_bytes());
        out.extend_from_slice(&[0, 0]);
        out
    }

    /// A kfpkg whose image at flash address 0 is `j .`.
    fn kfpkg() -> Vec<u8> {
        let app = 0x0000_006fu32.to_le_bytes();
        let list = br#"{"version":"0.1.1","files":[
            {"address":0,"bin":"bootloader_lo.bin","sha256Prefix":true}]}"#;
        zip(&[("flash-list.json", list), ("bootloader_lo.bin", &app)])
    }

    #[test]
    fn a_synthetic_krux_forks_identically() {
        let img = kfpkg();
        let d = forks_identically(
            &|| open("krux-m5stickv", &img).unwrap(),
            5_000_000,
            5_000_000,
            true,
        );
        assert!(d.contains("hart0 pc=0x80000000 "), "{d}");
    }

    /// A published release (`WLTEMU_KRUX_ZIP`), saved while MaixPy starts.
    #[test]
    fn a_stock_krux_forks_identically() {
        let Some(path) = std::env::var_os("WLTEMU_KRUX_ZIP") else {
            return;
        };
        let img = std::fs::read(path).unwrap();
        forks_identically(
            &|| open("krux-m5stickv", &img).unwrap(),
            500_000_000,
            200_000_000,
            false,
        );
    }
}
