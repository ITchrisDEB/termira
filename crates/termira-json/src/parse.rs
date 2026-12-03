//! JSON parser (RFC 8259), strict: no comments, no trailing commas, no BOM, no NaN.

use crate::error::{Error, ErrorKind};
use crate::number::Number;
use crate::value::{Map, Value};

/// Default maximum nesting depth (same value as `serde_json`).
pub const DEFAULT_MAX_DEPTH: usize = 128;

#[derive(Debug, Clone, Copy)]
pub struct Options {
    /// Maximum depth of nested arrays/objects.
    pub max_depth: usize,
    /// Maximum input size in bytes.
    pub max_input: usize,
}

impl Default for Options {
    fn default() -> Self {
        Options { max_depth: DEFAULT_MAX_DEPTH, max_input: usize::MAX }
    }
}

pub fn parse(src: &str) -> Result<Value, Error> {
    parse_with(src, Options::default())
}

pub fn parse_with(src: &str, opts: Options) -> Result<Value, Error> {
    if src.len() > opts.max_input {
        return Err(Error::at(ErrorKind::InputTooLarge, src.as_bytes(), opts.max_input));
    }
    // Guard: an excessive depth would exhaust the stack (recursion).
    let opts = Options { max_depth: opts.max_depth.min(10_000), ..opts };
    let mut p = Parser { s: src.as_bytes(), src, pos: 0, opts };
    p.ws();
    let v = p.value(0)?;
    p.ws();
    if p.pos < p.s.len() {
        return Err(p.err(ErrorKind::TrailingCharacters));
    }
    Ok(v)
}

/// Like [`parse`], but from bytes (validated as UTF-8 first).
pub fn parse_bytes(src: &[u8]) -> Result<Value, Error> {
    match std::str::from_utf8(src) {
        Ok(s) => parse(s),
        Err(e) => Err(Error::at(ErrorKind::InvalidUtf8, src, e.valid_up_to())),
    }
}

struct Parser<'a> {
    s: &'a [u8],
    src: &'a str,
    pos: usize,
    opts: Options,
}

impl<'a> Parser<'a> {
    fn err(&self, kind: ErrorKind) -> Error {
        Error::at(kind, self.s, self.pos)
    }
    fn err_at(&self, kind: ErrorKind, pos: usize) -> Error {
        Error::at(kind, self.s, pos)
    }

    fn peek(&self) -> Option<u8> {
        self.s.get(self.pos).copied()
    }

    fn ws(&mut self) {
        while let Some(b' ' | b'\t' | b'\n' | b'\r') = self.peek() {
            self.pos += 1;
        }
    }

    fn value(&mut self, depth: usize) -> Result<Value, Error> {
        match self.peek() {
            None => Err(self.err(ErrorKind::UnexpectedEof)),
            Some(b'n') => self.literal("null", Value::Null),
            Some(b't') => self.literal("true", Value::Bool(true)),
            Some(b'f') => self.literal("false", Value::Bool(false)),
            Some(b'"') => Ok(Value::String(self.string()?)),
            Some(b'[') => self.array(depth + 1),
            Some(b'{') => self.object(depth + 1),
            Some(b'-' | b'0'..=b'9') => self.number(),
            Some(_) => Err(self.err(ErrorKind::UnexpectedChar)),
        }
    }

    fn literal(&mut self, word: &str, v: Value) -> Result<Value, Error> {
        if self.s[self.pos..].starts_with(word.as_bytes()) {
            self.pos += word.len();
            // "nullx": the word must be followed by a delimiter.
            if matches!(self.peek(), Some(b) if b.is_ascii_alphanumeric()) {
                return Err(self.err(ErrorKind::InvalidLiteral));
            }
            Ok(v)
        } else {
            // Position of the first mismatch, for a precise message.
            let common = self.s[self.pos..].iter().zip(word.bytes()).take_while(|(a, b)| *a == b).count();
            self.pos += common;
            if self.pos >= self.s.len() {
                Err(self.err(ErrorKind::UnexpectedEof))
            } else {
                Err(self.err(ErrorKind::InvalidLiteral))
            }
        }
    }

