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
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::UnknownModel => f.write_str("unknown wallet model"),
            Error::BadImage(why) => write!(f, "malformed firmware image: {why}"),
            Error::WrongModel => f.write_str("firmware image is for a different model"),
            Error::Unimplemented(what) => write!(f, "not implemented yet: {what}"),
        }
    }
}

impl core::error::Error for Error {}

/// `Result` with [`Error`].
pub type Result<T> = core::result::Result<T, Error>;
