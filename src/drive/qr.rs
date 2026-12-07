//! A QR code encoder, for putting a payload in front of a wallet's camera.
//!
//! The QR-airgapped wallets (Foundation Passport, Krux, ...) take seeds,
//! PSBTs and descriptors through their camera, so a scenario needs to show
//! one a QR code: `camera qr <text>` renders [`encode_auto`]'s symbol into
//! a picture ([`render`]) and the board's camera sees it.
//!
//! One segment in byte mode or alphanumeric mode, any error-correction
//! level, versions 1 to 40, the mask with the lowest penalty. Written from
//! ISO/IEC 18004:2015 (the symbol structure §6.3, alphanumeric mode §7.4.4,
//! byte mode §7.4.5, the bit stream §7.4.10, error
//! correction §7.5 with Table 9's block structure, codeword placement §7.7,
//! masking §7.8 with the penalty rules of Table 11, format and version
//! information §7.9 and §7.10). Byte mode is checked bit for bit against
//! another encoder (`qrencode`, all four levels, versions 1 to 27:
//! tests/qr_render.rs); the unit tests pin the parts the standard fixes
//! (alphanumeric mode: §7.4.4's example) and read every symbol back.
//!
//! The reader ([`read_rgba`]) and [`Parts`], which puts an animated
//! sequence back together (pMofN, BBQr, UR), read a wallet's screen; with
//! the `btc` feature [`sequence`] cuts a payload into BBQr or UR parts.

use alloc::string::String;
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
    encode_in(data, false, ecc, mask)
}

/// Encode `text` in alphanumeric mode (§7.4.4: `0`-`9`, `A`-`Z`, space and
/// `$%*+-./:`, eleven bits a pair) at `ecc`, in the smallest version that
/// holds it. `None` if a character is outside that set, or it does not fit.
/// What a phone wallet's QR library does with BBQr or an upper-case UR.
pub fn encode_alphanumeric(text: &[u8], ecc: Ecc) -> Option<Symbol> {
    encode_in(text, true, ecc, None)
}

/// Alphanumeric mode when every byte allows it, byte mode otherwise: the
/// choice a QR library makes for a whole payload in one segment.
pub fn encode_auto(data: &[u8], ecc: Ecc) -> Option<Symbol> {
    let alnum = !data.is_empty() && data.iter().all(|&b| alnum_value(b).is_some());
    encode_in(data, alnum, ecc, None)
}

/// A character's value in alphanumeric mode (§7.4.4, Table 5).
fn alnum_value(c: u8) -> Option<u32> {
    const SET: &[u8; 45] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ $%*+-./:";
    SET.iter().position(|&x| x == c).map(|i| i as u32)
}

/// The length of the data in bits after the mode indicator and the count
/// (§7.4.4, §7.4.5), and the count's width (Table 3).
fn segment_bits(len: usize, alnum: bool, version: usize) -> (usize, usize) {
    let band = usize::from(version >= 10) + usize::from(version >= 27);
    if alnum {
        (11 * (len / 2) + 6 * (len % 2), [9, 11, 13][band])
    } else {
        (8 * len, [8, 16, 16][band])
    }
}

