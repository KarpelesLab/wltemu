//! Reading text off the screen with glyph templates learned from emulator
//! renders.
//!
//! The firmware's fonts are bitmaps inside the firmware; copying them out of
//! its source or its image is exactly what CLAUDE.md rules out. So the matcher
//! knows no font of its own: a person shows it a frame the emulator drew, says
//! what the text reads (`wltemu glyphs learn`), and it keeps one template per
//! character it saw. Wallet screens are pixel-exact and the emulator is
//! deterministic, so matching is **exact bitmap equality**, which keeps it
//! simple and free of false positives.
//!
//! # Segmentation
//!
//! 1. **Binarise**: the background is the most common colour; a pixel is
//!    *ink* when its brightness differs from the background's by more than a
//!    quarter of the range. A light-on-dark OLED and a dark-on-light LCD read
//!    the same.
//! 2. **Lines**: runs of rows with ink, separated by blank rows. Two runs one
//!    blank row apart, one of them at most 2 rows tall, are one line (the dot
//!    of an `i`, an umlaut); so are two runs two rows apart, one of them at
//!    most 4 rows tall (the same in a font drawn at double size).
//! 3. **Inverted lines**: a line whose bounding box has ink all along its
//!    four edges (a selected menu item drawn as a bar) is inverted inside
//!    that box and segmented again.
//! 4. **Glyphs**: runs of columns with ink inside a line, separated by blank
//!    columns, each cropped to its own ink. Its vertical place is kept as the
//!    distance from its bottom to the line's baseline (the most common glyph
//!    bottom), which tells `-` from `_` and `,` from `'`.
//! 5. **Spaces**: a gap of at least [`Font::space`] blank columns.
//!
//! # Splitting
//!
//! Letters that touch (no blank column between them, a bold face) segment
//! as one blob. A blob no template equals whole is read as a row of
//! templates side by side ([`Font::split`]), found by a depth-first search
//! from its left column:
//!
//! - each piece sits on the baseline at its template's rise, inside the
//!   blob; the next starts where it ends, or (in a font with `overlap N`)
//!   up to N columns earlier, the shared columns' ink ORed;
//! - the pieces' ink must equal the blob's exactly. Only in a face that
//!   shares columns, and only after no exact row is found, may pixels of
//!   the shared columns differ (a letter drawn with its background over
//!   its neighbour's last column), at most one in [`SPLIT_SLACK`] of the
//!   blob's ink; a wrong pixel anywhere else is a wrong letter;
//! - rows are ranked by wrong pixels, then by fewest pieces (a learned
//!   ligature beats its letters). If two rows that read differently rank
//!   the same, the blob stays unknown rather than guessed;
//! - the line's baseline is tried first, then the blob's bottom at each
//!   other rise the font knows (a word that is one blob is its own line,
//!   and its descender's bottom was taken for the baseline);
//! - the search counts the templates it tries and gives up (unknown) past
//!   [`SPLIT_STEPS`]: bounded, and the same on every run.
//!
//! Learning uses the same search to teach letters from a blob: given its
//! letters (`[a b c]`, or plain text with more letters than the line has
//! glyphs), the blob must split into templates of those letters and at
//! most one letter not known yet, whose template is the columns left over;
//! or it is cut at given widths (`[a:W b:W c]`).
//!
//! # Limits
//!
//! A blob that holds two letters not learned yet, or one the font knows by
//! a different bitmap, reads as one unknown glyph, U+FFFD ([`UNKNOWN`]);
//! so does a character made of two column runs (`"`) unless it was learned that way. Two
//! characters with identical bitmaps and baselines (`l` and `I` in some
//! fonts) cannot be told apart: learning refuses the second label unless
//! forced.
//!
//! # File format
//!
//! Plain text, one directive per line, `#` comments:
//!
//! ```text
//! font  coldcard-mk3
//! space 3
//! glyph A 5 7 0 .###. #...# #...# ##### #...# #...# #...#
//! ```
//!
//! `glyph <label> <width> <height> <baseline offset> <rows...>`: each row is
//! `width` characters, `#` ink and `.` background. `<label>` is what the
//! glyph reads as: one character, or several for letters that touch in a
//! bold anti-aliased face (learned with `{ab}` in the text); `\u{XX}` (hex)
//! for whitespace and `\`. `overlap N` (optional, written only when not 0):
//! the columns two touching letters may share when a blob is split. `pitch
//! N` (optional, by hand): the rows from one line of text to the next, for
//! a face set so tight that a descender touches the next line's capitals
//! ([`segment_pitched`]).

use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

/// A binary picture: `true` is ink.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Bitmap {
    /// Width in pixels.
    pub width: usize,
    /// Height in pixels.
    pub height: usize,
    /// Row-major, `width * height`.
    pub ink: Vec<bool>,
}

impl Bitmap {
    /// Binarise an RGBA8888 picture against its most common colour.
    pub fn from_rgba(width: usize, height: usize, rgba: &[u8]) -> Bitmap {
        let luma = |p: &[u8; 4]| (u32::from(p[0]) * 3 + u32::from(p[1]) * 6 + u32::from(p[2])) / 10;
        let mut hist = [0u32; 256];
        let px: Vec<u32> = rgba
            .as_chunks::<4>()
            .0
            .iter()
            .take(width * height)
            .map(|p| luma(p).min(255))
            .collect();
        // The background is the most common colour along the frame's edges:
        // a screen can be mostly light boxes on a dark panel (a Trezor One's
        // word list), where the most common colour overall is the boxes'.
        // Whole frame when it is too small to have edges.
        let edge = |i: usize| {
            let (x, y) = (i % width.max(1), i / width.max(1));
            x == 0 || y == 0 || x + 1 == width || y + 1 == height
        };
        let small = width < 3 || height < 3;
        for (i, &l) in px.iter().enumerate() {
            if small || edge(i) {
                hist[l as usize] += 1;
            }
        }
        let bg = (0..256).max_by_key(|&i| hist[i]).unwrap_or(0) as i32;
        let ink = px.iter().map(|&l| (l as i32 - bg).abs() > 64).collect();
        Bitmap { width, height, ink }
    }

    /// Binarise a rectangle of an RGBA8888 picture against the rectangle's
    /// own background (the most common colour along its edges), so dark
    /// text on a light button reads as ink on a frame whose panel is dark
    /// (anti-aliased fonts on a colour TFT). Clipped to the picture.
    pub fn from_rgba_region(
        width: usize,
        height: usize,
        rgba: &[u8],
        x: usize,
        y: usize,
        w: usize,
        h: usize,
    ) -> Bitmap {
        let mut sub = Vec::with_capacity(w * h * 4);
        for yy in y..y + h {
            for xx in x..x + w {
                if xx < width && yy < height {
                    let i = (yy * width + xx) * 4;
                    sub.extend_from_slice(rgba.get(i..i + 4).unwrap_or(&[0, 0, 0, 255]));
                } else {
                    sub.extend_from_slice(&[0, 0, 0, 255]);
                }
            }
        }
        Bitmap::from_rgba(w, h, &sub)
    }

    /// The pixel at (x, y); outside is background.
    pub fn get(&self, x: usize, y: usize) -> bool {
        x < self.width && y < self.height && self.ink[y * self.width + x]
    }

    /// A rectangle of this bitmap (clipped).
    pub fn crop(&self, x: usize, y: usize, w: usize, h: usize) -> Bitmap {
        let mut ink = Vec::with_capacity(w * h);
        for yy in y..y + h {
            for xx in x..x + w {
                ink.push(self.get(xx, yy));
            }
        }
        Bitmap {
            width: w,
            height: h,
            ink,
        }
    }

    fn row_has_ink(&self, y: usize, x0: usize, x1: usize) -> bool {
        (x0..x1).any(|x| self.get(x, y))
    }

    fn col_has_ink(&self, x: usize, y0: usize, y1: usize) -> bool {
        (y0..y1).any(|y| self.get(x, y))
    }

    /// `#`/`.` rows, for templates and for showing a frame in a terminal.
    pub fn rows(&self) -> Vec<String> {
        (0..self.height)
            .map(|y| {
                (0..self.width)
                    .map(|x| if self.get(x, y) { '#' } else { '.' })
                    .collect()
            })
            .collect()
    }
}

/// One glyph found on the screen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GlyphBox {
    /// Left column.
    pub x: usize,
    /// Top row.
    pub y: usize,
    /// The glyph's ink, cropped.
    pub bitmap: Bitmap,
    /// Rows between the glyph's bottom and its line's baseline (positive:
    /// above the baseline).
    pub rise: i32,
}

impl GlyphBox {
    /// What decides how a font reads it, as bytes: its rise (`i32`), width
    /// and height (`u32` each, little-endian), and its ink, eight pixels a
    /// byte, row-major, the first pixel in the low bit. Not its place.
    pub fn key(&self) -> Vec<u8> {
        let b = &self.bitmap;
        let mut k = Vec::with_capacity(12 + b.ink.len().div_ceil(8));
        k.extend_from_slice(&self.rise.to_le_bytes());
        k.extend_from_slice(&(b.width as u32).to_le_bytes());
        k.extend_from_slice(&(b.height as u32).to_le_bytes());
        for c in b.ink.chunks(8) {
            k.push(
                c.iter()
                    .enumerate()
                    .fold(0, |a, (i, &p)| a | (u8::from(p) << i)),
            );
        }
        k
    }

