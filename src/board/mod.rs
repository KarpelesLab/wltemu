//! Wallet boards as rsemu machines.
//!
//! A wallet board is its MCU plus the wiring around it. The MCU is rsemu's
//! (a generated `.machine` file in rsemu's catalog, e.g. `stm32l476`); the
//! wiring is ours, a *fragment* of statements in `machines/<board>.board`:
//! the display, keypad, secure elements, external flash and LEDs, wired to
//! the MCU's pins and buses by the object names the MCU file declares.
//!
//! [`compose`] makes one machine of the two: rsemu's MCU text, renamed to the
//! board, with the fragment spliced in before its closing brace. So a board
//! follows rsemu's MCU description as rsemu improves it, without a copy of it
//! here, and moving a board to another MCU description (the Coldcard Mk3 from
//! the L476 stand-in to the STM32L496, rsemu#62) is a one-line change.

use alloc::format;
use alloc::string::String;

use crate::{Error, Result};

/// One change a board needs inside the MCU's own statements, which a
/// fragment appended at the end cannot make (re-pointing the CPU at another
/// space, say). `find` must occur exactly once in the MCU source, so an rsemu
/// update that changes the text fails loudly instead of composing wrongly.
#[derive(Debug, Clone, Copy)]
pub struct Edit {
    /// Text to replace; must be unique in the MCU source.
    pub find: &'static str,
    /// Its replacement.
    pub replace: &'static str,
    /// Why the board needs it, for the error message.
    pub why: &'static str,
}

/// Splice `fragment` into the machine `mcu_source` declares, after applying
/// `edits`, and name the result `board`.
///
/// `mcu_source` must hold exactly one `machine "<name>" { ... }` block (what
/// rsemu's catalog entries are). Comments before the block are kept, and a
/// header naming the composition is added.
pub fn compose_with(
    mcu_source: &str,
    edits: &[Edit],
    board: &str,
    fragment: &str,
) -> Result<String> {
    let mut src = String::from(mcu_source);
    for e in edits {
        if src.matches(e.find).count() != 1 {
            return Err(Error::Emulator(format!(
                "board {board}: the MCU machine no longer matches an edit the board needs ({}): {:?}",
                e.why, e.find
            )));
        }
        src = src.replacen(e.find, e.replace, 1);
    }
    compose(&src, board, fragment)
}

/// [`compose_with`] without edits.
pub fn compose(mcu_source: &str, board: &str, fragment: &str) -> Result<String> {
    let start =
        find_machine(mcu_source).ok_or(Error::BadImage("MCU source has no machine block"))?;
    let open = start
        + mcu_source[start..]
            .find('{')
            .ok_or(Error::BadImage("MCU machine block has no body"))?;
    let close = mcu_source
        .rfind('}')
        .filter(|&c| c > open)
        .ok_or(Error::BadImage("MCU machine block is not closed"))?;
    let header = &mcu_source[start..open];
    let mcu_name = header
        .split('"')
        .nth(1)
        .ok_or(Error::BadImage("MCU machine block has no name"))?;
    // What follows the name before the body, such as `extends "k210-soc"`
    // (rsemu 0.0.28's K210 boards extend a shared base): kept.
    let extends = header
        .splitn(3, '"')
        .nth(2)
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .map(|t| format!("{t} "))
        .unwrap_or_default();
    Ok(format!(
        "# {board}: rsemu's `{mcu_name}` with the board wiring from wltemu (src/board).\n\
         {head}machine \"{board}\" {extends}{body}\n\
         # ---- board: {board} -------------------------------------------------\n\
         {fragment}\n\
         }}\n",
        head = &mcu_source[..start],
        body = &mcu_source[open..close],
    ))
}

/// Byte offset of the `machine` keyword that opens the block, skipping
/// comment lines (which may well mention the word).
fn find_machine(src: &str) -> Option<usize> {
    let mut at = 0;
    for line in src.split_inclusive('\n') {
        let t = line.trim_start();
        if t.starts_with("machine ") || t.starts_with("machine\t") {
            return Some(at + (line.len() - t.len()));
        }
        at += line.len();
    }
    None
}

