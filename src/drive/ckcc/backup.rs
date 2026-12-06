//! A Coldcard backup file, read back: an encrypted 7-Zip archive (AES-256)
//! whose password is the 12 words the device shows (hw-reference
//! `firmware-features.md` §7, `help-and-warning-screens.md` §9).
//!
//! The container is 7-Zip's, from its published format description
//! (`7zFormat.txt` in Igor Pavlov's LZMA SDK, public domain): a 32-byte
//! signature header pointing at a header at the end of the file, the header
//! describing *folders* (chains of coders) over *pack streams*. The AES
//! coder (method `06 F1 07 01`) derives its key as SHA-256 over 2^n rounds of
//! salt ‖ password (UTF-16LE) ‖ round counter (64-bit little-endian), and
//! decrypts AES-256-CBC with the IV in its properties. Only what a backup
//! needs is read: the Copy and AES coders in a chain, plain or encoded
//! headers, the file names. A compressing coder (LZMA, Deflate) is reported,
//! not decoded. Nothing here is Coinkite's.

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

use purecrypto::cipher::{Aes256, Cbc};
use purecrypto::hash::{Digest, Sha256};

/// The six bytes a 7-Zip archive starts with.
pub const SIGNATURE: [u8; 6] = [b'7', b'z', 0xBC, 0xAF, 0x27, 0x1C];

const AES: &[u8] = &[0x06, 0xF1, 0x07, 0x01];
const COPY: &[u8] = &[0x00];

/// CRC-32 (IEEE 802.3, reflected, as 7-Zip and zlib use it).
pub fn crc32(data: &[u8]) -> u32 {
    let mut c = 0xFFFF_FFFFu32;
    for &b in data {
        c ^= u32::from(b);
        for _ in 0..8 {
            c = if c & 1 != 0 {
                (c >> 1) ^ 0xEDB8_8320
            } else {
                c >> 1
            };
        }
    }
    !c
}

/// One coder of a folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Coder {
    /// Its method id (`06 F1 07 01` is AES-256 + SHA-256).
    pub method: Vec<u8>,
    /// Its properties.
    pub props: Vec<u8>,
}

impl Coder {
    /// The method's name, for a report.
    pub fn name(&self) -> String {
        match self.method.as_slice() {
            AES => "AES-256".into(),
            COPY => "Copy".into(),
            [0x03, 0x01, 0x01] => "LZMA".into(),
            [0x21] => "LZMA2".into(),
            [0x04, 0x01, 0x08] => "Deflate".into(),
            m => format!("method {}", crate::drive::proto::hex(m)),
        }
    }
}

/// A chain of coders over one pack stream (the only shape read here).
#[derive(Debug, Clone, PartialEq, Eq)]
struct Folder {
    /// In the archive's order.
    coders: Vec<Coder>,
    /// The order they decode in: the first takes the pack stream, each
    /// next one the output of the one before (the bind pairs), the last
    /// gives the unpacked data.
    order: Vec<usize>,
    /// Each coder's output size.
    sizes: Vec<u64>,
    crc: Option<u32>,
}

impl Folder {
    /// The unpacked size: the last coder's output.
    fn size(&self) -> u64 {
        self.order
            .last()
            .and_then(|&i| self.sizes.get(i))
            .copied()
            .unwrap_or(0)
    }
}

/// What a backup file is, without its password.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Structure {
    /// The format version (major, minor).
    pub version: (u8, u8),
    /// Whether the header is itself packed (encoded).
    pub encoded_header: bool,
    /// The coders of the first folder, in decoding order (the one that
    /// reads the file first).
    pub coders: Vec<Coder>,
    /// The AES coder's key-derivation rounds, as a power of two.
    pub cycles_power: Option<u8>,
}

/// The decrypted archive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Archive {
    /// What [`structure`] says.
    pub structure: Structure,
    /// Each file's name (empty when the header names none) and contents.
    pub files: Vec<(String, Vec<u8>)>,
}

struct Rd<'a> {
    b: &'a [u8],
    at: usize,
}