    /// The glyph a [`GlyphBox::key`] describes, at the origin; `None` for
    /// bytes that are not one.
    pub fn from_key(k: &[u8]) -> Option<GlyphBox> {
        let word = |i: usize| -> Option<[u8; 4]> { k.get(i..i + 4)?.try_into().ok() };
        let rise = i32::from_le_bytes(word(0)?);
        let width = u32::from_le_bytes(word(4)?) as usize;
        let height = u32::from_le_bytes(word(8)?) as usize;
        let n = width.checked_mul(height)?;
        let bits = k.get(12..)?;
        if bits.len() != n.div_ceil(8) {
            return None;
        }
        let ink = (0..n).map(|i| bits[i / 8] >> (i % 8) & 1 == 1).collect();
        Some(GlyphBox {
            x: 0,
            y: 0,
            bitmap: Bitmap { width, height, ink },
            rise,
        })
    }
}

/// One line of glyphs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    /// Top row of the line.
    pub top: usize,
    /// One past its bottom row.
    pub bottom: usize,
    /// Its glyphs, left to right.
    pub glyphs: Vec<GlyphBox>,
}

/// Split a bitmap into lines of glyphs (see the module documentation).
pub fn segment(bm: &Bitmap) -> Vec<Line> {
    segment_pitched(bm, 0)
}

/// [`segment`], for a font whose lines are `pitch` rows apart (0: not
/// known): a band of ink taller than one and a half lines is lines set so
/// close that no blank row separates them (a descender above the next
/// line's capitals), and is taken apart by [`split_by_pitch`].
pub fn segment_pitched(bm: &Bitmap, pitch: usize) -> Vec<Line> {
    let mut out = Vec::new();
    segment_into(bm, 0, bm.width, 0, bm.height, true, pitch, &mut out);
    out.sort_by_key(|l| (l.top, l.glyphs.first().map_or(0, |g| g.x)));
    out
}

/// Lines with no blank row between them, taken apart: the band's ink in
/// 8-connected pieces (a letter, the dot of an `i`), the pieces in order of
/// their top row, and a piece that starts at least two thirds of a `pitch`
/// below the first piece of the current line starts the next one (a
/// line's capitals and its lower case start within a third of a line of
/// each other; the next line's start a whole line lower). Each line is
/// then a bitmap of its own pieces only, so a descender stays with its
/// letter and the letters under it are not cut. `None` when the band holds
/// one line after all.
fn split_by_pitch(
    bm: &Bitmap,
    x0: usize,
    x1: usize,
    top: usize,
    bottom: usize,
    pitch: usize,
) -> Option<Vec<Bitmap>> {
    let w = bm.width;
    let mut seen = alloc::vec![false; bm.ink.len()];
    // (top row, pixels) of each piece.
    let mut pieces: Vec<(usize, Vec<usize>)> = Vec::new();
    for y in top..bottom {
        for x in x0..x1 {
            let i = y * w + x;
            if !bm.ink[i] || seen[i] {
                continue;
            }
            seen[i] = true;
            let mut stack = alloc::vec![i];
            let mut px = Vec::new();
            while let Some(j) = stack.pop() {
                px.push(j);
                let (jx, jy) = (j % w, j / w);
                for ny in jy.saturating_sub(1)..=(jy + 1).min(bottom - 1) {
                    for nx in jx.saturating_sub(1).max(x0)..=(jx + 1).min(x1 - 1) {
                        let k = ny * w + nx;
                        if ny >= top && bm.ink[k] && !seen[k] {
                            seen[k] = true;
                            stack.push(k);
                        }
                    }
                }
            }
            pieces.push((y, px));
        }
    }
    pieces.sort_by_key(|p| p.0);
    let next = (2 * pitch).div_ceil(3);
    let mut lines: Vec<(usize, Bitmap)> = Vec::new();
    for (t, px) in pieces {
        if lines.last().is_none_or(|l| t >= l.0 + next) {
            lines.push((
                t,
                Bitmap {
                    width: bm.width,
                    height: bm.height,
                    ink: alloc::vec![false; bm.ink.len()],
                },
            ));
        }
        let line = &mut lines.last_mut()?.1;
        for j in px {
            line.ink[j] = true;
        }
    }
    (lines.len() > 1).then(|| lines.into_iter().map(|l| l.1).collect())
}

fn bands(bm: &Bitmap, x0: usize, x1: usize, y0: usize, y1: usize) -> Vec<(usize, usize)> {
    let mut runs: Vec<(usize, usize)> = Vec::new();
    let mut start = None;
    for y in y0..=y1 {
        let ink = y < y1 && bm.row_has_ink(y, x0, x1);
        match (ink, start) {
            (true, None) => start = Some(y),
            (false, Some(s)) => {
                runs.push((s, y));
                start = None;
            }
            _ => {}
        }
    }
    // Merge a sliver one blank row from its neighbour (the dot of an `i`,
    // three rows tall in an anti-aliased face), or two rows in a font drawn
    // at double size (a Trezor One's seed words).
    let mut merged: Vec<(usize, usize)> = Vec::new();
    for r in runs {
        if let Some(last) = merged.last_mut()
            && let gap = r.0 - last.1
            && (1..=2).contains(&gap)
            && let sliver = (r.1 - r.0).min(last.1 - last.0)
            && (sliver <= 2 * gap || (gap == 1 && sliver <= 3))
        {
            last.1 = r.1;
            continue;
        }
        merged.push(r);
    }
    merged
}

#[allow(clippy::too_many_arguments)]
fn segment_into(
    bm: &Bitmap,
    x0: usize,
    x1: usize,
    y0: usize,
    y1: usize,
    allow_invert: bool,
    pitch: usize,
    out: &mut Vec<Line>,
) {
    for (top, bottom) in bands(bm, x0, x1, y0, y1) {
        if pitch > 0
            && bottom - top > pitch + pitch / 2
            && let Some(lines) = split_by_pitch(bm, x0, x1, top, bottom, pitch)
        {
            for l in &lines {
                segment_into(l, x0, x1, top, bottom, allow_invert, 0, out);
            }
            continue;
        }
        // Horizontal extent of this band.
        let lx0 = (x0..x1)
            .find(|&x| bm.col_has_ink(x, top, bottom))
            .unwrap_or(x0);
        let lx1 = (x0..x1)
            .rev()
            .find(|&x| bm.col_has_ink(x, top, bottom))
            .map_or(x1, |x| x + 1);
        // A bar's four edges are ink; a line of text's are not.
        let full_row =
            |y: usize| (lx0..lx1).filter(|&x| bm.get(x, y)).count() * 10 >= (lx1 - lx0) * 9;
        let full_col =
            |x: usize| (top..bottom).filter(|&y| bm.get(x, y)).count() * 10 >= (bottom - top) * 9;
        let bar = bottom - top >= 4
            && lx1 - lx0 >= 4
            && full_row(top)
            && full_row(bottom - 1)
            && full_col(lx0)
            && full_col(lx1 - 1);
        if allow_invert && bar {
            // A highlight bar: read what is inside it, inverted.
            let mut inv = bm.crop(lx0, top, lx1 - lx0, bottom - top);
            inv.ink.iter_mut().for_each(|p| *p = !*p);
            let mut sub = Vec::new();
            segment_into(&inv, 0, inv.width, 0, inv.height, false, 0, &mut sub);
            for mut l in sub {
                l.top += top;
                l.bottom += top;
                for g in &mut l.glyphs {
                    g.x += lx0;
                    g.y += top;
                }
                out.push(l);
            }
            continue;
        }
        let mut glyphs = Vec::new();
        let mut start = None;
        for x in lx0..=lx1 {
            let ink = x < lx1 && bm.col_has_ink(x, top, bottom);
            match (ink, start) {
                (true, None) => start = Some(x),
                (false, Some(s)) => {
                    let gy0 = (top..bottom)
                        .find(|&y| bm.row_has_ink(y, s, x))
                        .unwrap_or(top);
                    let gy1 = (top..bottom)
                        .rev()
                        .find(|&y| bm.row_has_ink(y, s, x))
                        .map_or(bottom, |y| y + 1);
                    glyphs.push(GlyphBox {
                        x: s,
                        y: gy0,
                        bitmap: bm.crop(s, gy0, x - s, gy1 - gy0),
                        rise: 0,
                    });
                    start = None;
                }
                _ => {}
            }
        }
        if allow_invert && split_beside_tall(bm, &glyphs, top, bottom, out) {
            continue;
        }
        let baseline = baseline_of(&glyphs).unwrap_or(bottom);
        for g in &mut glyphs {
            g.rise = baseline as i32 - (g.y + g.bitmap.height) as i32;
        }
        out.push(Line {
            top,
            bottom,
            glyphs,
        });
    }
}

