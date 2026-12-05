//! BIP-39 mnemonics: the English word list, the checksum, and the seed.
//!
//! <https://github.com/bitcoin/bips/blob/master/bip-0039.mediawiki>. The
//! word list is `bip-0039/english.txt` from that repository, embedded as is
//! (SHA-256 `2f5eed53…24dbda`, checked by a test).
//!
//! BIP-39 normalises the mnemonic and the passphrase to Unicode NFKD before
//! hashing. English words are ASCII, so the mnemonic needs nothing; a
//! passphrase is used as given, which is right for ASCII and for text that is
//! already NFKD (there are no Unicode tables in a `no_std` build). A
//! non-ASCII passphrase in another form would give a different seed than a
//! device that normalises; [`mnemonic_to_seed`] says so rather than guess.

use alloc::string::String;
use alloc::vec::Vec;

use purecrypto::hash::Sha512;

use super::{Error, sha256};

/// The 2048 words, one per line, in order.
const ENGLISH: &str = include_str!("english.txt");

/// The English word list, in index order.
pub fn wordlist() -> impl Iterator<Item = &'static str> {
    ENGLISH.lines()
}

/// The index of `word` in the English list (it is sorted, so a binary search
/// over the lines).
pub fn word_index(word: &str) -> Option<u16> {
    let words: Vec<&str> = wordlist().collect();
    words.binary_search(&word).ok().map(|i| i as u16)
}

/// The words of a mnemonic, lower-cased, whatever whitespace separated them.
pub fn normalize(mnemonic: &str) -> String {
    let words: Vec<String> = mnemonic
        .split_whitespace()
        .map(|w| w.to_lowercase())
        .collect();
    words.join(" ")
}

/// The entropy a mnemonic encodes, its checksum verified: 12, 15, 18, 21 or
/// 24 words of the English list, the last `words / 3` bits being the first
/// bits of SHA-256 of the entropy.
pub fn mnemonic_to_entropy(mnemonic: &str) -> Result<Vec<u8>, Error> {
    let words = normalize(mnemonic);
    let words: Vec<&str> = words.split(' ').filter(|w| !w.is_empty()).collect();
    if !matches!(words.len(), 12 | 15 | 18 | 21 | 24) {
        return Err(Error::Invalid(alloc::format!(
            "a mnemonic has 12, 15, 18, 21 or 24 words, not {}",
            words.len()
        )));
    }
    let list: Vec<&str> = wordlist().collect();
    let mut bits: Vec<bool> = Vec::with_capacity(words.len() * 11);
    for w in &words {
        let i = list
            .binary_search(w)
            .map_err(|_| Error::Invalid(alloc::format!("{w:?} is not a BIP-39 English word")))?;
        bits.extend((0..11).rev().map(|b| (i >> b) & 1 == 1));
    }
    let cs = words.len() / 3;
    let ent_bits = bits.len() - cs;
    let entropy: Vec<u8> = bits[..ent_bits]
        .chunks(8)
        .map(|c| c.iter().fold(0u8, |a, &b| a << 1 | u8::from(b)))
        .collect();
    let hash = sha256(&entropy);
    let want = (0..cs).map(|b| (hash[b / 8] >> (7 - b % 8)) & 1 == 1);
    if !bits[ent_bits..].iter().copied().eq(want) {
        return Err(Error::Invalid("BIP-39 checksum mismatch".into()));
    }
    Ok(entropy)
}

/// Whether `mnemonic` is a valid English BIP-39 mnemonic (word list and
/// checksum).
pub fn mnemonic_is_valid(mnemonic: &str) -> bool {
    mnemonic_to_entropy(mnemonic).is_ok()
}

/// The mnemonic for `entropy` (16, 20, 24, 28 or 32 bytes).
pub fn entropy_to_mnemonic(entropy: &[u8]) -> Result<String, Error> {
    if !matches!(entropy.len(), 16 | 20 | 24 | 28 | 32) {
        return Err(Error::Invalid(
            "entropy is 16 to 32 bytes, a multiple of 4".into(),
        ));
    }
    let hash = sha256(entropy);
    let cs = entropy.len() / 4;
    let bit = |i: usize| {
        let b = if i < entropy.len() * 8 {
            entropy[i / 8]
        } else {
            hash[(i - entropy.len() * 8) / 8]
        };
        (b >> (7 - i % 8)) & 1
    };
    let list: Vec<&str> = wordlist().collect();
    let n = (entropy.len() * 8 + cs) / 11;
    let words: Vec<&str> = (0..n)
        .map(|w| list[(0..11).fold(0usize, |a, k| a << 1 | usize::from(bit(w * 11 + k)))])
        .collect();
    Ok(words.join(" "))
}

