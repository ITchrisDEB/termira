//! Search (occurrences) and filter (blocks) in commands, outputs, labels, and annotations.
//!
//! Patterns go through `termira_term::minire` (no external dependency). Search is done logical line
//! by logical line: a pattern does not cross a newline.

use crate::blocks::Blocks;
use crate::book::BlockBook;
use crate::model::{Block, BlockId, Gutter};
use termira_term::minire::{Error, Regex};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Pattern {
    /// Literal text.
    Text(String),
    /// `minire` regular expression.
    Regex(String),
}

/// Where to search.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Scope {
    pub command: bool,
    pub output: bool,
    /// Label and annotations (requires a [`BlockBook`]).
    pub meta: bool,
}

impl Scope {
    pub const COMMAND: Scope = Scope { command: true, output: false, meta: false };
    pub const OUTPUT: Scope = Scope { command: false, output: true, meta: false };
    pub const BOTH: Scope = Scope { command: true, output: true, meta: false };
    pub const ALL: Scope = Scope { command: true, output: true, meta: true };
}

/// Restriction on block state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatusFilter {
    Any,
    Success,
    Failure,
    Running,
}

impl StatusFilter {
    pub fn accepts(self, b: &Block) -> bool {
        match self {
            StatusFilter::Any => true,
            StatusFilter::Success => b.status.gutter() == Gutter::Success,
            StatusFilter::Failure => b.status.gutter() == Gutter::Failure,
            StatusFilter::Running => b.status.gutter() == Gutter::Running,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Query {
    pub pattern: Pattern,
    pub case_insensitive: bool,
    pub scope: Scope,
    pub status: StatusFilter,
}

impl Query {
    pub fn text(s: &str) -> Query {
        Query { pattern: Pattern::Text(s.to_string()), case_insensitive: false, scope: Scope::BOTH, status: StatusFilter::Any }
    }

    pub fn regex(s: &str) -> Query {
        Query { pattern: Pattern::Regex(s.to_string()), case_insensitive: false, scope: Scope::BOTH, status: StatusFilter::Any }
    }

    pub fn scope(mut self, s: Scope) -> Query {
        self.scope = s;
        self
    }

    pub fn ignore_case(mut self, on: bool) -> Query {
        self.case_insensitive = on;
        self
    }

    pub fn status(mut self, s: StatusFilter) -> Query {
        self.status = s;
        self
    }

    fn compile(&self) -> Result<Option<Regex>, Error> {
        let src = match &self.pattern {
            Pattern::Text(t) if t.is_empty() => return Ok(None),
            Pattern::Regex(r) if r.is_empty() => return Ok(None),
            Pattern::Text(t) => Regex::escape(t),
            Pattern::Regex(r) => r.clone(),
        };
        let src = if self.case_insensitive && !src.starts_with("(?i)") { format!("(?i){src}") } else { src };
        Regex::new(&src).map(Some)
    }
}

/// Field where an occurrence was found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Field {
    Command,
    Output,
    Label,
    Note,
}

/// One occurrence; `start`/`end` are character indices in `line`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hit {
    pub id: BlockId,
    pub field: Field,
    /// Stable identifier of the row (0 for label and annotations).
    pub row: i64,
    pub start: usize,
    pub end: usize,
    pub line: String,
}

fn scan_lines(re: &Regex, id: BlockId, field: Field, lines: &[(i64, String)], out: &mut Vec<Hit>) {
    for (row, line) in lines {
        let chars: Vec<char> = line.chars().collect();
        for (s, e) in re.find_all(&chars) {
            if e > s {
                out.push(Hit { id, field, row: *row, start: s, end: e, line: line.clone() });
            }
        }
    }
}

impl<T> Blocks<'_, T> {
    /// Every occurrence, in terminal order. An empty pattern finds nothing.
    pub fn search(&self, q: &Query, book: Option<&BlockBook>) -> Result<Vec<Hit>, Error> {
        let Some(re) = q.compile()? else { return Ok(Vec::new()) };
        let mut hits = Vec::new();
        for b in self.all().iter().filter(|b| q.status.accepts(b)) {
            if q.scope.command {
                if let Ok(ex) = self.command_extract(b) {
                    let lines: Vec<_> = ex.lines.iter().map(|l| (l.row, l.text.clone())).collect();
                    scan_lines(&re, b.id, Field::Command, &lines, &mut hits);
                }
            }
            if q.scope.output && b.is_command() {
                if let Ok(ex) = self.output_extract(b) {
                    let lines: Vec<_> = ex.lines.iter().map(|l| (l.row, l.text.clone())).collect();
                    scan_lines(&re, b.id, Field::Output, &lines, &mut hits);
                }
            }
            if let (true, Some(bk)) = (q.scope.meta, book) {
                if let Some(l) = bk.label(b.id) {
                    scan_lines(&re, b.id, Field::Label, &[(0, l.to_string())], &mut hits);
                }
                let notes: Vec<_> = bk.notes(b.id).iter().map(|n| (0, n.clone())).collect();
                scan_lines(&re, b.id, Field::Note, &notes, &mut hits);
            }
        }
        Ok(hits)
    }

    /// Filter: the blocks (in order) that contain at least one occurrence. An empty pattern
    /// keeps only the status filter.
    pub fn filter(&self, q: &Query, book: Option<&BlockBook>) -> Result<Vec<BlockId>, Error> {
        if q.compile()?.is_none() {
            return Ok(self.commands().filter(|b| q.status.accepts(b)).map(|b| b.id).collect());
        }
        let hits = self.search(q, book)?;
        let mut ids: Vec<BlockId> = Vec::new();
        for h in hits {
            if ids.last() != Some(&h.id) {
                ids.push(h.id);
            }
        }
        Ok(ids)
    }
}
