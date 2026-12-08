//! What a Passport's bootloader leaves behind for the firmware, minted here
//! (a declared stand-in: no Passport bootloader image is published).
//!
//! The firmware drives the ATECC608A itself (from the image's code: its own
//! `Read`, `Write`, `Nonce`, `GenDig`, `MAC`, `CheckMac`, `SHA` and `Counter`
//! commands, never `Lock` or a configuration write), so the part it finds
//! must already be configured and locked, and the pairing secret it
//! authenticates with must be in the MCU's flash. On a real unit the
//! bootloader does both on first boot. Here the board comes up that way.
//!
//! # The secrets page, `0x0801FF00`
//!
//! The last 256 bytes of the bootloader's 128 KiB sector. Its fields, by how
//! the firmware uses them (from the image's code):
//!
//! | offset | size | what | the firmware |
//! |---|---|---|---|
//! | `0x00` | 32 | pairing secret | the key of every `CheckMac` on slot 1, the first input of its PIN hash |
//! | `0x20` | 9 | the SE's serial number | its `SN[0:3]` and `SN[4:7]` in the `MAC` digest it checks |
//! | `0x29` | 72 | one-time-pad key | hashed with the serial, the pairing secret and the MCU's unique ID into the pad of the seed |
//! | `0x71` | 32 | hash-cache secret | its PIN-cache digest |
//!
//! Everything else stays erased. All of it is minted from a fixed stream
//! (one emulated unit), never copied from a device (CLAUDE.md).
//!
//! # The secure element
//!
//! The firmware uses the slots of the Coldcard Mk3's map (it derives from
//! that firmware): 1 pairing (`CheckMac`), 2 the PIN stretch key (`SHA`'s
//! HMAC), 3 the main PIN (`CheckMac`, and the `WriteKey` and `ReadKey` of
//! 5, 6 and 9), 4 the attempt key (`SHA`'s HMAC, limited use), 5 last good
//! login and 6 the attempt limit (counters, written encrypted under 3), 9
//! the seed (encrypted read and write under 3). The configuration written
//! here is the Mk3's template as the Coldcard hardware reference tabulates
//! it (`../coldcard/hw-reference/secure-elements.md`, "Mk3 (ATECC608A)") in
//! the byte layout of the ATECC608A data sheet (DS40001977, §2.2): which
//! template Foundation's bootloader writes is not known `[?]`.
//!
//! The data a blank unit holds, by what the firmware then does with it:
//! slot 3 all zeros, because a blank PIN hashes to 32 zero bytes (from the
//! image's code: the PIN hash returns zeros for an empty PIN, and "is blank"
//! is a `CheckMac` of those against slot 3); slot 6's first word 32, what
//! the firmware itself writes for counter 0 (`(counter + 53) & !31`), so
//! that the limited-use attempt key is usable; slot 9 zeros (no seed); the
//! keys random.

use alloc::vec;
use alloc::vec::Vec;

use rsemu::core::rand::{Stream, derive_seed};

/// Where the secrets page is.
pub const PAGE: u32 = 0x0801_FF00;
/// Offsets in it.
const PAIRING: usize = 0x00;
const SERIAL: usize = 0x20;
const OTP_KEY: usize = 0x29;
const HASH_CACHE: usize = 0x71;

/// The data zone's slot sizes (DS40001977 §2.3: 36 bytes for 0-7, 416 for
/// 8, 72 for 9-15).
const fn slot_size(slot: usize) -> usize {
    match slot {
        0..=7 => 36,
        8 => 416,
        _ => 72,
    }
}

const fn slot_offset(slot: usize) -> usize {
    let mut at = 0;
    let mut s = 0;
    while s < slot {
        at += slot_size(s);
        s += 1;
    }
    at
}

/// The data zone's length.
pub const DATA_BYTES: usize = slot_offset(16);

/// `SlotConfig` and `KeyConfig` of each slot, in memory order (the first
/// byte at the lower address), the Mk3 template.
const SLOTS: [([u8; 2], [u8; 2]); 16] = [
    ([0x00, 0x00], [0x3c, 0x00]), // 0 unused
    ([0x8f, 0x2d], [0x5c, 0x00]), // 1 pairing
    ([0x8f, 0x80], [0xbc, 0x01]), // 2 pin stretch
    ([0x8f, 0x43], [0xfc, 0x01]), // 3 main PIN
    ([0xaf, 0x80], [0xbc, 0x01]), // 4 attempt key (limited use)
    ([0x00, 0x43], [0x9c, 0x01]), // 5 last good
    ([0x00, 0x43], [0x9c, 0x01]), // 6 attempt limit
    ([0x8f, 0x47], [0xfc, 0x01]), // 7 (Mk3: duress PIN)
    ([0xc3, 0x43], [0xdc, 0x03]), // 8 long secret
    ([0xc3, 0x43], [0xdc, 0x03]), // 9 secret
    ([0xc7, 0x47], [0xdc, 0x07]), // 10 (Mk3: duress secret)
    ([0x00, 0x47], [0x9c, 0x01]), // 11 (Mk3: duress last good)
    ([0x00, 0x00], [0x3c, 0x00]), // 12 unused
    ([0x8f, 0x4d], [0xfc, 0x01]), // 13 (Mk3: brickme)
    ([0x8f, 0x43], [0xdc, 0x01]), // 14 firmware
    ([0x00, 0x00], [0x3c, 0x00]), // 15 unused
];

