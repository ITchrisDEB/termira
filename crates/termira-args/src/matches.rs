//! Parse result: values read by argument identifier.

use std::collections::HashMap;
use std::str::FromStr;

use crate::error::{Error, ErrorKind};

/// Where a value comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    Cli,
    Env,
    Default,
}

#[derive(Clone, Debug)]
pub struct Entry {
    pub values: Vec<String>,
    pub occurrences: usize,
    pub source: Source,
}

#[derive(Clone, Debug, Default)]
pub struct Matches {
    name: &'static str,
    entries: HashMap<&'static str, Entry>,
    sub: Option<Box<Matches>>,
}

impl Matches {
    pub fn new(name: &'static str) -> Self {
        Matches { name, entries: HashMap::new(), sub: None }
    }

    /// Name of the parsed command.
    pub fn name(&self) -> &'static str {
        self.name
    }

    pub(crate) fn entry(&self, id: &str) -> Option<&Entry> {
        self.entries.get(id)
    }
    pub(crate) fn entry_mut(&mut self, id: &'static str, source: Source) -> &mut Entry {
        self.entries.entry(id).or_insert(Entry { values: Vec::new(), occurrences: 0, source })
    }
    pub(crate) fn remove(&mut self, id: &str) {
        self.entries.remove(id);
    }
    pub(crate) fn set_sub(&mut self, m: Matches) {
        self.sub = Some(Box::new(m));
    }
    pub(crate) fn put(&mut self, id: &'static str, e: Entry) {
        self.entries.insert(id, e);
    }

    /// True when the argument was given (command line or environment).
    pub fn is_present(&self, id: &str) -> bool {
        self.entries.get(id).is_some_and(|e| e.source != Source::Default)
    }
    /// True when the argument was given on the command line itself.
    pub fn is_explicit(&self, id: &str) -> bool {
        self.entries.get(id).is_some_and(|e| e.source == Source::Cli)
    }
    /// Boolean option.
    pub fn flag(&self, id: &str) -> bool {
        self.entries.get(id).is_some_and(|e| e.occurrences > 0 && e.source != Source::Default)
    }
    /// Number of occurrences (`-ddd` gives 3), saturated at 255.
    pub fn count(&self, id: &str) -> u8 {
        self.entries.get(id).map_or(0, |e| e.occurrences.min(255) as u8)
    }
    /// Last value of the argument.
    pub fn get(&self, id: &str) -> Option<&str> {
        self.entries.get(id).and_then(|e| e.values.last()).map(String::as_str)
    }
    /// Every value of the argument.
    pub fn values(&self, id: &str) -> &[String] {
        self.entries.get(id).map_or(&[], |e| &e.values)
    }
    /// Last value parsed as a `T`.
    pub fn parsed<T: FromStr>(&self, id: &str) -> Result<Option<T>, Error>
    where
        T::Err: std::fmt::Display,
    {
        match self.get(id) {
            None => Ok(None),
            Some(v) => v.parse::<T>().map(Some).map_err(|e| {
                Error::new(ErrorKind::InvalidValue, format!("error: invalid value '{v}' for '{id}': {e}\n"))
            }),
        }
    }
    /// Chosen subcommand, with its results.
    pub fn subcommand(&self) -> Option<(&'static str, &Matches)> {
        self.sub.as_deref().map(|m| (m.name, m))
    }
    /// Results of one specific subcommand.
    pub fn subcommand_matches(&self, name: &str) -> Option<&Matches> {
        self.sub.as_deref().filter(|m| m.name == name)
    }
}