fn encode_in(data: &[u8], alnum: bool, ecc: Ecc, mask: Option<u32>) -> Option<Symbol> {
    if alnum && !data.iter().all(|&b| alnum_value(b).is_some()) {
        return None;
    }
    let version = (1..=40).find(|&v| {
        let (bits, count_bits) = segment_bits(data.len(), alnum, v);
        4 + count_bits + bits <= data_codewords(v, ecc) * 8
    })?;
    let codewords = add_ecc(&bit_stream(data, alnum, version, ecc), version, ecc);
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
fn bit_stream(data: &[u8], alnum: bool, version: usize, ecc: Ecc) -> Vec<u8> {
    let mut bits = Bits::default();
    let (_, count_bits) = segment_bits(data.len(), alnum, version);
    if alnum {
        bits.push(0b0010, 4);
        bits.push(data.len() as u32, count_bits);
        let v = |b: u8| alnum_value(b).unwrap_or(0);
        for pair in data.chunks(2) {
            match *pair {
                [a, b] => bits.push(45 * v(a) + v(b), 11),
                [a] => bits.push(v(a), 6),
                _ => {}
            }
        }
    } else {
        bits.push(0b0100, 4);
        bits.push(data.len() as u32, count_bits);
        for &b in data {
            bits.push(u32::from(b), 8);
        }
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
/// `a` to the power `n` in GF(2^8).
fn gf_pow(a: u8, n: usize) -> u8 {
    (0..n % 255).fold(1, |r, _| gf_mul(r, a))
}

/// The inverse of `a` (not 0) in GF(2^8): `a^254`.
fn gf_inv(a: u8) -> u8 {
    gf_pow(a, 254)
}

/// The value at `x` of a polynomial, its coefficients from degree 0 up.
fn poly_eval(p: &[u8], x: u8) -> u8 {
    p.iter().rev().fold(0, |r, &c| gf_mul(r, x) ^ c)
}

/// Correct `block` (data then `ecc_len` error-correction codewords, the
/// first byte of the highest degree; the generator's roots are α^0 to
/// α^(ecc_len-1), §7.5.2) in place, if it holds at most `max_errors`
/// wrong codewords: syndromes, Berlekamp-Massey for the error locator, a
/// Chien search for the positions and Forney's formula for the values.
/// `false` when it holds more, or the result does not check.
fn rs_correct(block: &mut [u8], ecc_len: usize, max_errors: usize) -> bool {
    let n = block.len();
    let syndromes = |b: &[u8]| -> Vec<u8> {
        (0..ecc_len)
            .map(|i| {
                let x = gf_pow(2, i);
                b.iter().fold(0, |r, &c| gf_mul(r, x) ^ c)
            })
            .collect()
    };
    let s = syndromes(block);
    if s.iter().all(|&v| v == 0) {
        return true;
    }
    // Berlekamp-Massey: the error locator Λ, from degree 0.
    let mut lambda = vec![1u8];
    let mut prev = vec![1u8];
    let (mut l, mut m, mut b) = (0usize, 1usize, 1u8);
    for k in 0..ecc_len {
        let mut d = s[k];
        for i in 1..=l.min(lambda.len() - 1) {
            d ^= gf_mul(lambda[i], s[k - i]);
        }
        if d == 0 {
            m += 1;
            continue;
        }
        let coef = gf_mul(d, gf_inv(b));
        let mut next = lambda.clone();
        if next.len() < prev.len() + m {
            next.resize(prev.len() + m, 0);
        }
        for (i, &c) in prev.iter().enumerate() {
            next[i + m] ^= gf_mul(coef, c);
        }
        if 2 * l <= k {
            l = k + 1 - l;
            prev = lambda;
            b = d;
            m = 1;
        } else {
            m += 1;
        }
        lambda = next;
    }
    while lambda.len() > 1 && lambda[lambda.len() - 1] == 0 {
        lambda.pop();
    }
    let errors = lambda.len() - 1;
    if errors == 0 || errors > max_errors || errors != l {
        return false;
    }
    // Ω = S Λ mod x^ecc_len; Λ' its formal derivative.
    let mut omega = vec![0u8; ecc_len];
    for (i, &li) in lambda.iter().enumerate() {
        for (j, &sj) in s.iter().enumerate() {
            if i + j < ecc_len {
                omega[i + j] ^= gf_mul(li, sj);
            }
        }
    }
    let deriv: Vec<u8> = (1..lambda.len())
        .map(|i| if i % 2 == 1 { lambda[i] } else { 0 })
        .collect();
    let mut found = 0;
    for deg in 0..n {
        let x = gf_pow(2, deg);
        let xinv = gf_inv(x);
        if poly_eval(&lambda, xinv) != 0 {
            continue;
        }
        let den = poly_eval(&deriv, xinv);
        if den == 0 {
            return false;
        }
        let e = gf_mul(x, gf_mul(poly_eval(&omega, xinv), gf_inv(den)));
        block[n - 1 - deg] ^= e;
        found += 1;
    }
    found == errors && syndromes(block).iter().all(|&v| v == 0)
}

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

/// The 15 format-information bits of `ecc` and `mask` (§7.9): BCH(15,5),
/// XOR 0x5412.
fn format_word(ecc: Ecc, mask: u32) -> u32 {
    let data = (ecc.format_bits() << 3) | mask;
    let mut rem = data;
    for _ in 0..10 {
        rem = (rem << 1) ^ ((rem >> 9) * 0x537);
    }
    ((data << 10) | rem) ^ 0x5412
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
        let bits = format_word(ecc, mask);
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

// ---- Reading a symbol off a screen ----------------------------------------
//
// A wallet that shows its result as a QR code (a signed PSBT, an address,
// an xpub) draws it on its own display, so a scenario reads it from the
// frame. Screen renders are exact: axis-aligned, every module the same
// whole number of pixels or nearly, no blur, no noise. So the reader is the
// standard's decoding steps without the parts a camera image needs: no
// perspective. Each block is Reed-Solomon corrected as any reader does
// (§7.5.2, within the misdecode-protection limit of the small symbols): a
// phone reads a symbol with a wrong module, and so must a scenario (Krux
// v26.11.0 on the M5StickV shows the last BBQr part of a signed PSBT with
// its bottom-right module light where the mask says dark). Same sources as the
// encoder: finder patterns §6.3.3 and the 1:1:3:1:1 ratio of §12 (the
// reference decode algorithm, step c-e), format information §7.9, data
// placement §7.7.3, block structure §7.6, the modes of §7.4.

/// A QR code read off a picture.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Decoded {
    /// The version, 1 to 40.
    pub version: usize,
    /// The error-correction level.
    pub ecc: Ecc,
    /// The payload: the concatenated segments (numeric and alphanumeric as
    /// their ASCII text, bytes as they are).
    pub data: Vec<u8>,
}

/// The QR code in a `width` × `height` RGBA picture (a [`Frame`]'s
/// pixels), dark modules on light or light on dark. `None` when there is
/// none, or it does not read cleanly.
///
/// [`Frame`]: crate::wallet::Frame
pub fn read_rgba(width: usize, height: usize, rgba: &[u8]) -> Option<Decoded> {
    let grey: Vec<u8> = rgba
        .as_chunks::<4>()
        .0
        .iter()
        .map(|p| {
            ((u32::from(p[0]) * 299 + u32::from(p[1]) * 587 + u32::from(p[2]) * 114) / 1000) as u8
        })
        .collect();
    read_grey(width, height, &grey)
}

/// [`read_rgba`] for a grey picture, one byte a pixel (as [`render`]
/// draws).
pub fn read_grey(width: usize, height: usize, grey: &[u8]) -> Option<Decoded> {
    if width == 0 || grey.len() < width * height {
        return None;
    }
    let grey = &grey[..width * height];
    let lo = *grey.iter().min()?;
    let hi = *grey.iter().max()?;
    if hi - lo < 32 {
        return None;
    }
    // A screen has a few grey levels, and the symbol's light modules need
    // not be the lightest (a grey panel on a black screen with white text):
    // try the middle of the range, then between each two levels that cover
    // a fair part of the picture.
    let mut hist = [0usize; 256];
    for &g in grey {
        hist[usize::from(g)] += 1;
    }
    let major: Vec<u16> = (0..256u16)
        .filter(|&g| hist[usize::from(g)] * 200 >= grey.len())
        .collect();
    let mut cuts = vec![(u16::from(lo) + u16::from(hi)).div_ceil(2)];
    cuts.extend(major.windows(2).map(|w| (w[0] + w[1]).div_ceil(2)));
    cuts.dedup();
    for t in cuts {
        for invert in [false, true] {
            let dark: Vec<bool> = grey.iter().map(|&g| (u16::from(g) < t) != invert).collect();
            let pic = Bitmap {
                width,
                height,
                dark,
            };
            if let Some(d) = pic.decode() {
                return Some(d);
            }
        }
    }
    None
}

struct Bitmap {
    width: usize,
    height: usize,
    dark: Vec<bool>,
}

/// A finder pattern's centre and module size, merged over the rows that
/// cross it.
#[derive(Debug, Clone, Copy)]
struct Finder {
    x: f32,
    y: f32,
    m: f32,
    hits: u32,
}

/// A square root without `std` (Newton's method; distances of a few
/// hundred pixels).
fn sqrt(v: f32) -> f32 {
    if v <= 0.0 {
        return 0.0;
    }
    let mut r = if v > 1.0 { v / 2.0 } else { 1.0 };
    for _ in 0..30 {
        r = (r + v / r) / 2.0;
    }
    r
}

/// Runs of one colour along a line: `(dark, start, length)`.
fn runs(line: impl Iterator<Item = bool>) -> Vec<(bool, usize, usize)> {
    let mut out: Vec<(bool, usize, usize)> = Vec::new();
    for (i, d) in line.enumerate() {
        match out.last_mut() {
            Some(r) if r.0 == d => r.2 += 1,
            _ => out.push((d, i, 1)),
        }
    }
    out
}

/// Whether five runs, dark first, are 1:1:3:1:1 (§12 c); their module size.
fn finder_ratio(r: &[(bool, usize, usize)]) -> Option<f32> {
    if r.len() != 5 || !r[0].0 {
        return None;
    }
    let total: usize = r.iter().map(|x| x.2).sum();
    let unit = total as f32 / 7.0;
    let tol = unit * 0.5 + 0.5;
    let ok = r
        .iter()
        .zip([1.0, 1.0, 3.0, 1.0, 1.0])
        .all(|(x, k)| (x.2 as f32 - k * unit).abs() <= tol * if k > 1.0 { 1.5 } else { 1.0 });
    ok.then_some(unit)
}

impl Bitmap {
    fn at(&self, x: usize, y: usize) -> bool {
        x < self.width && y < self.height && self.dark[y * self.width + x]
    }

    /// Sample the pixel at a module centre.
    fn sample(&self, x: f32, y: f32) -> bool {
        if x < 0.0 || y < 0.0 {
            return false;
        }
        self.at(x as usize, y as usize)
    }

    fn finders(&self) -> Vec<Finder> {
        let mut found: Vec<Finder> = Vec::new();
        for y in 0..self.height {
            let row = runs((0..self.width).map(|x| self.at(x, y)));
            for k in 0..row.len().saturating_sub(4) {
                let Some(unit) = finder_ratio(&row[k..k + 5]) else {
                    continue;
                };
                let (_, start, len) = row[k + 2];
                let cx = start + len / 2;
                // The column through the centre must cross it the same way.
                let col = runs((0..self.height).map(|yy| self.at(cx, yy)));
                let Some(c) = col.iter().position(|r| r.1 <= y && y < r.1 + r.2) else {
                    continue;
                };
                if c < 2 || c + 3 > col.len() {
                    continue;
                }
                let Some(vunit) = finder_ratio(&col[c - 2..c + 3]) else {
                    continue;
                };
                if (vunit - unit).abs() > unit * 0.5 + 0.5 {
                    continue;
                }
                let x = start as f32 + len as f32 / 2.0;
                let yy = col[c].1 as f32 + col[c].2 as f32 / 2.0;
                let m = (unit + vunit) / 2.0;
                match found
                    .iter_mut()
                    .find(|f| (f.x - x).abs() < f.m * 2.0 && (f.y - yy).abs() < f.m * 2.0)
                {
                    Some(f) => {
                        let n = f.hits as f32;
                        f.x = (f.x * n + x) / (n + 1.0);
                        f.y = (f.y * n + yy) / (n + 1.0);
                        f.m = (f.m * n + m) / (n + 1.0);
                        f.hits += 1;
                    }
                    None => found.push(Finder {
                        x,
                        y: yy,
                        m,
                        hits: 1,
                    }),
                }
            }
        }
        found.sort_by_key(|f| core::cmp::Reverse(f.hits));
        found
    }

    /// Whether the 7 × 7 modules around `f` are a finder pattern: the dark
    /// ring, the light ring, the dark 3 × 3 core (§6.3.3).
    fn is_finder(&self, f: &Finder) -> bool {
        (-3i32..=3).all(|dy| {
            (-3i32..=3).all(|dx| {
                let ring = dx.abs().max(dy.abs());
                let dark = ring != 2;
                self.sample(f.x + dx as f32 * f.m, f.y + dy as f32 * f.m) == dark
            })
        })
    }

    fn decode(&self) -> Option<Decoded> {
        let mut f = self.finders();
        f.retain(|c| self.is_finder(c));
        f.truncate(8);
        // Data can look like a finder pattern too: try the triples, the
        // right-angled ones with even legs first; the block check decides.
        let mut triples = Vec::new();
        for a in 0..f.len() {
            for b in a + 1..f.len() {
                for c in b + 1..f.len() {
                    let t = [f[a], f[b], f[c]];
                    let m = (t[0].m + t[1].m + t[2].m) / 3.0;
                    if t.iter().any(|x| (x.m - m).abs() > m * 0.3 + 0.5) {
                        continue;
                    }
                    let d = |p: Finder, q: Finder| {
                        sqrt((p.x - q.x) * (p.x - q.x) + (p.y - q.y) * (p.y - q.y))
                    };
                    let mut s = [d(t[0], t[1]), d(t[1], t[2]), d(t[0], t[2])];
                    s.sort_by(f32::total_cmp);
                    // Legs equal, hypotenuse √2 longer.
                    let bad = (s[0] - s[1]).abs() / s[1]
                        + (s[2] / s[1] - core::f32::consts::SQRT_2).abs();
                    if bad < 0.2 {
                        triples.push((bad, t));
                    }
                }
            }
        }
        triples.sort_by(|a, b| a.0.total_cmp(&b.0));
        triples.into_iter().find_map(|(_, t)| self.decode_from(t))
    }

    fn decode_from(&self, f: [Finder; 3]) -> Option<Decoded> {
        // The corner finder is the one opposite the longest side.
        let d2 = |a: Finder, b: Finder| (a.x - b.x) * (a.x - b.x) + (a.y - b.y) * (a.y - b.y);
        let sides = [d2(f[1], f[2]), d2(f[0], f[2]), d2(f[0], f[1])];
        let corner = (0..3).max_by(|&a, &b| sides[a].total_cmp(&sides[b]))?;
        let tl = f[corner];
        let (mut a, mut b) = (f[(corner + 1) % 3], f[(corner + 2) % 3]);
        // With y down, top-right × bottom-left is positive.
        if (a.x - tl.x) * (b.y - tl.y) - (a.y - tl.y) * (b.x - tl.x) < 0.0 {
            core::mem::swap(&mut a, &mut b);
        }
        let (tr, bl) = (a, b);
        let m = (tl.m + tr.m + bl.m) / 3.0;
        let span = (sqrt(d2(tl, tr)) + sqrt(d2(tl, bl))) / 2.0 / m + 7.0;
        let guess = ((span - 17.0) / 4.0 + 0.5).max(0.0) as i32;
        for version in [guess, guess - 1, guess + 1] {
            if !(1..=40).contains(&version) {
                continue;
            }
            if let Some(d) = self.read_symbol(version as usize, tl, tr, bl) {
                return Some(d);
            }
        }
        None
    }

    fn read_symbol(&self, version: usize, tl: Finder, tr: Finder, bl: Finder) -> Option<Decoded> {
        let size = version * 4 + 17;
        let n = (size - 7) as f32;
        let (ux, uy) = ((tr.x - tl.x) / n, (tr.y - tl.y) / n);
        let (vx, vy) = ((bl.x - tl.x) / n, (bl.y - tl.y) / n);
        // Module (i, j)'s centre: the top-left finder's centre is module 3.
        let module = |i: usize, j: usize| {
            let (di, dj) = (i as f32 - 3.0, j as f32 - 3.0);
            self.sample(tl.x + di * ux + dj * vx, tl.y + di * uy + dj * vy)
        };
        // Format information, either copy, the nearest valid word (§7.9).
        let word = |cells: &[(usize, usize)]| -> u32 {
            cells
                .iter()
                .enumerate()
                .map(|(i, &(x, y))| u32::from(module(x, y)) << i)
                .sum()
        };
        let mut first = Vec::with_capacity(15);
        first.extend((0..6).map(|i| (8, i)));
        first.extend([(8, 7), (8, 8), (7, 8)]);
        first.extend((9..15).map(|i| (14 - i, 8)));
        let mut second = Vec::with_capacity(15);
        second.extend((0..8).map(|i| (size - 1 - i, 8)));
        second.extend((8..15).map(|i| (8, size - 15 + i)));
        let read = [word(&first), word(&second)];
        let mut best = (u32::MAX, Ecc::M, 0);
        for ecc in [Ecc::L, Ecc::M, Ecc::Q, Ecc::H] {
            for mask in 0..8 {
                let w = format_word(ecc, mask);
                let d = read
                    .iter()
                    .map(|r| (r ^ w).count_ones())
                    .min()
                    .unwrap_or(15);
                if d < best.0 {
                    best = (d, ecc, mask);
                }
            }
        }
        let (dist, ecc, mask) = best;
        if dist > 3 {
            return None;
        }

        let mut g = Grid::new(version);
        g.function_patterns(ecc);
        for y in 0..size {
            for x in 0..size {
                let k = y * size + x;
                if !g.function[k] {
                    g.modules[k] = module(x, y);
                }
            }
        }
        g.apply_mask(mask);
        let raw = raw_modules(version) / 8;
        let codewords = g.take(raw);

        // Undo the interleaving (§7.6) and check each block.
        let blocks = usize::from(BLOCKS[ecc.index()][version]);
        let ecc_len = usize::from(ECC_PER_BLOCK[ecc.index()][version]);
        let short = blocks - raw % blocks;
        let short_len = raw / blocks;
        let data_len = |j: usize| short_len - ecc_len + usize::from(j >= short);
        let mut data: Vec<Vec<u8>> = (0..blocks)
            .map(|j| Vec::with_capacity(data_len(j)))
            .collect();
        let mut ecw: Vec<Vec<u8>> = (0..blocks).map(|_| Vec::with_capacity(ecc_len)).collect();
        let mut it = codewords.into_iter();
        for i in 0..=short_len - ecc_len {
            for (j, d) in data.iter_mut().enumerate() {
                if i < data_len(j) {
                    d.push(it.next()?);
                }
            }
        }
        for _ in 0..ecc_len {
            for e in ecw.iter_mut() {
                e.push(it.next()?);
            }
        }
        // Each block corrected as a reader does (§7.5.2: up to half its
        // error-correction codewords, less the misdecode-protection ones
        // of the smallest symbols), then the data taken.
        let p = match (version, ecc) {
            (1, Ecc::L) => 3,
            (1, Ecc::M) | (2, Ecc::L) => 2,
            (1, _) | (3, Ecc::L) => 1,
            _ => 0,
        };
        for (d, e) in data.iter_mut().zip(&ecw) {
            let n = d.len();
            let mut block = d.clone();
            block.extend_from_slice(e);
            if !rs_correct(&mut block, ecc_len, (ecc_len - p) / 2) {
                return None;
            }
            d.copy_from_slice(&block[..n]);
        }
        let stream: Vec<u8> = data.concat();
        let payload = parse_segments(&stream, version)?;
        Some(Decoded {
            version,
            ecc,
            data: payload,
        })
    }
}

impl Grid {
    /// The codewords in the zigzag ([`Grid::place`]'s inverse): `n` bytes.
    fn take(&self, n: usize) -> Vec<u8> {
        let s = self.size;
        let mut out = vec![0u8; n];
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
                    if !self.function[k] && i < n * 8 {
                        if self.modules[k] {
                            out[i >> 3] |= 0x80 >> (i & 7);
                        }
                        i += 1;
                    }
                }
            }
            right -= 2;
        }
        out
    }
}

