//! The crate-level error type.

use core::fmt;

/// Everything that can go wrong in wltemu.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Error {
    /// No model in the catalog has this id.
    UnknownModel,
    /// The firmware image is malformed; the string says where.
    BadImage(&'static str),
    /// The image is well formed but is not for this model.
    WrongModel,
    /// The feature is planned but not built yet; the string names it.
    Unimplemented(&'static str),
    /// rsemu refused to build or run the machine; the string is its message.
    Emulator(alloc::string::String),
    /// A save state was refused (another model, image or version) or is
    /// malformed; the string says which (`wallet::state`).
    State(alloc::string::String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::UnknownModel => f.write_str("unknown wallet model"),
            Error::BadImage(why) => write!(f, "malformed firmware image: {why}"),
            Error::WrongModel => f.write_str("firmware image is for a different model"),
            Error::Unimplemented(what) => write!(f, "not implemented yet: {what}"),
            Error::Emulator(msg) => write!(f, "emulator: {msg}"),
            Error::State(msg) => write!(f, "save state: {msg}"),
        }
    }
}

impl core::error::Error for Error {}

/// `Result` with [`Error`].
pub type Result<T> = core::result::Result<T, Error>;
