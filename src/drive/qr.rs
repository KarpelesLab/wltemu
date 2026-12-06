//! A QR code encoder, for putting a payload in front of a wallet's camera.
//!
//! The QR-airgapped wallets (Foundation Passport, Krux, ...) take seeds,
//! PSBTs and descriptors through their camera, so a scenario needs to show
//! one a QR code: `camera qr <text>` renders [`encode`]'s symbol into a
//! picture ([`render`]) and the board's camera sees it.
//!
//! Byte mode only, any error-correction level, versions 1 to 40, the mask
//! with the lowest penalty. Written from ISO/IEC 18004:2015 (the symbol
//! structure §6.3, byte mode §7.4.5, the bit stream §7.4.10, error
//! correction §7.5 with Table 9's block structure, codeword placement §7.7,
//! masking §7.8 with the penalty rules of Table 11, format and version
//! information §7.9 and §7.10). Checked bit for bit against another encoder
//! (`qrencode`, all four levels, versions 1 to 27: tests/qr_render.rs); the
//! unit tests pin the parts the standard fixes.

use alloc::vec;
use alloc::vec::Vec;

/// Error-correction level.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ecc {
    /// About 7 % recoverable.
    L,
    /// About 15 %.
    M,
    /// About 25 %.
    Q,
    /// About 30 %.
    H,
}

impl Ecc {
    fn index(self) -> usize {
        self as usize
    }
    /// The two format-information bits (§7.9.1, Table 12).
    fn format_bits(self) -> u32 {
        match self {
            Ecc::L => 1,
            Ecc::M => 0,
            Ecc::Q => 3,
            Ecc::H => 2,
        }
    }
}

/// Error-correction codewords per block, by level and version (Table 9).
const ECC_PER_BLOCK: [[u8; 41]; 4] = [
    [
        0, 7, 10, 15, 20, 26, 18, 20, 24, 30, 18, 20, 24, 26, 30, 22, 24, 28, 30, 28, 28, 28, 28,
        30, 30, 26, 28, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30,
    ],
    [
        0, 10, 16, 26, 18, 24, 16, 18, 22, 22, 26, 30, 22, 22, 24, 24, 28, 28, 26, 26, 26, 26, 28,
        28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28,
    ],
    [
        0, 13, 22, 18, 26, 18, 24, 18, 22, 20, 24, 28, 26, 24, 20, 30, 24, 28, 28, 26, 30, 28, 30,
        30, 30, 30, 28, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30,
    ],
    [
        0, 17, 28, 22, 16, 22, 28, 26, 26, 24, 28, 24, 28, 22, 24, 24, 30, 28, 28, 26, 28, 30, 24,
        30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30,
    ],
];

/// Error-correction blocks, by level and version (Table 9).
const BLOCKS: [[u8; 41]; 4] = [
    [
        0, 1, 1, 1, 1, 1, 2, 2, 2, 2, 4, 4, 4, 4, 4, 6, 6, 6, 6, 7, 8, 8, 9, 9, 10, 12, 12, 12, 13,
        14, 15, 16, 17, 18, 19, 19, 20, 21, 22, 24, 25,
    ],
    [
        0, 1, 1, 1, 2, 2, 4, 4, 4, 5, 5, 5, 8, 9, 9, 10, 10, 11, 13, 14, 16, 17, 17, 18, 20, 21,
        23, 25, 26, 28, 29, 31, 33, 35, 37, 38, 40, 43, 45, 47, 49,
    ],
    [
        0, 1, 1, 2, 2, 4, 4, 6, 6, 8, 8, 8, 10, 12, 16, 12, 17, 16, 18, 21, 20, 23, 23, 25, 27, 29,
        34, 34, 35, 38, 40, 43, 45, 48, 51, 53, 56, 59, 62, 65, 68,
    ],
    [
        0, 1, 1, 2, 4, 4, 4, 5, 6, 8, 8, 11, 11, 16, 16, 18, 16, 19, 21, 25, 25, 25, 34, 30, 32,
        35, 37, 40, 42, 45, 48, 51, 54, 57, 60, 63, 66, 70, 74, 77, 81,
    ],
];