/// A band that holds something as tall as the band itself beside other
/// glyphs is two layouts in one: an icon beside two lines of text (a Trezor
/// One's prompt), or several button bars side by side on one row. Split it:
/// each tall glyph becomes its own line (a wide bar is read inverted), and
/// the columns between them are segmented again, where they fall into
/// lines of their own. Only when that changes something (a bar, or text
/// that splits into several lines); a plain line of text is left alone.
/// Text of stacked lines whose letters share columns (no blank column
/// between the icon and two text lines) stays one unreadable band.
fn split_beside_tall(
    bm: &Bitmap,
    glyphs: &[GlyphBox],
    top: usize,
    bottom: usize,
    out: &mut Vec<Line>,
) -> bool {
    let h = bottom - top;
    // As tall as the band and solid top to bottom (no blank row: two
    // letters of stacked lines that share columns have one between them).
    // An icon or a bar is at least half as wide as it is tall; a letter
    // that fills the band (an `l` beside lower case) is not.
    let tall = |g: &GlyphBox| {
        g.bitmap.height == h
            && h >= 4
            && g.bitmap.width * 2 >= h
            && (0..g.bitmap.height).all(|y| g.bitmap.row_has_ink(y, 0, g.bitmap.width))
    };
    // A bar: wide, and its four edges ink (a button, a highlight), not two
    // capitals of a heading that touch.
    let bar = |g: &GlyphBox| {
        let b = &g.bitmap;
        let full_row = |y: usize| (0..b.width).filter(|&x| b.get(x, y)).count() * 10 >= b.width * 9;
        let full_col =
            |x: usize| (0..b.height).filter(|&y| b.get(x, y)).count() * 10 >= b.height * 9;
        tall(g)
            && b.width >= 2 * h
            && full_row(0)
            && full_row(b.height - 1)
            && full_col(0)
            && full_col(b.width - 1)
    };
    if glyphs.len() < 2 || !glyphs.iter().any(tall) {
        return false;
    }
    // Column ranges of the glyphs between tall ones, with how many glyphs
    // each holds: text beside an icon is several glyphs, or one wide blob
    // when its two lines share every column; one narrow glyph in two
    // pieces, a `:`, is not stacked text.
    let mut ranges: Vec<(usize, usize, usize)> = Vec::new();
    let mut cur: Option<(usize, usize, usize)> = None;
    for g in glyphs {
        if tall(g) {
            ranges.extend(cur.take());
        } else {
            let e = g.x + g.bitmap.width;
            cur = Some(cur.map_or((g.x, e, 1), |(s, _, n)| (s, e, n + 1)));
        }
    }
    ranges.extend(cur);
    // Stacked text is lines of letters; marks of two rows or fewer (a
    // closing quote over a full stop, after a tall letter: KeepKey's
    // `word "sheriff".`) are punctuation on one line.
    let stacked = ranges.iter().any(|&(a, b, n)| {
        (n > 1 || b - a >= h)
            && bands(bm, a, b, top, bottom)
                .iter()
                .filter(|(t, e)| e - t > 2)
                .count()
                > 1
    });
    if !stacked && !glyphs.iter().any(bar) {
        return false;
    }
    let mut cur: Option<(usize, usize)> = None;
    let flush = |cur: &mut Option<(usize, usize)>, out: &mut Vec<Line>| {
        if let Some((a, b)) = cur.take() {
            segment_into(bm, a, b, top, bottom, true, 0, out);
        }
    };
    for g in glyphs {
        if bar(g) {
            flush(&mut cur, out);
            segment_into(bm, g.x, g.x + g.bitmap.width, top, bottom, true, 0, out);
        } else if stacked && tall(g) {
            // An icon beside stacked text: a line of its own.
            flush(&mut cur, out);
            out.push(Line {
                top,
                bottom,
                glyphs: alloc::vec![g.clone()],
            });
        } else {
            let e = g.x + g.bitmap.width;
            cur = Some(cur.map_or((g.x, e), |(s, _)| (s, e)));
        }
    }
    flush(&mut cur, out);
    true
}

/// A line's baseline: the most common glyph bottom. On a tie ("plug", or
/// "jump": two descenders, two letters on the line) the descenders are the
/// glyphs that start no higher than the others yet end lower, so the lowest
/// top of each group decides: the group whose lowest top is higher is on
/// the baseline (letters against a `-`); equal lowest tops (the x-height)
/// mean the lower group hangs below it, and the higher bottom wins.
fn baseline_of(glyphs: &[GlyphBox]) -> Option<usize> {
    let mut bottoms: Vec<usize> = glyphs.iter().map(|g| g.y + g.bitmap.height).collect();
    bottoms.sort_unstable();
    bottoms.dedup();
    let ending = |b: usize| glyphs.iter().filter(move |g| g.y + g.bitmap.height == b);
    let best = bottoms.iter().map(|&b| ending(b).count()).max()?;
    bottoms
        .into_iter()
        .filter(|&b| ending(b).count() == best)
        .min_by_key(|&b| (ending(b).map(|g| g.y).max().unwrap_or(b), b))
}

/// A learned glyph.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Template {
    /// What it reads as: one character, or several for a blob of letters
    /// that touch (a bold anti-aliased face: a ligature, as learned).
    pub ch: String,
    /// Its ink.
    pub bitmap: Bitmap,
    /// Its place relative to the baseline.
    pub rise: i32,
}

/// A set of learned glyphs: one font of one firmware, as the emulator draws it.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Font {
    /// A name, for reports.
    pub name: String,
    /// Blank columns that make a space (0: not learned yet; 3 is assumed).
    pub space: usize,
    /// Columns two touching letters may share when a blob is split (a bold
    /// face that draws a letter over its neighbour's last column); 0, the
    /// default, splits only letters that touch side by side. Set by hand
    /// (`overlap N` in the file): more is more ways to misread.
    pub overlap: usize,
    /// Rows from one line of text to the next, for a face set so tight that
    /// no blank row separates its lines ([`segment_pitched`]); 0, the
    /// default, splits lines at blank rows only. Set by hand (`pitch N`).
    pub pitch: usize,
    /// The glyphs.
    pub glyphs: Vec<Template>,
}

/// One unit of a label.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Tok {
    /// The letters, one per template: one for a character or a `{...}`
    /// ligature, several for a `[...]` blob.
    labels: Vec<String>,
    /// `[a:W b:W c]`: the width of each letter but the last.
    widths: Vec<usize>,
    /// A `{...}` or `[...]`: one glyph, never grouped with its neighbours.
    fixed: bool,
    /// A space comes before it.
    spaced: bool,
}

/// A label's units: a character; `{...}` for a blob learned whole (a
/// ligature); `[a b c]` for a blob of touching letters learned one by one,
/// `[a:W b:W c]` cutting it at the widths given.
fn tokens(label: &str) -> Result<Vec<Tok>, String> {
    let mut out = Vec::new();
    let mut pending = false;
    let mut it = label.trim().chars();
    let until = |it: &mut core::str::Chars, close: char| {
        let mut u = String::new();
        loop {
            match it.next() {
                Some(c) if c == close => break,
                Some(x) => u.push(x),
                None => return Err(format!("{label:?}: an unclosed group, wants {close}")),
            }
        }
        if u.trim().is_empty() {
            return Err(format!("{label:?}: an empty group"));
        }
        Ok(u)
    };
    while let Some(c) = it.next() {
        if c.is_whitespace() {
            pending = true;
            continue;
        }
        let tok = match c {
            '{' => Tok {
                labels: alloc::vec![until(&mut it, '}')?],
                widths: Vec::new(),
                fixed: true,
                spaced: pending,
            },
            '[' => {
                let body = until(&mut it, ']')?;
                let (mut labels, mut widths) = (Vec::new(), Vec::new());
                let items: Vec<&str> = body.split_whitespace().collect();
                for (i, item) in items.iter().enumerate() {
                    let mut cs = item.chars();
                    let letter = cs.next().unwrap_or(' ');
                    let rest = cs.as_str();
                    labels.push(letter.to_string());
                    if let Some(w) = rest.strip_prefix(':') {
                        let w: usize = w
                            .parse()
                            .ok()
                            .filter(|&w| w > 0)
                            .ok_or_else(|| format!("{label:?}: {item:?} wants letter:width"))?;
                        if i + 1 == items.len() {
                            return Err(format!(
                                "{label:?}: the last letter of [...] takes the rest, it has no width"
                            ));
                        }
                        widths.push(w);
                    } else if !rest.is_empty() {
                        return Err(format!(
                            "{label:?}: {item:?}: one letter per item in [...], spaces between"
                        ));
                    }
                }
                if !widths.is_empty() && widths.len() + 1 != labels.len() {
                    return Err(format!(
                        "{label:?}: give a width to every letter of [...] but the last, or none"
                    ));
                }
                Tok {
                    labels,
                    widths,
                    fixed: true,
                    spaced: pending,
                }
            }
            c => Tok {
                labels: alloc::vec![c.to_string()],
                widths: Vec::new(),
                fixed: false,
                spaced: pending,
            },
        };
        out.push(tok);
        pending = false;
    }
    Ok(out)
}

/// A line's glyphs as `width@x`, for messages.
fn widths_at(line: &Line) -> String {
    let w: Vec<String> = line
        .glyphs
        .iter()
        .map(|g| format!("{}@{}", g.bitmap.width, g.x))
        .collect();
    w.join(" ")
}

/// Columns `x..x + w` of a blob, cropped to their ink, as a glyph of the
/// same line (`base`: the baseline's row in the blob).
fn piece(g: &GlyphBox, x: usize, w: usize, base: isize) -> Option<GlyphBox> {
    let b = &g.bitmap;
    let y0 = (0..b.height).find(|&y| b.row_has_ink(y, x, x + w))?;
    let y1 = (0..b.height).rev().find(|&y| b.row_has_ink(y, x, x + w))? + 1;
    Some(GlyphBox {
        x: g.x + x,
        y: g.y + y0,
        bitmap: b.crop(x, y0, w, y1 - y0),
        rise: (base - y1 as isize) as i32,
    })
}

