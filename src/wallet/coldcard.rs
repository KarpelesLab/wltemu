//! Coinkite Coldcard boards (docs/wallets/coldcard.md).
//!
//! Plan: one rsemu machine per board generation — `coldcard-mk3`
//! (STM32L496RG) and `coldcard-mk4` (STM32L4S5VI, also the Mk5 with the
//! `STRAP_MK5` strap pulled low, and the Q1 with its LCD, keyboard, GPU and QR
//! scanner) — in `machines/`. The release `.dfu` carries both the application
//! and the factory bootloader, so the real bootloader runs; the per-device
//! pairing secret it does not carry is minted by the emulator and written to
//! both the flash page and the virtual secure elements.

use alloc::boxed::Box;

use super::{Wallet, expect_dfuse};
use crate::catalog::Model;
use crate::firmware::Image;
use crate::{Error, Result};

/// Where the application element of a release must sit, per generation.
fn app_base(model: &Model) -> u32 {
    match model.internal {
        "mk3" => 0x0800_8000,
        _ => 0x0802_0000,
    }
}

pub(crate) fn open(model: &'static Model, image: Image) -> Result<Box<dyn Wallet>> {
    let dfu = expect_dfuse(image)?;
    if !dfu.elements().any(|e| e.address == app_base(model)) {
        return Err(Error::WrongModel);
    }
    Err(Error::Unimplemented("Coldcard board"))
}