/// Modules available for data and error correction in `version` (the
/// symbol less its function patterns and format/version areas).
fn raw_modules(version: usize) -> usize {
    let v = version;
    let mut n = (16 * v + 128) * v + 64;
    if v >= 2 {
        let align = v / 7 + 2;
        n -= (25 * align - 10) * align - 55;
        if v >= 7 {
            n -= 36;
        }
    }
    n
}

/// Data codewords of `version` at `ecc`.
fn data_codewords(version: usize, ecc: Ecc) -> usize {
    raw_modules(version) / 8
        - usize::from(ECC_PER_BLOCK[ecc.index()][version])
            * usize::from(BLOCKS[ecc.index()][version])
}

/// A QR symbol: `size` × `size` modules, `true` dark.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Symbol {
    /// Modules per side (`4 × version + 17`).
    pub size: usize,
    /// The version, 1 to 40.
    pub version: usize,
    modules: Vec<bool>,
}

impl Symbol {
    /// Whether the module at column `x`, row `y` is dark.
    pub fn dark(&self, x: usize, y: usize) -> bool {
        x < self.size && y < self.size && self.modules[y * self.size + x]
    }
}

/// Encode `data` in byte mode at `ecc`, in the smallest version that holds
/// it. `None` if it does not fit version 40.
pub fn encode(data: &[u8], ecc: Ecc) -> Option<Symbol> {
    encode_with_mask(data, ecc, None)
}

/// [`encode`] with the mask pattern (0 to 7) forced, or chosen by penalty
/// when `None`. For comparing with another encoder's symbol.
pub fn encode_with_mask(data: &[u8], ecc: Ecc, mask: Option<u32>) -> Option<Symbol> {
    let version = (1..=40).find(|&v| {
        let count_bits = if v < 10 { 8 } else { 16 };
        4 + count_bits + 8 * data.len() <= data_codewords(v, ecc) * 8
    })?;
    let codewords = add_ecc(&bit_stream(data, version, ecc), version, ecc);
    let mut q = Grid::new(version);
    q.function_patterns(ecc);
    q.place(&codewords);
    // §7.8.3: the mask whose result scores lowest.
    let mut best = (u32::MAX, 0);
    for mask in mask.map_or(0..8, |m| m & 7..(m & 7) + 1) {
        q.apply_mask(mask);
        q.format_bits(ecc, mask);
        let p = q.penalty();
        if p < best.0 {
            best = (p, mask);
        }
        q.apply_mask(mask);
    }
    q.apply_mask(best.1);
    q.format_bits(ecc, best.1);
    Some(Symbol {
        size: q.size,
        version,
        modules: q.modules,
    })
}

/// The data codewords: mode, count, bytes, terminator, padding (§7.4).
fn bit_stream(data: &[u8], version: usize, ecc: Ecc) -> Vec<u8> {
    let mut bits = Bits::default();
    bits.push(0b0100, 4);
    bits.push(data.len() as u32, if version < 10 { 8 } else { 16 });
    for &b in data {
        bits.push(u32::from(b), 8);
    }
    let cap = data_codewords(version, ecc) * 8;
    let term = (cap - bits.len).min(4);
    bits.push(0, term);
    let pad = (8 - bits.len % 8) % 8;
    bits.push(0, pad);
    let mut out = bits.bytes;
    let mut fill = [0xEC, 0x11].iter().cycle();
    while out.len() < cap / 8 {
        out.push(*fill.next().unwrap_or(&0xEC));
    }
    out
}

#[derive(Default)]
struct Bits {
    bytes: Vec<u8>,
    len: usize,
}

impl Bits {
    fn push(&mut self, value: u32, n: usize) {
        for i in (0..n).rev() {
            if self.len.is_multiple_of(8) {
                self.bytes.push(0);
            }
            if (value >> i) & 1 != 0 {
                let last = self.bytes.len() - 1;
                self.bytes[last] |= 0x80 >> (self.len % 8);
            }
            self.len += 1;
        }
    }
}

/// GF(2^8) product modulo x^8 + x^4 + x^3 + x^2 + 1 (§7.5.2).
fn gf_mul(a: u8, b: u8) -> u8 {
    let mut r: u16 = 0;
    for i in (0..8).rev() {
        r = (r << 1) ^ ((r >> 7) * 0x11D);
        r ^= u16::from((b >> i) & 1) * u16::from(a);
    }
    r as u8
}

