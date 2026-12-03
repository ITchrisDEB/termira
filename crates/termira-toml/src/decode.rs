//! Decoding and encoding without serde: [`FromToml`] / [`ToToml`] traits,
//! a table reader that rejects unknown keys, and an error path.

use crate::path::is_bare_key;
use crate::ser::basic_string;
use crate::suggest::closest;
use crate::value::{Table, Value};
use std::fmt;

/// Segment of an error path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PathSeg {
    Key(String),
    Index(usize),
}

/// Decode error with a full path (`profiles.default.font_size`).
#[derive(Debug, Clone, PartialEq)]
pub struct DecodeError {
    pub path: Vec<PathSeg>,
    pub message: String,
    pub suggestion: Option<String>,
    /// Line and column, filled in by `Document::decode`.
    pub position: Option<(usize, usize)>,
}

impl DecodeError {
    pub fn new(message: impl Into<String>) -> Self {
        DecodeError { path: Vec::new(), message: message.into(), suggestion: None, position: None }
    }

    pub fn with_suggestion(mut self, s: impl Into<String>) -> Self {
        self.suggestion = Some(s.into());
        self
    }

    /// Prefixes the path with a key (called while unwinding the levels).
    pub fn in_key(mut self, key: &str) -> Self {
        self.path.insert(0, PathSeg::Key(key.to_string()));
        self
    }

    /// Prefixes the path with an array index.
    pub fn in_index(mut self, i: usize) -> Self {
        self.path.insert(0, PathSeg::Index(i));
        self
    }

    /// Readable path: `keybindings[2].action`.
    pub fn path_string(&self) -> String {
        let mut s = String::new();
        for seg in &self.path {
            match seg {
                PathSeg::Key(k) => {
                    if !s.is_empty() {
                        s.push('.');
                    }
                    if is_bare_key(k) {
                        s.push_str(k);
                    } else {
                        s.push_str(&basic_string(k));
                    }
                }
                PathSeg::Index(i) => s.push_str(&format!("[{i}]")),
            }
        }
        s
    }

    /// "Expected type" error.
    pub fn expected(what: &str, found: &Value) -> Self {
        DecodeError::new(format!("expected {what}, found {}", found.type_name()))
    }
}

impl fmt::Display for DecodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if !self.path.is_empty() {
            write!(f, "{}: ", self.path_string())?;
        }
        f.write_str(&self.message)?;
        if let Some((l, c)) = self.position {
            write!(f, " (line {l}, column {c})")?;
        }
        if let Some(s) = &self.suggestion {
            write!(f, "\n  suggestion: {s}")?;
        }
        Ok(())
    }
}

impl std::error::Error for DecodeError {}

/// Builds a Rust value from a TOML value.
pub trait FromToml: Sized {
    fn from_toml(v: &Value) -> Result<Self, DecodeError>;

    /// Value used when the key is absent (`None` = required key).
    fn from_missing() -> Option<Self> {
        None
    }
}

/// Conversion of a Rust value into a TOML value.
pub trait ToToml {
    fn to_toml(&self) -> Value;

    /// True for `None`: the key is then not written.
    fn is_absent(&self) -> bool {
        false
    }
}

/// Table reader: reads fields one by one, then `finish` rejects unread
/// keys, with a suggestion of the closest key.
pub struct TableReader<'a> {
    table: &'a Table,
    known: Vec<String>,
}

impl<'a> TableReader<'a> {
    pub fn new(v: &'a Value) -> Result<Self, DecodeError> {
        match v {
            Value::Table(t) => Ok(TableReader { table: t, known: Vec::new() }),
            other => Err(DecodeError::expected("a table", other)),
        }
    }

    /// Reads a field; `Option<T>` is optional, the others are required.
    pub fn field<T: FromToml>(&mut self, key: &str) -> Result<T, DecodeError> {
        self.known.push(key.to_string());
        match self.table.get(key) {
            Some(v) => T::from_toml(v).map_err(|e| e.in_key(key)),
            None => T::from_missing().ok_or_else(|| {
                let mut e = DecodeError::new("missing required key").in_key(key);
                let others = self.table.keys().filter(|k| !self.known.iter().any(|n| n == k));
                if let Some(near) = closest(key, others) {
                    e = e.with_suggestion(format!("key `{near}` looks like `{key}`"));
                }
                e
            }),
        }
    }

    /// Reads an optional field with a default value.
    pub fn field_or<T: FromToml>(&mut self, key: &str, default: T) -> Result<T, DecodeError> {
        self.known.push(key.to_string());
        match self.table.get(key) {
            Some(v) => T::from_toml(v).map_err(|e| e.in_key(key)),
            None => Ok(default),
        }
    }

    /// Raw value of a key (marked as read).
    pub fn raw(&mut self, key: &str) -> Option<&'a Value> {
        self.known.push(key.to_string());
        self.table.get(key)
    }

    /// Rejects the first unknown key.
    pub fn finish(self) -> Result<(), DecodeError> {
        for k in self.table.keys() {
            if !self.known.iter().any(|n| n == k) {
                let mut e = DecodeError::new(format!("unknown key `{k}`")).in_key(k);
                match closest(k, self.known.iter().map(String::as_str)) {
                    Some(near) => e = e.with_suggestion(format!("did you mean `{near}`?")),
                    None => {
                        let list = self.known.join(", ");
                        e = e.with_suggestion(format!("known keys: {list}"));
                    }
                }
                return Err(e);
            }
        }
        Ok(())
    }
}

/// Builds a table, skipping absent fields (`None`).
#[derive(Default)]
pub struct TableBuilder {
    table: Table,
}

impl TableBuilder {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn insert<T: ToToml + ?Sized>(&mut self, key: &str, v: &T) {
        if !v.is_absent() {
            self.table.insert(key, v.to_toml());
        }
    }

    pub fn finish(self) -> Value {
        Value::Table(self.table)
    }
}
