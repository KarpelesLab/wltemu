//! The Specter DIY board: it composes, realizes, runs from `0x08000000`,
//! takes touch and QR codes, and power-cycles.
//!
//! Vendor firmware is never committed (CLAUDE.md), so the CI test boots a
//! synthetic image: a vector table and a loop. A published
//! `initial_firmware_v*.bin` can be pointed at with `WLTEMU_SPECTER_BIN`
//! (from `cryptoadvance/specter-diy` releases; `wltemu fw fetch specter-diy`),
//! and the real boot chain is then checked as far as the first-boot read
//! protection screen and the power cycle after it.

#![cfg(feature = "specter")]

use wltemu::wallet::{InputEvent, open};

/// A vector table at `0x08000000`: stack at the top of SRAM, every vector a
/// `b .` at `0x08000040`.
fn image() -> Vec<u8> {
    let mut f = vec![0u8; 0x44];
    f[0..4].copy_from_slice(&0x2005_0000u32.to_le_bytes());
    for v in 1..16 {
        f[v * 4..v * 4 + 4].copy_from_slice(&0x0800_0041u32.to_le_bytes());
    }
    f[0x40..0x42].copy_from_slice(&[0xfe, 0xe7]);
    f
}

#[test]
fn the_board_runs_an_image_from_the_start_of_flash() {
    let mut w = open("specter-diy", &image()).expect("board builds");
    w.run_for(2_000_000).expect("runs");
    let d = w.diag();
    assert!(d.contains("pc=0x08000040"), "{d}");
    let f = w.frame();
    assert_eq!((f.width, f.height), (480, 800));
    w.input(InputEvent::Touch {
        x: 240,
        y: 400,
        down: true,
    });
    w.run_for(1_000_000).expect("runs with a finger down");
    // The scanner, in its factory continuous mode, reads a code as soon as
    // it is shown and sends it down the line.
    w.show_code(b"bitcoin:bc1qtest?index=0").expect("a scanner");
    w.run_for(1_000_000).expect("runs");
    assert!(w.diag().contains("qr-reads=1"), "{}", w.diag());
    w.power_cycle().expect("power cycle");
    w.run_for(1_000_000).expect("runs after the power cycle");
    assert!(w.diag().contains("pc=0x08000040"), "{}", w.diag());
    // One meter, the MCU's RNG.
    assert_eq!(w.entropy().len(), 1);
}

#[test]
fn not_an_initial_firmware_is_refused() {
    // An upgrade file starts with its own header, not a vector table.
    assert!(open("specter-diy", b"SPECTRUM-UPGRADE-FILE.........").is_err());
}

/// The first boot of a published image: the bootloader sets read protection
/// level 1 and asks for a power cycle; after it the main firmware starts.
#[test]
fn a_published_image_boots_through_its_bootloader() {
    let Some(path) = std::env::var_os("WLTEMU_SPECTER_BIN") else {
        eprintln!("WLTEMU_SPECTER_BIN not set: skipped");
        return;
    };
    let bytes = std::fs::read(path).expect("image");
    let mut w = open("specter-diy", &bytes).expect("board builds");
    w.run_for(3_000_000_000).expect("runs");
    // Waiting for the power button, in the bootloader (run from SRAM at 0).
    let d = w.diag();
    assert!(d.contains("vtor=0x00000000"), "{d}");
    assert!(d.contains("bus-faults=0"), "{d}");
    w.power_cycle().expect("power cycle");
    w.run_for(20_000_000_000).expect("runs");
    // The main firmware's vector table.
    let d = w.diag();
    assert!(d.contains("vtor=0x08020000"), "{d}");
}

/// The microSD socket: empty at power-on, a card in and out, its bytes
/// kept across a power cycle and in a save state.
#[test]
fn a_card_goes_in_and_out() {
    let mut w = open("specter-diy", &image()).expect("board builds");
    assert_eq!(w.card_slots(), 1);
    assert!(w.card(0).is_none(), "the socket starts empty");
    let mut img = vec![0u8; 1 << 20];
    img[510..512].copy_from_slice(&[0x55, 0xaa]);
    w.insert_card(0, &img).expect("a card goes in");
    w.run_for(1_000_000).unwrap();
    w.power_cycle().unwrap();
    let c = w.card(0).expect("still in");
    assert!(c.len() >= img.len());
    assert_eq!(&c[510..512], &[0x55, 0xaa]);
    let state = w.save_state().unwrap();
    assert_eq!(&w.eject_card(0).unwrap()[510..512], &[0x55, 0xaa]);
    assert!(w.card(0).is_none());
    w.load_state(&state).unwrap();
    assert!(w.card(0).is_some(), "the state has the card in");
    assert!(w.insert_card(1, &img).is_err(), "one slot");
}

/// The front ends' `inspect` (the web UI asks it before opening an image)
/// knows an `initial_firmware`.
#[test]
fn inspect_reports_an_initial_firmware() {
    let r = wltemu::json::image_report(&image());
    assert_eq!(r, "{\"format\":\"specter-initial\",\"size\":68}");
}

/// `scenarios/specter-diy/unsigned.psbt`, the PSBT `restore.wlt` shows the
/// scanner (its `env PSBT` line carries the same text), is what
/// `wltemu::drive::btc::psbt::unsigned` makes from BIP-39's "abandon ...
/// about" wallet: one P2WPKH input of 100,000 sat at m/84'/0'/0'/0/0,
/// 60,000 sat to the BIP-173 example address, 39,000 sat of change to
/// m/84'/0'/0'/1/0, 1,000 sat of fee. `WLTEMU_WRITE_FIXTURES=1` rewrites
/// the file (the scenario's line then by hand).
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
    let text = std::str::from_utf8(&b64[..n]).unwrap();
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/scenarios/specter-diy");
    let file = format!("{dir}/unsigned.psbt");
    if std::env::var_os("WLTEMU_WRITE_FIXTURES").is_some() {
        std::fs::write(&file, format!("{text}\n")).unwrap();
    }
    assert_eq!(std::fs::read_to_string(&file).unwrap(), format!("{text}\n"));
    let scenario = std::fs::read_to_string(format!("{dir}/restore.wlt")).unwrap();
    assert!(
        scenario.contains(&format!("env     PSBT {text}\n")),
        "restore.wlt shows the scanner another PSBT"
    );
}