impl<'a> Rd<'a> {
    fn byte(&mut self) -> Result<u8, String> {
        let v = *self.b.get(self.at).ok_or("the header ends early")?;
        self.at += 1;
        Ok(v)
    }
    fn bytes(&mut self, n: usize) -> Result<&'a [u8], String> {
        let v = self
            .b
            .get(self.at..self.at + n)
            .ok_or("the header ends early")?;
        self.at += n;
        Ok(v)
    }
    /// 7-Zip's variable-length number: the first byte's leading ones count
    /// the little-endian bytes that follow; its remaining bits are the top.
    fn num(&mut self) -> Result<u64, String> {
        let first = self.byte()?;
        let mut v = 0u64;
        for i in 0..8 {
            let mask = 0x80u8 >> i;
            if first & mask == 0 {
                let high = u64::from(first & mask.wrapping_sub(1));
                return Ok(v | (high << (8 * i)));
            }
            v |= u64::from(self.byte()?) << (8 * i);
        }
        Ok(v)
    }
    /// An unknown property inside PackInfo, UnPackInfo or SubStreamsInfo:
    /// its size, then that many bytes, skipped (as 7-Zip's own reader skips
    /// them while it waits for the next property it knows). A stock Coldcard
    /// Mk3 backup has one, `01 00`, after its folder.
    fn skip(&mut self) -> Result<(), String> {
        let n = self.usize()?;
        self.bytes(n).map(|_| ())
    }
    fn usize(&mut self) -> Result<usize, String> {
        usize::try_from(self.num()?).map_err(|_| "a size out of range".into())
    }
    fn u32le(&mut self) -> Result<u32, String> {
        let b = self.bytes(4)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }
    /// A bit vector of `n` bits, preceded by an "all defined" byte when
    /// `all_byte`.
    fn bits(&mut self, n: usize, all_byte: bool) -> Result<Vec<bool>, String> {
        if all_byte && self.byte()? != 0 {
            return Ok(alloc::vec![true; n]);
        }
        let mut v = Vec::with_capacity(n);
        let mut cur = 0u8;
        for i in 0..n {
            if i % 8 == 0 {
                cur = self.byte()?;
            }
            v.push(cur & (0x80 >> (i % 8)) != 0);
        }
        Ok(v)
    }
    fn digests(&mut self, n: usize) -> Result<Vec<Option<u32>>, String> {
        let def = self.bits(n, true)?;
        def.into_iter()
            .map(|d| if d { self.u32le().map(Some) } else { Ok(None) })
            .collect()
    }
}

/// Streams info: where the pack streams are and the folders over them.
#[derive(Default)]
struct Streams {
    pack_pos: u64,
    pack_sizes: Vec<u64>,
    folders: Vec<Folder>,
    /// Per folder, the sizes of its files (SubStreamsInfo), when given.
    sub_sizes: Vec<Vec<u64>>,
    /// Per file, its CRC when the archive gives one (SubStreamsInfo).
    file_crcs: Vec<Option<u32>>,
}

fn folder(r: &mut Rd<'_>) -> Result<Folder, String> {
    let n = r.usize()?;
    let mut coders = Vec::new();
    let (mut ins, mut outs) = (0usize, 0usize);
    for _ in 0..n {
        let flag = r.byte()?;
        let method = r.bytes(usize::from(flag & 0x0F))?.to_vec();
        if flag & 0x10 != 0 {
            ins += r.usize()?;
            outs += r.usize()?;
        } else {
            ins += 1;
            outs += 1;
        }
        let props = if flag & 0x20 != 0 {
            let len = r.usize()?;
            r.bytes(len)?.to_vec()
        } else {
            Vec::new()
        };
        if flag & 0x80 != 0 {
            return Err("an alternative-methods coder (not in the format any more)".into());
        }
        coders.push(Coder { method, props });
    }
    if ins != outs {
        return Err(format!(
            "a folder of {ins} inputs and {outs} outputs (not a chain)"
        ));
    }
    if ins != n {
        return Err("a coder of several streams (not a chain)".into());
    }
    // Bind pairs: coder `i`'s input is coder `o`'s output. With one stream
    // per coder, stream numbers are coder numbers.
    let mut from = alloc::vec![None; n];
    for _ in 0..n - 1 {
        let (i, o) = (r.usize()?, r.usize()?);
        *from.get_mut(i).ok_or("a bind pair out of range")? = Some(o);
    }
    let first = (0..n)
        .find(|&i| from[i].is_none())
        .ok_or("a folder with no packed input")?;
    let mut order = alloc::vec![first];
    while let Some(next) = (0..n).find(|&i| from[i] == order.last().copied()) {
        if order.len() > n {
            return Err("a folder bound in a loop".into());
        }
        order.push(next);
    }
    if order.len() != n {
        return Err("a folder that is not one chain".into());
    }
    Ok(Folder {
        coders,
        order,
        sizes: Vec::new(),
        crc: None,
    })
}

