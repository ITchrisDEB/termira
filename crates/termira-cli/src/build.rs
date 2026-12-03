//! Read parse results into the command-line types.

use std::path::PathBuf;

use termira_args::{Error, ErrorKind, Matches, ValueEnum};

pub(crate) fn string(m: &Matches, id: &str) -> Option<String> {
    m.get(id).map(str::to_string)
}

pub(crate) fn path(m: &Matches, id: &str) -> Option<PathBuf> {
    m.get(id).map(PathBuf::from)
}

pub(crate) fn strings(m: &Matches, id: &str) -> Vec<String> {
    m.values(id).to_vec()
}

/// Value of an enumeration; when absent, it is `None`.
pub(crate) fn variant<E: ValueEnum>(m: &Matches, id: &str) -> Result<Option<E>, Error> {
    match m.get(id) {
        None => Ok(None),
        Some(v) => E::from_name(v)
            .map(Some)
            .ok_or_else(|| Error::new(ErrorKind::InvalidValue, format!("error: invalid value '{v}' for '{id}'\n"))),
    }
}

/// Value of a required enumeration (required positional argument).
pub(crate) fn required<E: ValueEnum>(m: &Matches, id: &str) -> Result<E, Error> {
    variant(m, id)?.ok_or_else(|| Error::new(ErrorKind::MissingRequired, format!("error: missing argument '{id}'\n")))
}

/// String of a required positional argument.
pub(crate) fn text(m: &Matches, id: &str) -> Result<String, Error> {
    string(m, id).ok_or_else(|| Error::new(ErrorKind::MissingRequired, format!("error: missing argument '{id}'\n")))
}
