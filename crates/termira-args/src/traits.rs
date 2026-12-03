//! Equivalents of clap's `ValueEnum` and `Parser`, and the [`Shell`] type.

use crate::{Command, Error, Matches};

/// Enumeration whose variants are option values (`--split horizontal`).
pub trait ValueEnum: Sized + Clone + 'static {
    fn variants() -> &'static [Self];
    /// Name typed on the command line.
    fn name(&self) -> &'static str;
    /// Help for the variant, optional.
    fn help(&self) -> Option<&'static str> {
        None
    }
    /// Variant named by `s` (case-sensitive).
    fn from_name(s: &str) -> Option<Self> {
        Self::variants().iter().find(|v| v.name() == s).cloned()
    }
}

/// Type built from a command line.
pub trait Parser: Sized {
    /// Full definition of the command.
    fn command() -> Command;
    /// Build the value from the parse result.
    fn from_matches(m: &Matches) -> Result<Self, Error>;

    /// Parse a list of arguments whose first item is the program name.
    fn try_parse_from<I, T>(args: I) -> Result<Self, Error>
    where
        I: IntoIterator<Item = T>,
        T: Into<String>,
    {
        let v: Vec<String> = args.into_iter().map(Into::into).collect();
        let m = crate::parse::parse(&Self::command(), v.get(1..).unwrap_or(&[]))?;
        Self::from_matches(&m)
    }

    /// Parse `std::env::args()`; print the error or the help and exit the process when needed.
    fn parse() -> Self {
        let args: Vec<String> = std::env::args_os().map(|a| a.to_string_lossy().into_owned()).collect();
        match Self::try_parse_from(args) {
            Ok(v) => v,
            Err(e) => e.exit(),
        }
    }
}

/// Shells for which completions are generated.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shell {
    Bash,
    Elvish,
    Fish,
    Zsh,
}

impl ValueEnum for Shell {
    fn variants() -> &'static [Self] {
        &[Shell::Bash, Shell::Elvish, Shell::Fish, Shell::Zsh]
    }
    fn name(&self) -> &'static str {
        match self {
            Shell::Bash => "bash",
            Shell::Elvish => "elvish",
            Shell::Fish => "fish",
            Shell::Zsh => "zsh",
        }
    }
}
