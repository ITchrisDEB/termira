//! Hand-written conversions between Rust types and [`Value`] (no derive).

use std::collections::{BTreeMap, HashMap};
use std::fmt;

use crate::value::{Map, Value};

/// Conversion error, with the path of the offending field (`a.b[2]`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConvError {
    pub path: String,
    pub message: String,
}

impl ConvError {
    pub fn new(message: impl Into<String>) -> ConvError {
        ConvError { path: String::new(), message: message.into() }
    }

    pub fn expected(what: &str, got: &Value) -> ConvError {
        ConvError::new(format!("{what} expected, found {}", got.type_name()))
    }

    /// Prefixes the path with a field segment.
    pub fn in_field(mut self, name: &str) -> ConvError {
        self.path = if self.path.is_empty() || self.path.starts_with('[') {
            format!("{name}{}", self.path)
        } else {
            format!("{name}.{}", self.path)
        };
        self
    }

    pub fn in_index(mut self, i: usize) -> ConvError {
        let sep = if self.path.is_empty() || self.path.starts_with('[') { "" } else { "." };
        self.path = format!("[{i}]{sep}{}", self.path);
        self
    }
}

impl fmt::Display for ConvError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.path.is_empty() {
            f.write_str(&self.message)
        } else {
            write!(f, "{}: {}", self.path, self.message)
        }
    }
}

impl std::error::Error for ConvError {}

pub trait ToJson {
    fn to_json(&self) -> Value;
}

pub trait FromJson: Sized {
    fn from_json(v: &Value) -> Result<Self, ConvError>;

    /// Value used when the object field is absent (`Option` returns `None`).
    fn missing() -> Option<Self> {
        None
    }
}

impl Value {
    /// Required field (or optional when `T::missing()` allows it).
    pub fn field<T: FromJson>(&self, name: &str) -> Result<T, ConvError> {
        let obj = self.as_object().ok_or_else(|| ConvError::expected("object", self))?;
        match obj.get(name) {
            Some(v) => T::from_json(v).map_err(|e| e.in_field(name)),
            None => T::missing().ok_or_else(|| ConvError::new(format!("missing field \"{name}\""))),
        }
    }

    /// Field with a default value when it is absent.
    pub fn field_or<T: FromJson>(&self, name: &str, default: T) -> Result<T, ConvError> {
        match self.get(name) {
            Some(v) => T::from_json(v).map_err(|e| e.in_field(name)),
            None => Ok(default),
        }
    }
}

macro_rules! to_from_int {
    ($($t:ty => $acc:ident as $wide:ty),*) => {$(
        impl ToJson for $t { fn to_json(&self) -> Value { Value::from(<$wide>::try_from(*self).unwrap_or_default()) } }
        impl FromJson for $t {
            fn from_json(v: &Value) -> Result<Self, ConvError> {
                let n = v.$acc().ok_or_else(|| ConvError::expected("integer", v))?;
                <$t>::try_from(n).map_err(|_| ConvError::new(format!("{n} out of range for {}", stringify!($t))))
            }
        }
    )*};
}
to_from_int!(u8 => as_u64 as u64, u16 => as_u64 as u64, u32 => as_u64 as u64, u64 => as_u64 as u64, usize => as_u64 as u64,
             i8 => as_i64 as i64, i16 => as_i64 as i64, i32 => as_i64 as i64, i64 => as_i64 as i64);

