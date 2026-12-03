//! Serialization and deserialization of D-Bus values (D-Bus specification wire format).
//!
//! Writing is always little-endian; reading accepts both byte orders.
//! Alignment positions are relative to the start of the buffer: for a message, the header
//! starts at the beginning of the message and the body starts on an 8-byte boundary, so the body
//! and the body buffer are equivalent.

use super::types::{err, DbusError, Type, Value, MAX_DEPTH};

/// Maximum array size in bytes (2^26).
pub const MAX_ARRAY: usize = 1 << 26;

/// Value writer.
#[derive(Default)]
pub struct Writer {
    pub buf: Vec<u8>,
}

impl Writer {
    pub fn align(&mut self, n: usize) {
        while !self.buf.len().is_multiple_of(n) {
            self.buf.push(0);
        }
    }

    pub fn u32(&mut self, v: u32) {
        self.align(4);
        self.buf.extend_from_slice(&v.to_le_bytes());
    }

    fn string_like(&mut self, s: &str) {
        self.u32(s.len() as u32);
        self.buf.extend_from_slice(s.as_bytes());
        self.buf.push(0);
    }

    fn signature(&mut self, s: &str) {
        self.buf.push(s.len() as u8);
        self.buf.extend_from_slice(s.as_bytes());
        self.buf.push(0);
    }

    /// Writes a value.
    pub fn value(&mut self, v: &Value) -> Result<(), DbusError> {
        match v {
            Value::Byte(x) => self.buf.push(*x),
            Value::Bool(x) => self.u32(u32::from(*x)),
            Value::I16(x) => {
                self.align(2);
                self.buf.extend_from_slice(&x.to_le_bytes());
            }
            Value::U16(x) => {
                self.align(2);
                self.buf.extend_from_slice(&x.to_le_bytes());
            }
            Value::I32(x) => {
                self.align(4);
                self.buf.extend_from_slice(&x.to_le_bytes());
            }
            Value::U32(x) => self.u32(*x),
            Value::I64(x) => {
                self.align(8);
                self.buf.extend_from_slice(&x.to_le_bytes());
            }
            Value::U64(x) => {
                self.align(8);
                self.buf.extend_from_slice(&x.to_le_bytes());
            }
            Value::F64(x) => {
                self.align(8);
                self.buf.extend_from_slice(&x.to_le_bytes());
            }
            Value::Str(s) | Value::ObjectPath(s) => {
                if s.as_bytes().contains(&0) {
                    return err("null byte in a string");
                }
                self.string_like(s);
            }
            Value::Signature(s) => {
                Type::parse_all(s)?;
                self.signature(s);
            }
            Value::Variant(inner) => {
                self.signature(&inner.sig());
                self.value(inner)?;
            }
            Value::Array(elem, items) => {
                self.u32(0);
                let len_pos = self.buf.len() - 4;
                self.align(elem.align());
                let start = self.buf.len();
                for it in items {
                    if it.ty() != *elem {
                        return err("array element of unexpected type");
                    }
                    self.value(it)?;
                }
                let n = self.buf.len() - start;
                if n > MAX_ARRAY {
                    return err("array too large");
                }
                self.buf[len_pos..len_pos + 4].copy_from_slice(&(n as u32).to_le_bytes());
            }
            Value::Struct(fields) => {
                self.align(8);
                for f in fields {
                    self.value(f)?;
                }
            }
            Value::DictEntry(k, val) => {
                self.align(8);
                self.value(k)?;
                self.value(val)?;
            }
        }
        Ok(())
    }
}

/// Value reader.
pub struct Reader<'a> {
    pub buf: &'a [u8],
    pub pos: usize,
    pub little: bool,
}

impl<'a> Reader<'a> {
    pub fn new(buf: &'a [u8], little: bool) -> Self {
        Reader { buf, pos: 0, little }
    }

