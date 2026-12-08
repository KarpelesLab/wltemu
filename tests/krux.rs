//! Krux on the M5StickV: the board realizes, and the boot ROM checks and
//! starts the image a kfpkg puts at flash address 0 (Kboot, on a release).
//!
//! Firmware is never committed (CLAUDE.md), so the CI test boots a synthetic
//! kfpkg whose application is one RISC-V instruction. A published release
//! (`krux-v<version>.zip` from github.com/selfcustody/krux) can be pointed at
//! with `WLTEMU_KRUX_ZIP`; `WLTEMU_KRUX_MS` sets how long it runs (default
//! 30 s of virtual time) and `WLTEMU_KRUX_PNG` where its last screen goes;
//! `WLTEMU_KRUX_STATE`, `WLTEMU_KRUX_KEYS` and `WLTEMU_KRUX_FRAMES` (see
//! [`a_release_boots`]) are bring-up aids.

#![cfg(feature = "krux")]

use wltemu::wallet::krux::open_board;
use wltemu::wallet::{CameraImage, InputEvent, Wallet};

/// A stored-only zip of `files`.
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
    let mut out = Vec::new();
    let mut dir = Vec::new();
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

#[test]
fn the_rom_starts_the_kfpkg_bootloader() {
    // `j .` at 0x80000000: the ROM loads the image at flash address 0.
    let app = 0x0000_006fu32.to_le_bytes();
    let list = br#"{"version":"0.1.1","files":[
        {"address":0,"bin":"bootloader_lo.bin","sha256Prefix":true},
        {"address":524288,"bin":"firmware.bin","sha256Prefix":true}]}"#;
    let pkg = zip(&[
        ("flash-list.json", list),
        ("bootloader_lo.bin", &app),
        ("firmware.bin", &app),
    ]);
    // The same package as a release zip carries it.
    let rel = zip(&[("krux-v0.0.1/maixpy_m5stickv/kboot.kfpkg", &pkg)]);
    for image in [&pkg, &rel] {
        let mut w = open_board("krux-m5stickv", image).expect("board builds");
        w.run_for(5_000_000).expect("runs");
        let d = w.diag();
        assert!(d.contains("hart0 pc=0x80000000 "), "{d}");
        let f = w.frame();
        assert_eq!((f.width, f.height), (135, 240));
        // The buttons, the power key and the camera all take input.
        for index in 0..3 {
            w.input(InputEvent::Button { index, down: true });
        }
        w.camera(CameraImage::grey(2, 2, vec![0, 255, 255, 0]))
            .expect("the board has a camera");
        w.run_for(1_000_000).expect("runs with keys down");
    }
    // A release without this board is the wrong model.
    let other = zip(&[("krux-v0.0.1/maixpy_dock/kboot.kfpkg", &pkg)]);
    assert!(open_board("krux-m5stickv", &other).is_err());
    assert!(open_board("krux-amigo", &other).is_err());

    // The Maix Amigo: rsemu's `maix-amigo`, the same chain from its own
    // directory of the release; the 320 x 480 ILI9486, three buttons and
    // the touch panel.
    let rel = zip(&[("krux-v0.0.1/maixpy_amigo/kboot.kfpkg", &pkg)]);
    let mut w = open_board("krux-amigo", &rel).expect("board builds");
    w.run_for(5_000_000).expect("runs");
    let d = w.diag();
    assert!(d.contains("hart0 pc=0x80000000 "), "{d}");
    let f = w.frame();
    assert_eq!((f.width, f.height), (320, 480));
    for index in 0..3 {
        w.input(InputEvent::Button { index, down: true });
    }
    w.input(InputEvent::Touch {
        x: 160,
        y: 240,
        down: true,
    });
    w.camera(CameraImage::grey(2, 2, vec![0, 255, 255, 0]))
        .expect("the board has a camera");
    w.run_for(1_000_000).expect("runs with keys down");
}

#[test]
fn the_scenarios_parse() {
    let inc = |name: &str| -> Result<String, String> {
        Ok(match name {
            "boot.inc" => include_str!("../scenarios/krux/boot.inc"),
            "words-abandon.inc" => include_str!("../scenarios/krux/words-abandon.inc"),
            "load-abandon.inc" => include_str!("../scenarios/krux/load-abandon.inc"),
            "sign-start.inc" => include_str!("../scenarios/krux/sign-start.inc"),
            "sign-review.inc" => include_str!("../scenarios/krux/sign-review.inc"),
            _ => return Err(format!("no {name}")),
        }
        .into())
    };
    for text in [
        include_str!("../scenarios/krux/restore-camera.wlt"),
        include_str!("../scenarios/krux/sign-psbt.wlt"),
        include_str!("../scenarios/krux/sign-psbt-bbqr.wlt"),
        include_str!("../scenarios/krux/sign-psbt-ur.wlt"),
        include_str!("../scenarios/krux/new-mnemonic-camera.wlt"),
        include_str!("../scenarios/krux/passphrase.wlt"),
        include_str!("../scenarios/krux/load-abandon.inc"),
        include_str!("../scenarios/passport/restore.wlt"),
    ] {
        wltemu::drive::script::parse_with(text, &mut |name| inc(name)).expect("parses");
    }

    // The Maix Amigo's, which tap the touch panel.
    let amigo = |name: &str| -> Result<String, String> {
        Ok(match name {
            "boot.inc" => include_str!("../scenarios/krux-amigo/boot.inc"),
            "words-abandon.inc" => include_str!("../scenarios/krux-amigo/words-abandon.inc"),
            "load-abandon.inc" => include_str!("../scenarios/krux-amigo/load-abandon.inc"),
            "address.inc" => include_str!("../scenarios/krux-amigo/address.inc"),
            "sign-start.inc" => include_str!("../scenarios/krux-amigo/sign-start.inc"),
            "sign-review.inc" => include_str!("../scenarios/krux-amigo/sign-review.inc"),
            _ => return Err(format!("no {name}")),
        }
        .into())
    };
    for text in [
        include_str!("../scenarios/krux-amigo/restore-camera.wlt"),
        include_str!("../scenarios/krux-amigo/sign-psbt.wlt"),
        include_str!("../scenarios/krux-amigo/sign-psbt-bbqr.wlt"),
        include_str!("../scenarios/krux-amigo/sign-psbt-ur.wlt"),
        include_str!("../scenarios/krux-amigo/new-mnemonic-camera.wlt"),
        include_str!("../scenarios/krux-amigo/new-mnemonic-dice.wlt"),
        include_str!("../scenarios/krux-amigo/passphrase.wlt"),
    ] {
        wltemu::drive::script::parse_with(text, &mut |name| amigo(name)).expect("parses");
    }
}

