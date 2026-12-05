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
//! # Limits
//!
//! Glyphs that touch (no blank column between them) read as one unknown
//! glyph, `?`; so does a character made of two column runs (`"`) unless it was
//! learned that way. Two characters with identical bitmaps and baselines (`l`
//! and `I` in some fonts) cannot be told apart: learning refuses the second
//! label unless forced.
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
//! for whitespace and `\`.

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
    let mut out = Vec::new();
    segment_into(bm, 0, bm.width, 0, bm.height, true, &mut out);
    out.sort_by_key(|l| (l.top, l.glyphs.first().map_or(0, |g| g.x)));
    out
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

fn segment_into(
    bm: &Bitmap,
    x0: usize,
    x1: usize,
    y0: usize,
    y1: usize,
    allow_invert: bool,
    out: &mut Vec<Line>,
) {
    for (top, bottom) in bands(bm, x0, x1, y0, y1) {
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
            segment_into(&inv, 0, inv.width, 0, inv.height, false, &mut sub);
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
    let stacked = ranges
        .iter()
        .any(|&(a, b, n)| (n > 1 || b - a >= h) && bands(bm, a, b, top, bottom).len() > 1);
    if !stacked && !glyphs.iter().any(bar) {
        return false;
    }
    let mut cur: Option<(usize, usize)> = None;
    let flush = |cur: &mut Option<(usize, usize)>, out: &mut Vec<Line>| {
        if let Some((a, b)) = cur.take() {
            segment_into(bm, a, b, top, bottom, true, out);
        }
    };
    for g in glyphs {
        if bar(g) {
            flush(&mut cur, out);
            segment_into(bm, g.x, g.x + g.bitmap.width, top, bottom, true, out);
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
    /// The glyphs.
    pub glyphs: Vec<Template>,
}

/// A label's units: one per glyph (a character, or `{...}` for several),
/// and for each whether a space comes before it.
fn units(label: &str) -> Result<(Vec<String>, Vec<bool>), String> {
    let (mut out, mut spaced) = (Vec::new(), Vec::new());
    let mut pending = false;
    let mut it = label.trim().chars();
    while let Some(c) = it.next() {
        if c.is_whitespace() {
            pending = true;
            continue;
        }
        let unit = if c == '{' {
            let mut u = String::new();
            loop {
                match it.next() {
                    Some('}') => break,
                    Some(x) => u.push(x),
                    None => return Err(format!("{label:?}: an unclosed {{")),
                }
            }
            if u.is_empty() {
                return Err(format!("{label:?}: an empty {{}}"));
            }
            u
        } else {
            c.to_string()
        };
        out.push(unit);
        spaced.push(pending);
        pending = false;
    }
    Ok((out, spaced))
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

/// The character a glyph that matches no template reads as.
pub const UNKNOWN: char = '?';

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

    /// Read a segmented line as text.
    pub fn read_line(&self, line: &Line) -> String {
        let mut s = String::new();
        let mut prev_end: Option<usize> = None;
        for g in &line.glyphs {
            if let Some(e) = prev_end
                && g.x - e >= self.space_gap()
            {
                s.push(' ');
            }
            match self.find(g) {
                Some(t) => s.push_str(t),
                None => s.push(UNKNOWN),
            }
            prev_end = Some(g.x + g.bitmap.width);
        }
        s
    }

    /// Every line of text on a bitmap, top to bottom.
    pub fn read(&self, bm: &Bitmap) -> Vec<String> {
        segment(bm).iter().map(|l| self.read_line(l)).collect()
    }

    /// Learn from `bm`, whose lines read `text` (one entry per segmented
    /// line, or only line `only` when given). Spaces in `text` do not count as
    /// glyphs, but teach the space width. Returns the number of new templates.
    ///
    /// Refuses, without changing anything, if a line's glyph count does not
    /// match its text, or (unless `force`) if a glyph is already known as a
    /// different character.
    pub fn learn(
        &mut self,
        bm: &Bitmap,
        only: Option<usize>,
        text: &[&str],
        force: bool,
    ) -> Result<usize, String> {
        let lines = segment(bm);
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
            // One unit per glyph: a character, or `{...}` for a blob that
            // reads as several; and which gaps are spaces.
            let (chars, spaced) = units(label)?;
            if chars.len() != line.glyphs.len() {
                let widths: Vec<String> = line
                    .glyphs
                    .iter()
                    .map(|g| format!("{}@{}", g.bitmap.width, g.x))
                    .collect();
                return Err(format!(
                    "line at row {} has {} glyphs but {:?} has {} (glyph widths@x: {}; group touching letters as {{ab}})",
                    line.top,
                    line.glyphs.len(),
                    label,
                    chars.len(),
                    widths.join(" ")
                ));
            }
            for (i, (g, c)) in line.glyphs.iter().zip(&chars).enumerate() {
                if i > 0 {
                    let prev = &line.glyphs[i - 1];
                    let gap = g.x - (prev.x + prev.bitmap.width);
                    if spaced[i] {
                        gap_at_space = gap_at_space.min(gap);
                    } else {
                        gap_in_word = gap_in_word.max(gap);
                    }
                }
                match new.find(g).map(str::to_string) {
                    Some(k) if k == *c => {}
                    Some(k) if !force => {
                        return Err(format!(
                            "the glyph at ({}, {}) is already learned as {k:?}, not {c:?} (identical bitmaps; --force replaces)",
                            g.x, g.y
                        ));
                    }
                    Some(_) => {
                        new.glyphs
                            .retain(|t| !(t.rise == g.rise && t.bitmap == g.bitmap));
                        new.glyphs.push(Template {
                            ch: c.clone(),
                            bitmap: g.bitmap.clone(),
                            rise: g.rise,
                        });
                    }
                    None => {
                        new.glyphs.push(Template {
                            ch: c.clone(),
                            bitmap: g.bitmap.clone(),
                            rise: g.rise,
                        });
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

    /// The font as text (the format in the module documentation).
    pub fn to_text(&self) -> String {
        let mut s = String::from("# wltemu glyph templates, learned from emulator renders\n");
        s += &format!("font  {}\nspace {}\n", self.name, self.space);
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
        assert_eq!(f.read(&bm), ["?? ??", "????"]);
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
        assert_eq!(read[..3], ["?", "HI", "OK"], "{read:?}");
        assert!(
            read[3].starts_with("OK") && read[3].ends_with("HI"),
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
}
