//! [`FromToml`] / [`ToToml`] implementations for the standard types.

use crate::datetime::Datetime;
use crate::decode::{DecodeError, FromToml, ToToml};
use crate::value::{Table, Value};
use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;

impl FromToml for Value {
    fn from_toml(v: &Value) -> Result<Self, DecodeError> {
        Ok(v.clone())
    }
}
impl ToToml for Value {
    fn to_toml(&self) -> Value {
        self.clone()
    }
}

impl FromToml for bool {
    fn from_toml(v: &Value) -> Result<Self, DecodeError> {
        v.as_bool().ok_or_else(|| DecodeError::expected("a boolean", v))
    }
}
impl ToToml for bool {
    fn to_toml(&self) -> Value {
        Value::Boolean(*self)
    }
}

impl FromToml for String {
    fn from_toml(v: &Value) -> Result<Self, DecodeError> {
        v.as_str().map(str::to_string).ok_or_else(|| DecodeError::expected("a string", v))
    }
}
impl ToToml for String {
    fn to_toml(&self) -> Value {
        Value::String(self.clone())
    }
}
impl ToToml for str {
    fn to_toml(&self) -> Value {
        Value::String(self.to_string())
    }
}
impl ToToml for &str {
    fn to_toml(&self) -> Value {
        Value::String((*self).to_string())
    }
}

impl FromToml for PathBuf {
    fn from_toml(v: &Value) -> Result<Self, DecodeError> {
        String::from_toml(v).map(PathBuf::from)
    }
}
impl ToToml for PathBuf {
    fn to_toml(&self) -> Value {
        Value::String(self.to_string_lossy().into_owned())
    }
}

impl FromToml for Datetime {
    fn from_toml(v: &Value) -> Result<Self, DecodeError> {
        v.as_datetime().copied().ok_or_else(|| DecodeError::expected("a date-time", v))
    }
}
impl ToToml for Datetime {
    fn to_toml(&self) -> Value {
        Value::Datetime(*self)
    }
}

macro_rules! int_impls {
    ($($t:ty),*) => {$(
        impl FromToml for $t {
            fn from_toml(v: &Value) -> Result<Self, DecodeError> {
                let i = v.as_integer().ok_or_else(|| DecodeError::expected("an integer", v))?;
                <$t>::try_from(i).map_err(|_| DecodeError::new(format!(
                    "{i} out of range for {} ({} to {})", stringify!($t), <$t>::MIN, <$t>::MAX)))
            }
        }
        impl ToToml for $t {
            fn to_toml(&self) -> Value {
                Value::Integer(i64::try_from(*self).unwrap_or(i64::MAX))
            }
        }
    )*};
}
int_impls!(i8, i16, i32, i64, isize, u8, u16, u32, u64, usize);

impl FromToml for f64 {
    /// Also accepts an integer (`size = 12`).
    fn from_toml(v: &Value) -> Result<Self, DecodeError> {
        match v {
            Value::Float(f) => Ok(*f),
            Value::Integer(i) => Ok(*i as f64),
            other => Err(DecodeError::expected("a number", other)),
        }
    }
}
impl ToToml for f64 {
    fn to_toml(&self) -> Value {
        Value::Float(*self)
    }
}
impl FromToml for f32 {
    fn from_toml(v: &Value) -> Result<Self, DecodeError> {
        f64::from_toml(v).map(|f| f as f32)
    }
}
impl ToToml for f32 {
    fn to_toml(&self) -> Value {
        // shortest decimal representation (12.1f32 -> 12.1)
        Value::Float(self.to_string().parse::<f64>().unwrap_or(f64::from(*self)))
    }
}

impl<T: FromToml> FromToml for Option<T> {
    fn from_toml(v: &Value) -> Result<Self, DecodeError> {
        T::from_toml(v).map(Some)
    }
    fn from_missing() -> Option<Self> {
        Some(None)
    }
}
impl<T: ToToml> ToToml for Option<T> {
    fn to_toml(&self) -> Value {
        match self {
            Some(v) => v.to_toml(),
            None => Value::Table(Table::new()),
        }
    }
    fn is_absent(&self) -> bool {
        self.is_none()
    }
}

impl<T: FromToml> FromToml for Box<T> {
    fn from_toml(v: &Value) -> Result<Self, DecodeError> {
        T::from_toml(v).map(Box::new)
    }
}
impl<T: ToToml> ToToml for Box<T> {
    fn to_toml(&self) -> Value {
        (**self).to_toml()
    }
}

impl<T: FromToml> FromToml for Vec<T> {
    fn from_toml(v: &Value) -> Result<Self, DecodeError> {
        let Value::Array(a) = v else {
            return Err(DecodeError::expected("an array", v));
        };
        a.iter()
            .enumerate()
            .map(|(i, e)| T::from_toml(e).map_err(|err| err.in_index(i)))
            .collect()
    }
}
impl<T: ToToml> ToToml for Vec<T> {
    fn to_toml(&self) -> Value {
        Value::Array(self.iter().map(ToToml::to_toml).collect())
    }
}

fn table_of(v: &Value) -> Result<&Table, DecodeError> {
    v.as_table().ok_or_else(|| DecodeError::expected("a table", v))
}

impl<T: FromToml> FromToml for BTreeMap<String, T> {
    fn from_toml(v: &Value) -> Result<Self, DecodeError> {
        table_of(v)?
            .iter()
            .map(|(k, e)| T::from_toml(e).map(|x| (k.to_string(), x)).map_err(|err| err.in_key(k)))
            .collect()
    }
}
impl<T: ToToml> ToToml for BTreeMap<String, T> {
    fn to_toml(&self) -> Value {
        let mut t = Table::new();
        for (k, v) in self {
            t.insert(k.clone(), v.to_toml());
        }
        Value::Table(t)
    }
}

impl<T: FromToml> FromToml for HashMap<String, T> {
    fn from_toml(v: &Value) -> Result<Self, DecodeError> {
        table_of(v)?
            .iter()
            .map(|(k, e)| T::from_toml(e).map(|x| (k.to_string(), x)).map_err(|err| err.in_key(k)))
            .collect()
    }
}
impl<T: ToToml> ToToml for HashMap<String, T> {
    /// Keys are sorted for a deterministic output.
    fn to_toml(&self) -> Value {
        let mut keys: Vec<&String> = self.keys().collect();
        keys.sort();
        let mut t = Table::new();
        for k in keys {
            t.insert(k.clone(), self[k].to_toml());
        }
        Value::Table(t)
    }
}
