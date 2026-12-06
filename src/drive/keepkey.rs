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

use crate::catalog::{Model, Vendor};
use crate::drive::proto::Schema;

/// The wire schema a host session on `model` speaks: KeepKey's on a
/// KeepKey, `None` for the other families.
pub fn schema_for(model: &Model) -> Option<&'static Schema> {
    (model.vendor == Vendor::KeepKey).then_some(&schema::SCHEMA)
}
