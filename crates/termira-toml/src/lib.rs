//! `termira-toml`: TOML 1.0 with no external dependency.
//!
//! * [`parse`]: full parse with precise errors ([`Error`]).
//! * [`Document`]: editable document that preserves comments, order,
//!   spacing, and formatting (equivalent to `toml_edit`).
//! * [`to_string`]: readable serializer.
//! * [`FromToml`] / [`ToToml`]: decoding of structs without serde, with
//!   rejection of unknown keys and an error path.
//!
//! Voir `docs/TOML.md`.

pub mod datetime;
pub mod decode;
mod decode_impls;
pub mod edit;
mod edit_ops;
pub mod error;
mod macros;
mod numbers;
mod parser;
pub mod path;
pub mod ser;
mod strings;
pub mod suggest;
mod tables;
pub mod value;

pub use datetime::{Date, Datetime, Offset, Time};
pub use decode::{DecodeError, FromToml, PathSeg, TableBuilder, TableReader, ToToml};
pub use edit::{Document, EditError};
pub use error::Error;
pub use ser::{inline as inline_value, to_string};
pub use value::{Table, Value};

/// Parses a TOML document and returns its root table.
pub fn parse(src: &str) -> Result<Value, Error> {
    parser::parse(src).map(|p| p.root)
}

/// Failure of [`from_str`]: parse or decode.
#[derive(Debug, Clone, PartialEq)]
pub enum LoadError {
    Parse(Error),
    Decode(DecodeError),
}

impl std::fmt::Display for LoadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            LoadError::Parse(e) => e.fmt(f),
            LoadError::Decode(e) => e.fmt(f),
        }
    }
}

impl std::error::Error for LoadError {}

/// Parses then decodes directly into a type `T` (the line of the decode
/// error is filled in).
pub fn from_str<T: FromToml>(src: &str) -> Result<T, LoadError> {
    Document::parse(src)
        .map_err(LoadError::Parse)?
        .decode()
        .map_err(LoadError::Decode)
}

/// Encodes a Rust value as readable TOML text.
pub fn encode<T: ToToml>(v: &T) -> String {
    to_string(&v.to_toml())
}
