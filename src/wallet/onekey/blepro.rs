//! The OneKey Pro's Bluetooth co-processor, at its serial protocol: the
//! commands of [`super::ble`]'s `variant = "pro"`.
//!
//! A **stand-in**, learned *from the image's code* (the Pro bootloader
//! 2.8.4: the sender at 0x0803ED54, the receiver's dispatch at 0x0803EF68,
//! the requests at 0x0803F1C8-0x0803F48C; docs/wallets/onekey.md, *Pro: the
//! BLE co-processor*). Requests are framed as the Classic's (`5A A5 LEN
//! CMD .. XOR`), two bytes (`83 02`, ...) or a command and its data;
//! answers start `A5 5A` instead (the MCU's frame search at 0x0803E880
//! looks for that pair, then checks `LEN` (1..252) and the XOR of
//! everything before it), and carry a type byte the MCU dispatches on,
//! then its data, with no length byte.
//!
//! | request | answer | the firmware |
//! |---|---|---|
//! | `83 01` | `01` + the name | the advertised name, at most 16 bytes, unpadded [?] |
//! | `83 02` | `05` + 5 bytes | the version, ASCII; the bootloader wants at least "2.2.3" ("Please upgrade the Bluetooth" otherwise) |
//! | `83 05` | `10` + 8 bytes | a build id, NUL-terminated [?] |
//! | `83 06` | `11` + 32 bytes | a hash [?] |
//! | `83 07` | `12` + 6 bytes | the MAC address [?] |
//! | `81 04` | `02 01` | the radio's switch: `01` on [?] |
//! | `87 01` | `0E 02` + 64 bytes | the co-processor's public key (secp256k1, X ‖ Y), which the MCU pins in its flash OTP (blocks 24 and 25) on first boot |
//! | `87 02` | `0E 00` | lock that key: status 0, done |
//! | `87 03` + data | `0E 03` + 64 bytes | ECDSA `r ‖ s` over SHA-256 of the data (a 16-byte challenge), checked against the pinned key |
//!
//! Every value the firmware only displays is ours. Requests not in the
//! table get no answer (`82 04`, `82 05` among them: power and charging
//! states the bootloader asks once and does not wait for).

use alloc::vec;
use alloc::vec::Vec;

use purecrypto::ec::secp256k1_ecdsa::Secp256k1EcdsaPrivateKey;
use purecrypto::hash::{Sha256, sha256};

/// The version reported: the lowest the bootloader 2.8.4 and application
/// 4.21.0 accept (both hold "2.2.3" beside "Please upgrade the Bluetooth").
pub const VERSION: &[u8; 5] = b"2.2.3";

/// An answer framed for the wire: `A5 5A`, `LEN` (BE16, the payload and
/// the check byte), the payload, the XOR of every byte before it.
pub fn frame(payload: &[u8]) -> Vec<u8> {
    let mut f = vec![0xA5, 0x5A];
    f.extend_from_slice(&((payload.len() + 1) as u16).to_be_bytes());
    f.extend_from_slice(payload);
    f.push(super::ble::xor(&f));
    f
}

/// The answer to `request`, as a payload (type byte first).
pub fn answer(key: &[u8; 32], request: &[u8]) -> Option<Vec<u8>> {
    let tag = sha256(&[b"wltemu onekey pro ble".as_slice(), key].concat());
    match request {
        [0x83, 0x01] => {
            // "Pro XXXX", the last four from the key's digest [?], as it
            // is: no NUL padding. The bootloader copies at most 17 bytes
            // (0x0803EFCA), and the application's push handler decodes
            // the whole payload as the name (`trezor/uart.py`
            // `_retrieve_ble_name`), which `storage.device.set_ble_name`
            // refuses past 16 bytes (`BLE_NAME_MAXLENGTH`, *from the
            // image's code*): padded to 17, its ValueError ended every
            // `set_homescreen` before the home screen, which never came.
            let mut a = vec![0x01];
            a.extend_from_slice(alloc::format!("Pro {:02X}{:02X}", tag[0], tag[1]).as_bytes());
            Some(a)
        }
        [0x83, 0x02] => {
            let mut a = vec![0x05];
            a.extend_from_slice(VERSION);
            Some(a)
        }
        [0x83, 0x05] => {
            let mut a = vec![0x10];
            a.extend_from_slice(b"wltemu\0\0");
            Some(a)
        }
        [0x83, 0x06] => {
            let mut a = vec![0x11];
            a.extend_from_slice(&tag);
            Some(a)
        }
        [0x83, 0x07] => {
            // A locally administered unicast address.
            let mut a = vec![0x12, (tag[2] | 0x02) & 0xFE];
            a.extend_from_slice(&tag[3..8]);
            Some(a)
        }
        [0x81, 0x04] => Some(vec![0x02, 0x01]),
        // The battery: its level in percent [?].
        [0x82, 0x04] => Some(vec![0x09, 100]),
        // The charger: state 1 (charging; 1, 3 and 4 count as plugged in)
        // and its source, 1 USB (2 wireless): the application's "charging
        // via usb" / "via wireless" (0x0812057C).
        [0x82, 0x05] => Some(vec![0x08, 0x01, 0x01]),
        [0x87, 0x01] => {
            let mut a = vec![0x0E, 0x02];
            a.extend_from_slice(&super::ble::public_key(key)?);
            Some(a)
        }
        [0x87, 0x02] => Some(vec![0x0E, 0x00]),
        [0x87, 0x03, msg @ ..] => {
            let sig = Secp256k1EcdsaPrivateKey::from_bytes(key)
                .ok()?
                .sign::<Sha256>(msg)
                .ok()?;
            let mut a = vec![0x0E, 0x03];
            a.extend_from_slice(&sig.to_bytes());
            Some(a)
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_challenge_is_signed_with_the_key_it_gives_out() {
        let key = super::super::ble::mint_key(1);
        let pk = answer(&key, &[0x87, 0x01]).unwrap();
        assert_eq!(&pk[..2], &[0x0E, 0x02]);
        let sig = answer(&key, &[0x87, 0x03, 1, 2, 3]).unwrap();
        let mut sec1 = vec![0x04];
        sec1.extend_from_slice(&pk[2..]);
        let pubkey =
            purecrypto::ec::secp256k1_ecdsa::Secp256k1EcdsaPublicKey::from_sec1(&sec1).unwrap();
        let sig = purecrypto::ec::secp256k1_ecdsa::Secp256k1EcdsaSignature::from_bytes(
            sig[2..].try_into().unwrap(),
        );
        assert!(pubkey.verify::<Sha256>(&[1, 2, 3], &sig).is_ok());
        assert_eq!(answer(&key, &[0x83, 0x02]).unwrap()[1..], *VERSION);
    }
}