impl ToJson for f64 {
    fn to_json(&self) -> Value {
        Value::from(*self)
    }
}
impl FromJson for f64 {
    fn from_json(v: &Value) -> Result<Self, ConvError> {
        v.as_f64().ok_or_else(|| ConvError::expected("number", v))
    }
}
impl ToJson for bool {
    fn to_json(&self) -> Value {
        Value::Bool(*self)
    }
}
impl FromJson for bool {
    fn from_json(v: &Value) -> Result<Self, ConvError> {
        v.as_bool().ok_or_else(|| ConvError::expected("boolean", v))
    }
}
impl ToJson for str {
    fn to_json(&self) -> Value {
        Value::String(self.to_string())
    }
}
impl ToJson for String {
    fn to_json(&self) -> Value {
        Value::String(self.clone())
    }
}
impl FromJson for String {
    fn from_json(v: &Value) -> Result<Self, ConvError> {
        v.as_str().map(str::to_string).ok_or_else(|| ConvError::expected("string", v))
    }
}
impl ToJson for Value {
    fn to_json(&self) -> Value {
        self.clone()
    }
}
impl FromJson for Value {
    fn from_json(v: &Value) -> Result<Self, ConvError> {
        Ok(v.clone())
    }
}
impl<T: ToJson + ?Sized> ToJson for &T {
    fn to_json(&self) -> Value {
        (**self).to_json()
    }
}
impl<T: ToJson + ?Sized> ToJson for Box<T> {
    fn to_json(&self) -> Value {
        (**self).to_json()
    }
}
impl<T: FromJson> FromJson for Box<T> {
    fn from_json(v: &Value) -> Result<Self, ConvError> {
        T::from_json(v).map(Box::new)
    }
}
impl<T: ToJson> ToJson for Option<T> {
    fn to_json(&self) -> Value {
        self.as_ref().map_or(Value::Null, ToJson::to_json)
    }
}
impl<T: FromJson> FromJson for Option<T> {
    fn from_json(v: &Value) -> Result<Self, ConvError> {
        if v.is_null() { Ok(None) } else { T::from_json(v).map(Some) }
    }
    fn missing() -> Option<Self> {
        Some(None)
    }
}
impl<T: ToJson> ToJson for [T] {
    fn to_json(&self) -> Value {
        Value::Array(self.iter().map(ToJson::to_json).collect())
    }
}
impl<T: ToJson> ToJson for Vec<T> {
    fn to_json(&self) -> Value {
        self.as_slice().to_json()
    }
}
impl<T: FromJson> FromJson for Vec<T> {
    fn from_json(v: &Value) -> Result<Self, ConvError> {
        let a = v.as_array().ok_or_else(|| ConvError::expected("array", v))?;
        a.iter().enumerate().map(|(i, x)| T::from_json(x).map_err(|e| e.in_index(i))).collect()
    }
}
impl<T: ToJson> ToJson for BTreeMap<String, T> {
    fn to_json(&self) -> Value {
        Value::Object(self.iter().map(|(k, v)| (k.clone(), v.to_json())).collect())
    }
}
impl<T: ToJson> ToJson for HashMap<String, T> {
    fn to_json(&self) -> Value {
        Value::Object(self.iter().map(|(k, v)| (k.clone(), v.to_json())).collect())
    }
}
impl<T: FromJson> FromJson for BTreeMap<String, T> {
    fn from_json(v: &Value) -> Result<Self, ConvError> {
        let o: &Map = v.as_object().ok_or_else(|| ConvError::expected("object", v))?;
        o.iter().map(|(k, x)| T::from_json(x).map(|t| (k.clone(), t)).map_err(|e| e.in_field(k))).collect()
    }
}
impl<T: FromJson> FromJson for HashMap<String, T> {
    fn from_json(v: &Value) -> Result<Self, ConvError> {
        BTreeMap::<String, T>::from_json(v).map(|m| m.into_iter().collect())
    }
}
impl<A: ToJson, B: ToJson> ToJson for (A, B) {
    fn to_json(&self) -> Value {
        Value::Array(vec![self.0.to_json(), self.1.to_json()])
    }
}
impl<A: FromJson, B: FromJson> FromJson for (A, B) {
    fn from_json(v: &Value) -> Result<Self, ConvError> {
        match v.as_array().map(Vec::as_slice) {
            Some([a, b]) => Ok((A::from_json(a).map_err(|e| e.in_index(0))?, B::from_json(b).map_err(|e| e.in_index(1))?)),
            _ => Err(ConvError::new("array of 2 elements expected")),
        }
    }
}
