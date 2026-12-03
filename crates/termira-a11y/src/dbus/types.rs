//! D-Bus types: signatures (`Type`) and values (`Value`).
//!
//! Supported basic types: y, b, n, q, i, u, x, t, d, s, o, g; containers: a, (), {}, v.
//! The `h` type (file descriptor) is not supported.

use std::fmt;

/// Maximum nesting depth accepted (the D-Bus specification limits the total to 64).
pub const MAX_DEPTH: usize = 64;

/// Signature, serialization, or deserialization error.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DbusError(pub String);

impl fmt::Display for DbusError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "D-Bus: {}", self.0)
    }
}
impl std::error::Error for DbusError {}

pub(crate) fn err<T>(msg: impl Into<String>) -> Result<T, DbusError> {
    Err(DbusError(msg.into()))
}

/// One complete D-Bus type.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Type {
    Byte,
    Bool,
    I16,
    U16,
    I32,
    U32,
    I64,
    U64,
    F64,
    Str,
    ObjectPath,
    Signature,
    Variant,
    Array(Box<Type>),
    Struct(Vec<Type>),
    Dict(Box<Type>, Box<Type>),
}

impl Type {
    /// Alignment in bytes of this type on the wire.
    pub fn align(&self) -> usize {
        match self {
            Type::Byte | Type::Signature | Type::Variant => 1,
            Type::I16 | Type::U16 => 2,
            Type::Bool | Type::I32 | Type::U32 | Type::Str | Type::ObjectPath | Type::Array(_) => 4,
            Type::I64 | Type::U64 | Type::F64 | Type::Struct(_) | Type::Dict(..) => 8,
        }
    }

    /// Writes this type's signature.
    pub fn write_sig(&self, out: &mut String) {
        match self {
            Type::Byte => out.push('y'),
            Type::Bool => out.push('b'),
            Type::I16 => out.push('n'),
            Type::U16 => out.push('q'),
            Type::I32 => out.push('i'),
            Type::U32 => out.push('u'),
            Type::I64 => out.push('x'),
            Type::U64 => out.push('t'),
            Type::F64 => out.push('d'),
            Type::Str => out.push('s'),
            Type::ObjectPath => out.push('o'),
            Type::Signature => out.push('g'),
            Type::Variant => out.push('v'),
            Type::Array(t) => {
                out.push('a');
                t.write_sig(out);
            }
            Type::Struct(ts) => {
                out.push('(');
                for t in ts {
                    t.write_sig(out);
                }
                out.push(')');
            }
            Type::Dict(k, v) => {
                out.push('{');
                k.write_sig(out);
                v.write_sig(out);
                out.push('}');
            }
        }
    }

    /// Signature of this type.
    pub fn sig(&self) -> String {
        let mut s = String::new();
        self.write_sig(&mut s);
        s
    }

    /// Parses one complete type at the start of `s`; returns the type and the remainder.
    pub fn parse(s: &[u8], depth: usize) -> Result<(Type, &[u8]), DbusError> {
        if depth > MAX_DEPTH {
            return err("signature nested too deeply");
        }
        let Some((&c, rest)) = s.split_first() else {
            return err("incomplete signature");
        };
        let simple = |t| Ok((t, rest));
        match c {
            b'y' => simple(Type::Byte),
            b'b' => simple(Type::Bool),
            b'n' => simple(Type::I16),
            b'q' => simple(Type::U16),
            b'i' => simple(Type::I32),
            b'u' => simple(Type::U32),
            b'x' => simple(Type::I64),
            b't' => simple(Type::U64),
            b'd' => simple(Type::F64),
            b's' => simple(Type::Str),
            b'o' => simple(Type::ObjectPath),
            b'g' => simple(Type::Signature),
            b'v' => simple(Type::Variant),
            b'a' => {
                let (t, rest) = Type::parse(rest, depth + 1)?;
                Ok((Type::Array(Box::new(t)), rest))
            }
            b'(' => {
                let mut rest = rest;
                let mut ts = Vec::new();
                loop {
                    match rest.first() {
                        Some(b')') => break,
                        Some(_) => {
                            let (t, r) = Type::parse(rest, depth + 1)?;
                            ts.push(t);
                            rest = r;
                        }
                        None => return err("unclosed structure"),
                    }
                }
                if ts.is_empty() {
                    return err("empty structure is forbidden");
                }
                Ok((Type::Struct(ts), &rest[1..]))
            }
            b'{' => {
                let (k, rest) = Type::parse(rest, depth + 1)?;
                if matches!(k, Type::Variant | Type::Array(_) | Type::Struct(_) | Type::Dict(..)) {
                    return err("dictionary entry key is not a basic type");
                }
                let (v, rest) = Type::parse(rest, depth + 1)?;
                match rest.first() {
                    Some(b'}') => Ok((Type::Dict(Box::new(k), Box::new(v)), &rest[1..])),
                    _ => err("unclosed dictionary entry"),
                }
            }
            other => err(format!("unknown type code {:?}", other as char)),
        }
    }

