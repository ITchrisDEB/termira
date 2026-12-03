//! TOML 1.0 parser: produces the value tree and the list of
//! statements with their positions (used by the editor).

use crate::error::Error;
use crate::numbers::{is_token_byte, looks_like_datetime, parse_scalar};
use crate::strings::parse_string;
use crate::tables::{current_mut, declare_header, insert_dotted, Key, SemErr};
use crate::value::{Origin, Table, Value};

const MAX_DEPTH: usize = 128;

/// Kind of a statement.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum StmtKind {
    /// `[a.b]`
    Header,
    /// `[[a.b]]`
    ArrayHeader,
    /// `key = value`
    KeyVal,
}

/// Document statement with its positions (in bytes).
#[derive(Debug, Clone)]
pub(crate) struct Stmt {
    pub kind: StmtKind,
    /// Path belonging to the statement (header, or dotted key).
    pub path: Vec<String>,
    /// Absolute path (current header + key).
    pub full: Vec<String>,
    /// Start of the line.
    pub start: usize,
    /// Start of the key or of `[`.
    pub key_start: usize,
    /// Span of the value text (key-value only).
    pub val_start: usize,
    pub val_end: usize,
    /// After the end of the line.
    pub end: usize,
}

pub(crate) struct Parsed {
    pub root: Value,
    pub stmts: Vec<Stmt>,
}

pub(crate) fn parse(src: &str) -> Result<Parsed, Error> {
    let mut p = Parser {
        src,
        b: src.as_bytes(),
        pos: if src.starts_with('\u{feff}') { 3 } else { 0 },
        root: Table::new(),
        cur: Vec::new(),
        stmts: Vec::new(),
        depth: 0,
    };
    p.document()?;
    Ok(Parsed { root: Value::Table(p.root), stmts: p.stmts })
}

struct Parser<'a> {
    src: &'a str,
    b: &'a [u8],
    pos: usize,
    root: Table,
    cur: Vec<String>,
    stmts: Vec<Stmt>,
    depth: usize,
}

type R<T> = Result<T, Error>;

