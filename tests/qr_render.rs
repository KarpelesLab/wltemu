//! The QR encoder against another one, bit for bit. Generate references
//! with `qrencode` (4.1.1 checked, 2026-12-06: 64 symbols, all four levels,
//! versions 1 to 27) and point `WLTEMU_QR_REF` at them:
//!
//! ```sh
//! for l in L M Q H; do for n in 1 8 15 29 50 78 106 134 200 300 401 520 700 900 1100 1270; do
//!   qrencode -8 -m 0 -l $l -t ASCII -o refs/$l-$n.txt "$(payload $n)"; done; done
//! ```
//!
//! where `payload n` is the first `n` letters of `abc...z` repeated.

use wltemu::drive::qr::{Ecc, encode_with_mask};

/// `abc...` of `len` bytes.
fn payload(len: usize) -> String {
    (0..len).map(|i| (b'a' + (i % 26) as u8) as char).collect()
}

/// With `WLTEMU_QR_REF=<dir>` holding `<level>-<len>.txt`, another
/// encoder's symbol for [`payload`] of `len` bytes as text (`qrencode -8 -m 0
/// -l <level> -t ASCII`, two `#` a dark module), each must equal this
/// encoder's symbol under one of the eight masks.
#[test]
fn symbols_match_another_encoder() {
    let Some(dir) = std::env::var_os("WLTEMU_QR_REF") else {
        return;
    };
    let mut checked = 0;
    for entry in std::fs::read_dir(dir).expect("WLTEMU_QR_REF") {
        let path = entry.expect("entry").path();
        let name = path.file_stem().unwrap().to_string_lossy().into_owned();
        let Some((level, len)) = name.split_once('-') else {
            continue;
        };
        let ecc = match level {
            "L" => Ecc::L,
            "M" => Ecc::M,
            "Q" => Ecc::Q,
            _ => Ecc::H,
        };
        let text = std::fs::read_to_string(&path).expect("read");
        let rows: Vec<Vec<bool>> = text
            .lines()
            .filter(|l| !l.is_empty())
            .map(|l| l.as_bytes().chunks(2).map(|c| c[0] == b'#').collect())
            .collect();
        let data = payload(len.parse().unwrap());
        let matched = (0..8).any(|m| {
            let s = encode_with_mask(data.as_bytes(), ecc, Some(m)).unwrap();
            s.size == rows.len()
                && rows.iter().enumerate().all(|(y, r)| {
                    (0..s.size).all(|x| r.get(x).copied().unwrap_or(false) == s.dark(x, y))
                })
        });
        assert!(matched, "{name}: no mask reproduces the reference symbol");
        checked += 1;
    }
    eprintln!("{checked} symbols match");
}

/// With `WLTEMU_QR_PNG=<dir>` holding PNG pictures of QR codes and, beside
/// each `X.png`, `X.txt` with its payload, the reader must read each. Make
/// them with another encoder, which picks numeric, alphanumeric and byte
/// modes and mixes them (2026-12-07: `qrencode` 4.1.1, all read), and take
/// screens from wallets:
///
/// ```sh
/// qrencode -s 3 -o refs/n.png 0123456789012345678; printf 0123456789012345678 > refs/n.txt
/// qrencode -s 1 -l H -o refs/a.png 'HELLO WORLD $%*+-./:'; printf 'HELLO WORLD $%%*+-./:' > refs/a.txt
/// ```
#[test]
fn the_reader_reads_other_renders() {
    let Some(dir) = std::env::var_os("WLTEMU_QR_PNG") else {
        return;
    };
    let mut checked = 0;
    for entry in std::fs::read_dir(dir).expect("WLTEMU_QR_PNG") {
        let path = entry.expect("entry").path();
        if path.extension().is_none_or(|e| e != "png") {
            continue;
        }
        let want = std::fs::read(path.with_extension("txt")).expect("its .txt");
        let pic = wltemu::drive::png::decode(&std::fs::read(&path).unwrap()).expect("a PNG");
        let got = wltemu::drive::qr::read_rgba(pic.width as usize, pic.height as usize, &pic.rgba)
            .unwrap_or_else(|| panic!("{}: no QR code read", path.display()));
        assert_eq!(got.data, want, "{}", path.display());
        checked += 1;
    }
    eprintln!("{checked} pictures read");
}