/// A glyph label as the file writes it: characters, `\u{XX}` escapes.
fn unescape(s: &str) -> Option<String> {
    let mut out = String::new();
    let mut rest = s;
    while !rest.is_empty() {
        if let Some(r) = rest.strip_prefix("\\u{") {
            let end = r.find('}')?;
            out.push(char::from_u32(u32::from_str_radix(&r[..end], 16).ok()?)?);
            rest = &r[end + 1..];
        } else {
            let c = rest.chars().next()?;
            out.push(c);
            rest = &rest[c.len_utf8()..];
        }
    }
    Some(out)
}

/// The character a glyph that matches no template reads as: U+FFFD, the
/// replacement character, so a step can tell it from a `?` the font knows
/// (`nth` refuses a text holding an unknown glyph, not one ending in a
/// question mark). A `?` in a text condition's needle still matches it
/// ([`super::text_matches`]), as it did when this was a `?`.
pub const UNKNOWN: char = '\u{FFFD}';

/// A split may leave one pixel in this many of the blob's ink wrong (after
/// no exact split was found), all in columns two letters share.
const SPLIT_SLACK: usize = 40;
/// Templates a split may try before giving up: a count, not a clock, so a
/// blob nothing explains costs bounded time and reads the same every run.
const SPLIT_STEPS: usize = 200_000;
/// Most label characters one blob may take when a label is aligned with a
/// line's glyphs.
const MAX_GROUP: usize = 16;

/// One piece of a split blob: a template, or (learning) the one letter not
/// known yet, which is the blob's own ink over its columns.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Place {
    /// The template; `None` for the letter being learned.
    t: Option<usize>,
    /// Left column, in the blob.
    x: usize,
    /// Top row, in the blob.
    y: usize,
    /// Width.
    w: usize,
}

/// How good a split is, best first: wrong pixels, letters not known, pieces.
type Key = (usize, usize, usize);

/// The depth-first search behind [`Font::split`] and label alignment.
struct Solver<'a> {
    font: &'a Font,
    blob: &'a Bitmap,
    /// The baseline's row in the blob (may lie below it).
    base: isize,
    /// Learning: the label of each piece in turn, and one of them may be
    /// a letter not known yet. Reading: any templates, all known.
    slots: Option<&'a [&'a str]>,
    /// Template indices, widest first (fewer pieces are found first).
    order: Vec<usize>,
    /// Most wrong pixels allowed.
    budget: usize,
    /// Most columns neighbouring pieces may share.
    overlap: usize,
    steps: usize,
    best: Option<(Key, Vec<Place>)>,
    /// Another split as good as `best` reads differently.
    tied: bool,
}

impl<'a> Solver<'a> {
    /// Search the splits of `g`, its bottom `rise` rows above the baseline.
    /// `None` when the search ran out of steps.
    fn run(
        font: &'a Font,
        g: &'a GlyphBox,
        rise: i32,
        slots: Option<&'a [&'a str]>,
        budget: usize,
        overlap: usize,
    ) -> Option<Solver<'a>> {
        let mut order: Vec<usize> = (0..font.glyphs.len())
            .filter(|&i| {
                let t = &font.glyphs[i];
                t.bitmap.width > 0
                    && t.bitmap.height > 0
                    && slots.is_none_or(|s| s.contains(&t.ch.as_str()))
            })
            .collect();
        order.sort_by_key(|&i| (core::cmp::Reverse(font.glyphs[i].bitmap.width), i));
        let mut s = Solver {
            font,
            blob: &g.bitmap,
            base: (g.bitmap.height as isize) + rise as isize,
            slots,
            order,
            budget,
            overlap,
            steps: 0,
            best: None,
            tied: false,
        };
        let mut path = Vec::new();
        s.next(&mut path, 0, 0, 0, 0);
        (s.steps <= SPLIT_STEPS).then_some(s)
    }

    /// The best split, unless another reads differently and does as well.
    fn answer(&self) -> Option<Vec<Place>> {
        match &self.best {
            Some((_, p)) if !self.tied => Some(p.clone()),
            _ => None,
        }
    }

    fn text(&self, path: &[Place]) -> String {
        let mut s = String::new();
        for (i, p) in path.iter().enumerate() {
            match (p.t, self.slots) {
                (Some(t), _) => s += &self.font.glyphs[t].ch,
                (None, Some(l)) => s += l[i],
                (None, None) => s.push(UNKNOWN),
            }
        }
        s
    }

    /// What tells two splits apart: their text, and where the unknown
    /// letter lies.
    fn signature(&self, path: &[Place]) -> (String, Vec<(usize, usize)>) {
        let unknown = path
            .iter()
            .filter(|p| p.t.is_none())
            .map(|p| (p.x, p.w))
            .collect();
        (self.text(path), unknown)
    }

    fn bound(&self) -> usize {
        match &self.best {
            Some((k, _)) => k.0.min(self.budget),
            None => self.budget,
        }
    }

    fn ink(&self, p: &Place, cx: usize, cy: usize) -> bool {
        if cx < p.x || cx >= p.x + p.w {
            return false;
        }
        match p.t {
            None => self.blob.get(cx, cy),
            Some(t) => cy >= p.y && self.font.glyphs[t].bitmap.get(cx - p.x, cy - p.y),
        }
    }

    /// Wrong pixels in columns `a..b`, which only the last pieces reach:
    /// their ink ORed, against the blob. Only a column two pieces share may
    /// be wrong (the firmware may draw the second letter's background over
    /// the first's ink); anywhere else a wrong pixel is a wrong letter, and
    /// costs more than any budget.
    fn cols_cost(&self, path: &[Place], a: usize, b: usize) -> usize {
        let near = &path[path.len().saturating_sub(3)..];
        let mut n = 0;
        for cx in a..b {
            let shared = near.iter().filter(|p| p.x <= cx && cx < p.x + p.w).count() > 1;
            for cy in 0..self.blob.height {
                if near.iter().any(|p| self.ink(p, cx, cy)) != self.blob.get(cx, cy) {
                    if !shared {
                        return usize::MAX / 2;
                    }
                    n += 1;
                }
            }
        }
        n
    }

    /// Template `t` with its left column at `x`, on the baseline: `None` if
    /// it does not fit in the blob, or puts ink where the blob has none
    /// outside the columns a neighbour may share, or more than `limit` pixels
    /// where the blob has none (wrong whatever its neighbours draw).
    fn place(&mut self, t: usize, x: usize, limit: usize) -> Option<Place> {
        self.steps += 1;
        let tm = &self.font.glyphs[t];
        let (w, h) = (tm.bitmap.width, tm.bitmap.height);
        let top = self.base - tm.rise as isize - h as isize;
        if x + w > self.blob.width || top < 0 || top as usize + h > self.blob.height {
            return None;
        }
        let y = top as usize;
        let mut extra = 0;
        for tx in 0..w {
            // Columns a neighbour may share: ink there may be drawn over.
            let edge = tx < self.overlap || tx + self.overlap >= w;
            for ty in 0..h {
                if tm.bitmap.get(tx, ty) && !self.blob.get(x + tx, y + ty) {
                    extra += 1;
                    if !edge || extra > limit {
                        return None;
                    }
                }
            }
        }
        Some(Place {
            t: Some(t),
            x,
            y,
            w,
        })
    }

    /// After the last piece of `path`: columns before `done` are scored
    /// (`cost`), `unknown` pieces are letters being learned.
    fn go(&mut self, path: &mut Vec<Place>, done: usize, cost: usize, unknown: usize) {
        let Some(&last) = path.last() else { return };
        let width = self.blob.width;
        let end = last.x + last.w;
        if end == width {
            if self.slots.is_none_or(|s| s.len() == path.len()) {
                let c = cost + self.cols_cost(path, done, width);
                if c <= self.bound() {
                    self.offer((c, unknown, path.len()), path);
                }
            }
            return;
        }
        if self.slots.is_some_and(|s| path.len() >= s.len()) {
            return;
        }
        let max_ov = match last.t {
            Some(_) => self.overlap.min(last.w - 1),
            None => 0,
        };
        for ov in 0..=max_ov {
            let nx = end - ov;
            let c = cost + self.cols_cost(path, done, nx);
            if c <= self.bound() {
                self.next(path, nx, ov, c, unknown);
            }
        }
    }

    /// Try every piece that can start at column `nx`.
    fn next(&mut self, path: &mut Vec<Place>, nx: usize, ov: usize, cost: usize, unknown: usize) {
        let slot = self.slots.map(|s| s[path.len()]);
        for i in 0..self.order.len() {
            if self.steps > SPLIT_STEPS || cost > self.bound() {
                return;
            }
            let t = self.order[i];
            if slot.is_some_and(|l| self.font.glyphs[t].ch != l) {
                continue;
            }
            if let Some(p) = self.place(t, nx, self.bound() - cost) {
                path.push(p);
                self.go(path, nx, cost, unknown);
                path.pop();
            }
        }
        // Learning: the one letter not known yet, of any width, touching
        // its neighbours.
        if slot.is_some() && unknown == 0 && ov == 0 {
            for w in 1..=self.blob.width - nx {
                self.steps += 1;
                if self.steps > SPLIT_STEPS {
                    return;
                }
                path.push(Place {
                    t: None,
                    x: nx,
                    y: 0,
                    w,
                });
                self.go(path, nx, cost, 1);
                path.pop();
            }
        }
    }

    fn offer(&mut self, key: Key, path: &[Place]) {
        match &self.best {
            Some((k, _)) if *k < key => {}
            Some((k, p)) if *k == key => {
                if self.signature(p) != self.signature(path) {
                    self.tied = true;
                }
            }
            _ => {
                self.best = Some((key, path.to_vec()));
                self.tied = false;
            }
        }
    }
}