    /// Parses a complete signature (zero, one, or several types).
    pub fn parse_all(sig: &str) -> Result<Vec<Type>, DbusError> {
        if sig.len() > 255 {
            return err("signature longer than 255 bytes");
        }
        let mut rest = sig.as_bytes();
        let mut out = Vec::new();
        while !rest.is_empty() {
            let (t, r) = Type::parse(rest, 0)?;
            out.push(t);
            rest = r;
        }
        Ok(out)
    }
}

/// A D-Bus value.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Byte(u8),
    Bool(bool),
    I16(i16),
    U16(u16),
    I32(i32),
    U32(u32),
    I64(i64),
    U64(u64),
    F64(f64),
    Str(String),
    ObjectPath(String),
    Signature(String),
    Variant(Box<Value>),
    /// Array: element type (required for an empty array) and elements.
    Array(Type, Vec<Value>),
    Struct(Vec<Value>),
    DictEntry(Box<Value>, Box<Value>),
}

impl Value {
    /// Type of this value.
    pub fn ty(&self) -> Type {
        match self {
            Value::Byte(_) => Type::Byte,
            Value::Bool(_) => Type::Bool,
            Value::I16(_) => Type::I16,
            Value::U16(_) => Type::U16,
            Value::I32(_) => Type::I32,
            Value::U32(_) => Type::U32,
            Value::I64(_) => Type::I64,
            Value::U64(_) => Type::U64,
            Value::F64(_) => Type::F64,
            Value::Str(_) => Type::Str,
            Value::ObjectPath(_) => Type::ObjectPath,
            Value::Signature(_) => Type::Signature,
            Value::Variant(_) => Type::Variant,
            Value::Array(t, _) => Type::Array(Box::new(t.clone())),
            Value::Struct(vs) => Type::Struct(vs.iter().map(Value::ty).collect()),
            Value::DictEntry(k, v) => Type::Dict(Box::new(k.ty()), Box::new(v.ty())),
        }
    }

    /// Signature of this value.
    pub fn sig(&self) -> String {
        self.ty().sig()
    }

    /// String (types `s`, `o`, `g`).
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Value::Str(s) | Value::ObjectPath(s) | Value::Signature(s) => Some(s),
            _ => None,
        }
    }
    pub fn as_i32(&self) -> Option<i32> {
        if let Value::I32(v) = self {
            Some(*v)
        } else {
            None
        }
    }
    pub fn as_u32(&self) -> Option<u32> {
        if let Value::U32(v) = self {
            Some(*v)
        } else {
            None
        }
    }
    pub fn as_bool(&self) -> Option<bool> {
        if let Value::Bool(v) = self {
            Some(*v)
        } else {
            None
        }
    }

    /// Builds a variant.
    pub fn variant(v: Value) -> Value {
        Value::Variant(Box::new(v))
    }

    /// AT-SPI object reference `(so)`.
    pub fn obj_ref(name: &str, path: &str) -> Value {
        Value::Struct(vec![Value::Str(name.into()), Value::ObjectPath(path.into())])
    }

    /// Array of strings `as`.
    pub fn str_array(items: &[&str]) -> Value {
        Value::Array(Type::Str, items.iter().map(|s| Value::Str((*s).into())).collect())
    }

    /// Empty dictionary `a{sv}`.
    pub fn empty_props() -> Value {
        Value::Array(Type::Dict(Box::new(Type::Str), Box::new(Type::Variant)), Vec::new())
    }
}

/// Concatenated signature of a list of values.
pub fn signature_of(values: &[Value]) -> String {
    values.iter().map(Value::sig).collect()
}
