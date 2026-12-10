//! SatoshiLabs Trezor boards (docs/wallets/trezor.md).
//!
//! Plan: one rsemu machine per MCU family — STM32F2 (Model One), STM32F4
//! (Model T, Safe 3 rev. A), STM32U5 (Safe 3 rev. B, Safe 5, Safe 7) — in
//! `machines/`. Update images carry no bootloader of their own on the later
//! models; how each model boots is in its module.
//!
//! - [`boot`]: what every Trezor board shares (placing images in flash,
//!   finding a bootloader an image carries, the direct-boot stub).
//! - [`t1`]: the Model One (T1B1), built.
//! - [`t2`]: the Model T (T2T1), built; [`board`] and [`direct`] are its
//!   machine builder and byte-capable direct-boot stub.
//! - [`t3`]: the Safe 3 rev. B (T3B1) and Safe 5 (T3T1), on the
//!   TrustZone-enabled STM32U585; boot as far as rsemu allows.
//!
//! The Trezor firmware is GPL-3.0: never read its source (CLAUDE.md).

use alloc::boxed::Box;

use super::Wallet;
use crate::catalog::Model;
use crate::firmware::Image;
use crate::firmware::trezor::Shape;
use crate::{Error, Result};

pub(crate) mod board;
pub(crate) mod boot;
pub mod direct;
pub mod t1;
pub mod t2;
pub mod t2b1;
pub mod t3;
pub mod t3w1;
pub(crate) mod tap;

pub(crate) fn open(
    model: &'static Model,
    image: Image,
    bytes: &[u8],
    bootloader: Option<&[u8]>,
    seed: Option<u64>,
    engine: crate::wallet::Engine,
) -> Result<Box<dyn Wallet>> {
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
    match model.internal {
        "T1B1" => t1::open(model, bytes, &img, bootloader, seed, engine),
        "T2T1" => t2::open(model, bytes, &img, bootloader, seed, engine),
        "T2B1" => t2b1::open(model, bytes, &img, bootloader, seed, engine),
        "T3B1" | "T3T1" => t3::open(model, bytes, &img, bootloader, seed, engine),
        "T3W1" => t3w1::open(model, bytes, &img, bootloader, seed, engine),
        _ => Err(Error::Unimplemented("Trezor board")),
    }
}