impl Font {
    fn space_gap(&self) -> usize {
        if self.space == 0 { 3 } else { self.space }
    }

    fn find(&self, g: &GlyphBox) -> Option<&str> {
        self.glyphs
            .iter()
            .find(|t| t.rise == g.rise && t.bitmap == g.bitmap)
            .map(|t| t.ch.as_str())
    }

    /// What one segmented glyph reads as: a template equal to it, or else
    /// the letters it splits into (see [`Font::split`]); `None` if neither.
    pub fn read_glyph(&self, g: &GlyphBox) -> Option<String> {
        match self.find(g) {
            Some(t) => Some(t.to_string()),
            None => self.split(g),
        }
    }

    /// Where a blob's bottom may sit, as a rise: the line's baseline
    /// first; then each other rise the font knows, nearest first (a word
    /// that is one blob is its own line, so its bottom, wherever a
    /// descender ends, was taken for the baseline).
    fn rises(&self, g: &GlyphBox) -> Vec<i32> {
        let mut rises: Vec<i32> = self.glyphs.iter().map(|t| t.rise).collect();
        rises.push(g.rise);
        rises.sort_unstable_by_key(|&r| ((r - g.rise).unsigned_abs(), r));
        rises.dedup();
        rises
    }

    /// Read a segmented line as text.
    pub fn read_line(&self, line: &Line) -> String {
        self.read_line_seen(line, &mut |_, _| {})
    }

    /// [`Font::read_line`], telling `seen` what each glyph read as (`None`:
    /// unknown). A line's text is decided by its glyphs' readings and the
    /// font's [`Font::space`]: [`Font::read_seen`].
    fn read_line_seen(&self, line: &Line, seen: &mut dyn FnMut(&GlyphBox, Option<&str>)) -> String {
        let mut s = String::new();
        let mut prev_end: Option<usize> = None;
        for g in &line.glyphs {
            if let Some(e) = prev_end
                && g.x - e >= self.space_gap()
            {
                s.push(' ');
            }
            let r = self.read_glyph(g);
            seen(g, r.as_deref());
            match r {
                Some(t) => s.push_str(&t),
                None => s.push(UNKNOWN),
            }
            prev_end = Some(g.x + g.bitmap.width);
        }
        s
    }

    /// Read a blob of touching letters that no template equals whole, as a
    /// row of templates side by side (module documentation, *Splitting*).
    /// `None` when no row of templates reproduces it, or when two rows that
    /// read differently do equally well.
    pub fn split(&self, g: &GlyphBox) -> Option<String> {
        if self.glyphs.is_empty() || g.bitmap.width < 2 {
            return None;
        }
        let rises = self.rises(g);
        let text = |s: &Solver, p: &[Place]| s.text(p);
        let mut overlaps = alloc::vec![0];
        if self.overlap > 0 {
            overlaps.push(self.overlap);
        }
        for &ov in &overlaps {
            for &r in &rises {
                let s = Solver::run(self, g, r, None, 0, ov)?;
                if let Some(p) = s.answer() {
                    return Some(text(&s, &p));
                }
            }
        }
        // Then, in a face whose letters share columns, allowing a few
        // pixels of those columns to differ; at the line's baseline only.
        let ink = g.bitmap.ink.iter().filter(|&&p| p).count();
        if self.overlap == 0 || ink / SPLIT_SLACK == 0 {
            return None;
        }
        let s = Solver::run(self, g, g.rise, None, ink / SPLIT_SLACK, self.overlap)?;
        s.answer().map(|p| text(&s, &p))
    }

    /// How many glyphs of `bm` this font cannot read (each reads as
    /// [`UNKNOWN`]): what a failed text condition reports, so the font can
    /// be taught them (`wltemu glyphs learn`). A literal `?` the font knows
    /// does not count.
    pub fn unknown_glyphs(&self, bm: &Bitmap) -> usize {
        segment_pitched(bm, self.pitch)
            .iter()
            .flat_map(|l| l.glyphs.iter())
            .filter(|g| self.read_glyph(g).is_none())
            .count()
    }

    /// Every line of text on a bitmap, top to bottom.
    pub fn read(&self, bm: &Bitmap) -> Vec<String> {
        self.read_seen(bm, &mut |_, _| {})
    }

    /// [`Font::read`], telling `seen` what each glyph read as (`None`:
    /// unknown). The segmentation depends on the bitmap and
    /// [`Font::pitch`] only, a glyph's reading on its [`GlyphBox::bitmap`]
    /// and [`GlyphBox::rise`] and the templates, so two fonts of the same
    /// `pitch` and `space` that read every glyph `seen` reports alike read
    /// the bitmap alike (a prefix state relies on it: `drive::script`).
    pub fn read_seen(
        &self,
        bm: &Bitmap,
        seen: &mut dyn FnMut(&GlyphBox, Option<&str>),
    ) -> Vec<String> {
        segment_pitched(bm, self.pitch)
            .iter()
            .map(|l| self.read_line_seen(l, seen))
            .collect()
    }

    /// Learn from `bm`, whose lines read `text` (one entry per segmented
    /// line, or only line `only` when given). Spaces in `text` do not count as
    /// glyphs, but teach the space width. Returns the number of new templates.
    ///
    /// A label has one unit per glyph (a character, `{ab}` for a blob
    /// learned whole, `[a b]` or `[a:W b]` for a blob learned letter by
    /// letter), or more characters than the line has glyphs: then they are
    /// aligned with the glyphs, a blob of touching letters taking several,
    /// so that every blob splits into known templates and at most one new
    /// letter. The alignment that learns the fewest new templates is taken,
    /// and only if no other does as well.
    ///
    /// Refuses, without changing anything, if a line's glyphs cannot be
    /// matched with its text, or (unless `force`) if a glyph is already
    /// known as a different character.
    pub fn learn(
        &mut self,
        bm: &Bitmap,
        only: Option<usize>,
        text: &[&str],
        force: bool,
    ) -> Result<usize, String> {
        let lines = segment_pitched(bm, self.pitch);
        let chosen: Vec<&Line> = match only {
            Some(i) => alloc::vec![lines.get(i).ok_or_else(|| format!(
                "there is no line {i}: the frame has {} lines",
                lines.len()
            ))?],
            None => lines.iter().collect(),
        };
        if chosen.len() != text.len() {
            return Err(format!(
                "the frame has {} text lines, {} labels were given",
                chosen.len(),
                text.len()
            ));
        }
        let mut new = self.clone();
        let (mut gap_in_word, mut gap_at_space) = (0usize, usize::MAX);
        let mut added = 0;
        for (line, label) in chosen.iter().zip(text) {
            // Which units of the label each glyph takes; and which gaps
            // are spaces.
            let toks = tokens(label)?;
            let groups: Vec<(usize, usize)> = if toks.len() == line.glyphs.len() {
                (0..toks.len()).map(|i| (i, i + 1)).collect()
            } else if toks.len() > line.glyphs.len() {
                new.align(line, &toks, label, force)?
            } else {
                return Err(format!(
                    "line at row {} has {} glyphs but {:?} has {} (glyph widths@x: {}; group touching letters as [ab] or {{ab}})",
                    line.top,
                    line.glyphs.len(),
                    label,
                    toks.len(),
                    widths_at(line)
                ));
            };
            for (i, (g, &(a, b))) in line.glyphs.iter().zip(&groups).enumerate() {
                if i > 0 {
                    let prev = &line.glyphs[i - 1];
                    let gap = g.x - (prev.x + prev.bitmap.width);
                    if toks[a].spaced {
                        gap_at_space = gap_at_space.min(gap);
                    } else {
                        gap_in_word = gap_in_word.max(gap);
                    }
                }
                for (c, p) in new.pieces(g, &toks[a..b])? {
                    if new.insert(&c, &p, force)? {
                        added += 1;
                    }
                }
            }
        }
        if gap_at_space != usize::MAX {
            if gap_at_space <= gap_in_word {
                return Err(format!(
                    "a space is {gap_at_space} columns wide but letters are up to {gap_in_word} apart: spaces cannot be told from gaps in this font"
                ));
            }
            // The narrowest space seen, but never inside a word's gaps.
            let lo = gap_in_word + 1;
            new.space = if new.space == 0 {
                gap_at_space.max(lo)
            } else {
                new.space.min(gap_at_space).max(lo)
            };
        }
        *self = new;
        Ok(added)
    }

    /// Add `g` as `c`; `Ok(true)` if it is a new template.
    fn insert(&mut self, c: &str, g: &GlyphBox, force: bool) -> Result<bool, String> {
        let t = Template {
            ch: c.to_string(),
            bitmap: g.bitmap.clone(),
            rise: g.rise,
        };
        match self.find(g).map(str::to_string) {
            Some(k) if k == c => Ok(false),
            Some(k) if !force => Err(format!(
                "the glyph at ({}, {}) is already learned as {k:?}, not {c:?} (identical bitmaps; --force replaces)",
                g.x, g.y
            )),
            Some(_) => {
                self.glyphs
                    .retain(|t| !(t.rise == g.rise && t.bitmap == g.bitmap));
                self.glyphs.push(t);
                Ok(false)
            }
            None => {
                self.glyphs.push(t);
                Ok(true)
            }
        }
    }

