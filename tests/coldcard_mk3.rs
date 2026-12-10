//! The Coldcard Mk3 board: it composes, realizes and runs.
//!
//! Vendor firmware is never committed (CLAUDE.md), so the CI test boots a
//! synthetic image: a DfuSe file whose application element holds a vector
//! table and a loop. A stock image can be pointed at with `WLTEMU_MK3_DFU`.

#![cfg(feature = "coldcard")]

use wltemu::wallet::{InputEvent, open};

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

#[test]
fn the_board_builds_and_runs_a_synthetic_image() {
    // Flash is blank but for the app element; the core boots from 0x08000000,
    // so put a vector table there too: SP at the top of SRAM1, reset handler a
    // `b .` at 0x08000100.
    let mut boot = vec![0xFFu8; 0x104];
    boot[0..4].copy_from_slice(&0x2001_8000u32.to_le_bytes());
    boot[4..8].copy_from_slice(&0x0800_0101u32.to_le_bytes());
    boot[0x100..0x102].copy_from_slice(&[0xfe, 0xe7]);
    // A Coldcard release's shape: the application, then the bootloader.
    let img = dfuse(&[(0x0800_8000, &[0u8; 16]), (0x0800_0000, &boot)]);
    let mut w = open("coldcard-mk3", &img).expect("board builds");
    w.run_for(5_000_000).expect("runs");
    let f = w.frame();
    assert_eq!((f.width, f.height), (128, 64));
    w.input(InputEvent::Button {
        index: 0,
        down: true,
    });
    w.run_for(1_000_000).expect("runs with a key held");
    assert!(w.diag().contains("pc=0x08000100"), "{}", w.diag());
}

/// An application without a bootloader (CatCard's shape) runs on the
/// bootloader element of another release: `open_with`'s `boot`. Only the
/// elements that cover none of the image's bytes are taken, so the other
/// release's application does not leak into flash.
#[test]
fn an_application_runs_on_another_releases_bootloader() {
    let mut bl = vec![0xFFu8; 0x104];
    bl[0..4].copy_from_slice(&0x2001_8000u32.to_le_bytes());
    bl[4..8].copy_from_slice(&0x0800_0101u32.to_le_bytes());
    bl[0x100..0x102].copy_from_slice(&[0xfe, 0xe7]);
    let release = dfuse(&[(0x0800_8000, &[0x55u8; 64]), (0x0800_0000, &bl)]);
    let app = dfuse(&[(0x0800_8000, &[0u8; 16])]);
    let mut w = wltemu::wallet::open_with("coldcard-mk3", &app, Some(&release)).unwrap();
    w.run_for(5_000_000).unwrap();
    assert!(w.diag().contains("pc=0x08000100"), "{}", w.diag());
    // Without it, the core finds erased flash and gets nowhere near.
    let mut w = open("coldcard-mk3", &app).unwrap();
    w.run_for(5_000_000).unwrap();
    assert!(!w.diag().contains("pc=0x08000100"), "{}", w.diag());
}

/// A stock Mk3 release boots its real bootloader to its first screen. Runs
/// only when `WLTEMU_MK3_DFU` names a release `.dfu`.
#[test]
fn a_stock_mk3_bootloader_draws_its_first_screen() {
    let Some(path) = std::env::var_os("WLTEMU_MK3_DFU") else {
        return;
    };
    let img = std::fs::read(path).unwrap();
    let mut w = open("coldcard-mk3", &img).unwrap();
    for _ in 0..30 {
        w.run_for(100_000_000).unwrap();
    }
    let f = w.frame();
    assert!(
        f.rgba.chunks(4).any(|p| p[0] > 128),
        "the screen is still blank: {}",
        w.diag()
    );
}

/// The guest PC, from the diagnostics line.
fn pc(diag: &str) -> u32 {
    let hex = diag
        .split_whitespace()
        .find_map(|t| t.strip_prefix("pc=0x"))
        .unwrap_or("0");
    u32::from_str_radix(hex, 16).unwrap_or(0)
}

