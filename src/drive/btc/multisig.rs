//! M-of-N multisig wallets as a Coldcard enrols them: the setup file, the
//! redeem/witness script of one address, and the address.
//!
//! The file is the plain-text form a Coldcard exports and imports (hw-reference
//! `wallet-export-formats.md`, Format J1): `Name:`, `Policy: M of N`,
//! `Format:` (absent for P2SH), `Derivation:` (applying to the cosigners
//! that follow it), then one `XFP: xpub` line per cosigner, `#` comments.
//!
//! The script is BIP-11's bare multisig, `OP_M <key>… OP_N OP_CHECKMULTISIG`,
//! its keys sorted as BIP-67 says (lexicographically, compressed); it is
//! wrapped as BIP-16 P2SH, BIP-141 P2WSH, or P2WSH nested in P2SH. The
//! derivation is BIP-32 (outscript); nothing here is Coinkite's.

use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

use outscript::bip32::{DerivationPath, ExtendedKey, ExtendedPubKey, XPUB};
use outscript::hash::{hash160, sha256_once};

use super::{Error, Network};

/// How the script is paid to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Format {
    /// BIP-16 P2SH (`3…`).
    P2sh,
    /// BIP-141 P2WSH (`bc1q…`, 32-byte program).
    P2wsh,
    /// P2WSH nested in P2SH (`3…`).
    P2shP2wsh,
}

impl Format {
    /// The `Format:` value of a setup file (case ignored): `P2SH`, `P2WSH`,
    /// `P2SH-P2WSH` (and the obsolete `P2WSH-P2SH`).
    pub fn parse(s: &str) -> Option<Format> {
        Some(match s.trim().to_ascii_uppercase().as_str() {
            "P2SH" => Format::P2sh,
            "P2WSH" => Format::P2wsh,
            "P2SH-P2WSH" | "P2WSH-P2SH" => Format::P2shP2wsh,
            _ => return None,
        })
    }

    /// Its name in a setup file.
    pub fn name(self) -> &'static str {
        match self {
            Format::P2sh => "P2SH",
            Format::P2wsh => "P2WSH",
            Format::P2shP2wsh => "P2SH-P2WSH",
        }
    }

    /// The ckcc address format code (hw-reference `usb-ckcc-protocol.md`
    /// §3.6: `AF_P2SH`, `AF_P2WSH`, `AF_P2WSH_P2SH`).
    pub fn ckcc_code(self) -> u32 {
        match self {
            Format::P2sh => 0x08,
            Format::P2wsh => 0x0e,
            Format::P2shP2wsh => 0x1a,
        }
    }
}

/// One cosigner: its master fingerprint, the path from its master key to
/// the xpub, and the xpub.
#[derive(Debug, Clone)]
pub struct Cosigner {
    /// The master key fingerprint, as its bytes.
    pub xfp: [u8; 4],
    /// The path from that master key to [`Cosigner::xpub`].
    pub path: Vec<u32>,
    /// The account key.
    pub xpub: ExtendedPubKey,
    /// The xpub as the file spells it.
    pub text: String,
}

/// A multisig wallet.
#[derive(Debug, Clone)]
pub struct Multisig {
    /// Its name.
    pub name: String,
    /// Signatures needed.
    pub m: usize,
    /// The cosigners, in the file's order.
    pub keys: Vec<Cosigner>,
    /// How its scripts are paid to.
    pub format: Format,
}

fn path_of(s: &str) -> Result<Vec<u32>, Error> {
    let s = s.trim().replace(['h', 'H'], "'");
    Ok(DerivationPath::parse(&s)?.iter().collect())
}

/// A path as text, `'` for hardened.
pub fn path_text(path: &[u32]) -> String {
    let mut s = String::from("m");
    for i in path {
        if i & 0x8000_0000 != 0 {
            s.push_str(&format!("/{}'", i & 0x7fff_ffff));
        } else {
            s.push_str(&format!("/{i}"));
        }
    }
    s
}