/// Build a `cpu.arm.v7m` from its machine-file properties, on `engine`: what
/// every Cortex-M board's binding for the class calls in place of
/// `ArmV7m::from_props`.
///
/// [`Engine::Jit`](crate::wallet::Engine::Jit) sets the core's `engine`
/// property to `jit-host` (rsemu's lifter with the host code generator) on
/// an ARMv7-M part — a Cortex-M3, M4 or M7, which is what the lifter
/// translates — and leaves every other part (the Coldcard Q's Cortex-M0+
/// co-processor) on the interpreter, where rsemu would refuse it. rsemu
/// resolves `jit-host` to the interpreter on a host with no code generator
/// for it (`Engine::effective`).
#[cfg(any(
    feature = "coldcard",
    feature = "trezor",
    feature = "onekey",
    feature = "passport",
    feature = "bitbox",
    feature = "specter",
    feature = "keepkey"
))]
pub(crate) fn cortex_m(
    props: &rsemu::core::props::Props,
    engine: crate::wallet::Engine,
) -> rsemu::Result<rsemu::cpu::arm::v7m::ArmV7m> {
    use rsemu::cpu::arm::v7m::ArmV7m;
    // `cpu.arm.v7m`'s default part is the Cortex-M4.
    let part = props.get("part").and_then(|v| v.as_str());
    let armv7m = matches!(
        part,
        None | Some(
            "cortex-m3"
                | "sc300"
                | "cortex-m4"
                | "cortex-m4f"
                | "cortex-m7"
                | "cortex-m7f"
                | "cortex-m7fd"
        )
    );
    if engine == crate::wallet::Engine::Jit && armv7m {
        let mut props = props.clone();
        props.insert("engine", "jit-host");
        return ArmV7m::from_props(&props);
    }
    ArmV7m::from_props(props)
}

/// What a core's translated engine has done, for a board's diagnostics
/// line: ` jit=<blocks lifted>/<instructions retired in blocks>/<interpreted
/// in their place>`, or nothing on the interpreter.
#[cfg(all(
    feature = "jit",
    any(
        feature = "coldcard",
        feature = "trezor",
        feature = "onekey",
        feature = "passport",
        feature = "bitbox",
        feature = "specter",
        feature = "keepkey"
    )
))]
pub(crate) fn jit_diag(cpu: &rsemu::cpu::arm::v7m::ArmV7m) -> String {
    match cpu.jit_stats() {
        Some(s) => format!(
            " jit=lifted:{} compiled:{} retired:{} interpreted:{}",
            s.lifted, s.compiled, s.retired, s.interpreted
        ),
        None => String::new(),
    }
}

/// [`jit_diag`] in a build without the JIT: nothing.
#[cfg(all(
    not(feature = "jit"),
    any(
        feature = "coldcard",
        feature = "trezor",
        feature = "onekey",
        feature = "passport",
        feature = "bitbox",
        feature = "specter",
        feature = "keepkey"
    )
))]
pub(crate) fn jit_diag(_cpu: &rsemu::cpu::arm::v7m::ArmV7m) -> String {
    String::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    const MCU: &str = "# the MCU\n# machine in a comment\nmachine \"mcu\" {\n  param x = 1\n  object a \"ram\" { size = 4K }\n}\n";

    #[test]
    fn splices_and_renames() {
        let out = compose(MCU, "board", "  object b \"ram\" { size = 1K }").unwrap();
        assert!(out.contains("machine \"board\" {"));
        assert!(!out.contains("machine \"mcu\""));
        let a = out.find("object a").unwrap();
        let b = out.find("object b").unwrap();
        assert!(a < b && b < out.rfind('}').unwrap());
        assert!(out.contains("# the MCU"));
    }

    #[test]
    fn edits_must_match_once() {
        let e = Edit {
            find: "param x = 1",
            replace: "param x = 2",
            why: "t",
        };
        assert!(
            compose_with(MCU, &[e], "b", "")
                .unwrap()
                .contains("param x = 2")
        );
        let missing = Edit {
            find: "param y",
            replace: "",
            why: "t",
        };
        assert!(compose_with(MCU, &[missing], "b", "").is_err());
    }

    #[test]
    fn rejects_non_machines() {
        assert!(compose("# nothing", "b", "").is_err());
    }
}
