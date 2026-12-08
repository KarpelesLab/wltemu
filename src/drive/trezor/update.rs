//! Installing firmware through the bootloader, as a host does it: the
//! bootloader's own messages, and the host's half of the upload, answered by
//! the session itself.
//!
//! The schema learned from the firmware image ([`super::schema`]) names the
//! bootloader's message types in its `MessageType` enum (`FirmwareErase` 6,
//! `FirmwareUpload` 7, `FirmwareRequest` 8) but defines no fields for them:
//! only the bootloader decodes them. Their fields here are read from the
//! code of the published Model T bootloader 2.1.16
//! (`bootloader-t2t1-2.1.16.bin`), whose nanopb message descriptors give
//! each field's number, type and whether it is required; the names are
//! ours, as the image carries none (docs/wallets/trezor.md, *Bootloader
//! mode*). Black-box, on the same bootloader: `FirmwareErase` with field 1
//! (the image length) is answered by `FirmwareRequest {1: 0, 2: 16384}`.
//!
//! The upload: the host sends `FirmwareErase` with the image's length; the
//! bootloader asks for each piece it wants with `FirmwareRequest` (offset,
//! length) and the host answers each with `FirmwareUpload` carrying those
//! bytes, until the bootloader answers `Success` (or `Failure`). The Model
//! One's bootloader instead acknowledges the erase with `Success` and takes
//! the whole image in one `FirmwareUpload` ([`Upload::reply`]). The session
//! answers from an [`Upload`] by itself; only the final answer reaches the
//! scenario.

use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

use crate::drive::proto::{Field, Fields, Message, Ty, Value};

/// The bootloader's messages the firmware's schema has no fields for.
pub static MESSAGES: &[Message] = &[
    // Descriptor at 0x0803A300 in bootloader 2.1.16: one optional uint32.
    Message {
        name: "FirmwareErase",
        wire_id: Some(6),
        fields: &[Field {
            name: "length",
            tag: 1,
            ty: Ty::Uint,
            repeated: false,
        }],
    },
    // Descriptor at 0x0803A2A8: a required bytes field the bootloader reads
    // with a callback (the payload, streamed into flash), and an optional
    // bytes field of at most 32 bytes (a hash).
    Message {
        name: "FirmwareUpload",
        wire_id: Some(7),
        fields: &[
            Field {
                name: "payload",
                tag: 1,
                ty: Ty::Bytes,
                repeated: false,
            },
            Field {
                name: "hash",
                tag: 2,
                ty: Ty::Bytes,
                repeated: false,
            },
        ],
    },
    // Descriptor at 0x0803A2D8, sent with wire type 8: two required uint32s.
    Message {
        name: "FirmwareRequest",
        wire_id: Some(8),
        fields: &[
            Field {
                name: "offset",
                tag: 1,
                ty: Ty::Uint,
                repeated: false,
            },
            Field {
                name: "length",
                tag: 2,
                ty: Ty::Uint,
                repeated: false,
            },
        ],
    },
];

/// The message called `name` among [`MESSAGES`].
pub fn message(name: &str) -> Option<&'static Message> {
    MESSAGES.iter().find(|m| m.name == name)
}

/// The message of wire type `id` among [`MESSAGES`].
pub fn by_wire_id(id: u16) -> Option<&'static Message> {
    MESSAGES.iter().find(|m| m.wire_id == Some(id))
}

/// A firmware image being uploaded.
#[derive(Clone, Debug)]
pub struct Upload {
    /// The whole image file, as published.
    pub image: Vec<u8>,
    /// Bytes sent so far.
    pub sent: usize,
    /// Pieces sent.
    pub pieces: usize,
}

/// What the session does with a message from the device during an upload.
#[derive(Debug, PartialEq)]
pub enum Step {
    /// Send `FirmwareUpload` with these fields; log it with the second set
    /// (the payload's size instead of its bytes).
    Send(Fields, Fields),
    /// The upload is over: the message is the bootloader's verdict.
    Done,
    /// Not the upload's: the scenario's to take.
    Pass,
}

impl Upload {
    /// An upload of `image`.
    pub fn new(image: Vec<u8>) -> Upload {
        Upload {
            image,
            sent: 0,
            pieces: 0,
        }
    }

    /// The `FirmwareErase` that starts it.
    pub fn erase(&self) -> Fields {
        alloc::vec![("length".to_string(), Value::Int(self.image.len() as i64))]
    }

