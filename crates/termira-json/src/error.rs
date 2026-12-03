//! Precise parse errors.

use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorKind {
    /// End of input in the middle of a value.
    UnexpectedEof,
    /// Character that cannot start or continue the construct in progress.
    UnexpectedChar,
    /// Content after the root value.
    TrailingCharacters,
    /// Unknown escape sequence (`\q`).
    InvalidEscape,
    /// `\u` followed by fewer than 4 hexadecimal digits.
    InvalidUnicodeEscape,
    /// Lone or ill-paired surrogate.
    LoneSurrogate,
    /// Unescaped control character (< U+0020) inside a string.
    ControlCharacter,
    /// Ill-formed number (leading zero, dot without a digit, …).
    InvalidNumber,
    /// Floating-point number outside the `f64` range.
    NumberOutOfRange,
    /// Nesting depth above the limit.
    DepthLimit,
    /// Non-UTF-8 bytes (parse from bytes).
    InvalidUtf8,
    /// A string was expected as an object key.
    ExpectedKey,
    /// `:` expected after a key.
    ExpectedColon,
    /// `,` or end of container expected.
    ExpectedCommaOrEnd,
    /// Trailing comma (`[1,]`) is not allowed.
    TrailingComma,
    /// Invalid literal (`tru`, `nul`, …).
    InvalidLiteral,
    /// Input larger than the configured maximum.
    InputTooLarge,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error {
    pub kind: ErrorKind,
    /// Byte offset from the start of the input.
    pub offset: usize,
    /// Line (starting at 1).
    pub line: usize,
    /// Column in characters (starting at 1).
    pub column: usize,
}

impl Error {
    pub(crate) fn at(kind: ErrorKind, src: &[u8], offset: usize) -> Error {
        let offset = offset.min(src.len());
        let before = &src[..offset];
        let line = 1 + before.iter().filter(|&&b| b == b'\n').count();
        let start = before.iter().rposition(|&b| b == b'\n').map_or(0, |p| p + 1);
        // Column in characters: UTF-8 continuation bytes are not counted.
        let column = 1 + before[start..].iter().filter(|&&b| (b & 0xC0) != 0x80).count();
        Error { kind, offset, line, column }
    }

    fn describe(&self) -> &'static str {
        match self.kind {
            ErrorKind::UnexpectedEof => "unexpected end of input",
            ErrorKind::UnexpectedChar => "unexpected character",
            ErrorKind::TrailingCharacters => "characters after the value",
            ErrorKind::InvalidEscape => "invalid escape",
            ErrorKind::InvalidUnicodeEscape => "invalid \\u escape",
            ErrorKind::LoneSurrogate => "lone Unicode surrogate",
            ErrorKind::ControlCharacter => "control character in a string",
            ErrorKind::InvalidNumber => "invalid number",
            ErrorKind::NumberOutOfRange => "number out of range",
            ErrorKind::DepthLimit => "maximum depth exceeded",
            ErrorKind::InvalidUtf8 => "invalid UTF-8",
            ErrorKind::ExpectedKey => "object key (string) expected",
            ErrorKind::ExpectedColon => "':' expected",
            ErrorKind::ExpectedCommaOrEnd => "',' or end of container expected",
            ErrorKind::TrailingComma => "trailing comma is not allowed",
            ErrorKind::InvalidLiteral => "invalid literal",
            ErrorKind::InputTooLarge => "input too large",
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} at line {}, column {} (byte {})", self.describe(), self.line, self.column, self.offset)
    }
}

impl std::error::Error for Error {}