/// The factory's first boot, end to end: a stock Mk3 bootloader finds the
/// pairing-secret page erased and SE1 blank, provisions SE1 over the single
/// wire (config template, config lock, data slots, slot locks, data lock),
/// commits the pairing secret to flash and asks for a replug. wltemu
/// power-cycles the board, and the provisioned unit verifies its firmware,
/// passes the pairing check with SE1 and hands over to the firmware.
///
/// Runs only when `WLTEMU_MK3_DFU` names a release `.dfu` (v4.1.9 and v4.2.0
/// pass on rsemu 0.0.25; docs/wallets/coldcard.md).
#[test]
fn a_stock_mk3_bootloader_provisions_se1_and_hands_over() {
    let Some(path) = std::env::var_os("WLTEMU_MK3_DFU") else {
        return;
    };
    let img = std::fs::read(path).unwrap();
    let mut w = open("coldcard-mk3", &img).unwrap();
    let mut replugged = false;
    // Provisioning takes about 5.7 s of virtual time (rsemu 0.0.27), the
    // second boot's verify about 5 s more.
    for _ in 0..120 {
        w.run_for(100_000_000).unwrap();
        let d = w.diag();
        if !replugged && d.contains("replugs=1") {
            replugged = true;
            assert!(d.contains("secrets=ok"), "{d}");
        }
        // Past the bootloader's flash: the firmware is running.
        if replugged && pc(&d) >= 0x0800_8000 && pc(&d) < 0x0810_0000 {
            return;
        }
    }
    panic!("never reached the firmware: {}", w.diag());
}

/// `scenarios/coldcard-mk3/unsigned.psbt`, the PSBT `sign-psbt.wlt` puts on
/// the card, is what `wltemu::drive::btc::psbt::unsigned` makes from BIP-39's
/// "abandon ... about" wallet: one P2WPKH input of 100,000 sat at
/// m/84'/0'/0'/0/0 (the BIP-84 vector's first address), 60,000 sat to the
/// BIP-173 example P2WPKH address, 39,000 sat of change to m/84'/0'/0'/1/0,
/// 1,000 sat of fee. `WLTEMU_WRITE_FIXTURES=1` rewrites it.
#[cfg(feature = "btc")]
#[test]
fn the_sign_psbt_fixture_is_the_generated_psbt() {
    use wltemu::drive::btc::{Network, outscript::psbt::Psbt, psbt};
    let abandon = "abandon abandon abandon abandon abandon abandon \
                   abandon abandon abandon abandon abandon about";
    let u = psbt::unsigned(
        abandon,
        "",
        &[psbt::Owned {
            path: "m/84h/0h/0h/0/0".into(),
            amount: 100_000,
        }],
        &[("bc1qw508d6qejxtdg4y5r3zarvary0c5xw7kv8f3t4".into(), 60_000)],
        &[psbt::Owned {
            path: "m/84h/0h/0h/1/0".into(),
            amount: 39_000,
        }],
        Network::Main,
    )
    .unwrap();
    let p = Psbt::parse(&u.psbt).unwrap();
    let mut b64 = vec![0u8; u.psbt.len() * 2 + 8];
    let n = p.encode_base64_to_slice(&mut b64).unwrap();
    let text = format!("{}\n", std::str::from_utf8(&b64[..n]).unwrap());
    let file = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/scenarios/coldcard-mk3/unsigned.psbt"
    );
    if std::env::var_os("WLTEMU_WRITE_FIXTURES").is_some() {
        std::fs::write(file, &text).unwrap();
    }
    assert_eq!(std::fs::read_to_string(file).unwrap(), text);
}

/// `scenarios/coldcard-mk3-catcard-unsigned.psbt`, the PSBT
/// `coldcard-mk3-catcard-host.wlt` has CatCard sign over its paired
/// channel, is what `wltemu::drive::btc::psbt::unsigned` makes from the
/// 12 words that scenario's wallet is made with: one P2WPKH input of
/// 100,000 sat at m/84'/0'/0'/0/0, 60,000 sat to the BIP-173 example
/// P2WPKH address, 39,000 sat of change to m/84'/0'/0'/1/0, 1,000 sat of
/// fee. `WLTEMU_WRITE_FIXTURES=1` rewrites it.
#[cfg(feature = "btc")]
#[test]
fn the_catcard_host_psbt_fixture_is_the_generated_psbt() {
    use wltemu::drive::btc::{Network, outscript::psbt::Psbt, psbt};
    let words = "rescue fish sun spoil bulk negative blade chronic say rural east bacon";
    let u = psbt::unsigned(
        words,
        "",
        &[psbt::Owned {
            path: "m/84h/0h/0h/0/0".into(),
            amount: 100_000,
        }],
        &[("bc1qw508d6qejxtdg4y5r3zarvary0c5xw7kv8f3t4".into(), 60_000)],
        &[psbt::Owned {
            path: "m/84h/0h/0h/1/0".into(),
            amount: 39_000,
        }],
        Network::Main,
    )
    .unwrap();
    let p = Psbt::parse(&u.psbt).unwrap();
    let mut b64 = vec![0u8; u.psbt.len() * 2 + 8];
    let n = p.encode_base64_to_slice(&mut b64).unwrap();
    let text = format!("{}\n", std::str::from_utf8(&b64[..n]).unwrap());
    let file = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/scenarios/coldcard-mk3-catcard-unsigned.psbt"
    );
    if std::env::var_os("WLTEMU_WRITE_FIXTURES").is_some() {
        std::fs::write(file, &text).unwrap();
    }
    assert_eq!(std::fs::read_to_string(file).unwrap(), text);
}

