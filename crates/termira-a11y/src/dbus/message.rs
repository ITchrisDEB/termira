//! D-Bus messages: METHOD_CALL, METHOD_RETURN, ERROR, and SIGNAL (header `yyyyuua(yv)`).

use super::marshal::{decode_body, encode_body, Reader, Writer};
use super::types::{err, signature_of, DbusError, Type, Value};

/// Maximum message size (2^27 bytes).
pub const MAX_MESSAGE: usize = 1 << 27;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    MethodCall = 1,
    MethodReturn = 2,
    Error = 3,
    Signal = 4,
}

pub const FLAG_NO_REPLY_EXPECTED: u8 = 0x1;
pub const FLAG_NO_AUTO_START: u8 = 0x2;

/// A decoded D-Bus message, or one to send.
#[derive(Debug, Clone, PartialEq)]
pub struct Message {
    pub kind: Kind,
    pub flags: u8,
    pub serial: u32,
    pub path: Option<String>,
    pub interface: Option<String>,
    pub member: Option<String>,
    pub error_name: Option<String>,
    pub reply_serial: Option<u32>,
    pub destination: Option<String>,
    pub sender: Option<String>,
    pub body: Vec<Value>,
}

impl Message {
    fn empty(kind: Kind) -> Self {
        Message {
            kind,
            flags: 0,
            serial: 0,
            path: None,
            interface: None,
            member: None,
            error_name: None,
            reply_serial: None,
            destination: None,
            sender: None,
            body: Vec::new(),
        }
    }

    pub fn method_call(dest: Option<&str>, path: &str, iface: Option<&str>, member: &str, body: Vec<Value>) -> Self {
        let mut m = Message::empty(Kind::MethodCall);
        m.destination = dest.map(Into::into);
        m.path = Some(path.into());
        m.interface = iface.map(Into::into);
        m.member = Some(member.into());
        m.body = body;
        m
    }

    pub fn signal(path: &str, iface: &str, member: &str, body: Vec<Value>) -> Self {
        let mut m = Message::empty(Kind::Signal);
        m.path = Some(path.into());
        m.interface = Some(iface.into());
        m.member = Some(member.into());
        m.flags = FLAG_NO_REPLY_EXPECTED;
        m.body = body;
        m
    }

    pub fn method_return(to: &Message, body: Vec<Value>) -> Self {
        let mut m = Message::empty(Kind::MethodReturn);
        m.reply_serial = Some(to.serial);
        m.destination = to.sender.clone();
        m.flags = FLAG_NO_REPLY_EXPECTED;
        m.body = body;
        m
    }

    pub fn error_reply(to: &Message, name: &str, text: &str) -> Self {
        let mut m = Message::empty(Kind::Error);
        m.error_name = Some(name.into());
        m.reply_serial = Some(to.serial);
        m.destination = to.sender.clone();
        m.flags = FLAG_NO_REPLY_EXPECTED;
        m.body = vec![Value::Str(text.into())];
        m
    }

    /// Body signature.
    pub fn body_signature(&self) -> String {
        signature_of(&self.body)
    }

    /// Serializes the complete message (serial already set, non-zero).
    pub fn encode(&self) -> Result<Vec<u8>, DbusError> {
        if self.serial == 0 {
            return err("null serial number");
        }
        let body = encode_body(&self.body)?;
        let mut fields: Vec<Value> = Vec::new();
        let mut field = |code: u8, v: Value| {
            fields.push(Value::Struct(vec![Value::Byte(code), Value::variant(v)]));
        };
        match self.kind {
            Kind::MethodCall => {
                if self.path.is_none() || self.member.is_none() {
                    return err("method call without path or member");
                }
            }
            Kind::Signal => {
                if self.path.is_none() || self.interface.is_none() || self.member.is_none() {
                    return err("signal without path, interface, or member");
                }
            }
            Kind::Error => {
                if self.error_name.is_none() || self.reply_serial.is_none() {
                    return err("error without name or reply serial");
                }
            }
            Kind::MethodReturn => {
                if self.reply_serial.is_none() {
                    return err("return without reply serial");
                }
            }
        }
        if let Some(p) = &self.path {
            if !valid_object_path(p) {
                return err(format!("invalid object path {p:?}"));
            }
            field(1, Value::ObjectPath(p.clone()));
        }
        if let Some(i) = &self.interface {
            if !valid_interface(i) {
                return err(format!("invalid interface name {i:?}"));
            }
            field(2, Value::Str(i.clone()));
        }
        if let Some(m) = &self.member {
            if !valid_member(m) {
                return err(format!("invalid member name {m:?}"));
            }
            field(3, Value::Str(m.clone()));
        }
        if let Some(e) = &self.error_name {
            field(4, Value::Str(e.clone()));
        }
        if let Some(r) = self.reply_serial {
            field(5, Value::U32(r));
        }
        if let Some(d) = &self.destination {
            field(6, Value::Str(d.clone()));
        }
        if let Some(s) = &self.sender {
            field(7, Value::Str(s.clone()));
        }
        let sig = self.body_signature();
        if !sig.is_empty() {
            field(8, Value::Signature(sig));
        }
        let fields_ty = Type::Struct(vec![Type::Byte, Type::Variant]);
        let mut w = Writer::default();
        w.buf.extend_from_slice(&[b'l', self.kind as u8, self.flags, 1]);
        w.u32(body.len() as u32);
        w.u32(self.serial);
        w.value(&Value::Array(fields_ty, fields))?;
        w.align(8);
        w.buf.extend_from_slice(&body);
        if w.buf.len() > MAX_MESSAGE {
            return err("message too large");
        }
        Ok(w.buf)
    }

