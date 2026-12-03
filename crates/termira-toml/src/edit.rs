//! Editable document: the source text is kept as-is; each
//! change is a targeted replacement of the text, followed by a new
//! parse (which validates the result). Comments, order, spacing, and
//! formatting of everything that is not touched stay identical, byte for
//! byte.

use crate::decode::{DecodeError, FromToml, PathSeg};
use crate::error::Error;
use crate::parser::{self, Stmt, StmtKind};
use crate::value::{Table, Value};
use std::fmt;
use std::str::FromStr;

/// Edit failure (invalid path, type conflict, invalid result).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EditError(pub String);

impl fmt::Display for EditError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for EditError {}

/// Replacement of a byte range.
pub(crate) type Splice = (usize, usize, String);

/// Editable TOML document that preserves formatting.
#[derive(Debug, Clone)]
pub struct Document {
    pub(crate) src: String,
    pub(crate) root: Value,
    pub(crate) stmts: Vec<Stmt>,
}

impl Document {
    /// Parses `src`; the document re-emits identically until it is
    /// modified.
    pub fn parse(src: &str) -> Result<Document, Error> {
        let p = parser::parse(src)?;
        Ok(Document { src: src.to_string(), root: p.root, stmts: p.stmts })
    }

    /// Current text of the document.
    pub fn as_str(&self) -> &str {
        &self.src
    }

    /// Value tree (always a table).
    pub fn value(&self) -> &Value {
        &self.root
    }

    /// Value at the dotted path (`appearance.renderer`).
    pub fn get(&self, path: &str) -> Option<&Value> {
        if path.trim().is_empty() {
            return Some(&self.root);
        }
        self.root.get_path(path)
    }

    pub fn contains(&self, path: &str) -> bool {
        self.get(path).is_some()
    }

    /// Decodes the whole document; the error line is filled in.
    pub fn decode<T: FromToml>(&self) -> Result<T, DecodeError> {
        T::from_toml(&self.root).map_err(|mut e| {
            let keys: Vec<&PathSeg> = e.path.iter().collect();
            e.position = self.locate_segments(&keys);
            e
        })
    }

    /// Position (line, column) of the key or table designated by a
    /// dotted path.
    pub fn locate(&self, path: &str) -> Option<(usize, usize)> {
        let segs = crate::path::parse(path).ok()?;
        let p: Vec<PathSeg> = segs.into_iter().map(PathSeg::Key).collect();
        self.locate_segments(&p.iter().collect::<Vec<_>>())
    }

    fn locate_segments(&self, segs: &[&PathSeg]) -> Option<(usize, usize)> {
        let mut keys: Vec<String> = Vec::new();
        let mut nth: Option<usize> = None;
        let mut rest: Vec<String> = Vec::new();
        for s in segs {
            match (s, nth) {
                (PathSeg::Key(k), None) => keys.push(k.clone()),
                (PathSeg::Key(k), Some(_)) => rest.push(k.clone()),
                (PathSeg::Index(i), None) => nth = Some(*i),
                (PathSeg::Index(_), Some(_)) => break,
            }
        }
        if let Some(n) = nth {
            let hit = self
                .stmts
                .iter()
                .enumerate()
                .filter(|(_, s)| s.kind == StmtKind::ArrayHeader && s.path == keys)
                .nth(n);
            if let Some((i, s)) = hit {
                let inner = self.stmts[i + 1..]
                    .iter()
                    .take_while(|t| t.kind == StmtKind::KeyVal)
                    .find(|t| !rest.is_empty() && t.path == rest);
                return Some(self.line_col(inner.unwrap_or(s).key_start));
            }
        }
        for n in (1..=keys.len()).rev() {
            let k = &keys[..n];
            let hit = self.stmts.iter().rev().find(|s| match s.kind {
                StmtKind::KeyVal => s.full == k || (s.full.len() < k.len() && k.starts_with(&s.full)),
                _ => s.path == k,
            });
            if let Some(s) = hit {
                return Some(self.line_col(s.key_start));
            }
        }
        None
    }

    fn line_col(&self, off: usize) -> (usize, usize) {
        let e = Error::new(&self.src, off, "");
        (e.line, e.column)
    }

    /// Line ending of the document (`\r\n` if the first line ending is).
    pub(crate) fn nl(&self) -> &'static str {
        match self.src.find('\n') {
            Some(i) if i > 0 && self.src.as_bytes()[i - 1] == b'\r' => "\r\n",
            _ => "\n",
        }
    }

    /// Applies disjoint replacements, then validates the result.
    pub(crate) fn splice(&mut self, mut edits: Vec<Splice>) -> Result<(), EditError> {
        edits.sort_by_key(|e| std::cmp::Reverse(e.0));
        let mut out = self.src.clone();
        for (a, b, text) in &edits {
            out.replace_range(*a..*b, text);
        }
        match parser::parse(&out) {
            Ok(p) => {
                self.src = out;
                self.root = p.root;
                self.stmts = p.stmts;
                Ok(())
            }
            Err(e) => Err(EditError(format!("the edit would produce invalid TOML:\n{e}"))),
        }
    }

    /// Start of the comment lines stuck just above the statement.
    pub(crate) fn attached_start(&self, idx: usize) -> usize {
        let lower = if idx == 0 { 0 } else { self.stmts[idx - 1].end };
        let mut cur = self.stmts[idx].start;
        while cur > lower {
            let prev = self.src[..cur - 1].rfind('\n').map_or(0, |i| i + 1);
            if prev < lower || !self.src[prev..cur].trim_start().starts_with('#') {
                break;
            }
            cur = prev;
        }
        cur
    }

    pub(crate) fn table_at(&self, segs: &[String]) -> Option<&Table> {
        if segs.is_empty() {
            return self.root.as_table();
        }
        match self.root.get_segments(segs)? {
            Value::Table(t) => Some(t),
            Value::Array(a) => a.last()?.as_table(),
            _ => None,
        }
    }
}

impl FromStr for Document {
    type Err = Error;
    fn from_str(s: &str) -> Result<Self, Error> {
        Document::parse(s)
    }
}

impl fmt::Display for Document {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.src)
    }
}
