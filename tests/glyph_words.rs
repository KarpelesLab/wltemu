//! The glyph splitter on real screens: backup words a firmware drew, given
//! by the person running the test (screens are renders of vendor fonts and
//! stay out of the repository). Skips unless `WLTEMU_GLYPH_WORDS` names
//! them:
//!
//! ```sh
//! WLTEMU_GLYPH_WORDS="/path/word-1st.png=hello;/path/word-2nd.png=gaze;..." \
//!   cargo test --test glyph_words -- --nocapture
//! ```
//!
//! `WLTEMU_GLYPH_REGION` (default `0,26,128,24`, a Trezor One's large seed
//! word before 1.10) is where the word sits; `WLTEMU_GLYPH_TEACH`
//! (comma-separated words, default the first half) the words a font is
//! taught from. It then reads the other words; every one whose letters were
//! taught must read right. The same again with each word's letters pushed
//! together into one blob: read by splitting, and taught letter by letter
//! with `[a:W b]` cuts. `WLTEMU_GLYPH_FONT` (a font file, only read) is the
//! font teaching starts from, to check that its other faces do not get in
//! the way; an empty font by default.

use wltemu::drive::glyph::{Bitmap, Font, segment};

struct Word {
    word: String,
    bm: Bitmap,
}

fn words() -> Option<Vec<Word>> {
    let list = std::env::var("WLTEMU_GLYPH_WORDS").ok()?;
    let region = std::env::var("WLTEMU_GLYPH_REGION").unwrap_or_else(|_| "0,26,128,24".into());
    let r: Vec<usize> = region
        .split(',')
        .map(|v| v.trim().parse().expect("WLTEMU_GLYPH_REGION: X,Y,W,H"))
        .collect();
    let mut out = Vec::new();
    for entry in list.split([';', '\n']).filter(|e| !e.trim().is_empty()) {
        let (path, word) = entry.trim().rsplit_once('=').expect("path=word");
        let png = std::fs::read(path).unwrap_or_else(|e| panic!("{path}: {e}"));
        let p = wltemu::drive::png::decode(&png).unwrap_or_else(|e| panic!("{path}: {e}"));
        let bm = Bitmap::from_rgba_region(
            p.width as usize,
            p.height as usize,
            &p.rgba,
            r[0],
            r[1],
            r[2],
            r[3],
        );
        out.push(Word {
            word: word.to_string(),
            bm,
        });
    }
    Some(out)
}

/// The word's glyphs side by side with no gap: one blob. With the widths
/// of its glyphs, for `[a:W b]` cuts.
fn pushed_together(bm: &Bitmap) -> (Bitmap, Vec<usize>) {
    let lines = segment(bm);
    assert_eq!(lines.len(), 1, "the region holds one line");
    let l = &lines[0];
    let widths: Vec<usize> = l.glyphs.iter().map(|g| g.bitmap.width).collect();
    let (w, h) = (widths.iter().sum::<usize>() + 4, l.bottom - l.top + 4);
    let mut out = Bitmap {
        width: w,
        height: h,
        ink: vec![false; w * h],
    };
    let mut x = 2;
    for g in &l.glyphs {
        for y in 0..g.bitmap.height {
            for dx in 0..g.bitmap.width {
                if g.bitmap.get(dx, y) {
                    out.ink[(g.y - l.top + 2 + y) * w + x + dx] = true;
                }
            }
        }
        x += g.bitmap.width;
    }
    (out, widths)
}

/// Read the held-out words; (hits, out of, misses that the taught letters
/// cover), printing each.
fn score(font: &Font, held: &[(&Word, Bitmap)], taught: &str, what: &str) -> (usize, usize, usize) {
    let (mut hits, mut covered_misses) = (0, 0);
    for (w, bm) in held {
        let read = font.read(bm).join(" | ");
        let ok = read == w.word;
        let covered = w.word.chars().all(|c| taught.contains(c));
        println!(
            "{what}: {:<10} reads {read:?}{}",
            w.word,
            if ok {
                ""
            } else if covered {
                "  MISS"
            } else {
                "  (letters not taught)"
            }
        );
        hits += usize::from(ok);
        covered_misses += usize::from(!ok && covered);
    }
    println!("{what}: {hits}/{} held-out words read right", held.len());
    (hits, held.len(), covered_misses)
}