    /// Total length of a message from its first 16 bytes.
    pub fn total_len(head: &[u8; 16]) -> Result<usize, DbusError> {
        let little = match head[0] {
            b'l' => true,
            b'B' => false,
            _ => return err("invalid endianness byte"),
        };
        if head[3] != 1 {
            return err("unsupported protocol version");
        }
        let rd = |o: usize| {
            let a = [head[o], head[o + 1], head[o + 2], head[o + 3]];
            if little {
                u32::from_le_bytes(a)
            } else {
                u32::from_be_bytes(a)
            }
        } as usize;
        let body = rd(4);
        let fields = rd(12);
        let hdr = (16 + fields).div_ceil(8) * 8;
        let total = hdr + body;
        if total > MAX_MESSAGE {
            return err("message too large");
        }
        Ok(total)
    }

    /// Decodes a complete message.
    pub fn decode(buf: &[u8]) -> Result<Message, DbusError> {
        if buf.len() < 16 {
            return err("message too short");
        }
        let little = buf[0] == b'l';
        let mut head = [0u8; 16];
        head.copy_from_slice(&buf[..16]);
        let total = Message::total_len(&head)?;
        if buf.len() != total {
            return err("inconsistent message length");
        }
        let kind = match buf[1] {
            1 => Kind::MethodCall,
            2 => Kind::MethodReturn,
            3 => Kind::Error,
            4 => Kind::Signal,
            _ => return err("unknown message type"),
        };
        let mut r = Reader::new(buf, little);
        r.pos = 4;
        let body_len = r.u32()? as usize;
        let serial = r.u32()?;
        if serial == 0 {
            return err("null serial number");
        }
        let fields_ty = Type::Array(Box::new(Type::Struct(vec![Type::Byte, Type::Variant])));
        let Value::Array(_, fields) = r.value(&fields_ty, 0)? else {
            return err("unreadable header fields");
        };
        r.align(8)?;
        let mut m = Message::empty(kind);
        m.flags = buf[2];
        m.serial = serial;
        let mut sig = String::new();
        for f in fields {
            let Value::Struct(parts) = f else { continue };
            let (Some(Value::Byte(code)), Some(Value::Variant(v))) = (parts.first(), parts.get(1)) else {
                continue;
            };
            let s = v.as_str().map(str::to_owned);
            match (*code, &**v) {
                (1, Value::ObjectPath(_)) => m.path = s,
                (2, Value::Str(_)) => m.interface = s,
                (3, Value::Str(_)) => m.member = s,
                (4, Value::Str(_)) => m.error_name = s,
                (5, Value::U32(n)) => m.reply_serial = Some(*n),
                (6, Value::Str(_)) => m.destination = s,
                (7, Value::Str(_)) => m.sender = s,
                (8, Value::Signature(g)) => sig = g.clone(),
                _ => {} // unknown field or unexpected type: ignored
            }
        }
        let body = &buf[r.pos..];
        if body.len() != body_len {
            return err("inconsistent body length");
        }
        m.body = decode_body(&sig, body, little)?;
        Ok(m)
    }
}

fn is_elem_char(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_'
}

/// Object path valid according to the specification.
pub fn valid_object_path(p: &str) -> bool {
    if p == "/" {
        return true;
    }
    p.starts_with('/') && !p.ends_with('/') && p[1..].split('/').all(|e| !e.is_empty() && e.bytes().all(is_elem_char))
}

/// Valid member name (method, signal).
pub fn valid_member(m: &str) -> bool {
    !m.is_empty() && m.len() <= 255 && !m.as_bytes()[0].is_ascii_digit() && m.bytes().all(is_elem_char)
}

/// Valid interface name (at least two elements separated by dots).
pub fn valid_interface(n: &str) -> bool {
    n.len() <= 255
        && n.split('.').count() >= 2
        && n.split('.').all(|e| !e.is_empty() && !e.as_bytes()[0].is_ascii_digit() && e.bytes().all(is_elem_char))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aller_retour_message() {
        let mut m = Message::method_call(
            Some("org.a11y.atspi.Registry"),
            "/org/a11y/atspi/accessible/root",
            Some("org.a11y.atspi.Socket"),
            "Embed",
            vec![Value::obj_ref(":1.9", "/x")],
        );
        m.serial = 7;
        let b = m.encode().unwrap();
        assert_eq!(Message::decode(&b).unwrap(), m);
    }

    #[test]
    fn signal_et_erreur() {
        let mut s = Message::signal("/a", "org.x.Y", "Z", vec![Value::Str("s".into()), Value::I32(-1)]);
        s.serial = 3;
        assert_eq!(Message::decode(&s.encode().unwrap()).unwrap(), s);
        let mut e = Message::error_reply(&s, "org.x.Err", "failed");
        e.serial = 4;
        assert_eq!(Message::decode(&e.encode().unwrap()).unwrap(), e);
    }

    #[test]
    fn noms_valides() {
        assert!(valid_object_path("/") && valid_object_path("/a/b_1"));
        assert!(!valid_object_path("/a/") && !valid_object_path("a") && !valid_object_path("/a//b"));
        assert!(valid_interface("org.a11y.atspi.Text") && !valid_interface("Text"));
        assert!(valid_member("GetText") && !valid_member("1a") && !valid_member("a-b"));
    }

    #[test]
    fn rejette_serial_nul() {
        let m = Message::signal("/a", "org.x.Y", "Z", vec![]);
        assert!(m.encode().is_err());
    }
}
