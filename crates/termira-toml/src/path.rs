//! Dotted paths (`appearance.renderer`, `a."b.c".d`).

use crate::strings::parse_string;

/// Splits a dotted path into segments (bare or quoted keys).
pub fn parse(path: &str) -> Result<Vec<String>, String> {
    let b = path.as_bytes();
    let mut segs = Vec::new();
    let mut i = 0;
    loop {
        while matches!(b.get(i), Some(b' ' | b'\t')) {
            i += 1;
        }
        match b.get(i) {
            Some(b'"' | b'\'') => {
                let (s, next) = parse_string(path, i).map_err(|e| e.message)?;
                segs.push(s);
                i = next;
            }
            Some(c) if is_bare(*c) => {
                let start = i;
                while b.get(i).is_some_and(|&c| is_bare(c)) {
                    i += 1;
                }
                segs.push(path[start..i].to_string());
            }
            _ => return Err(format!("invalid path segment in `{path}`")),
        }
        while matches!(b.get(i), Some(b' ' | b'\t')) {
            i += 1;
        }
        match b.get(i) {
            None => return Ok(segs),
            Some(b'.') => i += 1,
            _ => return Err(format!("`.` expected in path `{path}`")),
        }
    }
}

fn is_bare(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_' || c == b'-'
}

/// Can a key be written without quotes?
pub(crate) fn is_bare_key(k: &str) -> bool {
    !k.is_empty() && k.bytes().all(is_bare)
}
