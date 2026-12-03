//! Complete JSON (RFC 8259) with no external dependency.
//!
//! - [`parse`] / [`parse_with`]: parse with precise errors (line, column, offset) and a depth limit.
//! - [`to_string`] / [`to_string_pretty`]: compact or indented serialization.
//! - [`ToJson`] / [`FromJson`]: hand-written conversions (no derive).
//!
//! The [`Value`] model follows `serde_json` (objects sorted by key, integer or floating-point numbers)
//! so it can be replaced later without surprises.

mod convert;
mod error;
mod number;
mod parse;
mod ser;
mod value;

pub use convert::{ConvError, FromJson, ToJson};
pub use error::{Error, ErrorKind};
pub use number::Number;
pub use parse::{parse, parse_bytes, parse_with, Options, DEFAULT_MAX_DEPTH};
pub use ser::{to_string, to_string_ascii, to_string_pretty};
pub use value::{Map, Value};