    pub fn align(&mut self, n: usize) -> Result<(), DbusError> {
        while !self.pos.is_multiple_of(n) {
            if self.pos >= self.buf.len() {
                return err("end of message during alignment");
            }
            if self.buf[self.pos] != 0 {
                return err("non-zero alignment padding");
            }
            self.pos += 1;
        }
        Ok(())
    }

    fn take(&mut self, n: usize) -> Result<&'a [u8], DbusError> {
        let end = self.pos.checked_add(n).filter(|&e| e <= self.buf.len());
        match end {
            Some(e) => {
                let s = &self.buf[self.pos..e];
                self.pos = e;
                Ok(s)
            }
            None => err("truncated message"),
        }
    }

    fn num<const N: usize>(&mut self) -> Result<[u8; N], DbusError> {
        self.align(N)?;
        let mut a = [0u8; N];
        a.copy_from_slice(self.take(N)?);
        if !self.little {
            a.reverse();
        }
        Ok(a)
    }

    pub fn u32(&mut self) -> Result<u32, DbusError> {
        Ok(u32::from_le_bytes(self.num::<4>()?))
    }

    fn string_like(&mut self) -> Result<String, DbusError> {
        let n = self.u32()? as usize;
        let b = self.take(n)?.to_vec();
        if self.take(1)?[0] != 0 {
            return err("string missing trailing nul");
        }
        String::from_utf8(b).or_else(|_| err("string is not UTF-8"))
    }

    fn signature(&mut self) -> Result<String, DbusError> {
        let n = self.take(1)?[0] as usize;
        let b = self.take(n)?.to_vec();
        if self.take(1)?[0] != 0 {
            return err("signature missing trailing nul");
        }
        String::from_utf8(b).or_else(|_| err("signature is not UTF-8"))
    }

    /// Reads a value of the given type.
    pub fn value(&mut self, t: &Type, depth: usize) -> Result<Value, DbusError> {
        if depth > MAX_DEPTH {
            return err("value nested too deeply");
        }
        Ok(match t {
            Type::Byte => Value::Byte(self.take(1)?[0]),
            Type::Bool => match self.u32()? {
                0 => Value::Bool(false),
                1 => Value::Bool(true),
                _ => return err("invalid boolean"),
            },
            Type::I16 => Value::I16(i16::from_le_bytes(self.num::<2>()?)),
            Type::U16 => Value::U16(u16::from_le_bytes(self.num::<2>()?)),
            Type::I32 => Value::I32(i32::from_le_bytes(self.num::<4>()?)),
            Type::U32 => Value::U32(self.u32()?),
            Type::I64 => Value::I64(i64::from_le_bytes(self.num::<8>()?)),
            Type::U64 => Value::U64(u64::from_le_bytes(self.num::<8>()?)),
            Type::F64 => Value::F64(f64::from_le_bytes(self.num::<8>()?)),
            Type::Str => Value::Str(self.string_like()?),
            Type::ObjectPath => Value::ObjectPath(self.string_like()?),
            Type::Signature => Value::Signature(self.signature()?),
            Type::Variant => {
                let sig = self.signature()?;
                let (inner, rest) = Type::parse(sig.as_bytes(), 0)?;
                if !rest.is_empty() {
                    return err("variant: more than one complete type");
                }
                Value::Variant(Box::new(self.value(&inner, depth + 1)?))
            }
            Type::Array(elem) => {
                let n = self.u32()? as usize;
                if n > MAX_ARRAY {
                    return err("array too large");
                }
                self.align(elem.align())?;
                let end = self.pos.checked_add(n).filter(|&e| e <= self.buf.len());
                let Some(end) = end else {
                    return err("array extends past the message");
                };
                let mut items = Vec::new();
                while self.pos < end {
                    items.push(self.value(elem, depth + 1)?);
                }
                if self.pos != end {
                    return err("array length is inconsistent");
                }
                Value::Array((**elem).clone(), items)
            }
            Type::Struct(ts) => {
                self.align(8)?;
                let mut fs = Vec::with_capacity(ts.len());
                for t in ts {
                    fs.push(self.value(t, depth + 1)?);
                }
                Value::Struct(fs)
            }
            Type::Dict(k, v) => {
                self.align(8)?;
                let k = self.value(k, depth + 1)?;
                let v = self.value(v, depth + 1)?;
                Value::DictEntry(Box::new(k), Box::new(v))
            }
        })
    }
}