    /// The answer to message `name` with `fields` from the device.
    ///
    /// Two ways of asking, both seen black-box: the Model T and Safe 5
    /// bootloaders answer `FirmwareErase` with a `FirmwareRequest` and ask
    /// for the image piece by piece; the Model One's (1.12.1, once its
    /// "Install new firmware?" is confirmed on the device) answers it with
    /// `Success` and then takes the whole image in one `FirmwareUpload`.
    pub fn reply(&mut self, name: &str, fields: &Fields) -> Result<Step, String> {
        match name {
            "FirmwareRequest" => {
                let int = |k: &str| {
                    fields.iter().find_map(|(n, v)| match v {
                        Value::Int(x) if n == k => usize::try_from(*x).ok(),
                        _ => None,
                    })
                };
                let offset = int("offset").unwrap_or(0);
                let length = int("length").ok_or("FirmwareRequest without a length")?;
                self.piece(offset, length)
            }
            // The erase done, nothing asked for yet: the whole image.
            "Success" if self.pieces == 0 => self.piece(0, self.image.len()),
            "Success" | "Failure" => Ok(Step::Done),
            _ => Ok(Step::Pass),
        }
    }

    fn piece(&mut self, offset: usize, length: usize) -> Result<Step, String> {
        let end = offset
            .checked_add(length)
            .filter(|&e| e <= self.image.len())
            .ok_or_else(|| {
                format!(
                    "the bootloader asks for {length} bytes at {offset}, past the image's {}",
                    self.image.len()
                )
            })?;
        self.sent += length;
        self.pieces += 1;
        let payload = self.image[offset..end].to_vec();
        let shown = alloc::vec![(
            "payload".to_string(),
            Value::Str(format!("<{length} bytes at {offset}>"))
        )];
        Ok(Step::Send(
            alloc::vec![("payload".to_string(), Value::Bytes(payload))],
            shown,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::drive::proto;
    use crate::drive::trezor::schema::SCHEMA;

    #[test]
    fn the_wire_ids_agree_with_the_firmware_schema() {
        // The firmware's MessageType enum names these numbers.
        let e = SCHEMA.enumeration("MessageType").unwrap();
        for m in MESSAGES {
            let id = e.values.iter().find(|(n, _)| *n == m.name).map(|(_, v)| *v);
            assert_eq!(id, m.wire_id.map(i64::from), "{}", m.name);
            assert!(SCHEMA.message(m.name).is_none(), "{}", m.name);
        }
    }

    #[test]
    fn the_bootloader_request_seen_decodes() {
        // What bootloader 2.1.16 answered a FirmwareErase with.
        let m = by_wire_id(8).unwrap();
        let f = proto::decode(&SCHEMA, m, &[0x08, 0x00, 0x10, 0x80, 0x80, 0x01]).unwrap();
        let mut u = Upload::new((0..=255u8).cycle().take(20000).collect());
        let Step::Send(up, shown) = u.reply("FirmwareRequest", &f).unwrap() else {
            panic!("answered");
        };
        assert!(matches!(&up[0].1, Value::Bytes(b) if b.len() == 16384 && b[1] == 1));
        assert!(matches!(&shown[0].1, Value::Str(s) if s == "<16384 bytes at 0>"));
        let bytes = proto::encode(&SCHEMA, message("FirmwareErase").unwrap(), &u.erase()).unwrap();
        assert_eq!(bytes, [0x08, 0xa0, 0x9c, 0x01]);
        let past = alloc::vec![
            ("offset".to_string(), Value::Int(16384)),
            ("length".to_string(), Value::Int(16384)),
        ];
        assert!(u.reply("FirmwareRequest", &past).is_err());
        assert_eq!(u.reply("Success", &Vec::new()), Ok(Step::Done));
    }

    #[test]
    fn a_success_to_the_erase_takes_the_whole_image() {
        let mut u = Upload::new(alloc::vec![7; 1000]);
        let Ok(Step::Send(up, _)) = u.reply("Success", &Vec::new()) else {
            panic!("the image follows the erase");
        };
        assert!(matches!(&up[0].1, Value::Bytes(b) if b.len() == 1000));
        assert_eq!(u.reply("ButtonRequest", &Vec::new()), Ok(Step::Pass));
        assert_eq!(u.reply("Success", &Vec::new()), Ok(Step::Done));
    }
}