/// The generator polynomial of `degree`, highest coefficient (always 1)
/// dropped.
fn rs_divisor(degree: usize) -> Vec<u8> {
    let mut d = vec![0u8; degree];
    d[degree - 1] = 1;
    let mut root = 1u8;
    for _ in 0..degree {
        for j in 0..degree {
            d[j] = gf_mul(d[j], root);
            if j + 1 < degree {
                d[j] ^= d[j + 1];
            }
        }
        root = gf_mul(root, 2);
    }
    d
}

fn rs_remainder(data: &[u8], divisor: &[u8]) -> Vec<u8> {
    let mut r = vec![0u8; divisor.len()];
    for &b in data {
        let f = b ^ r.remove(0);
        r.push(0);
        for (x, &c) in r.iter_mut().zip(divisor) {
            *x ^= gf_mul(c, f);
        }
    }
    r
}

/// Split into blocks, add each block's error correction, interleave
/// (§7.5.2, §7.6).
fn add_ecc(data: &[u8], version: usize, ecc: Ecc) -> Vec<u8> {
    let blocks = usize::from(BLOCKS[ecc.index()][version]);
    let ecc_len = usize::from(ECC_PER_BLOCK[ecc.index()][version]);
    let raw = raw_modules(version) / 8;
    let short = blocks - raw % blocks;
    let short_len = raw / blocks;
    let divisor = rs_divisor(ecc_len);
    let mut all = Vec::with_capacity(blocks);
    let mut k = 0;
    for i in 0..blocks {
        let n = short_len - ecc_len + usize::from(i >= short);
        let mut block = data[k..k + n].to_vec();
        k += n;
        let e = rs_remainder(&block, &divisor);
        if i < short {
            block.push(0);
        }
        block.extend_from_slice(&e);
        all.push(block);
    }
    let mut out = Vec::with_capacity(raw);
    for i in 0..all[0].len() {
        for (j, b) in all.iter().enumerate() {
            if i != short_len - ecc_len || j >= short {
                out.push(b[i]);
            }
        }
    }
    out
}

struct Grid {
    size: usize,
    version: usize,
    modules: Vec<bool>,
    function: Vec<bool>,
}

impl Grid {
    fn new(version: usize) -> Grid {
        let size = version * 4 + 17;
        Grid {
            size,
            version,
            modules: vec![false; size * size],
            function: vec![false; size * size],
        }
    }

    fn set(&mut self, x: usize, y: usize, dark: bool) {
        let i = y * self.size + x;
        self.modules[i] = dark;
        self.function[i] = true;
    }

    fn alignment_positions(&self) -> Vec<usize> {
        if self.version == 1 {
            return Vec::new();
        }
        let n = self.version / 7 + 2;
        let step = if self.version == 32 {
            26
        } else {
            (self.version * 4 + n * 2 + 1) / (n * 2 - 2) * 2
        };
        let mut out = vec![6];
        let mut p: Vec<usize> = (0..n - 1).map(|i| self.size - 7 - i * step).collect();
        p.reverse();
        out.extend(p);
        out
    }

    fn function_patterns(&mut self, ecc: Ecc) {
        let s = self.size;
        // Timing patterns (§6.3.5).
        for i in 0..s {
            self.set(6, i, i % 2 == 0);
            self.set(i, 6, i % 2 == 0);
        }
        // Finder patterns with their separators (§6.3.3, §6.3.4).
        for (cx, cy) in [(3, 3), (s - 4, 3), (3, s - 4)] {
            for dy in -4i32..=4 {
                for dx in -4i32..=4 {
                    let (x, y) = (cx as i32 + dx, cy as i32 + dy);
                    if (0..s as i32).contains(&x) && (0..s as i32).contains(&y) {
                        let d = dx.abs().max(dy.abs());
                        self.set(x as usize, y as usize, d != 2 && d != 4);
                    }
                }
            }
        }
        // Alignment patterns (§6.3.6), not over the finders.
        let pos = self.alignment_positions();
        let last = pos.len().saturating_sub(1);
        for (i, &cx) in pos.iter().enumerate() {
            for (j, &cy) in pos.iter().enumerate() {
                if (i == 0 && j == 0) || (i == 0 && j == last) || (i == last && j == 0) {
                    continue;
                }
                for dy in -2i32..=2 {
                    for dx in -2i32..=2 {
                        let d = dx.abs().max(dy.abs());
                        self.set((cx as i32 + dx) as usize, (cy as i32 + dy) as usize, d != 1);
                    }
                }
            }
        }
        // Reserve the format areas (filled per mask) and draw the version.
        self.format_bits(ecc, 0);
        if self.version >= 7 {
            let v = self.version as u32;
            let mut rem = v;
            for _ in 0..12 {
                rem = (rem << 1) ^ ((rem >> 11) * 0x1F25);
            }
            let bits = (v << 12) | rem;
            for i in 0..18 {
                let dark = (bits >> i) & 1 != 0;
                let a = s - 11 + i % 3;
                let b = i / 3;
                self.set(a, b, dark);
                self.set(b, a, dark);
            }
        }
    }

