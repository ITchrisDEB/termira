//! Interpret the escapes of `msg send-text`.

/// Interpret `\n`, `\r`, `\t`, `\e`, `\\` and `\xNN` escapes.
pub fn unescape(s: &str) -> String {
    let mut out = String::new();
    let mut it = s.chars().peekable();
    while let Some(c) = it.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match it.next() {
            Some('n') => out.push('\n'),
            Some('r') => out.push('\r'),
            Some('t') => out.push('\t'),
            Some('e') => out.push('\u{1b}'),
            Some('\\') => out.push('\\'),
            Some('x') => {
                let h: String = (0..2).filter_map(|_| it.next_if(|c| c.is_ascii_hexdigit())).collect();
                match u8::from_str_radix(&h, 16) {
                    Ok(b) if !h.is_empty() => out.push(b as char),
                    _ => out.push_str("\\x"),
                }
            }
            Some(o) => {
                out.push('\\');
                out.push(o);
            }
            None => out.push('\\'),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unescape_works() {
        assert_eq!(unescape("a\\nb\\x41\\e"), "a\nbA\u{1b}");
        assert_eq!(unescape("\\q"), "\\q");
    }
}
