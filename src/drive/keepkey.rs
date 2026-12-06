//! The host side of the KeepKey wire protocol.
//!
//! A KeepKey frames its messages exactly as a Trezor does (observed on the
//! emulated interrupt endpoint: `?##`, the type as a big-endian u16, the
//! length as a big-endian u32, then the protobuf payload, in 64-byte
//! reports), so the session is [`super::trezor::Session`] speaking
//! [`schema::SCHEMA`], learned from a KeepKey image: the message map and its
//! nanopb field tables (tools/keepkey-schema/FORMAT.md). A scenario opens it
//! with `trezor start` on a KeepKey, as on a Trezor (docs/automation.md).
//!
//! The KeepKey firmware is LGPL-3.0 and derives from Trezor's GPL code;
//! neither source was read (CLAUDE.md).

pub mod schema;

use alloc::collections::BTreeMap;
use alloc::format;
use alloc::string::String;

use crate::catalog::{Model, Vendor};
use crate::drive::Rect;
use crate::drive::proto::Schema;

/// Where the cipher screen of a recovery draws its two alphabets (observed
/// on 7.14.2): the plain letters `a`-`m` over their cipher letters, then
/// `n`-`z` over theirs, right of the "Recovery Cipher:" label. Each pair
/// of rows: (plain, cipher).
pub const CIPHER_ROWS: [(Rect, Rect); 2] = [
    (
        Rect {
            x: 70,
            y: 0,
            w: 186,
            h: 14,
        },
        Rect {
            x: 70,
            y: 14,
            w: 186,
            h: 17,
        },
    ),
    (
        Rect {
            x: 70,
            y: 31,
            w: 186,
            h: 15,
        },
        Rect {
            x: 70,
            y: 46,
            w: 186,
            h: 18,
        },
    ),
];

/// The substitution a cipher screen shows: plain letter to the letter to
/// send. `rows` are the texts read from [`CIPHER_ROWS`], in order (plain,
/// cipher, plain, cipher).
pub fn cipher_table(rows: [&str; 4]) -> Result<BTreeMap<char, char>, String> {
    let mut t = BTreeMap::new();
    for pair in [(rows[0], rows[1]), (rows[2], rows[3])] {
        let plain: alloc::vec::Vec<char> = pair.0.chars().filter(|c| !c.is_whitespace()).collect();
        let cipher: alloc::vec::Vec<char> = pair.1.chars().filter(|c| !c.is_whitespace()).collect();
        if plain.len() != 13
            || cipher.len() != 13
            || plain.iter().chain(&cipher).any(|c| !c.is_ascii_lowercase())
        {
            return Err(format!(
                "not a cipher screen: {:?} over {:?}",
                pair.0, pair.1
            ));
        }
        t.extend(plain.into_iter().zip(cipher));
    }
    Ok(t)
}

/// What the host sends for a `CharacterRequest`, recovering `mnemonic`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CipherAnswer {
    /// This plain letter, to be sent through the screen's cipher.
    Letter(char),
    /// A space: the word is complete, on to the next.
    Space,
    /// `done`: the last word is complete.
    Done,
}

/// The answer to a `CharacterRequest` for (`word_pos`, `character_pos`):
/// the word's next letter, up to its first four (enough to name any BIP-39
/// word, which the device completes, observed), then a space, or `done`
/// after the last word.
pub fn cipher_answer(
    mnemonic: &str,
    word_pos: usize,
    character_pos: usize,
) -> Result<CipherAnswer, String> {
    let words: alloc::vec::Vec<&str> = mnemonic.split_whitespace().collect();
    let w = words
        .get(word_pos)
        .ok_or_else(|| format!("the device asks for word {word_pos} of {}", words.len()))?;
    let typed = w.len().min(4);
    Ok(match w.chars().nth(character_pos) {
        Some(c) if character_pos < typed => CipherAnswer::Letter(c),
        _ if word_pos + 1 == words.len() => CipherAnswer::Done,
        _ => CipherAnswer::Space,
    })
}

/// The wire schema a host session on `model` speaks: KeepKey's on a
/// KeepKey, `None` for the other families.
pub fn schema_for(model: &Model) -> Option<&'static Schema> {
    (model.vendor == Vendor::KeepKey).then_some(&schema::SCHEMA)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cipher_screens() {
        // As 7.14.2 drew its first cipher (seed 1).
        let t = cipher_table([
            "abcdefghijklm",
            "yagfxptnqrkoc",
            "nopqrstuvwxyz",
            "imvzhdwblujes",
        ])
        .unwrap();
        assert_eq!(t[&'a'], 'y');
        assert_eq!(t[&'n'], 'i');
        assert_eq!(t[&'z'], 's');
        assert!(cipher_table(["abc", "yag", "nop", "imv"]).is_err());
        assert!(
            cipher_table([
                "abcdefghijklm",
                "y?gfxptnqrkoc",
                "nopqrstuvwxyz",
                "imvzhdwblujes"
            ])
            .is_err()
        );
    }

    #[test]
    fn cipher_answers() {
        let m = "abandon about";
        assert_eq!(cipher_answer(m, 0, 0), Ok(CipherAnswer::Letter('a')));
        assert_eq!(cipher_answer(m, 0, 3), Ok(CipherAnswer::Letter('n')));
        assert_eq!(cipher_answer(m, 0, 4), Ok(CipherAnswer::Space));
        assert_eq!(cipher_answer(m, 1, 4), Ok(CipherAnswer::Done));
        assert_eq!(cipher_answer("zoo", 0, 3), Ok(CipherAnswer::Done));
        assert!(cipher_answer(m, 2, 0).is_err());
    }

    #[test]
    fn the_schema_has_what_the_scenarios_send() {
        let s = &schema::SCHEMA;
        for name in [
            "Initialize",
            "ResetDevice",
            "EntropyAck",
            "RecoveryDevice",
            "CharacterAck",
            "GetAddress",
            "GetPublicKey",
            "ApplySettings",
            "SignMessage",
            "SignTx",
            "TxAckInput",
            "TxAckOutput",
            "TxAckPrevMeta",
            "TxAckPrevInput",
            "TxAckPrevOutput",
        ] {
            assert!(s.message(name).is_some(), "{name}");
        }
        // The image's own TxAck answers wire id 22.
        assert_eq!(s.by_wire_id(22).map(|m| m.name), Some("TxAck"));
        assert_eq!(s.by_wire_id(80).map(|m| m.name), Some("CharacterRequest"));
    }
}
