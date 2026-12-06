//! The Coldcard Mk4 and Mk5 boards: they compose, realize and run.
//!
//! Vendor firmware is never committed (CLAUDE.md), so the CI test boots a
//! synthetic image: a DfuSe file shaped like a Mk4 `-factory` image, with an
//! application element and a bootloader element holding a vector table and a
//! loop. A stock factory image can be pointed at with `WLTEMU_MK4_FACTORY_DFU`.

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

/// A Mk4-shaped factory image: the application at 0x08020000 and a
/// bootloader at 0x08000000 whose reset handler is a `b .` at 0x08000100.
fn factory() -> Vec<u8> {
    let mut boot = vec![0xFFu8; 0x104];
    // The Mk4 bootloader's initial MSP, the top of SRAM (platform.md).
    boot[0..4].copy_from_slice(&0x200a_0000u32.to_le_bytes());
    boot[4..8].copy_from_slice(&0x0800_0101u32.to_le_bytes());
    boot[0x100..0x102].copy_from_slice(&[0xfe, 0xe7]);
    dfuse(&[(0x0802_0000, &[0u8; 16]), (0x0800_0000, &boot)])
}

#[test]
fn the_mk4_and_mk5_boards_build_and_run_a_synthetic_image() {
    for model in ["coldcard-mk4", "coldcard-mk5"] {
        let mut w = open(model, &factory()).expect("board builds");
        w.run_for(5_000_000).expect("runs");
        let f = w.frame();
        assert_eq!((f.width, f.height), (128, 64));
        w.input(InputEvent::Button {
            index: 0,
            down: true,
        });
        w.run_for(1_000_000).expect("runs with a key held");
        let d = w.diag();
        assert!(d.contains("pc=0x08000100"), "{model}: {d}");
        // Nothing has provisioned the secrets page: it is erased flash.
        assert!(d.contains("secrets=blank"), "{model}: {d}");
        // One meter per entropy source: the MCU's RNG, SE1, SE2.
        assert_eq!(w.entropy().len(), 3);
        w.power_cycle().expect("replug");
        w.run_for(10_000_000).expect("runs after a replug");
        assert!(w.diag().contains("pc=0x08000100"), "{model}: {}", w.diag());
    }
}

#[test]
fn a_plain_mk4_release_is_refused_with_a_pointer_to_the_factory_image() {
    let img = dfuse(&[(0x0802_0000, &[0u8; 16])]);
    let e = open("coldcard-mk4", &img).unwrap_err().to_string();
    assert!(e.contains("-factory"), "{e}");
}

/// A stock factory image boots its real bootloader, which provisions both
/// secure elements, commits the pairing secret and asks for a replug; wltemu
/// replugs it and the second boot draws "Verifying". Runs only when
/// `WLTEMU_MK4_FACTORY_DFU` names a Mk4/Mk5 `-factory.dfu`.
#[test]
fn a_stock_mk4_bootloader_provisions_replugs_and_verifies() {
    let Some(path) = std::env::var_os("WLTEMU_MK4_FACTORY_DFU") else {
        return;
    };
    let img = std::fs::read(path).unwrap();
    for model in ["coldcard-mk4", "coldcard-mk5"] {
        let mut w = open(model, &img).unwrap();
        for _ in 0..65 {
            w.run_for(100_000_000).unwrap();
        }
        // Mono OLED: lit pixels are the contrast level, which is low on the
        // Mk5's panel (display.md), so any non-black pixel counts.
        let f = w.frame();
        assert!(
            f.rgba.chunks(4).any(|p| p[0] > 32),
            "{model}: the screen is still blank: {}",
            w.diag()
        );
        let d = w.diag();
        assert!(d.contains("secrets=ok"), "{model}: {d}");
        assert!(d.contains("replugs=1"), "{model}: {d}");
    }
}