    /// The glyphs blob `g` teaches when labelled `toks`, each with its
    /// label: the blob whole for one label; else its pieces, cut at the
    /// widths given or found by splitting it into the labels' known
    /// templates and at most one letter not known yet (the columns left).
    fn pieces(&self, g: &GlyphBox, toks: &[Tok]) -> Result<Vec<(String, GlyphBox)>, String> {
        let labels: Vec<&str> = toks
            .iter()
            .flat_map(|t| t.labels.iter().map(String::as_str))
            .collect();
        if let [one] = labels[..] {
            return Ok(alloc::vec![(one.to_string(), g.clone())]);
        }
        let base = |r: i32| g.bitmap.height as isize + r as isize;
        let at = || format!("the glyph at ({}, {}), {} wide,", g.x, g.y, g.bitmap.width);
        if let [t] = toks
            && !t.widths.is_empty()
        {
            let cut = |r: i32| -> Result<Vec<(String, GlyphBox)>, String> {
                let mut out = Vec::new();
                let mut x = 0;
                for (i, l) in t.labels.iter().enumerate() {
                    let w = match t.widths.get(i) {
                        Some(&w) => w,
                        None => g.bitmap.width.saturating_sub(x),
                    };
                    let p = (w > 0 && x + w <= g.bitmap.width)
                        .then(|| piece(g, x, w, base(r)))
                        .flatten()
                        .ok_or_else(|| format!("{} is narrower than the widths given", at()))?;
                    out.push((l.clone(), p));
                    x += w;
                }
                Ok(out)
            };
            // On the line's baseline, unless a letter already known is
            // found on another (a line that is one blob).
            for r in self.rises(g) {
                let out = cut(r)?;
                if out.iter().any(|(c, p)| self.find(p) == Some(c.as_str())) {
                    return Ok(out);
                }
            }
            return cut(g.rise);
        }
        // The first baseline any split works on.
        let mut found = None;
        for r in self.rises(g) {
            let s = Solver::run(self, g, r, Some(&labels), 0, self.overlap)
                .ok_or_else(|| format!("{} took too long to split; cut it with [a:W b]", at()))?;
            if s.best.is_some() {
                found = Some((s, r));
                break;
            }
        }
        let Some((s, r)) = found else {
            return Err(format!(
                "{} does not split into {:?} with at most one letter not learned yet; cut it with [a:W b]",
                at(),
                labels.concat()
            ));
        };
        match (&s.best, s.tied) {
            (None, _) => Err(format!(
                "{} does not split into {:?} with at most one letter not learned yet; cut it with [a:W b]",
                at(),
                labels.concat()
            )),
            (Some(_), true) => Err(format!(
                "{} splits into {:?} in several ways; cut it with [a:W b]",
                at(),
                labels.concat()
            )),
            (Some((_, path)), false) => Ok(path
                .iter()
                .enumerate()
                .filter(|(_, p)| p.t.is_none())
                .filter_map(|(i, p)| {
                    piece(g, p.x, p.w, base(r)).map(|b| (labels[i].to_string(), b))
                })
                .collect()),
        }
    }

    /// Which units of `toks` each glyph of `line` takes, when there are
    /// more units than glyphs: the alignment that learns the fewest new
    /// templates, if no other does as well (see [`Font::learn`]).
    fn align(
        &self,
        line: &Line,
        toks: &[Tok],
        label: &str,
        force: bool,
    ) -> Result<Vec<(usize, usize)>, String> {
        let (m, n) = (line.glyphs.len(), toks.len());
        // best[j][a]: glyphs j.. taking units a..: (new templates, ways to
        // do as well (at most 2), end of glyph j's units).
        let mut best: Vec<Vec<Option<(usize, usize, usize)>>> =
            alloc::vec![alloc::vec![None; n + 1]; m + 1];
        best[m][n] = Some((0, 1, n));
        for j in (0..m).rev() {
            for a in 0..n {
                let mut cell: Option<(usize, usize, usize)> = None;
                for b in a + 1..=n.min(a + MAX_GROUP) {
                    // Several characters share a glyph only when none is a
                    // group of its own and no space falls between them.
                    if b > a + 1
                        && toks[a..b]
                            .iter()
                            .enumerate()
                            .any(|(k, t)| t.fixed || (k > 0 && t.spaced))
                    {
                        break;
                    }
                    let Some((rest, ways, _)) = best[j + 1][b] else {
                        continue;
                    };
                    let Ok(pieces) = self.pieces(&line.glyphs[j], &toks[a..b]) else {
                        continue;
                    };
                    let mut fresh = 0;
                    let mut clash = false;
                    for (c, p) in &pieces {
                        match self.find(p) {
                            Some(k) if k == c => {}
                            Some(_) if !force => clash = true,
                            _ => fresh += 1,
                        }
                    }
                    if clash {
                        continue;
                    }
                    let cost = rest + fresh;
                    cell = match cell {
                        Some((c, w, e)) if c < cost => Some((c, w, e)),
                        Some((c, w, e)) if c == cost => Some((c, (w + ways).min(2), e)),
                        _ => Some((cost, ways, b)),
                    };
                }
                best[j][a] = cell;
            }
        }
        let hint = format!(
            "glyph widths@x: {}; cut touching letters with [a:W b]",
            widths_at(line)
        );
        match best[0][0] {
            None => Err(format!(
                "line at row {}: {label:?} does not fit its {m} glyphs, each split into known letters and at most one new one ({hint})",
                line.top
            )),
            Some((_, ways, _)) if ways > 1 => Err(format!(
                "line at row {}: {label:?} fits its {m} glyphs in several ways ({hint})",
                line.top
            )),
            Some(_) => {
                let mut out = Vec::new();
                let mut a = 0;
                for row in best.iter().take(m) {
                    let (_, _, b) = row[a].ok_or("alignment lost")?;
                    out.push((a, b));
                    a = b;
                }
                Ok(out)
            }
        }
    }

    /// The font as text (the format in the module documentation).
    pub fn to_text(&self) -> String {
        let mut s = String::from("# wltemu glyph templates, learned from emulator renders\n");
        s += &format!("font  {}\nspace {}\n", self.name, self.space);
        if self.overlap > 0 {
            s += &format!("overlap {}\n", self.overlap);
        }
        if self.pitch > 0 {
            s += &format!("pitch {}\n", self.pitch);
        }
        let mut gl: Vec<&Template> = self.glyphs.iter().collect();
        gl.sort_by_key(|t| (t.ch.clone(), t.rise));
        for t in gl {
            let ch: String =
                t.ch.chars()
                    .map(|c| {
                        if c.is_whitespace() || c == '\\' || c.is_control() {
                            format!("\\u{{{:x}}}", c as u32)
                        } else {
                            c.to_string()
                        }
                    })
                    .collect();
            s += &format!(
                "glyph {ch} {} {} {} {}\n",
                t.bitmap.width,
                t.bitmap.height,
                t.rise,
                t.bitmap.rows().join(" ")
            );
        }
        s
    }