/// The segments of a data bit stream (§7.4): numeric, alphanumeric, byte,
/// ECI designators skipped. `None` on a mode this reader does not know
/// (Kanji, structured append, FNC1) or a stream that runs out.
fn parse_segments(stream: &[u8], version: usize) -> Option<Vec<u8>> {
    let total = stream.len() * 8;
    let mut pos = 0usize;
    let mut read = |n: usize| -> Option<u32> {
        if pos + n > total {
            return None;
        }
        let mut v = 0u32;
        for _ in 0..n {
            v = (v << 1) | u32::from((stream[pos >> 3] >> (7 - (pos & 7))) & 1);
            pos += 1;
        }
        Some(v)
    };
    let group = if version < 10 {
        0
    } else if version < 27 {
        1
    } else {
        2
    };
    const ALNUM: &[u8; 45] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ $%*+-./:";
    let mut out = Vec::new();
    while let Some(mode) = read(4) {
        match mode {
            0 => break,
            1 => {
                let mut count = read([10, 12, 14][group])? as usize;
                while count > 0 {
                    let (digits, bits) = match count {
                        1 => (1, 4),
                        2 => (2, 7),
                        _ => (3, 10),
                    };
                    let v = read(bits)?;
                    let text = alloc::format!("{v:0digits$}");
                    out.extend_from_slice(text.as_bytes());
                    count -= digits;
                }
            }
            2 => {
                let mut count = read([9, 11, 13][group])? as usize;
                while count >= 2 {
                    let v = read(11)? as usize;
                    out.push(*ALNUM.get(v / 45)?);
                    out.push(*ALNUM.get(v % 45)?);
                    count -= 2;
                }
                if count == 1 {
                    out.push(*ALNUM.get(read(6)? as usize)?);
                }
            }
            4 => {
                let count = read([8, 16, 16][group])?;
                for _ in 0..count {
                    out.push(read(8)? as u8);
                }
            }
            7 => {
                // ECI: an 8, 16 or 24-bit designator; the bytes stay as read.
                let first = read(8)?;
                if first & 0x80 != 0 {
                    read(if first & 0x40 == 0 { 8 } else { 16 })?;
                }
            }
            _ => return None,
        }
    }
    Some(out)
}