    fn enter(&self, depth: usize) -> Result<(), Error> {
        if depth > self.opts.max_depth {
            Err(self.err(ErrorKind::DepthLimit))
        } else {
            Ok(())
        }
    }

    fn array(&mut self, depth: usize) -> Result<Value, Error> {
        self.enter(depth)?;
        self.pos += 1;
        let mut items = Vec::new();
        self.ws();
        if self.peek() == Some(b']') {
            self.pos += 1;
            return Ok(Value::Array(items));
        }
        loop {
            self.ws();
            items.push(self.value(depth)?);
            self.ws();
            match self.peek() {
                Some(b',') => {
                    self.pos += 1;
                    self.ws();
                    if self.peek() == Some(b']') {
                        return Err(self.err(ErrorKind::TrailingComma));
                    }
                }
                Some(b']') => {
                    self.pos += 1;
                    return Ok(Value::Array(items));
                }
                None => return Err(self.err(ErrorKind::UnexpectedEof)),
                Some(_) => return Err(self.err(ErrorKind::ExpectedCommaOrEnd)),
            }
        }
    }

    fn object(&mut self, depth: usize) -> Result<Value, Error> {
        self.enter(depth)?;
        self.pos += 1;
        let mut map = Map::new();
        self.ws();
        if self.peek() == Some(b'}') {
            self.pos += 1;
            return Ok(Value::Object(map));
        }
        loop {
            self.ws();
            match self.peek() {
                Some(b'"') => {}
                None => return Err(self.err(ErrorKind::UnexpectedEof)),
                Some(b'}') if !map.is_empty() => return Err(self.err(ErrorKind::TrailingComma)),
                Some(_) => return Err(self.err(ErrorKind::ExpectedKey)),
            }
            let key = self.string()?;
            self.ws();
            match self.peek() {
                Some(b':') => self.pos += 1,
                None => return Err(self.err(ErrorKind::UnexpectedEof)),
                Some(_) => return Err(self.err(ErrorKind::ExpectedColon)),
            }
            self.ws();
            let v = self.value(depth)?;
            // Duplicate key: the last one wins (like serde_json).
            map.insert(key, v);
            self.ws();
            match self.peek() {
                Some(b',') => self.pos += 1,
                Some(b'}') => {
                    self.pos += 1;
                    return Ok(Value::Object(map));
                }
                None => return Err(self.err(ErrorKind::UnexpectedEof)),
                Some(_) => return Err(self.err(ErrorKind::ExpectedCommaOrEnd)),
            }
        }
    }

    fn hex4(&mut self) -> Result<u32, Error> {
        let start = self.pos;
        let mut n = 0u32;
        for i in 0..4 {
            match self.s.get(start + i).and_then(|b| (*b as char).to_digit(16)) {
                Some(d) => n = n * 16 + d,
                None if start + i >= self.s.len() => {
                    self.pos = self.s.len();
                    return Err(self.err(ErrorKind::UnexpectedEof));
                }
                None => {
                    self.pos = start + i;
                    return Err(self.err(ErrorKind::InvalidUnicodeEscape));
                }
            }
        }
        self.pos = start + 4;
        Ok(n)
    }