    /// Parse the text format.
    pub fn parse(text: &str) -> Result<Font, String> {
        let mut f = Font::default();
        for (n, line) in text.lines().enumerate() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let err = |m: &str| format!("line {}: {m}", n + 1);
            let mut w = line.split_whitespace();
            match w.next() {
                Some("font") => f.name = w.collect::<Vec<_>>().join(" "),
                Some("space") => {
                    f.space = w
                        .next()
                        .and_then(|v| v.parse().ok())
                        .ok_or_else(|| err("space wants a number"))?
                }
                Some("overlap") => {
                    f.overlap = w
                        .next()
                        .and_then(|v| v.parse().ok())
                        .ok_or_else(|| err("overlap wants a number"))?
                }
                Some("pitch") => {
                    f.pitch = w
                        .next()
                        .and_then(|v| v.parse().ok())
                        .ok_or_else(|| err("pitch wants a number"))?
                }
                Some("glyph") => {
                    let ch = w.next().ok_or_else(|| err("glyph wants a character"))?;
                    let ch = unescape(ch).ok_or_else(|| err("bad \\u{..} escape"))?;
                    let num = |v: Option<&str>| v.and_then(|v| v.parse::<i64>().ok());
                    let (Some(wd), Some(ht), Some(rise)) =
                        (num(w.next()), num(w.next()), num(w.next()))
                    else {
                        return Err(err("glyph wants: char width height rise rows..."));
                    };
                    let rows: Vec<&str> = w.collect();
                    if wd < 0 || ht < 0 || rows.len() as i64 != ht {
                        return Err(err("row count does not match the height"));
                    }
                    let mut ink = Vec::new();
                    for r in rows {
                        if r.len() as i64 != wd {
                            return Err(err("row length does not match the width"));
                        }
                        ink.extend(r.chars().map(|c| c == '#'));
                    }
                    f.glyphs.push(Template {
                        ch,
                        bitmap: Bitmap {
                            width: wd as usize,
                            height: ht as usize,
                            ink,
                        },
                        rise: rise as i32,
                    });
                }
                Some(other) => return Err(err(&format!("unknown directive {other:?}"))),
                None => {}
            }
        }
        Ok(f)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A toy 3x5 font, drawn for these tests (not any firmware's).
    pub(crate) fn toy(c: char) -> [&'static str; 5] {
        match c {
            'H' => ["#.#", "#.#", "###", "#.#", "#.#"],
            'I' => ["###", ".#.", ".#.", ".#.", "###"],
            'O' => ["###", "#.#", "#.#", "#.#", "###"],
            'K' => ["#.#", "##.", "#..", "##.", "#.#"],
            '-' => ["...", "...", "###", "...", "..."],
            '_' => ["...", "...", "...", "...", "###"],
            _ => ["...", "...", "...", "...", "..."],
        }
    }

    /// Draw `lines` in the toy font, 1 column between letters, 4 for a space,
    /// white on black, into a `w`x`h` RGBA frame.
    pub(crate) fn render(w: usize, h: usize, lines: &[(usize, usize, &str)]) -> Vec<u8> {
        let mut px = alloc::vec![0u8; w * h * 4];
        for p in px.chunks_mut(4) {
            p[3] = 255;
        }
        for &(x0, y0, text) in lines {
            let mut x = x0;
            for c in text.chars() {
                if c == ' ' {
                    x += 3;
                    continue;
                }
                for (dy, row) in toy(c).iter().enumerate() {
                    for (dx, b) in row.chars().enumerate() {
                        if b == '#' {
                            let i = ((y0 + dy) * w + x + dx) * 4;
                            px[i..i + 3].copy_from_slice(&[255, 255, 255]);
                        }
                    }
                }
                x += 4;
            }
        }
        px
    }

    #[test]
    fn learn_then_read() {
        let px = render(64, 32, &[(2, 2, "HI OK"), (2, 12, "OH-_")]);
        let bm = Bitmap::from_rgba(64, 32, &px);
        let lines = segment(&bm);
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0].glyphs.len(), 4);
        let mut f = Font::default();
        assert_eq!(
            f.read(&bm),
            [
                "\u{FFFD}\u{FFFD} \u{FFFD}\u{FFFD}",
                "\u{FFFD}\u{FFFD}\u{FFFD}\u{FFFD}"
            ]
        );
        let added = f.learn(&bm, None, &["HI OK", "OH-_"], false).unwrap();
        assert_eq!(added, 6); // H I O K - _
        assert_eq!(f.space, 4);
        assert_eq!(f.read(&bm), ["HI OK", "OH-_"]);
        // A fresh render with the same font reads back.
        let px = render(64, 16, &[(10, 4, "KO HI")]);
        assert_eq!(f.read(&Bitmap::from_rgba(64, 16, &px)), ["KO HI"]);
        // Round trip through the text format.
        let g = Font::parse(&f.to_text()).unwrap();
        assert_eq!(g.read(&bm), ["HI OK", "OH-_"]);
    }

    #[test]
    fn a_pitch_splits_lines_with_no_blank_row_between_them() {
        // Two lines five rows apart: no blank row between them, so they
        // segment as one band without a pitch. (Side by side, so no letter
        // touches one of the other line, as in a real face.)
        let px = render(32, 16, &[(1, 1, "HI"), (12, 6, "OK")]);
        let bm = Bitmap::from_rgba(32, 16, &px);
        assert_eq!(segment(&bm).len(), 1);
        let lines = segment_pitched(&bm, 5);
        assert_eq!(lines.len(), 2);
        let mut f = Font {
            pitch: 5,
            ..Font::default()
        };
        f.learn(&bm, None, &["HI", "OK"], false).unwrap();
        assert_eq!(f.read(&bm), ["HI", "OK"]);
        // The directive survives the text format.
        assert_eq!(Font::parse(&f.to_text()).unwrap().pitch, 5);
    }

    #[test]
    fn learn_refuses_a_miscount_and_a_relabel() {
        let px = render(32, 8, &[(1, 1, "HI")]);
        let bm = Bitmap::from_rgba(32, 8, &px);
        let mut f = Font::default();
        assert!(f.learn(&bm, None, &["HIO"], false).is_err());
        f.learn(&bm, None, &["HI"], false).unwrap();
        assert!(f.learn(&bm, Some(0), &["IH"], false).is_err());
        assert_eq!(f.read(&bm), ["HI"]);
        f.learn(&bm, Some(0), &["IH"], true).unwrap();
        assert_eq!(f.read(&bm), ["IH"]);
    }

    #[test]
    fn unknown_glyphs_are_counted() {
        let px = render(40, 8, &[(1, 1, "HI OK")]);
        let bm = Bitmap::from_rgba(40, 8, &px);
        let mut f = Font::default();
        assert_eq!(f.unknown_glyphs(&bm), 4);
        let hi = render(40, 8, &[(1, 1, "HI")]);
        f.learn(&Bitmap::from_rgba(40, 8, &hi), None, &["HI"], false)
            .unwrap();
        assert_eq!(f.unknown_glyphs(&bm), 2);
    }

    #[test]
    fn inverted_bar_is_read() {
        let mut px = render(40, 12, &[(4, 3, "OK")]);
        // Paint a bar over rows 2..9, columns 2..14 and invert it.
        for y in 2..9 {
            for x in 2..14 {
                let i = (y * 40 + x) * 4;
                let v = 255 - px[i];
                px[i..i + 3].copy_from_slice(&[v, v, v]);
            }
        }
        let normal = render(40, 12, &[(4, 3, "OK")]);
        let mut f = Font::default();
        f.learn(&Bitmap::from_rgba(40, 12, &normal), None, &["OK"], false)
            .unwrap();
        assert_eq!(f.read(&Bitmap::from_rgba(40, 12, &px)), ["OK"]);
    }

    fn invert_box(px: &mut [u8], w: usize, x0: usize, y0: usize, x1: usize, y1: usize) {
        for y in y0..y1 {
            for x in x0..x1 {
                let i = (y * w + x) * 4;
                let v = 255 - px[i];
                px[i..i + 3].copy_from_slice(&[v, v, v]);
            }
        }
    }

    #[test]
    fn an_icon_beside_two_lines_and_bars_on_one_row() {
        // A solid 6x12 "icon" at the left, two text lines beside it, and two
        // inverted bars on one row below; the bars cover most of the frame,
        // so the background must come from the edges.
        let (w, h) = (40, 30);
        let mut px = render(
            w,
            h,
            &[(9, 1, "HI"), (9, 8, "OK"), (3, 21, "OK"), (24, 21, "HI")],
        );
        for y in 1..13 {
            for x in 1..7 {
                let i = (y * w + x) * 4;
                px[i..i + 3].copy_from_slice(&[255, 255, 255]);
            }
        }
        invert_box(&mut px, w, 1, 19, 18, 28);
        invert_box(&mut px, w, 21, 19, 38, 28);
        let plain = render(w, 8, &[(1, 1, "HI OK")]);
        let mut f = Font::default();
        f.learn(&Bitmap::from_rgba(w, 8, &plain), None, &["HI OK"], false)
            .unwrap();
        let read = f.read(&Bitmap::from_rgba(w, h, &px));
        // The icon is its own (unknown) glyph; the text beside it reads as
        // two lines; the two bars, close together, read as one inverted bar
        // whose gap is a glyph of its own (a Trezor One grid's `│`).
        assert_eq!(read[..3], ["\u{FFFD}", "HI", "OK"], "{read:?}");
        assert!(
            read[3].starts_with("OK") && read[3].ends_with("HI"),
            "{read:?}"
        );
    }

    #[test]
    fn punctuation_after_a_tall_letter_is_one_line() {
        // "H" fills the band; after it a one-row mark at the top (a closing
        // quote) and an `_` at the bottom (a full stop), three blank rows
        // apart: one line, not an icon beside two lines.
        let (w, h) = (20, 7);
        let mut px = render(w, h, &[(1, 1, "H"), (9, 1, "_")]);
        let i = (w + 6) * 4;
        px[i..i + 3].copy_from_slice(&[255, 255, 255]);
        let read = toy_font().read(&Bitmap::from_rgba(w, h, &px));
        assert_eq!(read.len(), 1, "{read:?}");
        assert!(
            read[0].starts_with('H') && read[0].ends_with('_'),
            "{read:?}"
        );
    }

    #[test]
    fn touching_letters_learn_as_one_glyph() {
        // "HI" drawn with no gap is one blob: learned as `{HI}`, read back.
        let (w, h) = (20, 8);
        let mut px = render(w, h, &[(1, 1, "HI")]);
        // Close the gap between H and I.
        for y in 1..6 {
            let i = (y * w + 4) * 4;
            px[i..i + 3].copy_from_slice(&[255, 255, 255]);
        }
        let bm = Bitmap::from_rgba(w, h, &px);
        let mut f = Font::default();
        assert!(f.learn(&bm, None, &["HI"], false).is_err());
        f.learn(&bm, None, &["{HI}"], false).unwrap();
        assert_eq!(f.read(&bm), ["HI"]);
        let back = Font::parse(&f.to_text()).unwrap();
        assert_eq!(back.read(&bm), ["HI"]);
    }

    #[test]
    fn a_region_reads_dark_text_on_a_light_button() {
        // Light button on a dark panel, dark "OK" inside: binarised against
        // the region's own background, the letters are ink.
        let (w, h) = (30, 14);
        let mut px = render(w, h, &[]);
        for p in px.chunks_mut(4) {
            p[..3].copy_from_slice(&[0, 0, 0]);
        }
        for y in 2..12 {
            for x in 2..28 {
                let i = (y * w + x) * 4;
                px[i..i + 3].copy_from_slice(&[200, 200, 200]);
            }
        }
        let ok = render(12, 8, &[(1, 1, "OK")]);
        for y in 0..8 {
            for x in 0..12 {
                let s = (y * 12 + x) * 4;
                if ok[s] > 128 {
                    let i = ((y + 4) * w + x + 8) * 4;
                    px[i..i + 3].copy_from_slice(&[20, 20, 20]);
                }
            }
        }
        let mut f = Font::default();
        f.learn(&Bitmap::from_rgba(12, 8, &ok), None, &["OK"], false)
            .unwrap();
        let region = Bitmap::from_rgba_region(w, h, &px, 4, 3, 22, 9);
        assert_eq!(f.read(&region), ["OK"]);
    }

    /// `text` in the toy font, letters `advance` columns apart (3: touching,
    /// 2: sharing a column, ORed), at (1, 1) of a `w`x8 frame, binarised.
    fn tight(w: usize, text: &str, advance: usize) -> Bitmap {
        let mut bm = Bitmap {
            width: w,
            height: 8,
            ink: alloc::vec![false; w * 8],
        };
        let mut x = 1;
        for c in text.chars() {
            if c == ' ' {
                x += 4;
                continue;
            }
            for (dy, row) in toy(c).iter().enumerate() {
                for (dx, b) in row.chars().enumerate() {
                    if b == '#' {
                        bm.ink[(1 + dy) * w + x + dx] = true;
                    }
                }
            }
            x += advance;
        }
        bm
    }

    fn toy_font() -> Font {
        let mut f = Font::default();
        let px = render(64, 8, &[(1, 1, "HIOK-_")]);
        f.learn(&Bitmap::from_rgba(64, 8, &px), None, &["HIOK-_"], false)
            .unwrap();
        f
    }

    #[test]
    fn touching_letters_split_into_learned_ones() {
        let f = toy_font();
        // Touching: one blob, read as the letters it is made of.
        let bm = tight(32, "HIOK", 3);
        assert_eq!(segment(&bm)[0].glyphs.len(), 1);
        assert_eq!(f.read(&bm), ["HIOK"]);
        assert_eq!(f.read(&tight(32, "KOIH OK", 3)), ["KOIH OK"]);
        // Sharing a column (a bold face): the letters ORed, when the font
        // allows it.
        assert_eq!(f.read(&tight(32, "HIK", 2)), ["\u{FFFD}"]);
        let mut bold = toy_font();
        bold.overlap = 1;
        assert_eq!(bold.read(&tight(32, "HIK", 2)), ["HIK"]);
        assert_eq!(Font::parse(&bold.to_text()).unwrap().overlap, 1);
        // A letter the font does not know keeps the blob unread.
        let mut g = toy_font();
        g.glyphs.retain(|t| t.ch != "I");
        assert_eq!(g.read(&tight(32, "HIO", 3)), ["\u{FFFD}"]);
        // A pixel off where letters only touch: a different letter, unread.
        let mut bm = tight(48, "HOKHOKH", 3);
        bm.ink[3 * 48 + 5] = true; // the O's hole
        assert_eq!(f.read(&bm), ["\u{FFFD}"]);
        // Letters that share a column, each drawn with its background over
        // the last one's: the shared column is the second letter's, not the
        // OR of both. Read under the slack, where the face allows sharing.
        let mut bm = tight(48, "HOKHOKH", 2);
        for (i, c) in "HOKHOKH".chars().enumerate().skip(1) {
            for (dy, row) in toy(c).iter().enumerate() {
                bm.ink[(1 + dy) * 48 + 1 + 2 * i] = row.starts_with('#');
            }
        }
        assert_eq!(f.read(&bm), ["\u{FFFD}"]);
        assert_eq!(bold.read(&bm), ["HOKHOKH"]);
    }

    #[test]
    fn a_split_that_reads_two_ways_is_unknown() {
        // `=` is `-` twice side by side, `+` is `-` and `=`: "---" reads as
        // "-=" or "=-" (two pieces each) as well as "---" (three): the two
        // two-piece readings tie, so the blob is unread rather than guessed.
        let dash = Bitmap {
            width: 2,
            height: 1,
            ink: alloc::vec![true; 2],
        };
        let dashes = |n: usize| Bitmap {
            width: 2 * n,
            height: 1,
            ink: alloc::vec![true; 2 * n],
        };
        let t = |ch: &str, bitmap: Bitmap| Template {
            ch: ch.into(),
            bitmap,
            rise: 0,
        };
        let f = Font {
            glyphs: alloc::vec![t("-", dash), t("=", dashes(2))],
            ..Font::default()
        };
        let blob = |n: usize| GlyphBox {
            x: 0,
            y: 0,
            bitmap: dashes(n),
            rise: 0,
        };
        assert_eq!(f.read_glyph(&blob(2)).as_deref(), Some("="));
        assert_eq!(f.split(&blob(4)).as_deref(), Some("=="));
        assert_eq!(f.split(&blob(3)), None);
    }

    #[test]
    fn a_word_that_is_one_blob_finds_its_baseline() {
        // `p` hangs two rows below `o`: "po" as one blob is the whole line,
        // so its bottom (the descender's) is taken for the baseline; the
        // split tries the blob's bottom on the descender's rise.
        let bm = |w: usize, rows: &[&str]| Bitmap {
            width: w,
            height: rows.len(),
            ink: rows
                .iter()
                .flat_map(|r| r.chars().map(|c| c == '#'))
                .collect(),
        };
        let o = bm(3, &["###", "#.#", "###"]);
        let p = bm(3, &["###", "#.#", "###", "#..", "#.."]);
        let f = Font {
            glyphs: alloc::vec![
                Template {
                    ch: "o".into(),
                    bitmap: o,
                    rise: 0
                },
                Template {
                    ch: "p".into(),
                    bitmap: p,
                    rise: -2
                },
            ],
            ..Font::default()
        };
        let po = bm(6, &["######", "#.##.#", "######", "#.....", "#....."]);
        let g = GlyphBox {
            x: 0,
            y: 0,
            bitmap: po,
            rise: 0,
        };
        assert_eq!(f.read_glyph(&g).as_deref(), Some("po"));
    }

    #[test]
    fn letters_learn_from_a_blob() {
        // Cut at the widths given.
        let mut f = Font::default();
        f.learn(&tight(32, "HI", 3), None, &["[H:3 I]"], false)
            .unwrap();
        assert_eq!(f.glyphs.len(), 2);
        assert_eq!(f.read(&tight(32, "IH H", 4)), ["IH H"]);
        // Split by the letters known: H is, I is learned from what is left.
        let mut g = Font::default();
        g.learn(&tight(32, "H", 4), None, &["H"], false).unwrap();
        assert_eq!(g.learn(&tight(32, "HI", 3), None, &["[H I]"], false), Ok(1));
        assert_eq!(g.glyphs, f.glyphs);
        // Plain text with more letters than glyphs is aligned: "HI" is one
        // blob (H known, I learned), O and K stand alone.
        let mut g = Font::default();
        g.learn(&tight(32, "H", 4), None, &["H"], false).unwrap();
        let mut bm = tight(40, "HI", 3);
        let ok = tight(40, "OK", 4);
        for (i, p) in ok.ink.iter().enumerate() {
            if *p && i % 40 < 20 {
                bm.ink[i + 12] = true;
            }
        }
        assert_eq!(segment(&bm)[0].glyphs.len(), 3);
        assert_eq!(g.learn(&bm, None, &["HI OK"], false), Ok(3));
        assert_eq!(g.read(&bm), ["HI OK"]);
        // Two letters not known yet in one blob: refused, nothing learned.
        let mut h = Font::default();
        let before = h.clone();
        assert!(h.learn(&tight(32, "HI", 3), None, &["HI"], false).is_err());
        assert!(
            h.learn(&tight(32, "HI", 3), None, &["[H I]"], false)
                .is_err()
        );
        assert_eq!(h, before);
        // A label that says the wrong thing is refused too.
        assert!(
            g.learn(&tight(32, "HO", 3), None, &["[H I]"], false)
                .is_err()
        );
    }

    #[test]
    fn label_tokens() {
        let t = tokens("ab {cd} [e:3 f:1 g:2 h] i").unwrap();
        let labels: Vec<Vec<String>> = t.iter().map(|t| t.labels.clone()).collect();
        assert_eq!(labels.len(), 5);
        assert_eq!(t[2].labels, ["cd"]);
        assert_eq!(t[3].labels, ["e", "f", "g", "h"]);
        assert_eq!(t[3].widths, [3, 1, 2]);
        assert!(t[2].fixed && t[3].fixed && !t[4].fixed);
        assert!(t[2].spaced && t[3].spaced && t[4].spaced && !t[1].spaced);
        assert!(tokens("[e:3 f]").unwrap()[0].widths == [3]);
        assert!(tokens("[e:3 f g]").is_err()); // a width missing
        assert!(tokens("[e f:2]").is_err()); // the last takes the rest
        assert!(tokens("[ef]").is_err());
        assert!(tokens("[e f").is_err());
    }
}