#[test]
fn real_words_split_and_learn() {
    let Some(words) = words() else {
        eprintln!("skipped: WLTEMU_GLYPH_WORDS names no screens");
        return;
    };
    let teach: Vec<String> = match std::env::var("WLTEMU_GLYPH_TEACH") {
        Ok(t) => t.split(',').map(|s| s.trim().to_string()).collect(),
        Err(_) => words[..words.len() / 2]
            .iter()
            .map(|w| w.word.clone())
            .collect(),
    };
    let (taught, held): (Vec<&Word>, Vec<&Word>) =
        words.iter().partition(|w| teach.contains(&w.word));
    let letters: String = taught.iter().map(|w| w.word.as_str()).collect();

    let start = match std::env::var("WLTEMU_GLYPH_FONT")
        .ok()
        .filter(|p| !p.is_empty())
    {
        Some(p) => {
            Font::parse(&std::fs::read_to_string(&p).expect("WLTEMU_GLYPH_FONT")).expect("a font")
        }
        None => Font::default(),
    };
    // Taught from the screens as drawn, plain labels.
    let mut font = start.clone();
    for w in &taught {
        font.learn(&w.bm, None, &[&w.word], false)
            .unwrap_or_else(|e| panic!("{}: {e}", w.word));
    }
    let as_drawn: Vec<(&Word, Bitmap)> = held.iter().map(|w| (*w, w.bm.clone())).collect();
    let (_, _, miss) = score(&font, &as_drawn, &letters, "as drawn");
    assert_eq!(miss, 0);

    // Every word pushed into one blob: read by splitting it into the
    // letters taught (a word that is one blob finds its own baseline).
    let together: Vec<(&Word, Bitmap)> = held
        .iter()
        .map(|w| (*w, pushed_together(&w.bm).0))
        .collect();
    let (_, _, miss) = score(&font, &together, &letters, "one blob");
    assert_eq!(miss, 0);

    // A font taught from the blobs, cut letter by letter, reads the
    // screens as drawn.
    let mut cut = start.clone();
    for w in &taught {
        let (bm, widths) = pushed_together(&w.bm);
        let chars: Vec<char> = w.word.chars().collect();
        assert_eq!(
            chars.len(),
            widths.len(),
            "{}: one glyph per letter",
            w.word
        );
        let items: Vec<String> = chars
            .iter()
            .zip(&widths)
            .enumerate()
            .map(|(i, (c, wd))| {
                if i + 1 == chars.len() {
                    c.to_string()
                } else {
                    format!("{c}:{wd}")
                }
            })
            .collect();
        let label = format!("[{}]", items.join(" "));
        cut.learn(&bm, None, &[&label], false)
            .unwrap_or_else(|e| panic!("{label}: {e}"));
    }
    let (_, _, miss) = score(&cut, &as_drawn, &letters, "taught cut");
    assert_eq!(miss, 0);

    // Taught from the blobs with plain labels: a blob splits into the
    // letters known so far and at most one new one. A word with two new
    // letters is refused (and taught as drawn instead, letters apart).
    let mut split = start.clone();
    let mut from_blobs = 0;
    for w in &taught {
        let (bm, _) = pushed_together(&w.bm);
        let before = split.clone();
        match split.learn(&bm, None, &[&w.word], false) {
            Ok(_) => from_blobs += 1,
            Err(e) => {
                assert_eq!(split, before, "a refused label changes nothing");
                println!("taught split: {:<10} refused: {e}", w.word);
                split.learn(&w.bm, None, &[&w.word], false).unwrap();
            }
        }
    }
    println!(
        "taught split: {from_blobs}/{} words taught as one blob",
        taught.len()
    );
    let (_, _, miss) = score(&split, &as_drawn, &letters, "taught split");
    assert_eq!(miss, 0);
}
