//! OneKey boards (docs/wallets/onekey.md).
//!
//! Plan: an STM32F2 board for the Classic line and an STM32H7 board for Touch
//! and Pro, in `machines/`, each with a protocol-level model of the secure
//! element (its application is shipped encrypted, so it cannot run as code).
//! Until the firmware licence is established, its source is not read
//! (CLAUDE.md); the image format is learned black-box like Trezor's.

use alloc::boxed::Box;

use super::Wallet;
use crate::catalog::Model;
use crate::firmware::Image;
use crate::{Error, Result};

pub(crate) fn open(_model: &'static Model, image: Image) -> Result<Box<dyn Wallet>> {
    // Classic-line images are `TRZF` with a OneKey model tag (`C2B2` on the
    // Classic 1S); Touch/Pro are `OKTV` + `TC2F` (firmware::trezor).
    let Image::Trezor(_) = image else {
        return Err(Error::WrongModel);
    };
    Err(Error::Unimplemented("OneKey board"))
}