    /// Format information (§7.9): level and mask, BCH(15,5), XOR 0x5412.
    fn format_bits(&mut self, ecc: Ecc, mask: u32) {
        let data = (ecc.format_bits() << 3) | mask;
        let mut rem = data;
        for _ in 0..10 {
            rem = (rem << 1) ^ ((rem >> 9) * 0x537);
        }
        let bits = ((data << 10) | rem) ^ 0x5412;
        let bit = |i: usize| (bits >> i) & 1 != 0;
        let s = self.size;
        for i in 0..6 {
            self.set(8, i, bit(i));
        }
        self.set(8, 7, bit(6));
        self.set(8, 8, bit(7));
        self.set(7, 8, bit(8));
        for i in 9..15 {
            self.set(14 - i, 8, bit(i));
        }
        for i in 0..8 {
            self.set(s - 1 - i, 8, bit(i));
        }
        for i in 8..15 {
            self.set(8, s - 15 + i, bit(i));
        }
        // The dark module.
        self.set(8, s - 8, true);
    }

    /// The codewords in the two-column zigzag (§7.7.3).
    fn place(&mut self, data: &[u8]) {
        let s = self.size;
        let mut i = 0usize;
        let mut right = s as i32 - 1;
        while right >= 1 {
            if right == 6 {
                right = 5;
            }
            for vert in 0..s {
                for j in 0..2 {
                    let x = (right - j) as usize;
                    let upward = (right + 1) & 2 == 0;
                    let y = if upward { s - 1 - vert } else { vert };
                    let k = y * s + x;
                    if !self.function[k] && i < data.len() * 8 {
                        self.modules[k] = (data[i >> 3] >> (7 - (i & 7))) & 1 != 0;
                        i += 1;
                    }
                }
            }
            right -= 2;
        }
    }

    /// XOR mask `mask` over the data modules (§7.8.2, Table 10). Its own
    /// inverse.
    fn apply_mask(&mut self, mask: u32) {
        let s = self.size;
        for y in 0..s {
            for x in 0..s {
                let flip = match mask {
                    0 => (x + y) % 2 == 0,
                    1 => y % 2 == 0,
                    2 => x % 3 == 0,
                    3 => (x + y) % 3 == 0,
                    4 => (x / 3 + y / 2) % 2 == 0,
                    5 => x * y % 2 + x * y % 3 == 0,
                    6 => (x * y % 2 + x * y % 3) % 2 == 0,
                    _ => ((x + y) % 2 + x * y % 3) % 2 == 0,
                };
                let k = y * s + x;
                if flip && !self.function[k] {
                    self.modules[k] ^= true;
                }
            }
        }
    }

