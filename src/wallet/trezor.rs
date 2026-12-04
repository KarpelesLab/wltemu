//! SatoshiLabs Trezor boards (docs/wallets/trezor.md).
//!
//! Plan: one rsemu machine per MCU family — STM32F2 (Model One), STM32F4
//! (Model T, Safe 3 rev. A), STM32U5 (Safe 3 rev. B, Safe 5, Safe 7) — in
//! `machines/`. Update images carry no bootloader; the boardloader and
//! bootloader are sourced separately (docs/firmware.md, open question).
//!
//! The Trezor firmware is GPL-3.0: never read its source (CLAUDE.md).

use alloc::boxed::Box;

use super::Wallet;
use crate::catalog::Model;
use crate::firmware::Image;
use crate::firmware::trezor::Shape;
use crate::{Error, Result};

pub(crate) fn open(model: &'static Model, image: Image) -> Result<Box<dyn Wallet>> {
    let Image::Trezor(img) = image else {
        return Err(Error::WrongModel);
    };
    let fits = match img.model {
        Some(tag) => tag == *model.internal.as_bytes(),
        // Untagged images predate the later models: only the original two.
        None => match img.shape {
            Shape::Legacy | Shape::Firmware => model.internal == "T1B1",
            Shape::Vendor => model.internal == "T2T1",
        },
    };
    if !fits {
        return Err(Error::WrongModel);
    }
    Err(Error::Unimplemented("Trezor board"))
}