/// The parts of a payload a wallet shows as a sequence of QR codes, put
/// back together. Formats known: Krux's "pMofN" (`p1of3 ` before each part
/// of the text); with the `btc` feature, Coinkite's BBQr (`B$ZP0300...`,
/// any order, none missed) and Blockchain Commons' multi-part UR
/// (`ur:crypto-psbt/1-3/...`, fountain-coded), both through outscript;
/// anything else is a single code.
#[derive(Debug, Default, Clone)]
pub struct Parts {
    format: Format,
    /// pMofN: `Some(n)` once a part said there are `n`.
    total: Option<usize>,
    parts: Vec<Option<Vec<u8>>>,
    single: Option<Vec<u8>>,
    /// BBQr and UR: each distinct part as read; they are put together
    /// (outscript's `Joiner` / `Decoder`) when asked.
    #[cfg_attr(not(feature = "btc"), allow(dead_code))]
    seq: Vec<String>,
}

/// The format of the codes a [`Parts`] has read.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Format {
    /// Nothing read yet.
    #[default]
    None,
    /// One code that is the whole payload.
    Single,
    /// Krux's `pMofN `.
    PMofN,
    /// BBQr.
    Bbqr,
    /// A multi-part (or single-part) UR.
    Ur,
}

impl Format {
    /// The format's name, for a log line.
    pub fn name(self) -> &'static str {
        match self {
            Format::None => "no code",
            Format::Single => "a single code",
            Format::PMofN => "pMofN parts",
            Format::Bbqr => "BBQr parts",
            Format::Ur => "UR parts (fragments)",
        }
    }

    /// The format of one code's payload. BBQr and UR are only told apart
    /// with the `btc` feature; without it they are single codes.
    pub fn of(data: &[u8]) -> Format {
        #[cfg(feature = "btc")]
        if let Ok(t) = core::str::from_utf8(data) {
            if outscript::bbqr::Header::parse(t).is_ok() {
                return Format::Bbqr;
            }
            if t.get(..3).is_some_and(|p| p.eq_ignore_ascii_case("ur:"))
                && outscript::bcur::Ur::parse(t).is_ok()
            {
                return Format::Ur;
            }
        }
        if pmofn(data).is_some() {
            Format::PMofN
        } else {
            Format::Single
        }
    }
}

