//! Command-line parsing for termira, with no external dependency.
//!
//! A command is described declaratively ([`Command`], [`Arg`]); the same description is used to
//! parse arguments ([`parse::parse`]), to produce help (`-h` / `--help`), the roff manual page
//! ([`man::ManPage`]), and completions for bash, zsh, fish and elvish
//! ([`complete::generate`]). Error messages suggest corrections
//! ("did you mean --maximise ?").

pub mod complete;
pub mod error;
pub mod help;
pub mod man;
pub mod matches;
pub mod model;
pub mod parse;
pub mod suggest;
pub mod traits;

pub use error::{Error, ErrorKind};
pub use matches::Matches;
pub use model::{Arg, Command, Kind, PossibleValue, ValueHint};
pub use traits::{Parser, Shell, ValueEnum};

/// Ready-made validators for [`Arg::validate`].
pub mod validators {
    use std::str::FromStr;

    /// Accept any value that parses as a `T`.
    pub fn number<T: FromStr>(s: &str) -> Result<(), String>
    where
        T::Err: std::fmt::Display,
    {
        s.parse::<T>().map(|_| ()).map_err(|e| e.to_string())
    }
}