/// Stock firmware speaks ckcc over the emulated USB, and wltemu's host
/// session (`drive::ckcc`) speaks it back: `vers` in the clear, the
/// encrypted link (`ncry` v1: ECDH on secp256k1, AES-256-CTR both ways),
/// then `vers` and `blkc` over it. The factory self-test (11 s of virtual
/// time after reset) already has USB up, so this runs on a released rsemu
/// without a seed or the microSD step. Runs only when `WLTEMU_MK3_DFU`
/// names a release `.dfu` (v4.2.0: docs/wallets/coldcard.md, "ckcc").
#[cfg(feature = "btc")]
#[test]
fn a_stock_mk3_speaks_ckcc_over_an_encrypted_link() {
    use wltemu::drive::ckcc::{Op, Session};
    use wltemu::drive::{Driver, ms};
    let Some(path) = std::env::var_os("WLTEMU_MK3_DFU") else {
        return;
    };
    let img = std::fs::read(path).unwrap();
    let mut d = Driver::new(open("coldcard-mk3", &img).unwrap());
    d.attach(Box::new(Session::new()));
    let ask = |d: &mut Driver, op: Op| {
        d.attachment_mut::<Session>().unwrap().queue(op);
        for _ in 0..30_000 {
            d.run(ms(1)).unwrap();
            if let Some(o) = d.attachment_mut::<Session>().unwrap().take() {
                return o;
            }
        }
        panic!("no answer: {}", d.wallet().diag());
    };
    // The firmware is up and has USB configured well within 20 s.
    let o = ask(&mut d, Op::Raw(b"vers".to_vec()));
    assert_eq!(o.name, "asci");
    let text = |o: &wltemu::drive::ckcc::Outcome, k: &str| {
        wltemu::drive::proto::get(&o.fields, k).unwrap().text()
    };
    let vers = text(&o, "text");
    assert!(vers.ends_with("\nmk3"), "{vers:?}");
    let o = ask(&mut d, Op::Encrypt(1));
    assert_eq!(o.name, "mypb");
    assert!(d.attachment::<Session>().unwrap().encrypted());
    // Over the link: the same answer, encrypted both ways.
    let o = ask(&mut d, Op::Raw(b"vers".to_vec()));
    assert_eq!(text(&o, "text"), vers);
    let o = ask(&mut d, Op::Raw(b"blkc".to_vec()));
    assert_eq!(text(&o, "text"), "BTC");
    let enc = d.attachment::<Session>().unwrap().history.len();
    assert!(enc >= 8, "{enc} messages");
}

