//! The Coldcard boards' host I/O on synthetic firmware: the microSD card
//! (insert, read back, eject, the card-detect switch) and the USB host.
//!
//! The firmware is a hand-assembled loop that reads SD_SW (PA9) and spins at
//! one of two addresses, so the core's PC says what the switch reads.

#![cfg(all(feature = "coldcard", feature = "fat"))]

use wltemu::fat;
use wltemu::wallet::{Wallet, open};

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

/// Where the loop spins while PA9 reads low (no card) and high (a card).
const ABSENT: core::ops::Range<u32> = 0x0800_010e..0x0800_0116;
const PRESENT: core::ops::Range<u32> = 0x0800_0116..0x0800_0120;

/// A Mk3 whose boot code enables GPIOA (RCC_AHB2ENR.GPIOAEN, RM0351
/// §6.4.16), makes PA9 an input (GPIOA_MODER, §8.4.1: its reset value
/// leaves PA9 analog), and then spins in one of two loops by IDR bit 9.
fn sd_sw_probe() -> Box<dyn Wallet> {
    let code: [u16; 16] = [
        0x4807, // 100: ldr r0, =RCC_AHB2ENR
        0x2101, // 102: movs r1, #1
        0x6001, // 104: str r1, [r0]
        0x4807, // 106: ldr r0, =GPIOA_MODER
        0x4907, // 108: ldr r1, =0xABF3FFFF (PA9 input)
        0x6001, // 10a: str r1, [r0]
        0x3010, // 10c: adds r0, #16 (GPIOA_IDR)
        0x6801, // 10e: absent: ldr r1, [r0]
        0x0589, // 110: lsls r1, r1, #22 (bit 9 to N)
        0xd400, // 112: bmi present
        0xe7fb, // 114: b absent
        0x6801, // 116: present: ldr r1, [r0]
        0x0589, // 118: lsls r1, r1, #22
        0xd5f8, // 11a: bpl absent
        0xe7fb, // 11c: b present
        0xbf00, // 11e: nop
    ];
    let mut boot = vec![0xFFu8; 0x12c];
    boot[0..4].copy_from_slice(&0x2001_8000u32.to_le_bytes());
    boot[4..8].copy_from_slice(&0x0800_0101u32.to_le_bytes());
    for (i, h) in code.iter().enumerate() {
        boot[0x100 + 2 * i..0x102 + 2 * i].copy_from_slice(&h.to_le_bytes());
    }
    for (i, lit) in [0x4002_104cu32, 0x4800_0000, 0xabf3_ffff]
        .iter()
        .enumerate()
    {
        boot[0x120 + 4 * i..0x124 + 4 * i].copy_from_slice(&lit.to_le_bytes());
    }
    let img = dfuse(&[(0x0800_8000, &[0u8; 16]), (0x0800_0000, &boot)]);
    open("coldcard-mk3", &img).expect("board builds")
}

fn pc(w: &dyn Wallet) -> u32 {
    let d = w.diag();
    let pc = d
        .split_whitespace()
        .find_map(|t| t.strip_prefix("pc="))
        .expect("diag has the pc");
    u32::from_str_radix(pc.trim_start_matches("0x"), 16).unwrap()
}

#[test]
fn a_card_goes_in_is_seen_and_comes_out() {
    let mut w = sd_sw_probe();
    assert_eq!(w.card_slots(), 1);
    // A unit starts with an empty socket: SD_SW reads low.
    assert!(w.card(0).is_none());
    w.run_for(2_000_000).unwrap();
    assert!(ABSENT.contains(&pc(w.as_ref())), "{}", w.diag());
    assert!(w.diag().contains("sd=empty"), "{}", w.diag());

    // Put a card in with a PSBT on it: the switch goes high.
    let mut img = fat::format(8 << 20, "").unwrap();
    fat::write(&mut img, "unsigned.psbt", b"psbt\xff\x01\x02").unwrap();
    w.insert_card(0, &img).unwrap();
    w.run_for(1_000_000).unwrap();
    assert!(PRESENT.contains(&pc(w.as_ref())), "{}", w.diag());
    assert!(w.diag().contains("sd=card"), "{}", w.diag());

    // Read back as it stands: the whole 32 MiB card, the image at its start.
    let card = w.card(0).expect("a card is in");
    assert_eq!(card.len(), 32 << 20);
    assert_eq!(&card[..img.len()], &img[..]);
    assert!(card[img.len()..].iter().all(|&b| b == 0));
    assert_eq!(
        fat::read(&card, "unsigned.psbt").unwrap(),
        b"psbt\xff\x01\x02"
    );

    // A replug keeps the card where it is.
    w.power_cycle().unwrap();
    w.run_for(2_000_000).unwrap();
    assert!(PRESENT.contains(&pc(w.as_ref())), "{}", w.diag());

    // Out it comes, with its bytes, and the switch drops.
    let out = w.eject_card(0).unwrap();
    assert_eq!(out, card);
    assert!(w.card(0).is_none());
    w.run_for(1_000_000).unwrap();
    assert!(ABSENT.contains(&pc(w.as_ref())), "{}", w.diag());
    assert!(w.eject_card(0).is_err(), "nothing left to eject");
}

#[test]
fn a_card_too_big_for_the_socket_is_refused() {
    let mut w = sd_sw_probe();
    let too_big = vec![0u8; (32 << 20) + 512];
    assert!(w.insert_card(0, &too_big).is_err());
    assert!(w.card(0).is_none());
    assert!(w.insert_card(1, &[0u8; 512]).is_err(), "one slot");
    // A full-size card is fine.
    w.insert_card(0, &fat::format(fat::DEFAULT_CARD, "x").unwrap())
        .unwrap();
    assert!(w.card(0).is_some());
}

#[test]
fn usb_is_unplugged_until_the_firmware_connects() {
    // The loop never touches the OTG core, so nothing is on the bus: the
    // host waits, and a bridge would say no device is there.
    let mut w = sd_sw_probe();
    w.run_for(3_000_000).unwrap();
    assert!(!w.usb_ready());
    assert!(w.diag().contains("usb=detached"), "{}", w.diag());
    w.usb_send(&[0u8; 64]);
    w.run_for(1_000_000).unwrap();
    assert!(w.usb_take().is_empty());
}
