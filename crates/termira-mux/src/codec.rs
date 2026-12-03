//! Binary coding: frames `[type: u8][length: u32 LE][req: u32 LE][body]` and an integer
//! reader/writer. Every decode returns an error instead of panicking, whatever the input.

use std::fmt;
use std::io::{self, Read, Write};

/// Maximum frame size after authentication (snapshots included).
pub const MAX_FRAME: usize = 64 << 20;
/// Maximum frame size before authentication (abuse limit).
pub const MAX_PREAUTH_FRAME: usize = 4096;
/// Maximum number of elements in a decoded list (bounds the allocation).
pub const MAX_ITEMS: usize = 65_536;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProtoError {
    Truncated,
    TooLarge,
    BadUtf8,
    UnknownType(u8),
    BadValue(&'static str),
}

impl fmt::Display for ProtoError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ProtoError::Truncated => write!(f, "truncated message"),
            ProtoError::TooLarge => write!(f, "message or field too large"),
            ProtoError::BadUtf8 => write!(f, "invalid UTF-8 text"),
            ProtoError::UnknownType(t) => write!(f, "unknown message type: {t}"),
            ProtoError::BadValue(w) => write!(f, "invalid value: {w}"),
        }
    }
}

impl std::error::Error for ProtoError {}

impl From<ProtoError> for io::Error {
    fn from(e: ProtoError) -> io::Error {
        io::Error::new(io::ErrorKind::InvalidData, e)
    }
}

/// A frame read from the wire.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frame {
    pub ty: u8,
    /// Request id (0 = no reply expected, or a server event).
    pub req: u32,
    pub body: Vec<u8>,
}

/// Encodes a complete frame, ready to write.
pub fn encode_frame(ty: u8, req: u32, body: &[u8]) -> Vec<u8> {
    let mut v = Vec::with_capacity(9 + body.len());
    v.push(ty);
    v.extend_from_slice(&((body.len() + 4) as u32).to_le_bytes());
    v.extend_from_slice(&req.to_le_bytes());
    v.extend_from_slice(body);
    v
}

pub fn write_frame(w: &mut impl Write, ty: u8, req: u32, body: &[u8]) -> io::Result<()> {
    w.write_all(&encode_frame(ty, req, body))
}

/// Reads a frame; `max` bounds the announced length before any allocation.
pub fn read_frame(r: &mut impl Read, max: usize) -> io::Result<Frame> {
    let mut h = [0u8; 5];
    r.read_exact(&mut h)?;
    let len = u32::from_le_bytes([h[1], h[2], h[3], h[4]]) as usize;
    if len < 4 {
        return Err(ProtoError::Truncated.into());
    }
    if len > max {
        return Err(ProtoError::TooLarge.into());
    }
    let mut p = vec![0u8; len];
    r.read_exact(&mut p)?;
    let req = u32::from_le_bytes([p[0], p[1], p[2], p[3]]);
    p.drain(..4);
    Ok(Frame { ty: h[0], req, body: p })
}

/// Writer of integers and length-prefixed fields.
#[derive(Default)]
pub struct Enc(pub Vec<u8>);

impl Enc {
    pub fn new() -> Enc {
        Enc(Vec::new())
    }
    pub fn u8(&mut self, v: u8) -> &mut Self {
        self.0.push(v);
        self
    }
    pub fn bool(&mut self, v: bool) -> &mut Self {
        self.u8(v as u8)
    }
    pub fn u16(&mut self, v: u16) -> &mut Self {
        self.0.extend_from_slice(&v.to_le_bytes());
        self
    }
    pub fn u32(&mut self, v: u32) -> &mut Self {
        self.0.extend_from_slice(&v.to_le_bytes());
        self
    }
    pub fn i32(&mut self, v: i32) -> &mut Self {
        self.0.extend_from_slice(&v.to_le_bytes());
        self
    }
    pub fn u64(&mut self, v: u64) -> &mut Self {
        self.0.extend_from_slice(&v.to_le_bytes());
        self
    }
    pub fn bytes(&mut self, b: &[u8]) -> &mut Self {
        self.u32(b.len() as u32);
        self.0.extend_from_slice(b);
        self
    }
    pub fn str(&mut self, s: &str) -> &mut Self {
        self.bytes(s.as_bytes())
    }
    pub fn opt_str(&mut self, s: &Option<String>) -> &mut Self {
        match s {
            Some(s) => self.u8(1).str(s),
            None => self.u8(0),
        }
    }
    pub fn opt_i32(&mut self, v: Option<i32>) -> &mut Self {
        match v {
            Some(v) => self.u8(1).i32(v),
            None => self.u8(0),
        }
    }
}

/// Bounded reader: every read checks what remains.
pub struct Dec<'a> {
    buf: &'a [u8],
    pos: usize,
}

impl<'a> Dec<'a> {
    pub fn new(buf: &'a [u8]) -> Dec<'a> {
        Dec { buf, pos: 0 }
    }
    fn take(&mut self, n: usize) -> Result<&'a [u8], ProtoError> {
        if self.buf.len() - self.pos < n {
            return Err(ProtoError::Truncated);
        }
        let s = &self.buf[self.pos..self.pos + n];
        self.pos += n;
        Ok(s)
    }
    pub fn u8(&mut self) -> Result<u8, ProtoError> {
        Ok(self.take(1)?[0])
    }
    pub fn bool(&mut self) -> Result<bool, ProtoError> {
        match self.u8()? {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err(ProtoError::BadValue("boolean")),
        }
    }
    pub fn u16(&mut self) -> Result<u16, ProtoError> {
        let b = self.take(2)?;
        Ok(u16::from_le_bytes([b[0], b[1]]))
    }
    pub fn u32(&mut self) -> Result<u32, ProtoError> {
        let b = self.take(4)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }
    pub fn i32(&mut self) -> Result<i32, ProtoError> {
        Ok(self.u32()? as i32)
    }
    pub fn u64(&mut self) -> Result<u64, ProtoError> {
        let b = self.take(8)?;
        let mut a = [0u8; 8];
        a.copy_from_slice(b);
        Ok(u64::from_le_bytes(a))
    }
    pub fn bytes(&mut self) -> Result<&'a [u8], ProtoError> {
        let n = self.u32()? as usize;
        self.take(n)
    }
    pub fn str(&mut self) -> Result<String, ProtoError> {
        String::from_utf8(self.bytes()?.to_vec()).map_err(|_| ProtoError::BadUtf8)
    }
    pub fn opt_str(&mut self) -> Result<Option<String>, ProtoError> {
        if self.bool()? { Ok(Some(self.str()?)) } else { Ok(None) }
    }
    pub fn opt_i32(&mut self) -> Result<Option<i32>, ProtoError> {
        if self.bool()? { Ok(Some(self.i32()?)) } else { Ok(None) }
    }
    /// Length of a list, bounded by [`MAX_ITEMS`] and by the bytes remaining.
    pub fn count(&mut self) -> Result<usize, ProtoError> {
        let n = self.u32()? as usize;
        if n > MAX_ITEMS || n > self.buf.len() - self.pos {
            return Err(ProtoError::TooLarge);
        }
        Ok(n)
    }
    pub fn finish(&self) -> Result<(), ProtoError> {
        if self.pos == self.buf.len() { Ok(()) } else { Err(ProtoError::BadValue("trailing bytes")) }
    }
}