impl Parts {
    /// Take one code's payload. An error when it contradicts what came
    /// before (another total, another format, another file).
    pub fn add(&mut self, data: &[u8]) -> Result<(), &'static str> {
        let format = Format::of(data);
        match (self.format, format) {
            (Format::None, _) => {}
            (a, b) if a == b => {}
            (Format::PMofN, _) => return Err("another kind of code among pMofN parts"),
            (Format::Bbqr, _) => return Err("another kind of code among BBQr parts"),
            (Format::Ur, _) => return Err("another kind of code among UR parts"),
            _ => return Err("parts after a single code"),
        }
        self.format = format;
        match format {
            Format::PMofN => {
                let (index, total, body) = pmofn(data).ok_or("not a pMofN part")?;
                if *self.total.get_or_insert(total) != total {
                    return Err("pMofN parts with different totals");
                }
                self.parts.resize(total, None);
                self.parts[index - 1] = Some(body.to_vec());
            }
            #[cfg(feature = "btc")]
            Format::Bbqr | Format::Ur => {
                let t = core::str::from_utf8(data).map_err(|_| "not text")?;
                if !self.seq.iter().any(|p| p == t) {
                    self.seq.push(t.into());
                    if let Err(e) = self.check() {
                        self.seq.pop();
                        return Err(e);
                    }
                }
            }
            _ => self.single = Some(data.to_vec()),
        }
        Ok(())
    }

    /// The format of the parts read.
    pub fn format(&self) -> Format {
        self.format
    }

    /// Whether every part is in.
    pub fn complete(&self) -> bool {
        match self.format {
            Format::None => false,
            Format::Single => self.single.is_some(),
            Format::PMofN => self.total.is_some() && self.parts.iter().all(Option::is_some),
            #[cfg(feature = "btc")]
            Format::Bbqr => self.bbqr().is_some_and(|j| j.is_complete()),
            #[cfg(feature = "btc")]
            Format::Ur => self.ur().is_some_and(|d| d.is_complete()),
            #[cfg(not(feature = "btc"))]
            Format::Bbqr | Format::Ur => false,
        }
    }

    /// Parts (UR: fragments) in and expected, for a progress line.
    pub fn count(&self) -> (usize, usize) {
        match self.format {
            Format::PMofN => (
                self.parts.iter().filter(|p| p.is_some()).count(),
                self.total.unwrap_or(0),
            ),
            #[cfg(feature = "btc")]
            Format::Bbqr => self
                .bbqr()
                .map_or((0, 0), |j| (j.received_part_count(), j.part_count())),
            #[cfg(feature = "btc")]
            Format::Ur => self.ur().map_or((0, 0), |d| {
                (d.received_fragment_count(), d.fragment_count())
            }),
            _ => (usize::from(self.single.is_some()), 1),
        }
    }

    /// The payload, once [`Parts::complete`]: the text of pMofN parts; the
    /// file of BBQr parts, uncompressed; the CBOR byte string of a UR of
    /// type `bytes`, `crypto-psbt` or `psbt`, the CBOR itself for another.
    pub fn result(&self) -> Option<Vec<u8>> {
        match self.format {
            Format::Single => self.single.clone(),
            Format::PMofN => {
                let mut out = Vec::new();
                for p in &self.parts {
                    out.extend_from_slice(p.as_ref()?);
                }
                self.total.map(|_| out)
            }
            #[cfg(feature = "btc")]
            Format::Bbqr => self.bbqr()?.finish().ok().map(|(_, data)| data),
            #[cfg(feature = "btc")]
            Format::Ur => {
                let d = self.ur()?;
                let cbor = d.message()?;
                Some(match d.ur_type() {
                    Some("bytes" | "crypto-psbt" | "psbt") => {
                        outscript::bcur::cbor_to_bytes(cbor).ok()?.to_vec()
                    }
                    _ => cbor.to_vec(),
                })
            }
            _ => None,
        }
    }

    /// The payload as text, once [`Parts::complete`]: text as it is; a
    /// binary PSBT (BBQr type `P`, a `crypto-psbt` or `psbt` UR) in Base64,
    /// as wallets write PSBTs out; other binary data in hex.
    pub fn text(&self) -> Option<String> {
        let data = self.result()?;
        #[cfg(feature = "btc")]
        {
            let psbt = match self.format {
                Format::Bbqr => self.bbqr()?.file_type()?.as_char() == 'P',
                Format::Ur => matches!(self.ur()?.ur_type(), Some("crypto-psbt" | "psbt")),
                _ => false,
            };
            if psbt {
                return Some(outscript::base64::encode(&data));
            }
            if matches!(self.format, Format::Bbqr | Format::Ur) {
                return Some(match String::from_utf8(data) {
                    Ok(t) => t,
                    Err(e) => hex(e.as_bytes()),
                });
            }
        }
        Some(String::from_utf8_lossy(&data).into_owned())
    }

    /// The BBQr parts so far, joined as far as they go.
    #[cfg(feature = "btc")]
    fn bbqr(&self) -> Option<outscript::bbqr::Joiner> {
        let mut j = outscript::bbqr::Joiner::new();
        for p in &self.seq {
            j.receive(p).ok()?;
        }
        Some(j)
    }

    /// The UR parts so far, decoded as far as they go.
    #[cfg(feature = "btc")]
    fn ur(&self) -> Option<outscript::bcur::Decoder> {
        let mut d = outscript::bcur::Decoder::new();
        for p in &self.seq {
            d.receive(p).ok()?;
        }
        Some(d)
    }

    /// Whether the parts so far agree with each other.
    #[cfg(feature = "btc")]
    fn check(&self) -> Result<(), &'static str> {
        match self.format {
            Format::Bbqr if self.bbqr().is_none() => Err("BBQr parts of different files"),
            Format::Ur if self.ur().is_none() => Err("UR parts of different messages"),
            _ => Ok(()),
        }
    }
}

