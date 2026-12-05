//! The Trezor wire schema, as learned from a published firmware image
//! (docs/wallets/trezor.md, *Wire protocol*).
//!
//! Placeholder until the extracted table lands: only the message types
//! seen on the wire so far, without fields (decoded fields show as `#n`).

use crate::drive::proto::{Message, Schema};

/// The schema.
pub static SCHEMA: Schema = Schema {
    messages: &[
        Message {
            name: "Initialize",
            wire_id: Some(0),
            fields: &[],
        },
        Message {
            name: "Success",
            wire_id: Some(2),
            fields: &[],
        },
        Message {
            name: "Failure",
            wire_id: Some(3),
            fields: &[],
        },
        Message {
            name: "ResetDevice",
            wire_id: Some(14),
            fields: &[],
        },
        Message {
            name: "Features",
            wire_id: Some(17),
            fields: &[],
        },
        Message {
            name: "ButtonRequest",
            wire_id: Some(26),
            fields: &[],
        },
        Message {
            name: "ButtonAck",
            wire_id: Some(27),
            fields: &[],
        },
    ],
    enums: &[],
};
