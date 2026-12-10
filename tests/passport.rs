//! The Passport Founder's Edition board: it composes, realizes, starts the
//! firmware from its own vector table (direct boot), and takes input.
//!
//! Firmware is never committed (CLAUDE.md), so the CI test boots a synthetic
//! image: an `SSAP` header around a vector table and a loop. A published
//! image (`v<version>-founders-passport.bin` from
//! github.com/Foundation-Devices/passport2) can be pointed at with
//! `WLTEMU_PASSPORT_BIN`; `WLTEMU_PASSPORT_MS` sets how long it runs
//! (default 2 s of virtual time), `WLTEMU_PASSPORT_PNG` where its last
//! screen goes, and `WLTEMU_PASSPORT_PEEK=0xADDR+0xLEN,...` words to dump.
//! Bring-up aids: `WLTEMU_PASSPORT_STATE` continues from a save state of the
//! release, `WLTEMU_PASSPORT_SAVE` writes one at the end,
//! `WLTEMU_PASSPORT_KEYS=<ms>:<label>,...` presses keys (150 ms) that many ms
//! into the run, and `WLTEMU_PASSPORT_FRAMES=<dir>` saves every new screen.

#![cfg(feature = "passport")]

use wltemu::wallet::passport::open_board;
use wltemu::wallet::{CameraImage, InputEvent, Wallet};

/// A Passport image whose code is `code`, linked at 0x08020800.
fn image(code: &[u8]) -> Vec<u8> {
    let mut f = vec![0u8; 0x800];
    f[..4].copy_from_slice(b"SSAP");
    f[8..20].copy_from_slice(b"Dec 06, 2026");
    f[0x16..0x1b].copy_from_slice(b"0.0.1");
    f[0x1e..0x22].copy_from_slice(&(code.len() as u32).to_le_bytes());
    f.extend_from_slice(code);
    f
}

#[test]
fn the_firmware_starts_from_its_own_vector_table() {
    // SP at the top of the AXI SRAM, reset handler a `b .` at 0x08020840.
    let mut code = vec![0u8; 0x44];
    code[0..4].copy_from_slice(&0x2408_0000u32.to_le_bytes());
    code[4..8].copy_from_slice(&0x0802_0841u32.to_le_bytes());
    code[0x40..0x42].copy_from_slice(&[0xfe, 0xe7]);
    let mut w = open_board(&image(&code)).expect("board builds");
    w.run_for(2_000_000).expect("runs");
    let d = w.diag();
    assert!(d.contains("pc=0x08020840"), "{d}");
    assert!(d.contains("fw=0.0.1"), "{d}");
    let f = w.frame();
    assert_eq!((f.width, f.height), (230, 303));
    // The header and the code are where the image says.
    assert_eq!(w.peek32(0x0802_0000), Some(u32::from_le_bytes(*b"SSAP")));
    assert_eq!(w.peek32(0x0802_0804), Some(0x0802_0841));
    // Every key and the camera take input.
    for index in 0..18 {
        w.input(InputEvent::Button { index, down: true });
    }
    w.camera(CameraImage::grey(2, 2, vec![0, 255, 255, 0]))
        .expect("the board has a camera");
    w.run_for(1_000_000).expect("runs with keys down");
    // The MCU's RNG and the secure element.
    assert_eq!(w.entropy().len(), 2);
}

#[test]
fn the_scenarios_parse() {
    let inc = |name: &str| -> Result<String, String> {
        Ok(match name {
            "setup.inc" => include_str!("../scenarios/passport/setup.inc"),
            "abandon.inc" => include_str!("../scenarios/passport/abandon.inc"),
            "about.inc" => include_str!("../scenarios/passport/about.inc"),
            "address.inc" => include_str!("../scenarios/passport/address.inc"),
            _ => return Err(format!("no {name}")),
        }
        .into())
    };
    for text in [
        include_str!("../scenarios/passport/onboarding.wlt"),
        include_str!("../scenarios/passport/restore.wlt"),
        include_str!("../scenarios/passport/passphrase.wlt"),
        include_str!("../scenarios/passport/sign-psbt.wlt"),
        include_str!("../scenarios/passport/sign-qr.wlt"),
    ] {
        wltemu::drive::script::parse_with(text, &mut |name| inc(name)).expect("parses");
    }
}

#[test]
fn a_truncated_image_is_refused() {
    let mut img = image(&[0u8; 16]);
    img.pop();
    assert!(open_board(&img).is_err());
}