/// Serializes a list of values (a message body).
pub fn encode_body(values: &[Value]) -> Result<Vec<u8>, DbusError> {
    let mut w = Writer::default();
    for v in values {
        w.value(v)?;
    }
    Ok(w.buf)
}

/// Deserializes a body according to its signature.
pub fn decode_body(sig: &str, body: &[u8], little: bool) -> Result<Vec<Value>, DbusError> {
    let types = Type::parse_all(sig)?;
    let mut r = Reader::new(body, little);
    let mut out = Vec::with_capacity(types.len());
    for t in &types {
        out.push(r.value(t, 0)?);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn roundtrip(v: Value) {
        let b = encode_body(std::slice::from_ref(&v)).unwrap();
        let back = decode_body(&v.sig(), &b, true).unwrap();
        assert_eq!(back, vec![v]);
    }

    #[test]
    fn exemple_de_la_specification_chaines() {
        // "foo", "+", "bar" in sequence starting at a position that is a multiple of 8.
        let b = encode_body(&[Value::Str("foo".into()), Value::Str("+".into()), Value::Str("bar".into())]).unwrap();
        assert_eq!(
            b,
            [3, 0, 0, 0, b'f', b'o', b'o', 0, 1, 0, 0, 0, b'+', 0, 0, 0, 3, 0, 0, 0, b'b', b'a', b'r', 0]
        );
    }

    #[test]
    fn exemple_de_la_specification_tableau_i64_gros_boutiste() {
        let b = [0, 0, 0, 8, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 5];
        let v = decode_body("at", &b, false).unwrap();
        assert_eq!(v, vec![Value::Array(Type::U64, vec![Value::U64(5)])]);
    }

    #[test]
    fn variant_u64_aligne_le_contenu() {
        // Example from the specification: signature, padding up to 8, value.
        let b = encode_body(&[Value::Byte(0), Value::variant(Value::U64(5))]).unwrap();
        assert_eq!(b, [0, 1, b't', 0, 0, 0, 0, 0, 5, 0, 0, 0, 0, 0, 0, 0]);
    }

    #[test]
    fn aller_retour_tous_types() {
        roundtrip(Value::Byte(7));
        roundtrip(Value::Bool(true));
        roundtrip(Value::I16(-3));
        roundtrip(Value::U16(65000));
        roundtrip(Value::I32(-5));
        roundtrip(Value::U32(9));
        roundtrip(Value::I64(-1 << 40));
        roundtrip(Value::U64(1 << 50));
        roundtrip(Value::F64(1.5));
        roundtrip(Value::Str("héllo".into()));
        roundtrip(Value::ObjectPath("/a/b".into()));
        roundtrip(Value::Signature("a{sv}".into()));
        roundtrip(Value::variant(Value::Str("x".into())));
        roundtrip(Value::Array(Type::I32, vec![]));
        roundtrip(Value::Array(Type::Str, vec![Value::Str("a".into()), Value::Str("b".into())]));
        roundtrip(Value::obj_ref(":1.2", "/org/a11y/atspi/accessible/root"));
        roundtrip(Value::Array(
            Type::Dict(Box::new(Type::Str), Box::new(Type::Variant)),
            vec![Value::DictEntry(Box::new(Value::Str("k".into())), Box::new(Value::variant(Value::I32(1))))],
        ));
    }

    #[test]
    fn signatures_invalides_et_troncature() {
        assert!(Type::parse_all("(").is_err());
        assert!(Type::parse_all("()").is_err());
        assert!(Type::parse_all("{vs}").is_err());
        assert!(Type::parse_all("a").is_err());
        assert!(decode_body("s", &[9, 0, 0, 0, b'a'], true).is_err());
        assert!(decode_body("b", &[2, 0, 0, 0], true).is_err());
    }
}