fn streams(r: &mut Rd<'_>) -> Result<Streams, String> {
    let mut s = Streams::default();
    loop {
        match r.byte()? {
            0x00 => return Ok(s),
            0x06 => {
                s.pack_pos = r.num()?;
                let n = r.usize()?;
                loop {
                    match r.byte()? {
                        0x00 => break,
                        0x09 => s.pack_sizes = (0..n).map(|_| r.num()).collect::<Result<_, _>>()?,
                        0x0A => {
                            r.digests(n)?;
                        }
                        _ => r.skip()?,
                    }
                }
            }
            0x07 => {
                if r.byte()? != 0x0B {
                    return Err("UnPackInfo without Folder".into());
                }
                let n = r.usize()?;
                if r.byte()? != 0 {
                    return Err("external folders".into());
                }
                s.folders = (0..n).map(|_| folder(r)).collect::<Result<_, _>>()?;
                loop {
                    match r.byte()? {
                        0x00 => break,
                        0x0C => {
                            for f in &mut s.folders {
                                f.sizes = (0..f.coders.len())
                                    .map(|_| r.num())
                                    .collect::<Result<_, _>>()?;
                            }
                        }
                        0x0A => {
                            let d = r.digests(s.folders.len())?;
                            for (f, c) in s.folders.iter_mut().zip(d) {
                                f.crc = c;
                            }
                        }
                        _ => r.skip()?,
                    }
                }
            }
            0x08 => {
                let mut counts = alloc::vec![1usize; s.folders.len()];
                loop {
                    match r.byte()? {
                        0x00 => break,
                        0x0D => {
                            for c in &mut counts {
                                *c = r.usize()?;
                            }
                        }
                        0x09 => {
                            for (i, &c) in counts.iter().enumerate() {
                                let total = s.folders[i].size();
                                let mut v = Vec::new();
                                for _ in 1..c {
                                    v.push(r.num()?);
                                }
                                let sum: u64 = v.iter().sum();
                                if c > 0 {
                                    v.push(total.saturating_sub(sum));
                                }
                                s.sub_sizes.push(v);
                            }
                        }
                        0x0A => {
                            // Every file but the lone file of a folder whose
                            // own CRC is known (7zFormat.txt, SubStreamsInfo).
                            let lone = |i: usize| counts[i] == 1 && s.folders[i].crc.is_some();
                            let n: usize = (0..counts.len())
                                .filter(|&i| !lone(i))
                                .map(|i| counts[i])
                                .sum();
                            let mut d = r.digests(n)?.into_iter();
                            s.file_crcs.clear();
                            for (i, &c) in counts.iter().enumerate() {
                                for _ in 0..c {
                                    s.file_crcs.push(if lone(i) {
                                        s.folders[i].crc
                                    } else {
                                        d.next().flatten()
                                    });
                                }
                            }
                        }
                        _ => r.skip()?,
                    }
                }
                if s.sub_sizes.is_empty() {
                    for (i, &c) in counts.iter().enumerate() {
                        let total = s.folders[i].size();
                        s.sub_sizes.push(if c == 1 {
                            alloc::vec![total]
                        } else {
                            Vec::new()
                        });
                    }
                }
            }
            p => return Err(format!("property {p:#04x} in StreamsInfo")),
        }
    }
}