/// One unit's minted secrets.
#[derive(Clone, PartialEq, Eq)]
pub struct Provision {
    pub pairing: [u8; 32],
    pub serial: [u8; 9],
    pub otp_key: [u8; 72],
    pub hash_cache: [u8; 32],
    /// The SE's own keys: PIN stretch (slot 2), attempt key (slot 4).
    pub stretch: [u8; 32],
    pub attempt: [u8; 32],
}

impl core::fmt::Debug for Provision {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Provision")
            .field("serial", &self.serial)
            .finish_non_exhaustive()
    }
}

impl Provision {
    /// The unit, minted from `seed` (deterministic).
    pub fn mint(seed: u64) -> Provision {
        let mut s = Stream::new(derive_seed(seed, "passport-founders/bootloader"));
        let mut p = Provision {
            pairing: [0; 32],
            serial: [0; 9],
            otp_key: [0; 72],
            hash_cache: [0; 32],
            stretch: [0; 32],
            attempt: [0; 32],
        };
        s.fill(&mut p.pairing);
        // DS40001977 §2.2: SN[0:1] = 01 23, SN[8] = EE.
        p.serial[0] = 0x01;
        p.serial[1] = 0x23;
        s.fill(&mut p.serial[2..8]);
        p.serial[8] = 0xee;
        s.fill(&mut p.otp_key);
        s.fill(&mut p.hash_cache);
        s.fill(&mut p.stretch);
        s.fill(&mut p.attempt);
        p
    }

    /// The serial number as the ATECC's `serial` property takes it.
    pub fn serial_hex(&self) -> alloc::string::String {
        self.serial
            .iter()
            .map(|b| alloc::format!("{b:02X}"))
            .collect()
    }

    /// Write the secrets page into `flash` (which starts at `base`).
    pub fn write_page(&self, flash: &mut [u8], base: u32) {
        let at = (PAGE - base) as usize;
        let page = &mut flash[at..at + 256];
        page[PAIRING..PAIRING + 32].copy_from_slice(&self.pairing);
        page[SERIAL..SERIAL + 9].copy_from_slice(&self.serial);
        page[OTP_KEY..OTP_KEY + 72].copy_from_slice(&self.otp_key);
        page[HASH_CACHE..HASH_CACHE + 32].copy_from_slice(&self.hash_cache);
    }

    /// The configuration zone (DS40001977 §2.2); bytes 0-15 and the lock
    /// bytes are the part's own and ignored by the model.
    pub fn config(&self) -> Vec<u8> {
        let mut c = vec![0u8; 128];
        // Byte 16 on a single-wire part: the GPIO an authorisation output,
        // signalling slot 14 (the Mk3's) [?].
        c[16] = 0xe1;
        // CountMatch on, its limit in slot 6.
        c[18] = 0x61;
        for (slot, (sc, kc)) in SLOTS.iter().enumerate() {
            c[20 + 2 * slot..22 + 2 * slot].copy_from_slice(sc);
            c[96 + 2 * slot..98 + 2 * slot].copy_from_slice(kc);
        }
        // Counter[0] and Counter[1] at zero in the packed encoding.
        c[52..56].fill(0xff);
        c[60..64].fill(0xff);
        // KdfIvLoc as shipped.
        c[72] = 0xf0;
        // ChipOptions: IOProtKeyEnable, ECDH and KDF outputs encrypted
        // under the I/O protection key in slot 1.
        c[90] = 0x02;
        c[91] = 0x15;
        c
    }

    /// The data zone a blank unit starts with.
    pub fn data(&self) -> Vec<u8> {
        let mut d = vec![0u8; DATA_BYTES];
        let mut put = |slot: usize, bytes: &[u8]| {
            let at = slot_offset(slot);
            d[at..at + bytes.len()].copy_from_slice(bytes);
        };
        put(1, &self.pairing);
        put(2, &self.stretch);
        put(4, &self.attempt);
        put(6, &32u32.to_le_bytes());
        d
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_layout_is_the_data_sheets() {
        assert_eq!(DATA_BYTES, 1208);
        assert_eq!(slot_offset(9), 8 * 36 + 416);
    }

    #[test]
    fn a_unit_is_minted_the_same_every_time() {
        let a = Provision::mint(0);
        assert!(a == Provision::mint(0));
        assert!(a != Provision::mint(1));
        assert_eq!(&a.serial[..2], &[0x01, 0x23]);
        assert_eq!(a.serial_hex().len(), 18);
        let mut flash = vec![0xffu8; 128 << 10];
        a.write_page(&mut flash, 0x0800_0000);
        assert_eq!(&flash[0x1ff00..0x1ff20], &a.pairing);
        assert_eq!(&flash[0x1ff71..0x1ff91], &a.hash_cache);
        assert!(flash[0x1ff91..].iter().all(|&b| b == 0xff));
        let d = a.data();
        assert_eq!(&d[36..68], &a.pairing);
        assert!(d[3 * 36..4 * 36].iter().all(|&b| b == 0));
    }
}
