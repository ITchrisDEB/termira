//! TOML value model: [`Value`] and [`Table`] (insertion order preserved).

use crate::datetime::Datetime;
use std::fmt;

/// Origin of a table, used to apply the TOML redefinition rules
/// during parsing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Origin {
    /// Defined by a header `[a]` (or an element of `[[a]]`).
    Explicit,
    /// Created as the parent of a header `[a.b]`.
    Implicit,
    /// Created by a dotted key `a.b = 1`.
    Dotted,
    /// Inline table `{ ... }` (immutable).
    Inline,
}

/// TOML table: key -> value associations in insertion order.
#[derive(Debug, Clone)]
pub struct Table {
    entries: Vec<(String, Value)>,
    pub(crate) origin: Origin,
}

impl Default for Table {
    fn default() -> Self {
        Table::new()
    }
}

impl PartialEq for Table {
    /// Equality independent of key order.
    fn eq(&self, other: &Self) -> bool {
        self.entries.len() == other.entries.len()
            && self
                .entries
                .iter()
                .all(|(k, v)| other.get(k).is_some_and(|o| o == v))
    }
}

impl Table {
    /// Empty table.
    pub fn new() -> Self {
        Table { entries: Vec::new(), origin: Origin::Explicit }
    }

    pub(crate) fn with_origin(origin: Origin) -> Self {
        Table { entries: Vec::new(), origin }
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn get(&self, key: &str) -> Option<&Value> {
        self.entries.iter().find(|(k, _)| k == key).map(|(_, v)| v)
    }

    pub fn get_mut(&mut self, key: &str) -> Option<&mut Value> {
        self.entries.iter_mut().find(|(k, _)| k == key).map(|(_, v)| v)
    }

    pub fn contains_key(&self, key: &str) -> bool {
        self.get(key).is_some()
    }

    /// Inserts or replaces (the position of an existing key is kept).
    pub fn insert(&mut self, key: impl Into<String>, value: Value) -> Option<Value> {
        let key = key.into();
        if let Some(slot) = self.get_mut(&key) {
            return Some(std::mem::replace(slot, value));
        }
        self.entries.push((key, value));
        None
    }

    pub fn remove(&mut self, key: &str) -> Option<Value> {
        let i = self.entries.iter().position(|(k, _)| k == key)?;
        Some(self.entries.remove(i).1)
    }

    pub fn iter(&self) -> impl Iterator<Item = (&str, &Value)> {
        self.entries.iter().map(|(k, v)| (k.as_str(), v))
    }

    pub fn keys(&self) -> impl Iterator<Item = &str> {
        self.entries.iter().map(|(k, _)| k.as_str())
    }

    pub fn values(&self) -> impl Iterator<Item = &Value> {
        self.entries.iter().map(|(_, v)| v)
    }
}

impl<'a> IntoIterator for &'a Table {
    type Item = (&'a str, &'a Value);
    type IntoIter = Box<dyn Iterator<Item = (&'a str, &'a Value)> + 'a>;
    fn into_iter(self) -> Self::IntoIter {
        Box::new(self.iter())
    }
}

/// TOML value.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    String(String),
    Integer(i64),
    Float(f64),
    Boolean(bool),
    Datetime(Datetime),
    Array(Vec<Value>),
    Table(Table),
}

impl Value {
    /// Type name, for error messages.
    pub fn type_name(&self) -> &'static str {
        match self {
            Value::String(_) => "a string",
            Value::Integer(_) => "an integer",
            Value::Float(_) => "a float",
            Value::Boolean(_) => "a boolean",
            Value::Datetime(_) => "a date-time",
            Value::Array(_) => "an array",
            Value::Table(_) => "a table",
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        if let Value::String(s) = self { Some(s) } else { None }
    }

    pub fn as_integer(&self) -> Option<i64> {
        if let Value::Integer(i) = self { Some(*i) } else { None }
    }

    pub fn as_float(&self) -> Option<f64> {
        if let Value::Float(f) = self { Some(*f) } else { None }
    }

    pub fn as_bool(&self) -> Option<bool> {
        if let Value::Boolean(b) = self { Some(*b) } else { None }
    }

    pub fn as_datetime(&self) -> Option<&Datetime> {
        if let Value::Datetime(d) = self { Some(d) } else { None }
    }

    pub fn as_array(&self) -> Option<&Vec<Value>> {
        if let Value::Array(a) = self { Some(a) } else { None }
    }

    pub fn as_table(&self) -> Option<&Table> {
        if let Value::Table(t) = self { Some(t) } else { None }
    }

    pub fn as_table_mut(&mut self) -> Option<&mut Table> {
        if let Value::Table(t) = self { Some(t) } else { None }
    }

    /// Key of a table.
    pub fn get(&self, key: &str) -> Option<&Value> {
        self.as_table()?.get(key)
    }

    /// Access by dotted path (`a.b."c.d"`). An array of tables is
    /// traversed through its last element.
    pub fn get_path(&self, path: &str) -> Option<&Value> {
        let segs = crate::path::parse(path).ok()?;
        self.get_segments(&segs)
    }

    pub(crate) fn get_segments(&self, segs: &[String]) -> Option<&Value> {
        let mut cur = self;
        for s in segs {
            cur = match cur {
                Value::Table(t) => t.get(s)?,
                Value::Array(a) => a.last()?.as_table()?.get(s)?,
                _ => return None,
            };
        }
        Some(cur)
    }
}

impl fmt::Display for Value {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&crate::ser::inline(self))
    }
}

impl From<&str> for Value {
    fn from(s: &str) -> Self {
        Value::String(s.to_string())
    }
}
impl From<String> for Value {
    fn from(s: String) -> Self {
        Value::String(s)
    }
}
impl From<i64> for Value {
    fn from(i: i64) -> Self {
        Value::Integer(i)
    }
}
impl From<i32> for Value {
    fn from(i: i32) -> Self {
        Value::Integer(i64::from(i))
    }
}
impl From<f64> for Value {
    fn from(f: f64) -> Self {
        Value::Float(f)
    }
}
impl From<bool> for Value {
    fn from(b: bool) -> Self {
        Value::Boolean(b)
    }
}
impl From<Datetime> for Value {
    fn from(d: Datetime) -> Self {
        Value::Datetime(d)
    }
}
impl From<Table> for Value {
    fn from(t: Table) -> Self {
        Value::Table(t)
    }
}
impl<T: Into<Value>> From<Vec<T>> for Value {
    fn from(v: Vec<T>) -> Self {
        Value::Array(v.into_iter().map(Into::into).collect())
    }
}

impl IntoIterator for Table {
    type Item = (String, Value);
    type IntoIter = std::vec::IntoIter<(String, Value)>;
    fn into_iter(self) -> Self::IntoIter {
        self.entries.into_iter()
    }
}

impl std::str::FromStr for Table {
    type Err = crate::Error;
    /// Parses a complete document into a root table.
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match crate::parse(s)? {
            Value::Table(t) => Ok(t),
            _ => Ok(Table::new()),
        }
    }
}

impl std::ops::Index<&str> for Table {
    type Output = Value;
    /// Panics if the key is absent (like `HashMap`).
    fn index(&self, key: &str) -> &Value {
        match self.get(key) {
            Some(v) => v,
            None => panic!("missing TOML key: `{key}`"),
        }
    }
}

impl std::ops::Index<&str> for Value {
    type Output = Value;
    /// Panics if the value is not a table or if the key is absent.
    fn index(&self, key: &str) -> &Value {
        match self.get(key) {
            Some(v) => v,
            None => panic!("missing TOML key: `{key}`"),
        }
    }
}
