//! TOML parse errors with a precise position, a source excerpt,
//! what was expected, and a suggestion.

use std::fmt;

/// Parse error: line and column (starting at 1), excerpt of the offending
/// line, what was expected, and, when possible, a correction suggestion.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error {
    /// Description of the problem.
    pub message: String,
    /// Line (starting at 1).
    pub line: usize,
    /// Column in characters (starting at 1).
    pub column: usize,
    /// Offset in bytes in the source.
    pub offset: usize,
    /// Text of the offending line (without the line ending).
    pub snippet: String,
    /// What was expected.
    pub expected: Option<String>,
    /// Proposed correction.
    pub suggestion: Option<String>,
}

impl Error {
    /// Builds an error at `offset` (bytes) in `src`.
    pub fn new(src: &str, offset: usize, message: impl Into<String>) -> Self {
        let mut off = offset.min(src.len());
        while !src.is_char_boundary(off) {
            off -= 1;
        }
        let before = &src[..off];
        let line = before.matches('\n').count() + 1;
        let line_start = before.rfind('\n').map_or(0, |i| i + 1);
        let column = src[line_start..off].chars().count() + 1;
        let line_end = src[line_start..]
            .find('\n')
            .map_or(src.len(), |i| line_start + i);
        Error {
            message: message.into(),
            line,
            column,
            offset: off,
            snippet: src[line_start..line_end].trim_end_matches('\r').to_string(),
            expected: None,
            suggestion: None,
        }
    }

    /// Adds what was expected.
    pub fn with_expected(mut self, s: impl Into<String>) -> Self {
        self.expected = Some(s.into());
        self
    }

    /// Adds a suggestion.
    pub fn with_suggestion(mut self, s: impl Into<String>) -> Self {
        self.suggestion = Some(s.into());
        self
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let num = self.line.to_string();
        let pad = " ".repeat(num.len());
        writeln!(
            f,
            "TOML error (line {}, column {}): {}",
            self.line, self.column, self.message
        )?;
        writeln!(f, " {pad} |")?;
        writeln!(f, " {num} | {}", self.snippet)?;
        let lead: String = self
            .snippet
            .chars()
            .take(self.column - 1)
            .map(|c| if c == '\t' { '\t' } else { ' ' })
            .collect();
        write!(f, " {pad} | {lead}^")?;
        if let Some(e) = &self.expected {
            write!(f, "\n {pad} = expected: {e}")?;
        }
        if let Some(s) = &self.suggestion {
            write!(f, "\n {pad} = suggestion: {s}")?;
        }
        Ok(())
    }
}

impl std::error::Error for Error {}