    /// Table 11's penalty: runs of five or more (N1), 2 × 2 blocks (N2),
    /// finder-like 1:1:3:1:1 runs (N3), and the dark balance (N4).
    fn penalty(&self) -> u32 {
        let s = self.size;
        let at = |x: usize, y: usize| self.modules[y * s + x];
        let mut p = 0u32;
        for horizontal in [true, false] {
            for a in 0..s {
                let line: Vec<bool> = (0..s)
                    .map(|b| if horizontal { at(b, a) } else { at(a, b) })
                    .collect();
                let mut run = 1;
                for b in 1..=s {
                    if b < s && line[b] == line[b - 1] {
                        run += 1;
                    } else {
                        if run >= 5 {
                            p += 3 + (run - 5);
                        }
                        run = 1;
                    }
                }
                // N3: dark-light-dark×3-light-dark with four light modules
                // (or the symbol's edge) on one side.
                let pattern = [true, false, true, true, true, false, true];
                for b in 0..s.saturating_sub(6) {
                    if line[b..b + 7] == pattern {
                        let light = |r: core::ops::Range<i32>| {
                            r.into_iter()
                                .all(|k| k < 0 || k >= s as i32 || !line[k as usize])
                        };
                        let b = b as i32;
                        if light(b - 4..b) || light(b + 7..b + 11) {
                            p += 40;
                        }
                    }
                }
            }
        }
        for y in 0..s - 1 {
            for x in 0..s - 1 {
                let c = at(x, y);
                if at(x + 1, y) == c && at(x, y + 1) == c && at(x + 1, y + 1) == c {
                    p += 3;
                }
            }
        }
        let dark = self.modules.iter().filter(|&&m| m).count() as u32;
        let total = (s * s) as u32;
        // Each 5 % away from half costs 10.
        let k = (dark * 20)
            .abs_diff(total * 10)
            .div_ceil(total)
            .saturating_sub(1);
        p + k * 10
    }
}

/// `symbol` drawn into a `width` × `height` grey picture, centred, with
/// the four-module quiet zone the standard asks for (§6.3.8) and the
/// largest whole number of pixels a module that fits. Dark modules 0,
/// light 255.
pub fn render(symbol: &Symbol, width: u32, height: u32) -> Vec<u8> {
    let span = symbol.size as u32 + 8;
    let px = (width.min(height) / span).max(1);
    let x0 = (width.saturating_sub(span * px)) / 2 + 4 * px;
    let y0 = (height.saturating_sub(span * px)) / 2 + 4 * px;
    let mut out = vec![255u8; (width * height) as usize];
    for y in 0..height {
        for x in 0..width {
            if x < x0 || y < y0 {
                continue;
            }
            let (mx, my) = (((x - x0) / px) as usize, ((y - y0) / px) as usize);
            if symbol.dark(mx, my) {
                out[(y * width + x) as usize] = 0;
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capacities_match_the_standard() {
        // Table 7: data codewords of versions 1 and 40 at L and H, and
        // version 7 at M.
        assert_eq!(data_codewords(1, Ecc::L), 19);
        assert_eq!(data_codewords(1, Ecc::H), 9);
        assert_eq!(data_codewords(7, Ecc::M), 124);
        assert_eq!(data_codewords(40, Ecc::L), 2956);
        assert_eq!(data_codewords(40, Ecc::H), 1276);
        // Table 1: total codewords of version 40.
        assert_eq!(raw_modules(40) / 8, 3706);
    }

    #[test]
    fn reed_solomon_and_format_bits() {
        // The 7-codeword generator of Annex A: α^0 x^7 + α^87 x^6 + ...;
        // its coefficients as bytes.
        assert_eq!(rs_divisor(7), [127, 122, 154, 164, 11, 68, 117]);
        // §7.9.1's example: level M, mask 5 → 100000011001110.
        let mut g = Grid::new(1);
        g.format_bits(Ecc::M, 5);
        let read: u32 = (0..6)
            .map(|i| g.modules[i * 21 + 8])
            .chain([
                g.modules[7 * 21 + 8],
                g.modules[8 * 21 + 8],
                g.modules[8 * 21 + 7],
            ])
            .chain((9..15).map(|i| g.modules[8 * 21 + (14 - i)]))
            .enumerate()
            .map(|(i, b)| u32::from(b) << i)
            .sum();
        assert_eq!(read, 0b100000011001110);
    }

    #[test]
    fn symbol_shape() {
        let s = encode(b"abandon abandon abandon", Ecc::M).unwrap();
        assert_eq!((s.version, s.size), (2, 25));
        // Finder corners dark, their separators light, the dark module.
        assert!(s.dark(0, 0) && s.dark(24, 0) && s.dark(0, 24));
        assert!(!s.dark(7, 0) && !s.dark(17, 0));
        assert!(s.dark(8, 25 - 8));
        // Too much for any version.
        assert!(encode(&[0u8; 3000], Ecc::L).is_none());
        let pic = render(&s, 64, 48);
        assert_eq!(pic.len(), 64 * 48);
        assert_eq!(pic[0], 255);
    }
}
