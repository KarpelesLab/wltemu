//! Firmware images: recognising them, taking them apart, finding them.
//!
//! wltemu never ships a vendor image (docs/firmware.md). It loads what the
//! user supplies or what [`sources`] points the fetcher at, and this module
//! turns those bytes into the flash contents a board programs before reset.
//!
//! | format | who | module |
//! |---|---|---|
//! | DfuSe (ST UM0391) | Coldcard `.dfu`: app + bootloader elements | [`dfuse`] |
//! | `TRZR` / `TRZF` / `TRZV` headers | Trezor `.bin` | [`trezor`] |

pub mod dfuse;
pub mod sources;
pub mod trezor;

/// What [`identify`] found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Image {
    /// A DfuSe container.
    DfuSe(dfuse::DfuSe),
    /// A Trezor firmware image.
    Trezor(trezor::TrezorImage),
}

/// Recognise an image by its magic and parse it.
pub fn identify(bytes: &[u8]) -> crate::Result<Image> {
    if bytes.starts_with(dfuse::MAGIC) {
        return dfuse::parse(bytes).map(Image::DfuSe);
    }
    if let Some(img) = trezor::parse(bytes)? {
        return Ok(Image::Trezor(img));
    }
    Err(crate::Error::BadImage("unrecognised firmware format"))
}

/// CRC-32 (IEEE 802.3, reflected, polynomial 0xEDB88320), without the final
/// inversion: the DFU suffix's `dwCRC` is this value (USB DFU 1.1, appendix B).
pub(crate) fn crc32_dfu(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in data {
        crc ^= u32::from(b);
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0xEDB8_8320 & (crc & 1).wrapping_neg());
        }
    }
    crc
}

pub(crate) fn le16(b: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(at..at + 2)?.try_into().ok()?))
}

pub(crate) fn le32(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?))
}
