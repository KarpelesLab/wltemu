//! The `wltemu` subcommands beyond `models`/`inspect`/`run`: the firmware
//! fetcher (PLAN phase 1) and the automation front ends (PLAN §6, phase 4).
//! docs/automation.md is the user guide.

pub mod fw;
pub mod glyphs;
pub mod http;
pub mod jsonv;
pub mod live;
pub mod matrix;
pub mod pgp;
pub mod script;
pub mod serve;