impl Multisig {
    /// Read a setup file.
    pub fn parse(text: &str) -> Result<Multisig, Error> {
        let bad = |w: &str| Error::Malformed(format!("multisig setup file: {w}"));
        let mut name = String::new();
        let mut policy: Option<(usize, usize)> = None;
        let mut format = Format::P2sh;
        let mut path: Option<Vec<u32>> = None;
        let mut keys = Vec::new();
        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let (k, v) = line
                .split_once(':')
                .ok_or_else(|| bad(&format!("a line without `:` ({line})")))?;
            let (k, v) = (k.trim(), v.trim());
            match k.to_ascii_lowercase().as_str() {
                "name" => name = v.to_string(),
                "policy" => {
                    let (m, n) = v
                        .split_once(" of ")
                        .ok_or_else(|| bad(&format!("Policy: {v}")))?;
                    let num = |s: &str| s.trim().parse::<usize>().map_err(|_| bad(v));
                    policy = Some((num(m)?, num(n)?));
                }
                "format" => {
                    format = Format::parse(v).ok_or_else(|| bad(&format!("Format: {v}")))?
                }
                "derivation" => path = Some(path_of(v)?),
                _ if k.len() == 8 && k.bytes().all(|b| b.is_ascii_hexdigit()) => {
                    let xfp: [u8; 4] = super::unhex(k)?
                        .try_into()
                        .map_err(|_| bad("a fingerprint"))?;
                    let (_, key) = ExtendedKey::decode(v)?;
                    keys.push(Cosigner {
                        xfp,
                        path: path
                            .clone()
                            .ok_or_else(|| bad("a cosigner before Derivation:"))?,
                        xpub: key.to_public(),
                        text: v.to_string(),
                    });
                }
                _ => return Err(bad(&format!("an unknown line ({line})"))),
            }
        }
        let (m, n) = policy.ok_or_else(|| bad("no Policy:"))?;
        if n != keys.len() || m == 0 || m > n || n > 15 {
            return Err(bad(&format!("Policy: {m} of {n} with {} keys", keys.len())));
        }
        Ok(Multisig {
            name,
            m,
            keys,
            format,
        })
    }

    /// The setup file (Format J1, one `Derivation:` per run of cosigners
    /// sharing it).
    pub fn to_text(&self) -> String {
        let mut s = format!(
            "# Coldcard Multisig setup file (wltemu)\n#\nName: {}\nPolicy: {} of {}\n",
            self.name,
            self.m,
            self.keys.len()
        );
        if self.format != Format::P2sh {
            s.push_str(&format!("Format: {}\n", self.format.name()));
        }
        let mut last: Option<&[u32]> = None;
        for k in &self.keys {
            if last != Some(&k.path[..]) {
                s.push_str(&format!("\nDerivation: {}\n\n", path_text(&k.path)));
                last = Some(&k.path);
            }
            s.push_str(&format!(
                "{}: {}\n",
                super::hex(&k.xfp).to_ascii_uppercase(),
                k.xpub.encode(XPUB)
            ));
        }
        s
    }

    /// The number of cosigners.
    pub fn n(&self) -> usize {
        self.keys.len()
    }

    /// The XOR of every cosigner's fingerprint as a little-endian `u32`
    /// (ckcc's `msck`, §3.7).
    pub fn xfp_xor(&self) -> u32 {
        self.keys
            .iter()
            .fold(0, |a, k| a ^ u32::from_le_bytes(k.xfp))
    }

    /// The script of the address at `sub` (non-hardened indices below each
    /// xpub: `[0, 5]` is `…/0/5`), and for each of its keys in script order
    /// the cosigner it belongs to.
    pub fn script(&self, sub: &[u32]) -> Result<(Vec<u8>, Vec<usize>), Error> {
        let mut pks = Vec::new();
        for (i, k) in self.keys.iter().enumerate() {
            let child = k.xpub.derive_path(sub.iter().copied())?;
            pks.push((child.public_key().serialize_compressed(), i));
        }
        pks.sort();
        let mut s = alloc::vec![0x50 + self.m as u8];
        for (pk, _) in &pks {
            s.push(33);
            s.extend_from_slice(pk);
        }
        s.push(0x50 + pks.len() as u8);
        s.push(0xae);
        Ok((s, pks.into_iter().map(|(_, i)| i).collect()))
    }

    /// The output script of the address at `sub`.
    pub fn script_pubkey(&self, sub: &[u32]) -> Result<Vec<u8>, Error> {
        let (s, _) = self.script(sub)?;
        let p2sh = |inner: &[u8]| {
            let mut o = alloc::vec![0xa9, 20];
            o.extend_from_slice(&hash160(inner));
            o.push(0x87);
            o
        };
        let p2wsh = |ws: &[u8]| {
            let mut o = alloc::vec![0x00, 32];
            o.extend_from_slice(&sha256_once(ws));
            o
        };
        Ok(match self.format {
            Format::P2sh => p2sh(&s),
            Format::P2wsh => p2wsh(&s),
            Format::P2shP2wsh => p2sh(&p2wsh(&s)),
        })
    }

    /// The address at `sub` on `network`.
    pub fn address(&self, sub: &[u32], network: Network) -> Result<String, Error> {
        super::script_to_address(&self.script_pubkey(sub)?, network)
            .ok_or_else(|| Error::Invalid("no address for this script".into()))
    }
}

/// A relative path, `0/5`, as its indices (`[0, 5]`).
pub fn subpath(s: &str) -> Result<Vec<u32>, Error> {
    path_of(s.trim_start_matches("m/"))
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILE: &str = include_str!("../../../scenarios/coldcard-mk3/multisig.txt");

    #[test]
    fn a_setup_file_reads_and_writes_back() {
        let ms = Multisig::parse(FILE).unwrap();
        assert_eq!((ms.m, ms.n(), ms.format), (2, 3, Format::P2wsh));
        assert_eq!(ms.name, "wltemu 2of3");
        assert_eq!(path_text(&ms.keys[1].path), "m/48'/0'/0'/2'");
        assert_eq!(ms.to_text(), FILE);
    }

    #[test]
    fn the_script_is_bip67_sorted_and_wrapped_per_format() {
        let mut ms = Multisig::parse(FILE).unwrap();
        let (s, order) = ms.script(&[0, 0]).unwrap();
        assert_eq!((s[0], s[s.len() - 2], s[s.len() - 1]), (0x52, 0x53, 0xae));
        let keys: Vec<&[u8]> = (0..3).map(|i| &s[2 + 34 * i..35 + 34 * i]).collect();
        assert!(keys.windows(2).all(|w| w[0] < w[1]));
        let mut o = order.clone();
        o.sort();
        assert_eq!(o, [0, 1, 2]);
        assert!(
            ms.address(&[0, 0], Network::Main)
                .unwrap()
                .starts_with("bc1q")
        );
        ms.format = Format::P2sh;
        assert!(ms.address(&[0, 0], Network::Main).unwrap().starts_with('3'));
        ms.format = Format::P2shP2wsh;
        assert!(ms.address(&[0, 0], Network::Main).unwrap().starts_with('3'));
    }

    #[test]
    fn a_bad_policy_is_refused() {
        let bad = FILE.replace("Policy: 2 of 3", "Policy: 2 of 4");
        assert!(Multisig::parse(&bad).is_err());
    }
}
