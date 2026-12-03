//! Text hygiene: removal of control sequences from what comes back, masking of obvious secrets
//! in what goes out.

/// Keeps text and newlines; drops escape sequences and other control characters.
pub fn sanitize(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut it = s.chars().peekable();
    while let Some(c) = it.next() {
        match c {
            '\x1b' => match it.next() {
                Some('[') => {
                    for n in it.by_ref() {
                        if ('\u{40}'..='\u{7e}').contains(&n) {
                            break;
                        }
                    }
                }
                Some(']') => {
                    while let Some(n) = it.next() {
                        if n == '\x07' {
                            break;
                        }
                        if n == '\x1b' {
                            it.next();
                            break;
                        }
                    }
                }
                _ => {}
            },
            '\t' => out.push_str("    "),
            '\n' => out.push('\n'),
            '\r' => {}
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out
}

const MASK: &str = "[redacted]";
const KEYWORDS: [&str; 8] = ["password", "passwd", "secret", "token", "api_key", "apikey", "api-key", "authorization"];

fn is_token_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '+' | '/' | '=')
}

/// Masks what looks like a secret: private-key blocks, `Bearer` tokens, well-known key prefixes
/// (`sk-`, `ghp_`, `AKIA`, `xox`), and the value of `password=`, `token: ` and similar.
/// Best effort: it lowers the risk, it does not remove the need to read what is sent.
pub fn redact(text: &str) -> String {
    let mut out = Vec::new();
    let mut in_key = false;
    for line in text.lines() {
        if line.contains("-----BEGIN") && line.contains("PRIVATE KEY") {
            in_key = true;
            out.push(MASK.to_string());
            continue;
        }
        if in_key {
            if line.contains("-----END") {
                in_key = false;
            }
            continue;
        }
        out.push(redact_line(line));
    }
    out.join("\n")
}

fn redact_line(line: &str) -> String {
    let lower = line.to_ascii_lowercase();
    let mut masked: Vec<(usize, usize)> = Vec::new();
    // keyword followed by `=` or `:` (optionally quoted): mask the value
    for k in KEYWORDS {
        let mut from = 0;
        while let Some(p) = lower[from..].find(k) {
            let after = from + p + k.len();
            let rest = &line[after..];
            let sep = rest.trim_start_matches(['"', '\'', ' ']);
            if sep.starts_with(['=', ':']) {
                let val = sep[1..].trim_start_matches([' ', '"', '\'']);
                let start = line.len() - val.len();
                // `Authorization: Bearer xxx`: skip the scheme word
                let val_start = if val.to_ascii_lowercase().starts_with("bearer ") || val.to_ascii_lowercase().starts_with("basic ") { start + val.find(' ').unwrap_or(0) + 1 } else { start };
                let len = line[val_start..].find(|c: char| c.is_whitespace() || c == '"' || c == '\'' || c == ',' || c == ';' || c == '&').unwrap_or(line.len() - val_start);
                if len > 0 {
                    masked.push((val_start, val_start + len));
                }
            }
            from = after;
        }
    }
    // standalone tokens
    let mut idx = 0;
    for word in line.split(|c: char| !is_token_char(c)) {
        let start = line[idx..].find(word).map(|p| p + idx).unwrap_or(idx);
        idx = start + word.len();
        let looks = (word.len() >= 20 && (word.starts_with("sk-") || word.starts_with("ghp_") || word.starts_with("gho_") || word.starts_with("glpat-")))
            || (word.len() == 20 && word.starts_with("AKIA"))
            || (word.len() >= 20 && word.starts_with("xox"))
            || (word.len() >= 30 && word.starts_with("eyJ") && word.matches('.').count() == 2);
        if looks {
            masked.push((start, start + word.len()));
        }
    }
    if masked.is_empty() {
        return line.to_string();
    }
    masked.sort_unstable();
    let mut out = String::new();
    let mut pos = 0;
    for (s, e) in masked {
        if s < pos {
            continue;
        }
        out.push_str(&line[pos..s]);
        out.push_str(MASK);
        pos = e;
    }
    out.push_str(&line[pos..]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitize_drops_escapes_keeps_newlines() {
        assert_eq!(sanitize("a\x1b[31mb\x1b]0;title\x07c\r\nd\x07"), "abc\nd");
    }

    #[test]
    fn masks_keyword_values() {
        assert_eq!(redact("curl -d password=hunter2 x"), "curl -d password=[redacted] x");
        assert_eq!(redact("Authorization: Bearer abc.def"), "Authorization: Bearer [redacted]");
        assert_eq!(redact("export API_KEY=\"abc123\""), "export API_KEY=\"[redacted]\"");
    }

    #[test]
    fn masks_known_prefixes() {
        let t = "token sk-abcdefghijklmnopqrstuv and ghp_0123456789abcdefghij ok";
        let r = redact(t);
        assert!(!r.contains("sk-abc") && !r.contains("ghp_0123"), "{r}");
        assert!(r.ends_with("ok"));
    }

    #[test]
    fn masks_private_key_blocks() {
        let r = redact("before\n-----BEGIN OPENSSH PRIVATE KEY-----\nAAAA\nBBBB\n-----END OPENSSH PRIVATE KEY-----\nafter");
        assert_eq!(r, "before\n[redacted]\nafter");
    }

    #[test]
    fn plain_text_is_unchanged() {
        let t = "error[E0382]: borrow of moved value\n  --> src/main.rs:4:5";
        assert_eq!(redact(t), t);
    }
}