/// `scenarios/coldcard-mk3/multisig.txt`, the 2-of-3 P2WSH wallet
/// `usb-multisig.wlt` enrols over USB, is what `wltemu::drive::btc::multisig`
/// writes for three BIP-39 test-vector wallets at BIP-48's P2WSH account path
/// m/48'/0'/0'/2': "abandon ... about" (the device's, 73C5DA0A), "legal
/// winner ... yellow" and "letter advice ... above". Its first receive
/// address (0/0) is derived here from the xpubs alone and pinned: the
/// scenario expects the device to show it. `WLTEMU_WRITE_FIXTURES=1`
/// rewrites the file.
#[cfg(feature = "btc")]
#[test]
fn the_multisig_fixture_is_the_generated_wallet() {
    use wltemu::drive::btc::{self, Network, multisig};
    let words = [
        "abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about",
        "legal winner thank year wave sausage worth useful legal winner thank yellow",
        "letter advice cage absurd amount doctor acoustic avoid letter advice cage above",
    ];
    let path = "m/48h/0h/0h/2h";
    let keys = words
        .iter()
        .map(|w| {
            let master =
                btc::outscript::bip32::ExtendedPrivKey::from_seed(&btc::seed(w, "").unwrap())
                    .unwrap();
            let xpub = btc::derive_key(w, "", path).unwrap().neuter();
            multisig::Cosigner {
                xfp: master.fingerprint(),
                path: multisig::subpath(&path.replace("m/", "")).unwrap(),
                text: xpub.encode(btc::outscript::bip32::XPUB),
                xpub,
            }
        })
        .collect();
    let ms = multisig::Multisig {
        name: "wltemu 2of3".into(),
        m: 2,
        keys,
        format: multisig::Format::P2wsh,
    };
    let text = ms.to_text();
    let file = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/scenarios/coldcard-mk3/multisig.txt"
    );
    if std::env::var_os("WLTEMU_WRITE_FIXTURES").is_some() {
        std::fs::write(file, &text).unwrap();
    }
    assert_eq!(std::fs::read_to_string(file).unwrap(), text);
    // Read back as the scenario reads it.
    let back = multisig::Multisig::parse(&text).unwrap();
    assert_eq!(back.keys[0].xfp, [0x73, 0xc5, 0xda, 0x0a]);
    assert_eq!(back.xfp_xor(), ms.xfp_xor());
    let addr = back.address(&[0, 0], Network::Main).unwrap();
    println!("0/0: {addr}");
    assert_eq!(
        addr,
        "bc1qm43n7nnev58aj3nrznz2xscgv98t7gxycq5pmp20a5vzfp5t0q2s7r6twa"
    );
}

/// `scenarios/coldcard-mk3/multisig.psbt`, the PSBT `usb-multisig.wlt` has
/// the device sign once it has enrolled `multisig.txt`: what
/// `wltemu::drive::btc::psbt::multisig_unsigned` makes for that wallet, one
/// input of 100,000 sat at its first receive address (0/0), 60,000 sat to the
/// BIP-173 example P2WPKH address, 39,000 sat of change to the wallet's 1/0,
/// 1,000 sat of fee. Signed offline by "abandon ... about" (the device's
/// key) and then by "legal winner ... yellow", it finalizes to a transaction
/// whose input verifies. `WLTEMU_WRITE_FIXTURES=1` rewrites it.
#[cfg(feature = "btc")]
#[test]
fn the_multisig_psbt_fixture_is_the_generated_psbt() {
    use wltemu::drive::btc::{Network, multisig, outscript::psbt::Psbt, psbt, tx};
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/scenarios/coldcard-mk3/");
    let ms =
        multisig::Multisig::parse(&std::fs::read_to_string(format!("{dir}multisig.txt")).unwrap())
            .unwrap();
    let u = psbt::multisig_unsigned(
        &ms,
        &[(vec![0, 0], 100_000)],
        &[("bc1qw508d6qejxtdg4y5r3zarvary0c5xw7kv8f3t4".into(), 60_000)],
        &[(vec![1, 0], 39_000)],
        Network::Main,
    )
    .unwrap();
    let p = Psbt::parse(&u.psbt).unwrap();
    let mut b64 = vec![0u8; u.psbt.len() * 2 + 8];
    let n = p.encode_base64_to_slice(&mut b64).unwrap();
    let text = format!("{}\n", std::str::from_utf8(&b64[..n]).unwrap());
    let file = format!("{dir}multisig.psbt");
    if std::env::var_os("WLTEMU_WRITE_FIXTURES").is_some() {
        std::fs::write(&file, &text).unwrap();
    }
    assert_eq!(std::fs::read_to_string(&file).unwrap(), text);
    // The addresses the scenario names.
    assert_eq!(
        ms.address(&[1, 0], Network::Main).unwrap(),
        "bc1qy0qa9lx04k0lk9lrv4542ndehul9spkcafdtcpdv38qx6ft5km2ssnce5d"
    );
    let abandon = "abandon abandon abandon abandon abandon abandon \
                   abandon abandon abandon abandon abandon about";
    let legal = "legal winner thank year wave sausage worth useful legal winner thank yellow";
    let one = psbt::cosign(&u.psbt, abandon, "").unwrap();
    assert_eq!(psbt::signed_by(&one, abandon, "").unwrap(), 1);
    let t = psbt::signed_tx(&psbt::cosign(&one, legal, "").unwrap()).unwrap();
    tx::verify(&t, &u.spent).unwrap();
}
