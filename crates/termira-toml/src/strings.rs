//! Parsing of the four TOML string forms (basic, literal, and their
//! multiline variants). Each function starts at an opening quote and
//! returns the decoded string and the next position.

use crate::error::Error;

fn is_ctrl(c: u8) -> bool {
    (c < 0x20 && c != b'\t') || c == 0x7f
}

fn unterminated(src: &str, start: usize, delim: &str) -> Error {
    Error::new(src, start, "unterminated string")
        .with_expected(format!("closing delimiter `{delim}`"))
}

fn ctrl_error(src: &str, i: usize) -> Error {
    Error::new(src, i, "control character not allowed in a string")
        .with_expected("printable character (tab allowed)")
        .with_suggestion("use an escape sequence such as \\u0000 (basic string)")
}

/// Parses a string starting at `start` (on `"` or `'`).
pub(crate) fn parse_string(src: &str, start: usize) -> Result<(String, usize), Error> {
    let b = src.as_bytes();
    let rest = &b[start..];
    match b[start] {
        b'"' if rest.starts_with(b"\"\"\"") => multiline(src, start, true),
        b'"' => basic(src, start),
        _ if rest.starts_with(b"'''") => multiline(src, start, false),
        _ => literal(src, start),
    }
}

fn push_char(src: &str, i: usize, out: &mut String) -> usize {
    let ch = src[i..].chars().next().unwrap_or('\u{fffd}');
    out.push(ch);
    i + ch.len_utf8()
}

fn basic(src: &str, start: usize) -> Result<(String, usize), Error> {
    let b = src.as_bytes();
    let mut i = start + 1;
    let mut out = String::new();
    loop {
        let Some(&c) = b.get(i) else {
            return Err(unterminated(src, start, "\""));
        };
        match c {
            b'"' => return Ok((out, i + 1)),
            b'\\' => i = escape(src, i, &mut out)?,
            b'\n' | b'\r' => {
                return Err(Error::new(src, i, "newline in a single-line string")
                    .with_expected("closing `\"` before the end of the line")
                    .with_suggestion(
                        "use a multiline string \"\"\"...\"\"\" or the \\n sequence",
                    ));
            }
            c if is_ctrl(c) => return Err(ctrl_error(src, i)),
            _ => i = push_char(src, i, &mut out),
        }
    }
}

fn literal(src: &str, start: usize) -> Result<(String, usize), Error> {
    let b = src.as_bytes();
    let mut i = start + 1;
    let mut out = String::new();
    loop {
        let Some(&c) = b.get(i) else {
            return Err(unterminated(src, start, "'"));
        };
        match c {
            b'\'' => return Ok((out, i + 1)),
            b'\n' | b'\r' => {
                return Err(Error::new(src, i, "newline in a literal string")
                    .with_expected("closing `'` before the end of the line")
                    .with_suggestion("use a multiline literal string '''...'''"));
            }
            c if is_ctrl(c) => return Err(ctrl_error(src, i)),
            _ => i = push_char(src, i, &mut out),
        }
    }
}

/// Decodes an escape sequence; `i` is on the backslash.
fn escape(src: &str, i: usize, out: &mut String) -> Result<usize, Error> {
    let b = src.as_bytes();
    let bad = |off: usize, msg: String| {
        Error::new(src, off, msg)
            .with_expected("\\b \\t \\n \\f \\r \\\" \\\\ \\uXXXX \\UXXXXXXXX")
    };
    let Some(&c) = b.get(i + 1) else {
        return Err(bad(i, "incomplete escape".into()));
    };
    let simple = match c {
        b'b' => Some('\u{8}'),
        b't' => Some('\t'),
        b'n' => Some('\n'),
        b'f' => Some('\u{c}'),
        b'r' => Some('\r'),
        b'"' => Some('"'),
        b'\\' => Some('\\'),
        _ => None,
    };
    if let Some(ch) = simple {
        out.push(ch);
        return Ok(i + 2);
    }
    let n = match c {
        b'u' => 4,
        b'U' => 8,
        _ => {
            let shown = src[i + 1..].chars().next().unwrap_or('?');
            return Err(bad(i, format!("invalid escape sequence `\\{shown}`")));
        }
    };
    let hex = src.get(i + 2..i + 2 + n).unwrap_or("");
    if hex.len() != n || !hex.bytes().all(|h| h.is_ascii_hexdigit()) {
        return Err(bad(i, format!("`\\{}` must be followed by {n} hexadecimal digits", c as char)));
    }
    let code = u32::from_str_radix(hex, 16).unwrap_or(0xffff_ffff);
    match char::from_u32(code) {
        Some(ch) => {
            out.push(ch);
            Ok(i + 2 + n)
        }
        None => Err(bad(i, format!("U+{code:04X} is not a Unicode scalar value"))),
    }
}

fn multiline(src: &str, start: usize, is_basic: bool) -> Result<(String, usize), Error> {
    let b = src.as_bytes();
    let q = if is_basic { b'"' } else { b'\'' };
    let delim = if is_basic { "\"\"\"" } else { "'''" };
    let mut i = start + 3;
    let mut out = String::new();
    if b.get(i) == Some(&b'\n') {
        i += 1;
    } else if b[i..].starts_with(b"\r\n") {
        i += 2;
    }
    loop {
        let Some(&c) = b.get(i) else {
            return Err(unterminated(src, start, delim));
        };
        if c == q {
            let run = b[i..].iter().take_while(|&&x| x == q).count();
            if run >= 3 {
                if run > 5 {
                    return Err(Error::new(src, i + 5, "too many consecutive quotes")
                        .with_expected("at most two quotes before the closing delimiter"));
                }
                for _ in 0..run - 3 {
                    out.push(q as char);
                }
                return Ok((out, i + run));
            }
            for _ in 0..run {
                out.push(q as char);
            }
            i += run;
            continue;
        }
        match c {
            b'\\' if is_basic => {
                let mut j = i + 1;
                while matches!(b.get(j), Some(b' ' | b'\t')) {
                    j += 1;
                }
                if b.get(j) == Some(&b'\n') || b[j.min(b.len())..].starts_with(b"\r\n") {
                    while j < b.len() {
                        if matches!(b[j], b' ' | b'\t' | b'\n') {
                            j += 1;
                        } else if b[j..].starts_with(b"\r\n") {
                            j += 2;
                        } else {
                            break;
                        }
                    }
                    i = j;
                } else {
                    i = escape(src, i, &mut out)?;
                }
            }
            b'\r' => {
                if b.get(i + 1) == Some(&b'\n') {
                    out.push_str("\r\n");
                    i += 2;
                } else {
                    return Err(Error::new(src, i, "bare carriage return in a string")
                        .with_expected("newline `\\n` or `\\r\\n`"));
                }
            }
            b'\n' => {
                out.push('\n');
                i += 1;
            }
            c if is_ctrl(c) => return Err(ctrl_error(src, i)),
            _ => i = push_char(src, i, &mut out),
        }
    }
}