/// A published release, when `WLTEMU_PASSPORT_BIN` names one.
#[test]
fn a_release_runs() {
    let Some(path) = std::env::var_os("WLTEMU_PASSPORT_BIN") else {
        return;
    };
    let bytes = std::fs::read(path).expect("WLTEMU_PASSPORT_BIN");
    let ms: u64 = std::env::var("WLTEMU_PASSPORT_MS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(2_000);
    let mut w = open_board(&bytes).expect("board builds");
    if let Some(state) = std::env::var_os("WLTEMU_PASSPORT_STATE") {
        // A board built directly has no image identity, so the board
        // section is loaded as it is: a state of this image from `wltemu
        // script` (`state save`) or from this test.
        let file = std::fs::read(state).expect("WLTEMU_PASSPORT_STATE");
        let file = wltemu::wallet::state::StateFile::decode(&file).expect("a save state");
        let board = file.section("board").expect("a board section");
        w.load_board(board).expect("loads");
    }
    let labels = [
        "1", "2", "3", "4", "5", "6", "7", "8", "9", "0", "up", "down", "left", "right", "back",
        "select", "fn", "power",
    ];
    let keys: Vec<(u64, u8)> = std::env::var("WLTEMU_PASSPORT_KEYS")
        .ok()
        .map(|v| {
            v.split(',')
                .map(|k| {
                    let (at, key) = k.split_once(':').expect("<ms>:<label>");
                    let index = labels.iter().position(|l| *l == key).expect("a key label");
                    (at.parse().expect("ms"), index as u8)
                })
                .collect()
        })
        .unwrap_or_default();
    // `WLTEMU_PASSPORT_QR=<ms>:<file>`: from that many ms in, the lines of
    // the file (QR texts, an animated code's parts) are held in front of
    // the camera in turn, 400 ms each, round and round.
    let qr: Option<(u64, Vec<String>)> = std::env::var("WLTEMU_PASSPORT_QR").ok().map(|v| {
        let (at, file) = v.split_once(':').expect("<ms>:<file>");
        let text = std::fs::read_to_string(file).expect("WLTEMU_PASSPORT_QR file");
        let lines = text.lines().filter(|l| !l.is_empty()).map(String::from);
        (at.parse().expect("ms"), lines.collect())
    });
    let mut done = 0;
    let mut shown = u64::MAX;
    while done < ms {
        if let Some((at, parts)) = &qr
            && done >= *at
            && !parts.is_empty()
            && (done - at) % 400 < 50
        {
            let part = &parts[((done - at) / 400) as usize % parts.len()];
            let symbol = wltemu::drive::qr::encode_auto(part.as_bytes(), wltemu::drive::qr::Ecc::M)
                .expect("a QR code");
            let grey = wltemu::drive::qr::render(&symbol, 640, 480);
            w.camera(CameraImage::grey(640, 480, grey))
                .expect("the board has a camera");
        }
        for &(at, index) in &keys {
            if at == done {
                w.input(InputEvent::Button { index, down: true });
                w.run_for(150_000_000).expect("runs");
                w.input(InputEvent::Button { index, down: false });
            }
        }
        w.run_for(50_000_000).expect("runs");
        done += 50;
        if std::env::var_os("WLTEMU_PASSPORT_TRACE").is_some() {
            eprintln!("{done:>6} ms gen={} {}", w.frame().generation, w.diag());
        }
        if let Some(dir) = std::env::var_os("WLTEMU_PASSPORT_FRAMES") {
            let f = w.frame();
            if f.generation != shown {
                shown = f.generation;
                let png = wltemu::drive::png::encode(f.width.into(), f.height.into(), f.rgba);
                std::fs::write(
                    std::path::Path::new(&dir).join(format!("{done:06}.png")),
                    png,
                )
                .expect("write PNG");
            }
        }
    }
    if let Some(out) = std::env::var_os("WLTEMU_PASSPORT_SAVE") {
        let state = wltemu::wallet::state::save(&w, &[]).expect("a save state");
        std::fs::write(out, state).expect("write the save state");
    }
    if let Ok(list) = std::env::var("WLTEMU_PASSPORT_PEEK") {
        for item in list.split(',') {
            let (base, len) = item.split_once('+').unwrap_or((item, "0x4"));
            let p = |s: &str| u32::from_str_radix(s.trim_start_matches("0x"), 16).unwrap();
            let (base, len) = (p(base), p(len));
            for a in (base..base + len).step_by(4) {
                eprintln!("{a:#010x}: {:x?}", w.peek32(a));
            }
        }
    }
    let (enabled, pending, systick) = w.interrupts();
    eprintln!("exceptions enabled {enabled:08x?} pending {pending:08x?} SysTick CSR {systick:#x}");
    eprintln!("{}", String::from_utf8_lossy(w.uart_log()));
    eprintln!("{}", w.diag());
    // The MCU's RNG, then the SE: a random `Nonce` counts a draw, so the
    // SE's count says whether the firmware's commands reach the part.
    eprintln!("entropy (rng, se): {:?}", w.entropy());
    if let Some(out) = std::env::var_os("WLTEMU_PASSPORT_PNG") {
        let f = w.frame();
        let png = wltemu::drive::png::encode(f.width.into(), f.height.into(), f.rgba);
        std::fs::write(out, png).expect("write PNG");
    }
}