impl Parser<'_> {
    fn err(&self, off: usize, msg: impl Into<String>) -> Error {
        Error::new(self.src, off, msg)
    }

    fn sem(&self, e: SemErr) -> Error {
        self.err(e.0, e.1)
    }

    fn peek(&self) -> Option<u8> {
        self.b.get(self.pos).copied()
    }

    fn skip_ws(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\t')) {
            self.pos += 1;
        }
    }

    fn skip_comment(&mut self) -> R<()> {
        if self.peek() != Some(b'#') {
            return Ok(());
        }
        while let Some(c) = self.peek() {
            if c == b'\n' || (c == b'\r' && self.b.get(self.pos + 1) == Some(&b'\n')) {
                break;
            }
            if (c < 0x20 && c != b'\t') || c == 0x7f {
                return Err(self.err(self.pos, "control character not allowed in a comment")
                    .with_expected("printable text"));
            }
            self.pos += 1;
        }
        Ok(())
    }

    /// Consumes `\n` or `\r\n` if there is one.
    fn newline(&mut self) -> R<bool> {
        match self.peek() {
            Some(b'\n') => {
                self.pos += 1;
                Ok(true)
            }
            Some(b'\r') if self.b.get(self.pos + 1) == Some(&b'\n') => {
                self.pos += 2;
                Ok(true)
            }
            Some(b'\r') => Err(self.err(self.pos, "bare carriage return").with_expected("newline `\\n` or `\\r\\n`")),
            _ => Ok(false),
        }
    }

    fn end_of_line(&mut self) -> R<()> {
        self.skip_ws();
        self.skip_comment()?;
        if self.peek().is_none() || self.newline()? {
            return Ok(());
        }
        Err(self.err(self.pos, "unexpected text after the value")
            .with_expected("end of line or `#` comment")
            .with_suggestion("a single key = value pair per line"))
    }

    fn document(&mut self) -> R<()> {
        loop {
            self.skip_ws();
            match self.peek() {
                None => return Ok(()),
                Some(b'#') => self.skip_comment()?,
                Some(b'[') => self.header()?,
                _ if self.newline()? => {}
                _ => self.keyval()?,
            }
        }
    }

    fn line_start(&self, off: usize) -> usize {
        self.src[..off].rfind('\n').map_or(0, |i| i + 1)
    }

    fn header(&mut self) -> R<()> {
        let key_start = self.pos;
        let is_array = self.b.get(self.pos + 1) == Some(&b'[');
        self.pos += if is_array { 2 } else { 1 };
        self.skip_ws();
        let keys = self.keys()?;
        self.skip_ws();
        let close = if is_array { "]]" } else { "]" };
        if !self.b[self.pos.min(self.b.len())..].starts_with(close.as_bytes()) {
            return Err(self.err(self.pos, format!("`{close}` expected to close the header"))
                .with_expected(format!("`{close}` after the table name")));
        }
        self.pos += close.len();
        declare_header(&mut self.root, &keys, is_array).map_err(|e| self.sem(e))?;
        self.cur = keys.iter().map(|k| k.0.clone()).collect();
        let (end, kind) = {
            self.end_of_line()?;
            (self.pos, if is_array { StmtKind::ArrayHeader } else { StmtKind::Header })
        };
        self.stmts.push(Stmt {
            kind,
            path: self.cur.clone(),
            full: self.cur.clone(),
            start: self.line_start(key_start),
            key_start,
            val_start: key_start,
            val_end: key_start,
            end,
        });
        Ok(())
    }

    fn keyval(&mut self) -> R<()> {
        let key_start = self.pos;
        let keys = self.keys()?;
        self.skip_ws();
        self.expect_equals(key_start)?;
        self.skip_ws();
        let val_start = self.pos;
        let value = self.value()?;
        let val_end = self.pos;
        let src = self.src;
        let table = current_mut(&mut self.root, &self.cur)
            .ok_or_else(|| Error::new(src, key_start, "current table not found"))?;
        insert_dotted(table, &keys, value).map_err(|e| Error::new(src, e.0, e.1))?;
        self.end_of_line()?;
        let path: Vec<String> = keys.into_iter().map(|k| k.0).collect();
        let mut full = self.cur.clone();
        full.extend(path.iter().cloned());
        self.stmts.push(Stmt {
            kind: StmtKind::KeyVal,
            path,
            full,
            start: self.line_start(key_start),
            key_start,
            val_start,
            val_end,
            end: self.pos,
        });
        Ok(())
    }

    fn expect_equals(&mut self, key_start: usize) -> R<()> {
        if self.peek() == Some(b'=') {
            self.pos += 1;
            return Ok(());
        }
        let mut e = self.err(self.pos, "`=` expected between the key and the value")
            .with_expected("`=` after the key");
        let line_end = self.src[key_start..].find('\n').map_or(self.src.len(), |i| key_start + i);
        if let Some(eq) = self.src[key_start..line_end].find('=') {
            let name = self.src[key_start..key_start + eq].trim();
            if !name.is_empty() && !name.contains('"') {
                e = e.with_suggestion(format!("quote the key: \"{name}\""));
            }
        }
        Err(e)
    }

    fn keys(&mut self) -> R<Vec<Key>> {
        let mut keys = Vec::new();
        loop {
            self.skip_ws();
            let off = self.pos;
            match self.peek() {
                Some(b'"' | b'\'') => {
                    let rest = &self.b[off..];
                    if rest.starts_with(b"\"\"\"") || rest.starts_with(b"'''") {
                        return Err(self.err(off, "a multiline string cannot be used as a key")
                            .with_expected("bare key or single-line string"));
                    }
                    let (s, next) = parse_string(self.src, self.pos)?;
                    keys.push((s, off));
                    self.pos = next;
                }
                Some(c) if c.is_ascii_alphanumeric() || c == b'_' || c == b'-' => {
                    while self.peek().is_some_and(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'-') {
                        self.pos += 1;
                    }
                    keys.push((self.src[off..self.pos].to_string(), off));
                }
                _ => {
                    return Err(self.err(off, "key expected")
                        .with_expected("bare key (A-Z a-z 0-9 _ -) or quoted"));
                }
            }
            self.skip_ws();
            if self.peek() == Some(b'.') {
                self.pos += 1;
            } else {
                return Ok(keys);
            }
        }
    }

    fn value(&mut self) -> R<Value> {
        match self.peek() {
            None | Some(b'\n' | b'\r') => Err(self.err(self.pos, "value expected after `=`")
                .with_expected("string, number, boolean, date, array, or table")),
            Some(b'"' | b'\'') => {
                let (s, next) = parse_string(self.src, self.pos)?;
                self.pos = next;
                Ok(Value::String(s))
            }
            Some(b'[') => self.nested(Self::array),
            Some(b'{') => self.nested(Self::inline_table),
            Some(_) => self.scalar(),
        }
    }

    fn nested(&mut self, f: fn(&mut Self) -> R<Value>) -> R<Value> {
        if self.depth >= MAX_DEPTH {
            return Err(self.err(self.pos, format!("nesting too deep (maximum {MAX_DEPTH})")));
        }
        self.depth += 1;
        let r = f(self);
        self.depth -= 1;
        r
    }

    fn scalar(&mut self) -> R<Value> {
        let start = self.pos;
        while self.peek().is_some_and(is_token_byte) {
            self.pos += 1;
        }
        // date-time with a space as separator
        if self.pos - start == 10
            && looks_like_datetime(&self.src[start..self.pos])
            && self.peek() == Some(b' ')
            && self.b.get(self.pos + 1).is_some_and(u8::is_ascii_digit)
            && self.b.get(self.pos + 2).is_some_and(u8::is_ascii_digit)
            && self.b.get(self.pos + 3) == Some(&b':')
        {
            self.pos += 1;
            while self.peek().is_some_and(is_token_byte) {
                self.pos += 1;
            }
        }
        let tok = &self.src[start..self.pos];
        match tok {
            "" => Err(self.err(start, format!("unexpected character `{}`", self.src[start..].chars().next().unwrap_or(' ')))
                .with_expected("a value: string, number, boolean, date, array, or table")),
            "true" => Ok(Value::Boolean(true)),
            "false" => Ok(Value::Boolean(false)),
            "inf" | "nan" | "+inf" | "-inf" | "+nan" | "-nan" => parse_scalar(self.src, start, tok),
            _ if tok.as_bytes()[0].is_ascii_alphabetic() => {
                let low = tok.to_ascii_lowercase();
                let sugg = if low == "true" || low == "false" { low } else { format!("\"{tok}\"") };
                Err(self.err(start, format!("unrecognized value `{tok}`"))
                    .with_expected("quoted string, number, `true`/`false`, date, array, or table")
                    .with_suggestion(format!("write {sugg}")))
            }
            _ => parse_scalar(self.src, start, tok),
        }
    }

    fn skip_blank(&mut self) -> R<()> {
        loop {
            self.skip_ws();
            self.skip_comment()?;
            if !self.newline()? {
                return Ok(());
            }
        }
    }

    fn array(&mut self) -> R<Value> {
        let start = self.pos;
        self.pos += 1;
        let mut items = Vec::new();
        let unterminated = |p: &Self| p.err(start, "unterminated array").with_expected("closing `]`");
        loop {
            self.skip_blank()?;
            match self.peek() {
                None => return Err(unterminated(self)),
                Some(b']') => {
                    self.pos += 1;
                    break;
                }
                _ => {}
            }
            items.push(self.value()?);
            self.skip_blank()?;
            match self.peek() {
                Some(b',') => self.pos += 1,
                Some(b']') => {
                    self.pos += 1;
                    break;
                }
                None => return Err(unterminated(self)),
                Some(_) => {
                    return Err(self.err(self.pos, "`,` or `]` expected in the array")
                        .with_expected("`,` between elements or `]` to close"));
                }
            }
        }
        Ok(Value::Array(items))
    }

    fn inline_table(&mut self) -> R<Value> {
        let start = self.pos;
        self.pos += 1;
        let mut t = Table::with_origin(Origin::Inline);
        self.skip_ws();
        if self.peek() == Some(b'}') {
            self.pos += 1;
            return Ok(Value::Table(t));
        }
        loop {
            self.skip_ws();
            let key_start = self.pos;
            let keys = self.keys()?;
            self.skip_ws();
            self.expect_equals(key_start)?;
            self.skip_ws();
            let v = self.value()?;
            insert_dotted(&mut t, &keys, v).map_err(|e| self.sem(e))?;
            self.skip_ws();
            match self.peek() {
                Some(b',') => {
                    self.pos += 1;
                    self.skip_ws();
                    if matches!(self.peek(), Some(b'\n' | b'\r')) {
                        return Err(self.err(self.pos, "newline not allowed in an inline table (TOML 1.0)")
                            .with_expected("the next key on the same line"));
                    }
                    if self.peek() == Some(b'}') {
                        return Err(self.err(self.pos, "trailing comma not allowed in an inline table (TOML 1.0)")
                            .with_expected("a key after the comma")
                            .with_suggestion("remove the comma before `}`"));
                    }
                }
                Some(b'}') => {
                    self.pos += 1;
                    return Ok(Value::Table(t));
                }
                Some(b'\n' | b'\r') => {
                    return Err(self.err(self.pos, "newline not allowed in an inline table")
                        .with_expected("`,` or `}` on the same line")
                        .with_suggestion("write the table with a [name] header or on a single line"));
                }
                None => return Err(self.err(start, "unterminated inline table").with_expected("closing `}`")),
                Some(_) => {
                    return Err(self.err(self.pos, "`,` or `}` expected in the inline table")
                        .with_expected("`,` between pairs or `}` to close"));
                }
            }
        }
    }
}