/// Lower-case hex.
#[cfg(feature = "btc")]
fn hex(data: &[u8]) -> String {
    const H: &[u8; 16] = b"0123456789abcdef";
    data.iter()
        .flat_map(|b| {
            [
                H[usize::from(b >> 4)] as char,
                H[usize::from(b & 15)] as char,
            ]
        })
        .collect()
}

/// How [`sequence`] cuts a payload.
#[cfg(feature = "btc")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sequence {
    /// BBQr parts of at most this many characters, header included
    /// (compressed when that is shorter, as outscript's `bbqr::split` does).
    Bbqr(usize),
    /// UR parts of fragments of at most this many bytes: the first
    /// `fragment_count` parts, all a reader that misses none needs, in
    /// upper case, as a phone wallet puts them in alphanumeric QR codes.
    Ur(usize),
}

/// The codes a wallet would animate to show `text`: a PSBT (Base64 or hex)
/// goes as the binary file (BBQr type `P`, UR type `crypto-psbt`), anything
/// else as UTF-8 text (BBQr type `U`, UR type `bytes`).
#[cfg(feature = "btc")]
pub fn sequence(text: &str, how: Sequence) -> Result<Vec<String>, &'static str> {
    use outscript::{bbqr, bcur};
    let t = text.trim();
    let psbt: Option<Vec<u8>> = if t.starts_with("cHNidP8") {
        outscript::base64::decode(t).ok()
    } else if t.len().is_multiple_of(2)
        && t.is_ascii()
        && t.to_ascii_lowercase().starts_with("70736274ff")
    {
        (0..t.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&t[i..i + 2], 16).ok())
            .collect()
    } else {
        None
    };
    match how {
        Sequence::Bbqr(n) => {
            let (data, ft) = match &psbt {
                Some(p) => (&p[..], bbqr::FileType::PSBT),
                None => (text.as_bytes(), bbqr::FileType::UNICODE),
            };
            bbqr::split(data, ft, n).map_err(|_| "BBQr: parts too short, or too many")
        }
        Sequence::Ur(n) => {
            let (data, ty) = match &psbt {
                Some(p) => (&p[..], bcur::TYPE_CRYPTO_PSBT),
                None => (text.as_bytes(), bcur::TYPE_BYTES),
            };
            let mut e = bcur::Encoder::new(ty, &bcur::bytes_to_cbor(data), n)
                .map_err(|_| "UR: an empty payload, or fragments of 0 bytes")?;
            Ok((0..e.fragment_count())
                .map(|_| e.next_part().to_ascii_uppercase())
                .collect())
        }
    }
}