/// The AES key 7-Zip derives from `password` with these properties, and
/// the IV.
fn aes_key(props: &[u8], password: &str) -> Result<([u8; 32], [u8; 16], u8), String> {
    let b0 = *props.first().ok_or("an AES coder without properties")?;
    let power = b0 & 0x3F;
    let (mut salt, mut iv) = (Vec::new(), [0u8; 16]);
    if b0 & 0xC0 != 0 {
        let b1 = *props.get(1).ok_or("AES properties end early")?;
        let salt_len = usize::from((b0 >> 7) & 1) + usize::from(b1 >> 4);
        let iv_len = usize::from((b0 >> 6) & 1) + usize::from(b1 & 0x0F);
        salt = props
            .get(2..2 + salt_len)
            .ok_or("AES properties end early")?
            .to_vec();
        let v = props
            .get(2 + salt_len..2 + salt_len + iv_len)
            .ok_or("AES properties end early")?;
        iv[..v.len()].copy_from_slice(v);
    }
    let pw: Vec<u8> = password
        .encode_utf16()
        .flat_map(|u| u.to_le_bytes())
        .collect();
    let mut key = [0u8; 32];
    if power == 0x3F {
        let raw: Vec<u8> = salt.iter().chain(&pw).copied().take(32).collect();
        key[..raw.len()].copy_from_slice(&raw);
    } else {
        if power > 24 {
            return Err(format!("2^{power} key-derivation rounds"));
        }
        let mut h = Sha256::new();
        for round in 0u64..(1u64 << power) {
            h.update(&salt);
            h.update(&pw);
            h.update(&round.to_le_bytes());
        }
        key.copy_from_slice(h.finalize().as_ref());
    }
    Ok((key, iv, power))
}

/// Unpack one folder from its pack stream.
fn unpack(f: &Folder, packed: &[u8], password: &str) -> Result<Vec<u8>, String> {
    let mut data = packed.to_vec();
    for &i in &f.order {
        let c = &f.coders[i];
        let size = usize::try_from(f.sizes.get(i).copied().unwrap_or(data.len() as u64))
            .map_err(|_| "a size out of range")?;
        match c.method.as_slice() {
            COPY => {}
            AES => {
                let (key, iv, _) = aes_key(&c.props, password)?;
                if !data.len().is_multiple_of(16) {
                    return Err(format!("{} bytes of AES-CBC data", data.len()));
                }
                Cbc::new(Aes256::new(&key), &iv)
                    .decrypt(&mut data)
                    .map_err(|_| "AES-CBC: a partial block")?;
            }
            _ => return Err(format!("a {} coder (not decoded here)", c.name())),
        }
        if data.len() < size {
            return Err(format!("a coder gave {} bytes, not {size}", data.len()));
        }
        data.truncate(size);
    }
    if let Some(crc) = f.crc
        && crc32(&data) != crc
    {
        return Err("the unpacked data fails its CRC (a wrong password?)".into());
    }
    Ok(data)
}

/// The signature header: the format version and where the header is.
fn start(data: &[u8]) -> Result<((u8, u8), &[u8]), String> {
    if data.len() < 32 || data[..6] != SIGNATURE {
        return Err("not a 7-Zip archive (no signature)".into());
    }
    let le64 = |at: usize| {
        let mut b = [0u8; 8];
        b.copy_from_slice(&data[at..at + 8]);
        u64::from_le_bytes(b)
    };
    let crc = u32::from_le_bytes([data[8], data[9], data[10], data[11]]);
    if crc32(&data[12..32]) != crc {
        return Err("the start header fails its CRC".into());
    }
    let (off, len) = (le64(12), le64(20));
    let next_crc = u32::from_le_bytes([data[28], data[29], data[30], data[31]]);
    let at = usize::try_from(off)
        .ok()
        .and_then(|o| o.checked_add(32))
        .ok_or("a header offset out of range")?;
    let header = usize::try_from(len)
        .ok()
        .and_then(|l| data.get(at..at.checked_add(l)?))
        .ok_or("the header is past the end of the file")?;
    if crc32(header) != next_crc {
        return Err("the header fails its CRC".into());
    }
    Ok(((data[6], data[7]), header))
}

fn pack_streams<'a>(data: &'a [u8], s: &Streams) -> Result<Vec<&'a [u8]>, String> {
    let mut at = usize::try_from(s.pack_pos).map_err(|_| "a pack position out of range")? + 32;
    let mut v = Vec::new();
    for &n in &s.pack_sizes {
        let n = usize::try_from(n).map_err(|_| "a pack size out of range")?;
        v.push(
            data.get(at..at + n)
                .ok_or("a pack stream past the end of the file")?,
        );
        at += n;
    }
    Ok(v)
}

fn structure_of(version: (u8, u8), encoded: bool, f: Option<&Folder>) -> Structure {
    let coders: Vec<Coder> = f
        .map(|f| f.order.iter().map(|&i| f.coders[i].clone()).collect())
        .unwrap_or_default();
    let cycles_power = coders
        .iter()
        .find(|c| c.method == AES)
        .and_then(|c| c.props.first())
        .map(|b| b & 0x3F);
    Structure {
        version,
        encoded_header: encoded,
        coders,
        cycles_power,
    }
}

