//! The host's half of a Model One matrix ("advanced") recovery, learned
//! black-box from the emulated device's screen (no firmware or trezorlib
//! source): the device asks for "the Nth word of your mnemonic" and draws a
//! grid under the prompt. Each cell holds a letter range of the word's
//! prefix ("A-B", "C", "AP-AR", "ARE", "AB A-O": prefix AB, third letter A
//! to O), or, at the last step, whole words, or "-" for an empty cell. The
//! host answers `WordAck` with the keypad position of the cell that holds
//! the wanted word:
//!
//! ```text
//! 3x3 grid      2x3 word list (left and right only)
//! 7 8 9         7 | 9
//! 4 5 6         4 | 6
//! 1 2 3         1 | 3
//! ```

use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

/// Whether `word` is behind `cell`.
fn fits(cell: &str, word: &str) -> bool {
    let cell = cell.trim().to_lowercase();
    if cell.is_empty() || cell == "-" {
        return false;
    }
    let (prefix, range) = match cell.split_once(' ') {
        Some((p, r)) => (p.to_string(), r.to_string()),
        None => (String::new(), cell),
    };
    let Some(rest) = word.strip_prefix(prefix.as_str()) else {
        return false;
    };
    match range.split_once('-') {
        Some((lo, hi)) => {
            let (lo, hi) = (lo.trim(), hi.trim());
            let head = &rest[..lo.len().min(rest.len())];
            lo <= head && head <= hi
        }
        None => rest.starts_with(range.as_str()),
    }
}

/// The word to type on the host for a release with no matrix recovery
/// (Model One 1.3.6 to 1.4.2, which answer a matrix `RecoveryDevice` with
/// their scrambled-words recovery): the device names the word to type,
/// either a decoy outright ("Please enter the word victory on your
/// computer") or a real one by its place in the mnemonic ("Please enter the
/// 12th word of your mnemonic", with no grid under it). `None` when `text`
/// is not such a screen (a grid, say).
pub fn typed_word(text: &str, mnemonic: &str) -> Option<String> {
    let joined = text
        .split('|')
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    if joined.contains("on your computer") {
        let (_, rest) = joined.split_once("enter the word ")?;
        let word = rest.split_whitespace().next()?;
        return Some(word.to_lowercase());
    }
    if !joined.trim_end().ends_with("of your mnemonic") {
        return None;
    }
    let index = ordinal(&joined)?;
    mnemonic
        .split_whitespace()
        .nth(index.checked_sub(1)?)
        .map(str::to_lowercase)
}

/// The key to answer for the screen `text` (lines joined by ` | `, as a
/// scenario's `capture X screen` reads it), recovering `mnemonic`.
pub fn key(text: &str, mnemonic: &str) -> Result<u8, String> {
    let lines: Vec<&str> = text
        .split('|')
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    let words: Vec<&str> = mnemonic.split_whitespace().collect();
    let joined = lines.join(" ");
    let index = ordinal(&joined).ok_or_else(|| format!("no 'Nth word' prompt on {joined:?}"))?;
    let word = words
        .get(index.wrapping_sub(1))
        .ok_or_else(|| format!("the device asks for word {index} of {}", words.len()))?
        .to_lowercase();
    let last = lines
        .iter()
        .rposition(|l| l.contains("mnemonic"))
        .ok_or_else(|| format!("no prompt on {joined:?}"))?;
    // One line per grid row, its cells split by the gaps between the boxes
    // (read as `│`). The cells' capital I and the bold lowercase l are the
    // same bitmap: in a cell of capitals it is an I.
    let cells: Vec<String> = lines[last + 1..]
        .iter()
        .flat_map(|row| row.split('│'))
        .map(|c| {
            let c = c.trim();
            if c.chars().any(char::is_uppercase) {
                c.replace('l', "I")
            } else {
                c.to_string()
            }
        })
        .collect();
    if cells
        .iter()
        .any(|c| c.contains(crate::drive::glyph::UNKNOWN))
    {
        return Err(format!("unknown glyphs in the cells {cells:?}: learn them"));
    }
    let keys: &[u8] = match cells.len() {
        9 => &[7, 8, 9, 4, 5, 6, 1, 2, 3],
        6 => &[7, 9, 4, 6, 1, 3],
        n => return Err(format!("expected 6 or 9 cells, read {n}: {cells:?}")),
    };
    let exact: Vec<u8> = keys
        .iter()
        .zip(&cells)
        .filter(|(_, c)| c.to_lowercase() == word)
        .map(|(k, _)| *k)
        .collect();
    let hits = if exact.is_empty() {
        keys.iter()
            .zip(&cells)
            .filter(|(_, c)| fits(c, &word))
            .map(|(k, _)| *k)
            .collect()
    } else {
        exact
    };
    match hits[..] {
        [k] => Ok(k),
        _ => Err(format!(
            "word {index} ({word}): {} cells fit in {cells:?}",
            hits.len()
        )),
    }
}

/// N in "Nth word" (1st, 2nd, 3rd, 4th ...).
fn ordinal(text: &str) -> Option<usize> {
    let at = text.find(" word")?;
    let head = &text[..at];
    let suffix_start = head.len().checked_sub(2)?;
    if !matches!(&head[suffix_start..], "st" | "nd" | "rd" | "th") {
        return None;
    }
    let digits: String = head[..suffix_start]
        .chars()
        .rev()
        .take_while(char::is_ascii_digit)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    digits.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    const M: &str = "abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about";

    #[test]
    fn types_the_word_named() {
        let s = "ⓘ Please enter the word victory on your computer";
        assert_eq!(typed_word(s, M).as_deref(), Some("victory"));
        let s = "ⓘ Please enter the | 12th word | of your mnemonic";
        assert_eq!(typed_word(s, M).as_deref(), Some("about"));
        let s = "Please enter the | 12th word of your mnemonic | A-B │ C-D │ E-F";
        assert_eq!(typed_word(s, M), None);
    }

    #[test]
    fn picks_the_range_cell() {
        let s = "Please enter the | 12th word of your mnemonic | A-B │ C-D │ E-F | G-H │ I-K │ L-M | N-P │ Q-S │ T-Z";
        assert_eq!(key(s, M), Ok(7));
    }

    #[test]
    fn picks_prefix_ranges_and_whole_words() {
        let s = "Please enter the | 1st word of your mnemonic | AB A-O │ AB P-Z │ AC | AD │ AE │ AF | AG │ AH │ AI";
        assert_eq!(key(s, M), Ok(7));
        let s = "Please enter the | 12th word of your mnemonic | about │ above | absent │ absorb | abstract │ absurd";
        assert_eq!(key(s, M), Ok(7));
        let s = "Please enter the | 3rd word of your mnemonic | ability │ able | about │ above | abandon │ -";
        assert_eq!(key(s, M), Ok(1));
    }

    #[test]
    fn reads_a_capital_i_read_as_l() {
        let s = "Please enter the | 2nd word of your mnemonic | lA │ AB │ AC | AD │ AE │ AF | AG │ AH │ AI";
        assert_eq!(key(s, M), Ok(8));
    }

    #[test]
    fn says_why_it_cannot_answer() {
        assert!(key("Home screen", M).is_err());
        assert!(key("Please enter the | 2nd word of your mnemonic | A? │ B", M).is_err());
    }
}