/// `pM ofN body` (Krux's `krux.qr`): the part index from 1, the total
/// (1 to 99), the body.
fn pmofn(data: &[u8]) -> Option<(usize, usize, &[u8])> {
    let rest = data.strip_prefix(b"p")?;
    let space = rest.iter().position(|&b| b == b' ')?;
    let head = core::str::from_utf8(&rest[..space]).ok()?;
    let (m, n) = head.split_once("of")?;
    let (m, n): (usize, usize) = (m.parse().ok()?, n.parse().ok()?);
    ((1..=99).contains(&n) && (1..=n).contains(&m)).then_some((m, n, &rest[space + 1..]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parts_assemble() {
        let mut p = Parts::default();
        p.add(b"p2of3 def").unwrap();
        assert!(!p.complete());
        p.add(b"p2of3 def").unwrap();
        p.add(b"p3of3 gh").unwrap();
        assert_eq!(p.count(), (2, 3));
        p.add(b"p1of3 abc").unwrap();
        assert!(p.complete());
        assert_eq!(p.result().unwrap(), b"abcdefgh");
        assert!(p.add(b"p1of2 x").is_err());
        assert!(p.add(b"plain").is_err());
        let mut s = Parts::default();
        s.add(b"cHNidP8B").unwrap();
        assert!(s.complete());
        assert_eq!(s.result().unwrap(), b"cHNidP8B");
        // Not a part header: a payload that starts with "p".
        assert_eq!(pmofn(b"p0of3 x"), None);
        assert_eq!(pmofn(b"psbt"), None);
    }

    /// scenarios/coldcard-mk3/unsigned.psbt, in Base64.
    #[cfg(feature = "btc")]
    const PSBT: &str = concat!(
        "cHNidP8BAHECAAAAAT7lkRHJCb3ITrYM+ARjkBicJf2ZlFvwAz9ESeRQRPcvAAAAAAD9////AmDq",
        "AAAAAAAAFgAUdR526BmRltRUlBxF0bOjI/FDO9ZYmAAAAAAAABYAFD40mF3Kb93J+zaZQOTH2OKH",
        "P1KcAAAAAAABAFICAAAAAaZW4WZ0x8FycXbF2oglvbjJbtrnggK01BhuSrgqCyGhAAAAAAD/////",
        "AaCGAQAAAAAAFgAUwM681sPTyox13F7GLr5VMw75EOIAAAAAAQEfoIYBAAAAAAAWABTAzrzWw9PK",
        "jHXcXsYuvlUzDvkQ4iIGAzDVT9DdQgpuX402JPXzSCyuNQ951fB1O/W+75wtka88GHPF2gpUAACA",
        "AAAAgAAAAIAAAAAAAAAAAAAAIgIDAlMkiI5Cmrjj268feAJki5zQHptBhIXF+kwbm1cA4aYYc8Xa",
        "ClQAAIAAAACAAAAAgAEAAAAAAAAAAA=="
    );

    /// A code put on a screen (2 px a module, on black) and read back.
    #[cfg(feature = "btc")]
    fn through_a_screen(text: &str) -> Vec<u8> {
        let s = encode(text.as_bytes(), Ecc::M).unwrap();
        let (w, h) = (s.size * 2 + 40, s.size * 2 + 40);
        let rgba = frame(
            &s,
            2,
            (20, 20),
            (w, h),
            [[0, 0, 0], [255, 255, 255], [0, 0, 0]],
        );
        read_rgba(w, h, &rgba).unwrap().data
    }

    #[test]
    #[cfg(feature = "btc")]
    fn bbqr_and_ur_sequences_read_back() {
        for (how, format) in [
            (Sequence::Bbqr(120), Format::Bbqr),
            (Sequence::Ur(60), Format::Ur),
        ] {
            let codes = sequence(PSBT, how).unwrap();
            assert!(codes.len() >= 3, "{how:?}: {codes:?}");
            // Out of order, the last first, each code seen twice.
            let mut p = Parts::default();
            for c in codes.iter().rev().chain(codes.iter().rev()) {
                p.add(&through_a_screen(c)).unwrap();
                if !p.complete() {
                    assert!(p.result().is_none() && p.text().is_none());
                }
            }
            assert!(p.complete(), "{how:?}");
            assert_eq!(p.format(), format);
            let (got, of) = p.count();
            assert_eq!(got, of);
            assert_eq!(p.text().unwrap(), PSBT, "{how:?}");
            assert_eq!(&p.result().unwrap()[..5], b"psbt\xff");
            // Text goes as text: BBQr type U, UR type bytes.
            let words = "abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about";
            let codes = sequence(
                words,
                match how {
                    Sequence::Bbqr(_) => Sequence::Bbqr(16),
                    Sequence::Ur(_) => Sequence::Ur(30),
                },
            )
            .unwrap();
            assert!(codes.len() >= 2);
            let mut p = Parts::default();
            for c in &codes {
                assert!(!p.complete());
                p.add(c.as_bytes()).unwrap();
            }
            assert_eq!(p.text().unwrap(), words);
            // Another kind of code among them is refused.
            assert!(p.add(b"p1of2 x").is_err());
            assert!(p.add(b"plain").is_err());
        }
        // The UR parts in lower case, as some wallets show them.
        let codes = sequence(PSBT, Sequence::Ur(100)).unwrap();
        let mut p = Parts::default();
        for c in &codes {
            p.add(c.to_ascii_lowercase().as_bytes()).unwrap();
        }
        assert_eq!(p.text().unwrap(), PSBT);
        // Parts of two files do not mix.
        let a = sequence(PSBT, Sequence::Bbqr(120)).unwrap();
        let b = sequence(PSBT, Sequence::Bbqr(60)).unwrap();
        assert_ne!(a.len(), b.len());
        let mut p = Parts::default();
        p.add(a[0].as_bytes()).unwrap();
        assert!(p.add(b[1].as_bytes()).is_err());
        p.add(a[1].as_bytes()).unwrap();
        assert_eq!(p.count(), (2, a.len()));
        let mut p = Parts::default();
        p.add(b"p1of2 x").unwrap();
        assert!(p.add(a[0].as_bytes()).is_err());
        // A hex PSBT goes as the same file.
        let hex_psbt = hex(&outscript::base64::decode(PSBT).unwrap());
        assert_eq!(
            sequence(&hex_psbt, Sequence::Bbqr(120)).unwrap(),
            sequence(PSBT, Sequence::Bbqr(120)).unwrap()
        );
    }

    #[test]
    fn reed_solomon_corrects() {
        // A version 5-Q block: 15 data codewords, 18 error-correction ones.
        let data: Vec<u8> = (0..15u8).map(|i| i.wrapping_mul(37) ^ 0x5a).collect();
        let mut block = data.clone();
        block.extend(rs_remainder(&data, &rs_divisor(18)));
        let good = block.clone();
        assert!(rs_correct(&mut block, 18, 9));
        for wrong in 1..=9usize {
            let mut b = good.clone();
            for k in 0..wrong {
                let at = (k * 7 + 3) % good.len();
                b[at] ^= 0x80 | (k as u8 + 1);
            }
            assert!(rs_correct(&mut b, 18, 9), "{wrong} errors");
            assert_eq!(b, good, "{wrong} errors");
        }
        // More than the limit is refused, never "corrected" to another word.
        let mut b = good.clone();
        for k in 0..3 {
            b[k * 5] ^= 0x11;
        }
        assert!(!rs_correct(&mut b, 18, 2));
    }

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

    /// `symbol` as a screen would draw it: `px` pixels a module, at
    /// (`x0`, `y0`) on a `w` × `h` RGBA frame, `dark`/`light` colours, the
    /// rest of the frame `bg`.
    fn frame(
        s: &Symbol,
        px: usize,
        (x0, y0): (usize, usize),
        (w, h): (usize, usize),
        [dark, light, bg]: [[u8; 3]; 3],
    ) -> Vec<u8> {
        let mut out = Vec::with_capacity(w * h * 4);
        let quiet = 2 * px;
        for y in 0..h {
            for x in 0..w {
                let inside = |v: usize, o: usize| v + quiet >= o && v < o + s.size * px + quiet;
                let c = if inside(x, x0) && inside(y, y0) {
                    if x >= x0 && y >= y0 && s.dark((x - x0) / px, (y - y0) / px) {
                        dark
                    } else {
                        light
                    }
                } else {
                    bg
                };
                out.extend_from_slice(&[c[0], c[1], c[2], 255]);
            }
        }
        out
    }

    #[test]
    fn a_rendered_symbol_reads_back() {
        let text: Vec<u8> = (0..1200u32).map(|i| b'a' + (i * 7 % 26) as u8).collect();
        for (len, ecc) in [
            (5, Ecc::L),
            (23, Ecc::M),
            (60, Ecc::Q),
            (150, Ecc::H),
            (300, Ecc::M),
            (700, Ecc::L),
            (1200, Ecc::L),
        ] {
            let s = encode(&text[..len], ecc).unwrap();
            for px in [1, 2, 3] {
                let (w, h) = (s.size * px + 40, s.size * px + 60);
                // Black on light grey, on a black screen: the address screen
                // of a Krux.
                let rgba = frame(
                    &s,
                    px,
                    (17, 23),
                    (w, h),
                    [[0, 0, 0], [190, 190, 190], [0, 0, 0]],
                );
                let d = read_rgba(w, h, &rgba)
                    .unwrap_or_else(|| panic!("v{} {ecc:?} at {px} px", s.version));
                assert_eq!((d.version, d.ecc), (s.version, ecc));
                assert_eq!(d.data, &text[..len]);
            }
        }
        // Light modules on dark: the same symbol inverted.
        let s = encode(b"inverted", Ecc::M).unwrap();
        let rgba = frame(
            &s,
            2,
            (10, 10),
            (80, 80),
            [[255, 255, 255], [0, 0, 0], [255, 255, 255]],
        );
        assert_eq!(read_rgba(80, 80, &rgba).unwrap().data, b"inverted");
        // The camera picture `render` draws.
        let g = render(&s, 640, 480);
        assert_eq!(read_grey(640, 480, &g).unwrap().data, b"inverted");
        // A damaged symbol does not read.
        let mut g = render(&encode(b"abandon about", Ecc::L).unwrap(), 210, 210);
        let px = 210 / (21 + 8);
        for y in 0..px * 3 {
            for x in 0..px * 3 {
                let (x, y) = (4 * px + 10 * px + x, 4 * px + 12 * px + y);
                g[y * 210 + x] ^= 0xff;
            }
        }
        assert!(read_grey(210, 210, &g).is_none());
        // Nothing to read.
        assert!(read_grey(8, 8, &[128; 64]).is_none());
    }

    #[test]
    fn alphanumeric_encoding() {
        // §7.4.4's example: "AC-42", version 1: 0010 000000101
        // 00111001110 11100111001 000010, then the terminator.
        let s = bit_stream(b"AC-42", true, 1, Ecc::M);
        assert_eq!(
            &s[..5],
            [
                0b0010_0000,
                0b0010_1001,
                0b1100_1110,
                0b1110_0111,
                0b0010_0001
            ]
        );
        assert_eq!(parse_segments(&s, 1).unwrap(), b"AC-42");
        // Not in the set: lower case, or nothing to choose from.
        assert!(encode_alphanumeric(b"ur:abc", Ecc::M).is_none());
        assert_eq!(encode_auto(b"ur:abc", Ecc::M).unwrap().version, 1);
        // Denser than byte mode, and it reads back.
        let text: Vec<u8> = (0..300u32)
            .map(|i| b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ $%*+-./:"[(i * 7 % 45) as usize])
            .collect();
        let a = encode_auto(&text, Ecc::M).unwrap();
        let b = encode(&text, Ecc::M).unwrap();
        assert!(a.version < b.version);
        // The count field widens at versions 10 and 27.
        for len in [1, 2, 25, 200, 900, 1800] {
            let s = encode_alphanumeric(&text.repeat(6)[..len], Ecc::L).unwrap();
            let g = render(&s, s.size as u32 + 8, s.size as u32 + 8);
            let d = read_grey(s.size + 8, s.size + 8, &g).unwrap();
            assert_eq!(d.data, &text.repeat(6)[..len], "{len}");
        }
    }

    #[test]
    fn numeric_and_alphanumeric_segments() {
        // §7.4.3's example: "01234567" in numeric mode, version 1:
        // 0001 0000001000 0000001100 0101011001 1000011, then a terminator.
        let mut b = Bits::default();
        for (v, n) in [(1, 4), (8, 10), (12, 10), (345, 10), (67, 7), (0, 4)] {
            b.push(v, n);
        }
        assert_eq!(parse_segments(&b.bytes, 1).unwrap(), b"01234567");
        // §7.4.4's example: "AC-42" in alphanumeric mode, version 1:
        // 0010 000000101 00111001110 11100111001 000010, after an ECI
        // designator (000003, 8 bits) that is skipped.
        let mut b = Bits::default();
        for (v, n) in [
            (7, 4),
            (3, 8),
            (2, 4),
            (5, 9),
            (462, 11),
            (1849, 11),
            (2, 6),
            (0, 4),
        ] {
            b.push(v, n);
        }
        assert_eq!(parse_segments(&b.bytes, 1).unwrap(), b"AC-42");
    }
}