    fn string(&mut self) -> Result<String, Error> {
        self.pos += 1; // opening quote
        let mut out = String::new();
        loop {
            // Segment with no escape and no control character: copied as a block (UTF-8 already valid).
            let start = self.pos;
            while let Some(&b) = self.s.get(self.pos) {
                if b == b'"' || b == b'\\' || b < 0x20 {
                    break;
                }
                self.pos += 1;
            }
            out.push_str(&self.src[start..self.pos]);
            match self.peek() {
                None => return Err(self.err(ErrorKind::UnexpectedEof)),
                Some(b'"') => {
                    self.pos += 1;
                    return Ok(out);
                }
                Some(b'\\') => {
                    let esc_start = self.pos;
                    self.pos += 1;
                    let Some(c) = self.peek() else { return Err(self.err(ErrorKind::UnexpectedEof)) };
                    self.pos += 1;
                    match c {
                        b'"' => out.push('"'),
                        b'\\' => out.push('\\'),
                        b'/' => out.push('/'),
                        b'b' => out.push('\u{8}'),
                        b'f' => out.push('\u{c}'),
                        b'n' => out.push('\n'),
                        b'r' => out.push('\r'),
                        b't' => out.push('\t'),
                        b'u' => out.push(self.unicode_escape(esc_start)?),
                        _ => return Err(self.err_at(ErrorKind::InvalidEscape, esc_start)),
                    }
                }
                Some(_) => return Err(self.err(ErrorKind::ControlCharacter)),
            }
        }
    }

    fn unicode_escape(&mut self, esc_start: usize) -> Result<char, Error> {
        let hi = self.hex4()?;
        match hi {
            0xD800..=0xDBFF => {
                if self.s[self.pos..].starts_with(b"\\u") {
                    self.pos += 2;
                    let lo = self.hex4()?;
                    if (0xDC00..=0xDFFF).contains(&lo) {
                        let cp = 0x10000 + ((hi - 0xD800) << 10) + (lo - 0xDC00);
                        return char::from_u32(cp).ok_or_else(|| self.err_at(ErrorKind::LoneSurrogate, esc_start));
                    }
                }
                Err(self.err_at(ErrorKind::LoneSurrogate, esc_start))
            }
            0xDC00..=0xDFFF => Err(self.err_at(ErrorKind::LoneSurrogate, esc_start)),
            _ => char::from_u32(hi).ok_or_else(|| self.err_at(ErrorKind::InvalidUnicodeEscape, esc_start)),
        }
    }

    fn digits(&mut self) -> usize {
        let start = self.pos;
        while let Some(b'0'..=b'9') = self.peek() {
            self.pos += 1;
        }
        self.pos - start
    }

    fn number(&mut self) -> Result<Value, Error> {
        let start = self.pos;
        let neg = self.peek() == Some(b'-');
        if neg {
            self.pos += 1;
        }
        match self.peek() {
            Some(b'0') => {
                self.pos += 1;
                if let Some(b'0'..=b'9') = self.peek() {
                    return Err(self.err(ErrorKind::InvalidNumber));
                }
            }
            Some(b'1'..=b'9') => {
                self.digits();
            }
            None => return Err(self.err(ErrorKind::UnexpectedEof)),
            Some(_) => return Err(self.err(ErrorKind::InvalidNumber)),
        }
        let mut is_float = false;
        if self.peek() == Some(b'.') {
            is_float = true;
            self.pos += 1;
            if self.digits() == 0 {
                return Err(if self.pos >= self.s.len() { self.err(ErrorKind::UnexpectedEof) } else { self.err(ErrorKind::InvalidNumber) });
            }
        }
        if let Some(b'e' | b'E') = self.peek() {
            is_float = true;
            self.pos += 1;
            if let Some(b'+' | b'-') = self.peek() {
                self.pos += 1;
            }
            if self.digits() == 0 {
                return Err(if self.pos >= self.s.len() { self.err(ErrorKind::UnexpectedEof) } else { self.err(ErrorKind::InvalidNumber) });
            }
        }
        let text = &self.src[start..self.pos];
        if !is_float {
            if neg {
                if text == "-0" {
                    return Ok(Value::Number(Number::Float(-0.0)));
                }
                if let Ok(i) = text.parse::<i64>() {
                    return Ok(Value::Number(Number::NegInt(i)));
                }
            } else if let Ok(u) = text.parse::<u64>() {
                return Ok(Value::Number(Number::PosInt(u)));
            }
        }
        match text.parse::<f64>() {
            Ok(f) if f.is_finite() => Ok(Value::Number(Number::Float(f))),
            _ => Err(self.err_at(ErrorKind::NumberOutOfRange, start)),
        }
    }
}