/// A published release, when `WLTEMU_KRUX_ZIP` names one.
#[test]
fn a_release_boots() {
    let Some(path) = std::env::var_os("WLTEMU_KRUX_ZIP") else {
        return;
    };
    let bytes = std::fs::read(path).expect("WLTEMU_KRUX_ZIP");
    let ms: u64 = std::env::var("WLTEMU_KRUX_MS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(30_000);
    // `WLTEMU_KRUX_MODEL=krux-amigo`: another board of the release.
    let model = std::env::var("WLTEMU_KRUX_MODEL").unwrap_or_else(|_| "krux-m5stickv".into());
    let labels: &[&str] = if model == "krux-amigo" {
        &["a", "b", "c"]
    } else {
        &["a", "b", "power"]
    };
    let mut w = open_board(&model, &bytes).expect("board builds");
    // `WLTEMU_KRUX_STATE=<file.wltstate>`: continue from a save state of
    // this release (bring-up: the console of a run a scenario reached).
    if let Some(state) = std::env::var_os("WLTEMU_KRUX_STATE") {
        let file = std::fs::read(state).expect("WLTEMU_KRUX_STATE");
        let file = wltemu::wallet::state::StateFile::decode(&file).expect("a save state");
        w.load_board(file.section("board").expect("a board section"))
            .expect("loads");
    }
    // `WLTEMU_KRUX_KEYS=<ms>:<label>,...`: press a button (100 ms) that many
    // ms into the run.
    let keys: Vec<(u64, u8)> = std::env::var("WLTEMU_KRUX_KEYS")
        .ok()
        .map(|v| {
            v.split(',')
                .map(|k| {
                    let (at, key) = k.split_once(':').expect("<ms>:<label>");
                    let index = labels.iter().position(|l| *l == key);
                    (
                        at.parse().expect("ms"),
                        index.expect("a button label") as u8,
                    )
                })
                .collect()
        })
        .unwrap_or_default();
    let mut done = 0;
    let mut shown = u64::MAX;
    while done < ms {
        for &(at, index) in &keys {
            if at == done {
                w.input(InputEvent::Button { index, down: true });
                w.run_for(100_000_000).expect("runs");
                w.input(InputEvent::Button { index, down: false });
            }
        }
        // `WLTEMU_KRUX_STEP=<ns>`: run in slices that short (bring-up).
        let step: u64 = std::env::var("WLTEMU_KRUX_STEP")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(100_000_000);
        for _ in 0..100_000_000 / step {
            w.run_for(step).expect("runs");
        }
        done += 100;
        if std::env::var_os("WLTEMU_KRUX_TRACE").is_some() {
            eprintln!("{done:>6} ms {}", w.diag());
        }
        // `WLTEMU_KRUX_FRAMES=<dir>`: every new screen, as `<ms>.png`.
        if let Some(dir) = std::env::var_os("WLTEMU_KRUX_FRAMES") {
            let f = w.frame();
            if f.generation != shown {
                shown = f.generation;
                let png = wltemu::drive::png::encode(f.width.into(), f.height.into(), f.rgba);
                std::fs::write(std::path::Path::new(&dir).join(format!("{done}.png")), png)
                    .expect("write PNG");
            }
        }
    }
    // `WLTEMU_KRUX_PEEK=0x50000000+0x400,...`: words to dump at the end, a
    // bring-up aid.
    if let Ok(list) = std::env::var("WLTEMU_KRUX_PEEK") {
        for item in list.split(',') {
            let (base, len) = item.split_once('+').unwrap_or((item, "0x8"));
            let p = |s: &str| u64::from_str_radix(s.trim_start_matches("0x"), 16).unwrap();
            let (base, len) = (p(base), p(len));
            for a in (base..base + len).step_by(4) {
                eprintln!("{a:#x}: {:x?}", w.peek32(a));
            }
        }
    }
    eprintln!("{}", String::from_utf8_lossy(w.console()));
    eprintln!("{}", w.diag());
    if let Some(out) = std::env::var_os("WLTEMU_KRUX_PNG") {
        let f = w.frame();
        let png = wltemu::drive::png::encode(f.width.into(), f.height.into(), f.rgba);
        std::fs::write(out, png).expect("write PNG");
    }
}
