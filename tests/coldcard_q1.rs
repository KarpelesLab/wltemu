//! The Coldcard Q board: it composes, realizes and runs.
//!
//! Vendor firmware is never committed (CLAUDE.md), so the CI test boots a
//! synthetic factory-shaped image. A stock Q factory image can be pointed at
//! with `WLTEMU_Q1_FACTORY_DFU`.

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
fn the_q_board_builds_and_runs_a_synthetic_image() {
    let mut boot = vec![0xFFu8; 0x104];
    boot[0..4].copy_from_slice(&0x200a_0000u32.to_le_bytes());
    boot[4..8].copy_from_slice(&0x0800_0101u32.to_le_bytes());
    boot[0x100..0x102].copy_from_slice(&[0xfe, 0xe7]);
    let img = dfuse(&[(0x0802_0000, &[0u8; 16]), (0x0800_0000, &boot)]);
    let mut w = open("coldcard-q1", &img).expect("board builds");
    w.run_for(5_000_000).expect("runs");
    // The landscape view of the 240x320 glass.
    let f = w.frame();
    assert_eq!((f.width, f.height), (320, 240));
    assert_eq!(f.rgba.len(), 320 * 240 * 4);
    w.input(InputEvent::Key {
        code: u32::from('q'),
        down: true,
    });
    w.run_for(1_000_000).expect("runs with a key held");
    let d = w.diag();
    assert!(d.contains("pc=0x08000100"), "{d}");
    assert!(d.contains("secrets=blank"), "{d}");
    assert_eq!(w.entropy().len(), 3);
    // The Q can run from its cells: external power comes and goes (its
    // power-path switch, NOT_BATTERY on PE7); the Mk4 has no battery.
    w.external_power(false).expect("the Q unplugs");
    w.run_for(1_000_000).expect("runs on its battery");
    w.external_power(true).expect("and plugs back in");
    // The QR scanner module is on USART2 (src/wallet/coldcard/qr.rs): out
    // of reset, awake at 9600, and a code held up waits for a scan.
    assert!(d.contains("qr-baud=9600"), "{d}");
    assert!(d.contains("qr-awake"), "{d}");
    w.show_code(b"hello").expect("the Q has a scanner");
    assert!(w.diag().contains("qr-waiting=1"));
    // Two microSD slots, A (0) and B (1), behind SD_MUX (PC13), which the
    // synthetic image leaves low: slot A on SDMMC1.
    assert_eq!(w.card_slots(), 2);
    let (a, b) = (vec![0xA5u8; 1 << 20], vec![0x5Au8; 1 << 20]);
    w.insert_card(1, &b).expect("slot B takes a card");
    let d = w.diag();
    assert!(d.contains("sd=empty") && d.contains("sd-b=card"), "{d}");
    assert!(d.contains("sd-mux=a"), "{d}");
    w.insert_card(0, &a).expect("slot A takes a card");
    // A card reads back as its image (a socket rounds the card up to a
    // size an SD card can have, so compare the image's own bytes).
    let holds = |img: Option<Vec<u8>>, want: &[u8]| img.is_some_and(|c| c.starts_with(want));
    assert!(holds(w.card(0), &a), "slot A's card");
    assert!(holds(w.card(1), &b), "slot B's card");
    assert!(holds(w.eject_card(1).ok(), &b), "slot B ejects its card");
    assert!(w.diag().contains("sd-b=empty"));
    assert!(w.insert_card(2, &a).is_err());
    let mut mk4 = open("coldcard-mk4", &img).expect("board builds");
    assert_eq!(mk4.card_slots(), 1);
    assert!(mk4.external_power(false).is_err());
    assert!(mk4.show_code(b"hello").is_err());
}

/// A stock Q factory image boots its bootloader, which provisions both
/// secure elements, writes the pairing secret and powers off for a replug;
/// the second boot draws "Verifying..." in the amber of the stock palette.
/// Runs only with `WLTEMU_Q1_FACTORY_DFU`.
#[test]
fn a_stock_q_bootloader_provisions_replugs_and_draws_amber() {
    let Some(path) = std::env::var_os("WLTEMU_Q1_FACTORY_DFU") else {
        return;
    };
    let img = std::fs::read(path).unwrap();
    let mut w = open("coldcard-q1", &img).unwrap();
    for _ in 0..65 {
        w.run_for(100_000_000).unwrap();
    }
    let f = w.frame();
    assert!(f.rgba.chunks(4).any(|p| p[0] > 64), "blank: {}", w.diag());
    // The stock picture is amber on black (hw-reference display.md): red and
    // green climb together and blue stays near zero. A pixel stream that
    // lands a byte off shows up as blue.
    assert!(
        f.rgba.chunks(4).all(|p| p[2] <= 8 && p[1] <= p[0]),
        "false colours on the Q's screen"
    );
    let d = w.diag();
    assert!(d.contains("secrets=ok"), "{d}");
    assert!(d.contains("replugs=1"), "{d}");
}

/// On its first boot after the replug a stock Q factory image finds the
/// GPU co-processor (the STM32C011) blank in ST's ROM bootloader, programs
/// it over I2C (AN4221) and starts it, and the C011 then runs the GPU
/// firmware: rsemu 0.0.29 (#192, #193) and G_RESET wired to its NRST
/// (#186). Runs only with `WLTEMU_Q1_FACTORY_DFU`.
#[test]
fn a_stock_q_programs_and_starts_its_gpu() {
    let Some(path) = std::env::var_os("WLTEMU_Q1_FACTORY_DFU") else {
        return;
    };
    let img = std::fs::read(path).unwrap();
    let mut w = open("coldcard-q1", &img).unwrap();
    for _ in 0..250 {
        w.run_for(100_000_000).unwrap();
        if w.diag().contains("gpu=app") {
            return;
        }
    }
    panic!("the GPU never ran its firmware: {}", w.diag());
}
