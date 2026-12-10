//! Direct boot: a stub of our own in place of a boot chain we do not have.
//!
//! Trezor update images carry neither the boardloader nor the bootloader, and
//! neither is published on its own (docs/wallets/trezor.md, *Boot*). A board
//! that runs one anyway puts this stub where the first stage would be, at the
//! start of flash. At reset it
//!
//! 1. replays a **hand-off table**: the register writes that leave the
//!    peripherals as the firmware expects to find them after a bootloader
//!    (clock tree, the RNG, pin functions, the panel), with waits on ready
//!    bits. Each board's table is established black-box: what the firmware
//!    uses without having set it up, seen in MMIO traces;
//! 2. points `VTOR` at the firmware's vector table, loads `MSP` from it and
//!    branches to its reset vector, as any Cortex-M loader does.
//!
//! A system reset runs the stub again, so the firmware restarts rather than
//! meeting a bootloader. The stub is MIT, ours; [`SOURCE`] is its source, and
//! the bytes below were assembled from it with GNU as (`arm-none-eabi-as`,
//! ARMv7-M Thumb, so it runs on the M3, M4 and M33 cores alike).

use alloc::vec::Vec;

/// Where the hand-off table sits, relative to the stub.
pub const TABLE_OFFSET: usize = 0x100;

/// The assembled stub. Word 22 (offset 0x54) is the firmware's vector table
/// and word 20 (0x50) the hand-off table's address; [`image`] fills both, and
/// word 1 (the reset vector) with the flash base the stub is programmed at:
/// on a part with TrustZone enabled the core resets Secure and must fetch
/// from the flash's Secure alias (`0x0C000000` on the STM32U5).
const CODE: [u8; 88] = [
    0x00, 0x04, 0x00, 0x20, 0x09, 0x00, 0x00, 0x08, 0x11, 0x4c, 0x54, 0xf8, 0x04, 0x0b, 0xa8, 0xb1,
    0x54, 0xf8, 0x04, 0x1b, 0x10, 0xf0, 0x01, 0x0f, 0x04, 0xd1, 0x10, 0xf0, 0x02, 0x0f, 0x05, 0xd1,
    0x01, 0x60, 0xf2, 0xe7, 0x20, 0xf0, 0x01, 0x00, 0x01, 0x70, 0xee, 0xe7, 0x20, 0xf0, 0x02, 0x00,
    0x03, 0x68, 0x03, 0xea, 0x01, 0x03, 0x8b, 0x42, 0xfa, 0xd1, 0xe6, 0xe7, 0x03, 0x48, 0x05, 0x49,
    0x01, 0x60, 0x0a, 0x68, 0x82, 0xf3, 0x08, 0x88, 0x4b, 0x68, 0x18, 0x47, 0x08, 0xed, 0x00, 0xe0,
    0x00, 0x01, 0x00, 0x08, 0x00, 0x16, 0x04, 0x08,
];

/// [`CODE`] with `cpsid f` (DDI 0403E §A7.7.30) as the first instruction
/// of `done`, so the next stage starts with `FAULTMASK` set (see
/// [`image_masked`]). Word 21 (0x54) is the hand-off table's address and
/// word 22 (0x58) the firmware's vector table.
const CODE_MASKED: [u8; 92] = [
    0x00, 0x04, 0x00, 0x20, 0x09, 0x00, 0x00, 0x08, 0x12, 0x4c, 0x54, 0xf8, 0x04, 0x0b, 0xa8, 0xb1,
    0x54, 0xf8, 0x04, 0x1b, 0x10, 0xf0, 0x01, 0x0f, 0x04, 0xd1, 0x10, 0xf0, 0x02, 0x0f, 0x05, 0xd1,
    0x01, 0x60, 0xf2, 0xe7, 0x20, 0xf0, 0x01, 0x00, 0x01, 0x70, 0xee, 0xe7, 0x20, 0xf0, 0x02, 0x00,
    0x03, 0x68, 0x03, 0xea, 0x01, 0x03, 0x8b, 0x42, 0xfa, 0xd1, 0xe6, 0xe7, 0x71, 0xb6, 0x04, 0x48,
    0x05, 0x49, 0x01, 0x60, 0x0a, 0x68, 0x82, 0xf3, 0x08, 0x88, 0x4b, 0x68, 0x18, 0x47, 0x00, 0xbf,
    0x08, 0xed, 0x00, 0xe0, 0x00, 0x01, 0x00, 0x08, 0x00, 0x16, 0x04, 0x08,
];

/// The stub's source ([`CODE_MASKED`] has `cpsid f` after `done:`).
pub const SOURCE: &str = "\
    .word 0x20000400        @ initial SP, only until the jump
    .word 0x08000009        @ reset: entry, Thumb (flash base + 9)
entry:
    ldr r4, table
next:
    ldr r0, [r4], #4        @ address, kind in bits 1:0
    cbz r0, done
    ldr r1, [r4], #4        @ value (or mask)
    tst r0, #1
    bne byte
    tst r0, #2
    bne wait
    str r1, [r0]
    b next