/// What the file is, checked as far as it can be without the password:
/// the signature, both header CRCs, and (for a plain header) its folders.
pub fn structure(data: &[u8]) -> Result<Structure, String> {
    let (version, header) = start(data)?;
    let mut r = Rd { b: header, at: 0 };
    match r.byte()? {
        0x17 => {
            let s = streams(&mut r)?;
            Ok(structure_of(version, true, s.folders.first()))
        }
        0x01 => {
            let (s, _) = main_streams(&mut r)?;
            Ok(structure_of(version, false, s.folders.first()))
        }
        p => Err(format!("a header that starts with {p:#04x}")),
    }
}

/// The header's streams, and whether FilesInfo follows.
fn main_streams(r: &mut Rd<'_>) -> Result<(Streams, bool), String> {
    let mut s = Streams::default();
    loop {
        match r.byte()? {
            0x00 => return Ok((s, false)),
            0x02 => return Err("archive properties (not read here)".into()),
            0x03 => {
                streams(r)?;
            }
            0x04 => s = streams(r)?,
            0x05 => return Ok((s, true)),
            p => return Err(format!("property {p:#04x} in the header")),
        }
    }
}

/// File names from FilesInfo (the header after MainStreamsInfo).
fn names(r: &mut Rd<'_>) -> Result<Vec<String>, String> {
    let n = r.usize()?;
    let mut names = Vec::new();
    loop {
        let p = r.byte()?;
        if p == 0x00 {
            break;
        }
        let size = r.usize()?;
        let body = r.bytes(size)?;
        if p == 0x11 {
            let b = body.get(1..).ok_or("an empty name list")?;
            let units: Vec<u16> = b
                .as_chunks::<2>()
                .0
                .iter()
                .map(|c| u16::from_le_bytes(*c))
                .collect();
            names = units
                .split(|&u| u == 0)
                .take(n)
                .map(String::from_utf16_lossy)
                .collect();
        }
    }
    Ok(names)
}