/// The 64-byte seed: PBKDF2-HMAC-SHA512 of the mnemonic, salted with
/// `"mnemonic" + passphrase`, 2048 iterations. The mnemonic's checksum is
/// checked first (BIP-39 allows a seed from any sentence; a wallet check
/// wants to know the words were right). The passphrase must be ASCII or
/// already in NFKD (see the module notes); anything else is refused.
pub fn mnemonic_to_seed(mnemonic: &str, passphrase: &str) -> Result<[u8; 64], Error> {
    mnemonic_to_entropy(mnemonic)?;
    if !passphrase.is_ascii() {
        return Err(Error::Unsupported(
            "a non-ASCII passphrase needs NFKD normalisation (not built in)".into(),
        ));
    }
    let words = normalize(mnemonic);
    let mut salt = Vec::with_capacity(8 + passphrase.len());
    salt.extend_from_slice(b"mnemonic");
    salt.extend_from_slice(passphrase.as_bytes());
    let mut seed = [0u8; 64];
    purecrypto::kdf::pbkdf2::<Sha512>(words.as_bytes(), &salt, 2048, &mut seed);
    Ok(seed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::drive::btc::encoding::{hex, unhex};

    #[test]
    fn wordlist_is_the_published_one() {
        assert_eq!(wordlist().count(), 2048);
        assert_eq!(
            hex(&sha256(ENGLISH.as_bytes())),
            "2f5eed53a4727b4bf8880d8f3f199efc90e58503646d9ff8eff3a2ed3b24dbda"
        );
        assert_eq!(word_index("abandon"), Some(0));
        assert_eq!(word_index("zoo"), Some(2047));
        assert_eq!(word_index("bitcoin"), None);
    }

    /// From the BIP-39 test vectors (`vectors.json`, which BIP-39 links):
    /// entropy, mnemonic, seed, all with the passphrase "TREZOR".
    const VECTORS: &[(&str, &str, &str)] = &[
        (
            "00000000000000000000000000000000",
            "abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about",
            "c55257c360c07c72029aebc1b53c05ed0362ada38ead3e3e9efa3708e53495531f09a6987599d18264c1e1c92f2cf141630c7a3c4ab7c81b2f001698e7463b04",
        ),
        (
            "ffffffffffffffffffffffffffffffff",
            "zoo zoo zoo zoo zoo zoo zoo zoo zoo zoo zoo wrong",
            "ac27495480225222079d7be181583751e86f571027b0497b5b5d11218e0a8a13332572917f0f8e5a589620c6f15b11c61dee327651a14c34e18231052e48c069",
        ),
        (
            "ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff",
            "zoo zoo zoo zoo zoo zoo zoo zoo zoo zoo zoo zoo zoo zoo zoo zoo zoo zoo zoo zoo zoo zoo zoo vote",
            "dd48c104698c30cfe2b6142103248622fb7bb0ff692eebb00089b32d22484e1613912f0a5b694407be899ffd31ed3992c456cdf60f5d4564b8ba3f05a69890ad",
        ),
        (
            "9f6a2878b2520799a44ef18bc7df394e7061a224d2c33cd015b157d746869863",
            "panda eyebrow bullet gorilla call smoke muffin taste mesh discover soft ostrich alcohol speed nation flash devote level hobby quick inner drive ghost inside",
            "72be8e052fc4919d2adf28d5306b5474b0069df35b02303de8c1729c9538dbb6fc2d731d5f832193cd9fb6aeecbc469594a70e3dd50811b5067f3b88b28c3e8d",
        ),
        (
            "f585c11aec520db57dd353c69554b21a89b20fb0650966fa0a9d6f74fd989d8f",
            "void come effort suffer camp survey warrior heavy shoot primary clutch crush open amazing screen patrol group space point ten exist slush involve unfold",
            "01f5bced59dec48e362f2c45b5de68b9fd6c92c6634f44d6d40aab69056506f0e35524a518034ddc1192e1dacd32c1ed3eaa3c3b131c88ed8e7e54c49a5d0998",
        ),
    ];

    #[test]
    fn published_vectors() {
        for (ent, words, seed) in VECTORS {
            assert_eq!(hex(&mnemonic_to_entropy(words).unwrap()), *ent);
            assert_eq!(entropy_to_mnemonic(&unhex(ent).unwrap()).unwrap(), *words);
            assert_eq!(hex(&mnemonic_to_seed(words, "TREZOR").unwrap()), *seed);
        }
    }

    #[test]
    fn checksum_and_words_are_checked() {
        let abandon11 = "abandon ".repeat(11);
        assert!(mnemonic_is_valid(&(abandon11.clone() + "about")));
        assert!(mnemonic_is_valid(&("  ABANDON  ".repeat(11) + "\tabout\n")));
        assert!(!mnemonic_is_valid(&(abandon11.clone() + "abandon")));
        assert!(!mnemonic_is_valid(&(abandon11.clone() + "bitcoin")));
        assert!(!mnemonic_is_valid(&abandon11));
        assert!(mnemonic_to_seed(&(abandon11 + "about"), "é").is_err());
    }
}