byte:
    bic r0, r0, #1
    strb r1, [r0]
    b next
wait:
    bic r0, r0, #2
poll:
    ldr r3, [r0]
    and r3, r3, r1
    cmp r3, r1
    bne poll
    b next
done:
    ldr r0, vtor_addr
    ldr r1, image           @ the firmware's vector table
    str r1, [r0]            @ VTOR = image
    ldr r2, [r1]
    msr msp, r2             @ its initial SP
    ldr r3, [r1, #4]
    bx r3                   @ its reset vector
    .align 2
vtor_addr: .word 0xE000ED08
table:     .word <flash base + 0x100>
image:     .word <vector table>";

/// One hand-off step.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// A 32-bit store.
    Word(u32, u32),
    /// An 8-bit store (a panel command or parameter on an 8-bit bus).
    Byte(u32, u8),
    /// Wait until every bit of the mask reads set at the (word) address.
    Wait(u32, u32),
}

/// The stub and its table, to be programmed at `flash_base`, for firmware
/// whose vector table is at `vectors`.
pub fn image(flash_base: u32, vectors: u32, steps: &[Step]) -> Vec<u8> {
    build(&CODE, 0x50, flash_base, vectors, steps)
}

/// [`image`], but the stub enters the next stage with `FAULTMASK` set, as a
/// Trezor boot stage does. From the image's code: the jump of every Model T
/// and Safe 3 bootloader seen (2.0.2 – 2.1.18; `0x0802D8AE` in Model T
/// 2.1.4) runs `cpsid f` first, and the reset handler of every bootloader
/// and firmware seen ends its RAM set-up with `cpsie f` (`0x08077ED6` in
/// Model T firmware 2.4.3). Without it the first SysTick interrupt can land
/// while that reset handler still zeroes RAM, before `.data` is copied
/// (docs/wallets/trezor.md, *Direct boot of 2.4+*). `FAULTMASK` raises the
/// execution priority to -1, so every exception with a configurable
/// priority stays pending (ARMv7-M ARM DDI 0403E §B1.4.3; the STM32F4
/// programming manual PM0214 §2.1.3; ARMv8-M keeps it, banked, for the
/// STM32U5).
pub fn image_masked(flash_base: u32, vectors: u32, steps: &[Step]) -> Vec<u8> {
    build(&CODE_MASKED, 0x54, flash_base, vectors, steps)
}

/// The stub `code`, whose hand-off table address is the word at `table`
/// and the vector table's the word after it, with its table.
fn build(code: &[u8], table: usize, flash_base: u32, vectors: u32, steps: &[Step]) -> Vec<u8> {
    let mut out = Vec::from(code);
    out[4..8].copy_from_slice(&(flash_base + 9).to_le_bytes());
    out[table..table + 4].copy_from_slice(&(flash_base + TABLE_OFFSET as u32).to_le_bytes());
    out[table + 4..table + 8].copy_from_slice(&vectors.to_le_bytes());
    out.resize(TABLE_OFFSET, 0xff);
    let mut push = |a: u32, v: u32| {
        out.extend_from_slice(&a.to_le_bytes());
        out.extend_from_slice(&v.to_le_bytes());
    };
    for s in steps {
        match *s {
            Step::Word(a, v) => push(a & !3, v),
            Step::Byte(a, v) => push(a | 1, u32::from(v)),
            Step::Wait(a, m) => push((a & !3) | 2, m),
        }
    }
    out.extend_from_slice(&0u32.to_le_bytes());
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_table_follows_the_code() {
        let s = image(
            0x0800_0000,
            0x0804_1600,
            &[
                Step::Byte(0x6000_0000, 0x11),
                Step::Wait(0x4002_3800, 1 << 17),
            ],
        );
        assert_eq!(&s[4..8], &0x0800_0009u32.to_le_bytes());
        assert_eq!(&s[0x50..0x54], &0x0800_0100u32.to_le_bytes());
        assert_eq!(&s[0x54..0x58], &0x0804_1600u32.to_le_bytes());
        assert_eq!(&s[0x100..0x108], &[0x01, 0, 0, 0x60, 0x11, 0, 0, 0]);
        assert_eq!(&s[0x108..0x10c], &0x4002_3802u32.to_le_bytes());
        assert_eq!(&s[s.len() - 4..], &[0; 4]);
        let m = image_masked(0x0800_0000, 0x0804_1600, &[]);
        assert_eq!(&m[0x3c..0x3e], &[0x71, 0xb6], "cpsid f");
        assert_eq!(&m[0x54..0x58], &0x0800_0100u32.to_le_bytes());
        assert_eq!(&m[0x58..0x5c], &0x0804_1600u32.to_le_bytes());
        assert_eq!(&m[TABLE_OFFSET..], &[0; 4]);
        let s = image(0x0c00_0000, 0x0c05_0800, &[]);
        assert_eq!(&s[4..8], &0x0c00_0009u32.to_le_bytes());
        assert_eq!(&s[0x50..0x54], &0x0c00_0100u32.to_le_bytes());
    }
}