/// Decrypt the archive with `password` and return its files.
pub fn open(data: &[u8], password: &str) -> Result<Archive, String> {
    let (version, header) = start(data)?;
    let mut r = Rd { b: header, at: 0 };
    let mut plain;
    let encoded = match r.byte()? {
        0x17 => {
            let s = streams(&mut r)?;
            let f = s
                .folders
                .first()
                .ok_or("an encoded header without a folder")?;
            let packed = pack_streams(data, &s)?;
            plain = unpack(f, packed.first().ok_or("no pack stream")?, password)?;
            if plain.first() != Some(&0x01) {
                return Err("the decoded header is not a header (a wrong password?)".into());
            }
            true
        }
        0x01 => {
            plain = header.to_vec();
            false
        }
        p => return Err(format!("a header that starts with {p:#04x}")),
    };
    let mut r = Rd { b: &plain, at: 1 };
    let (s, has_files) = main_streams(&mut r)?;
    let file_names = if has_files {
        names(&mut r)?
    } else {
        Vec::new()
    };
    let packed = pack_streams(data, &s)?;
    let mut files = Vec::new();
    for (i, f) in s.folders.iter().enumerate() {
        let out = unpack(
            f,
            packed.get(i).ok_or("a folder without its pack stream")?,
            password,
        )?;
        let sizes = s
            .sub_sizes
            .get(i)
            .cloned()
            .unwrap_or_else(|| alloc::vec![out.len() as u64]);
        let mut at = 0usize;
        for n in sizes {
            let n = usize::try_from(n).map_err(|_| "a size out of range")?;
            let name = file_names.get(files.len()).cloned().unwrap_or_default();
            let body = out
                .get(at..at + n)
                .ok_or("a file past its folder")?
                .to_vec();
            if let Some(Some(crc)) = s.file_crcs.get(files.len())
                && crc32(&body) != *crc
            {
                return Err(format!("{name} fails its CRC (a wrong password?)"));
            }
            files.push((name, body));
            at += n;
        }
    }
    let structure = structure_of(version, encoded, s.folders.first());
    plain.clear();
    Ok(Archive { structure, files })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crc32_is_ieee() {
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
    }

    #[test]
    fn numbers_are_7zip_varints() {
        let mut r = Rd {
            b: &[0x05, 0x81, 0x02, 0xC0, 0x34, 0x12],
            at: 0,
        };
        assert_eq!(r.num().unwrap(), 5);
        assert_eq!(r.num().unwrap(), 0x0102);
        assert_eq!(r.num().unwrap(), 0x1234);
    }

    fn unhex(s: &str) -> Vec<u8> {
        crate::drive::proto::unhex(s).unwrap()
    }

    /// Made by 7-Zip 24 (`7zz a -m0=Copy -mhe=off -p"settle window police"`)
    /// from a 46-byte text file: a plain header, one folder of Copy then
    /// AES (2^19 rounds).
    const PLAIN_HEADER: &str = "377abcaf271c0004a21571d030000000000000004e0000000000000099f2a165407992c97f9f31a6cb1ea4c259c6a8b61ba5833f17f2f36edbf683bde8c4eb25acc6c9801e3d197c21a0af8f94946f360104060001093000070b0100022406f1070112530f4a5fcc51068fb00840e33a1d8bbd7059010001000c2d2d00080a0127b681cc000005011903000000110d0074002e0074007800740000000000";
    /// The same with the header encrypted too (`-mhe=on`).
    const ENCODED_HEADER: &str = "377abcaf271c000400a1e72190000000000000002e00000000000000ebd8eb50327526d88b8f9382f673df53a175074cbf2b6625b77bde8c5d7c949c1fe0cc316c2ec35a20d14947a99e3236d03b64013e599ed00fe340090e66442e41a97a10ccfc0c1e2ed3fed8c3dd020dd43ecd0c3f23b3f29b32c29a9ddc5e5938cd9e71bb74923799bd77d013e93f5d8c42a879cc13049c014c5bb5314fccb0b619b2b9d26c421e7a72eae7d77334fb67222fd217063001096000070b0100012406f1070112530fa8153bb1731277d4c6d49d357ea871e70c560a017f8c8b1d0000";
    const TEXT: &[u8] = b"mnemonic = abandon abandon about\nchain = BTC\n";

    #[test]
    fn a_7zip_archive_decrypts() {
        let data = unhex(PLAIN_HEADER);
        let s = structure(&data).unwrap();
        assert!(!s.encoded_header);
        assert_eq!(s.cycles_power, Some(19));
        let names: Vec<String> = s.coders.iter().map(Coder::name).collect();
        assert_eq!(names, ["AES-256", "Copy"]);
        let a = open(&data, "settle window police").unwrap();
        assert_eq!(a.files, [(String::from("t.txt"), TEXT.to_vec())]);
        let e = open(&data, "settle window polite").unwrap_err();
        assert!(e.contains("CRC"), "{e}");
    }

    #[test]
    fn an_encrypted_header_decrypts() {
        let data = unhex(ENCODED_HEADER);
        assert!(structure(&data).unwrap().encoded_header);
        let a = open(&data, "settle window police").unwrap();
        assert_eq!(a.files, [(String::from("t.txt"), TEXT.to_vec())]);
        assert!(open(&data, "nope").is_err());
    }

    #[test]
    fn a_damaged_archive_fails_its_crc() {
        let mut data = unhex(PLAIN_HEADER);
        let n = data.len();
        data[n - 20] ^= 1;
        assert!(structure(&data).unwrap_err().contains("CRC"));
    }

    /// A backup a device made (`ckcc save backup FILE`), opened with its
    /// words. Runs only with `WLTEMU_CKCC_BACKUP` (the file) and
    /// `WLTEMU_CKCC_BACKUP_WORDS`.
    #[cfg(feature = "std")]
    #[test]
    fn a_device_backup_opens() {
        let (Some(f), Some(w)) = (
            std::env::var_os("WLTEMU_CKCC_BACKUP"),
            std::env::var("WLTEMU_CKCC_BACKUP_WORDS").ok(),
        ) else {
            return;
        };
        let data = std::fs::read(f).unwrap();
        let a = open(&data, &w).unwrap();
        assert_eq!(a.files.len(), 1, "{:?}", a.structure);
        assert!(a.files[0].1.starts_with(b"# Coldcard backup file!"));
    }

    #[test]
    fn a_non_archive_is_refused() {
        assert!(structure(b"not a seven-zip file at all, sorry").is_err());
    }
}
