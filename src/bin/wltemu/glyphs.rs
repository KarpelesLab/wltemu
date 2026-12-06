//! `wltemu glyphs show|learn`: build a glyph font from emulator renders.
//!
//! ```text
//! wltemu glyphs show  <frame.png|ppm> [--font F]
//! wltemu glyphs learn <font-file> <frame.png|ppm> --text "line 1|line 2" [--line N] [--force] [--name NAME]
//!   both: [--region X,Y,W,H]   only that part of the frame
//!   --text units: a character; {ab} a blob learned whole; [a b] or [a:W b] a blob
//!   learned letter by letter (split by known letters, or cut at the widths)
//! ```
//!
//! Frames come from a scenario's `png` command (or any PPM). `show` prints how
//! the frame segments, line by line, and what the font reads; `learn` labels
//! the glyphs of the frame (or of one line) with the text given, `|`
//! separating lines, and writes the font. See `wltemu::drive::glyph`.

use wltemu::drive::glyph::{Bitmap, Font, segment_pitched};
use wltemu::drive::png;

use super::fw::{take_flag, take_opt};

fn read_frame(path: &str, region: Option<(usize, usize, usize, usize)>) -> Result<Bitmap, String> {
    let b = std::fs::read(path).map_err(|e| format!("{path}: {e}"))?;
    if b.starts_with(b"P6") {
        // Binary PPM: P6 <w> <h> <max> then RGB.
        let mut fields = Vec::new();
        let mut at = 2;
        while fields.len() < 3 {
            while at < b.len() && (b[at].is_ascii_whitespace() || b[at] == b'#') {
                if b[at] == b'#' {
                    while at < b.len() && b[at] != b'\n' {
                        at += 1;
                    }
                }
                at += 1;
            }
            let s = at;
            while at < b.len() && b[at].is_ascii_digit() {
                at += 1;
            }
            fields.push(
                std::str::from_utf8(&b[s..at])
                    .ok()
                    .and_then(|v| v.parse::<usize>().ok())
                    .ok_or(format!("{path}: bad PPM header"))?,
            );
        }
        let (w, h) = (fields[0], fields[1]);
        let px = b
            .get(at + 1..at + 1 + w * h * 3)
            .ok_or(format!("{path}: short PPM"))?;
        let rgba: Vec<u8> = px.chunks(3).flat_map(|p| [p[0], p[1], p[2], 255]).collect();
        return Ok(binarise(w, h, &rgba, region));
    }
    let p = png::decode(&b).map_err(|e| format!("{path}: {e}"))?;
    Ok(binarise(
        p.width as usize,
        p.height as usize,
        &p.rgba,
        region,
    ))
}

/// The whole frame, or a region binarised against its own background, as
/// a scenario reads it.
fn binarise(
    w: usize,
    h: usize,
    rgba: &[u8],
    region: Option<(usize, usize, usize, usize)>,
) -> Bitmap {
    match region {
        Some((x, y, rw, rh)) => Bitmap::from_rgba_region(w, h, rgba, x, y, rw, rh),
        None => Bitmap::from_rgba(w, h, rgba),
    }
}

pub fn main(mut args: Vec<String>) -> Result<(), String> {
    let font_path = take_opt(&mut args, "--font");
    let text = take_opt(&mut args, "--text");
    let line = take_opt(&mut args, "--line")
        .map(|l| l.parse::<usize>().map_err(|_| "--line wants a number"))
        .transpose()?;
    let force = take_flag(&mut args, "--force");
    let name = take_opt(&mut args, "--name");
    // `--region X,Y,W,H`: only that part of the frame (as a scenario's
    // `region` conditions and `capture ... region` read it).
    let region = match take_opt(&mut args, "--region") {
        Some(r) => {
            let v: Vec<usize> = r.split(',').filter_map(|n| n.trim().parse().ok()).collect();
            match v[..] {
                [x, y, w, h] => Some((x, y, w, h)),
                _ => return Err("--region wants X,Y,W,H".into()),
            }
        }
        None => None,
    };
    let read_frame = |p: &str| read_frame(p, region);
    match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["show", frame] => {
            let bm = read_frame(frame)?;
            let font = match &font_path {
                Some(p) => Some(Font::parse(&std::fs::read_to_string(p).map_err(|e| format!("{p}: {e}"))?)?),
                None => None,
            };
            for (i, l) in segment_pitched(&bm, font.as_ref().map_or(0, |f| f.pitch)).iter().enumerate() {
                let read = font.as_ref().map(|f| f.read_line(l)).unwrap_or_default();
                println!(
                    "line {i}: rows {}..{}, {} glyphs{}",
                    l.top,
                    l.bottom,
                    l.glyphs.len(),
                    if font.is_some() { format!(", reads {read:?}") } else { String::new() }
                );
                let x0 = l.glyphs.first().map_or(0, |g| g.x);
                let x1 = l.glyphs.last().map_or(0, |g| g.x + g.bitmap.width);
                // Each glyph's columns (from the line's first, as drawn
                // below), width, and reading: what `[a:W b]` cuts need.
                let boxes: Vec<String> = l
                    .glyphs
                    .iter()
                    .map(|g| {
                        let r = font
                            .as_ref()
                            .map(|f| format!("={:?}", f.read_glyph(g).unwrap_or_else(|| "?".into())))
                            .unwrap_or_default();
                        format!("{}+{}{r}", g.x - x0, g.bitmap.width)
                    })
                    .collect();
                println!("  glyphs (x+width): {}", boxes.join(" "));
                for row in bm.crop(x0, l.top, x1 - x0, l.bottom - l.top).rows() {
                    println!("  {}", row.replace('.', " "));
                }
            }
            Ok(())
        }
        ["learn", fontfile, frame] => {
            let bm = read_frame(frame)?;
            let mut font = match std::fs::read_to_string(fontfile) {
                Ok(t) => Font::parse(&t).map_err(|e| format!("{fontfile}: {e}"))?,
                Err(_) => Font::default(),
            };
            if let Some(n) = name {
                font.name = n;
            }
            let text = text.ok_or("learn wants --text \"line 1|line 2\"")?;
            let labels: Vec<&str> = text.split('|').collect();
            let added = font.learn(&bm, line, &labels, force)?;
            std::fs::write(fontfile, font.to_text()).map_err(|e| format!("{fontfile}: {e}"))?;
            eprintln!(
                "{fontfile}: {added} new glyphs, {} in all, space = {} columns",
                font.glyphs.len(),
                font.space
            );
            Ok(())
        }
        _ => Err("usage:\n  wltemu glyphs show <frame.png|ppm> [--font F]\n  wltemu glyphs learn <font> <frame.png|ppm> --text \"line 1|line 2\" [--line N] [--force] [--name NAME]\n  (both take --region X,Y,W,H)".into()),
    }
}
