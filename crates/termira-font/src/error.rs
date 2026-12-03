//! Typed errors for the crate. No public function panics on invalid data:
//! any out-of-bounds read or inconsistency becomes a [`FontError`].

use std::fmt;

/// Error while reading, parsing, or rendering a font.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FontError {
    /// The data ends before the end of a structure.
    Truncated(&'static str),
    /// Unknown file signature (magic).
    BadMagic(u32),
    /// A required table is missing.
    MissingTable(&'static str),
    /// Inconsistent or out-of-range value.
    Invalid(&'static str),
    /// Unsupported feature (for example CFF outlines).
    Unsupported(&'static str),
    /// A safety limit (size, depth, element count) is exceeded.
    TooLarge(&'static str),
    /// Font index outside a .ttc collection.
    IndexOutOfRange { index: u32, count: u32 },
    /// I/O error (the system error message).
    Io(String),
}

impl fmt::Display for FontError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Truncated(w) => write!(f, "truncated data ({w})"),
            Self::BadMagic(m) => write!(f, "unknown font signature: {m:#010x}"),
            Self::MissingTable(t) => write!(f, "required table missing: {t}"),
            Self::Invalid(w) => write!(f, "invalid value ({w})"),
            Self::Unsupported(w) => write!(f, "unsupported: {w}"),
            Self::TooLarge(w) => write!(f, "limit exceeded ({w})"),
            Self::IndexOutOfRange { index, count } => {
                write!(f, "font index {index} out of a collection of {count}")
            }
            Self::Io(m) => write!(f, "I/O error: {m}"),
        }
    }
}

impl std::error::Error for FontError {}

impl From<std::io::Error> for FontError {
    fn from(e: std::io::Error) -> Self {
        Self::Io(e.to_string())
    }
}

/// Standard result type of the crate.
pub type Result<T> = std::result::Result<T, FontError>;
