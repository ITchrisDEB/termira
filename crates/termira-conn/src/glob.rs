//! Wildcards: host patterns (`*`, `?`) and simplified glob(7) paths (`*`, `?`, `[a-z]`, `[!x]`).

use std::path::{Path, PathBuf};

/// Does `texte` match `pat`? `brackets` enables `[...]` classes (paths).
pub fn glob_match(pat: &str, text: &str, brackets: bool) -> bool {
    let (p, t): (Vec<char>, Vec<char>) = (pat.chars().collect(), text.chars().collect());
    let (mut pi, mut ti) = (0usize, 0usize);
    let mut star: Option<(usize, usize)> = None;
    while ti < t.len() {
        let step = match p.get(pi) {
            Some('*') => {
                star = Some((pi, ti));
                pi += 1;
                continue;
            }
            Some('?') => Some(pi + 1),
            Some('[') if brackets => class_match(&p, pi, t[ti]),
            Some(&c) if c == t[ti] => Some(pi + 1),
            _ => None,
        };
        match (step, star) {
            (Some(n), _) => {
                pi = n;
                ti += 1;
            }
            (None, Some((sp, st))) => {
                pi = sp + 1;
                ti = st + 1;
                star = Some((sp, st + 1));
            }
            (None, None) => return false,
        }
    }
    p[pi..].iter().all(|&c| c == '*')
}

/// Evaluates the class starting at `p[i] == '['`; returns the next index if `c` is a member.
fn class_match(p: &[char], i: usize, c: char) -> Option<usize> {
    let mut j = i + 1;
    let neg = matches!(p.get(j), Some('!' | '^'));
    if neg {
        j += 1;
    }
    let (mut hit, mut first) = (false, true);
    while let Some(&x) = p.get(j) {
        if x == ']' && !first {
            return (hit != neg).then_some(j + 1);
        }
        first = false;
        if p.get(j + 1) == Some(&'-') && p.get(j + 2).is_some_and(|&e| e != ']') {
            let e = p[j + 2];
            hit |= x <= c && c <= e;
            j += 3;
        } else {
            hit |= x == c;
            j += 1;
        }
    }
    // Unclosed class: literal `[`.
    (c == '[').then_some(i + 1)
}

fn has_wild(s: &str) -> bool {
    s.contains(['*', '?', '['])
}

/// Expands an absolute path containing wildcards; the result is sorted lexically. A path
/// with no wildcard is returned as-is if it exists. Hidden files match only a
/// pattern that starts with `.`.
pub fn glob_paths(path: &Path) -> Vec<PathBuf> {
    let mut cur = vec![PathBuf::from("/")];
    for comp in path.components().skip(1) {
        let name = comp.as_os_str().to_string_lossy().into_owned();
        let mut next = Vec::new();
        for dir in &cur {
            if !has_wild(&name) {
                let p = dir.join(&name);
                if p.exists() {
                    next.push(p);
                }
                continue;
            }
            let Ok(rd) = std::fs::read_dir(dir) else { continue };
            let mut hits: Vec<PathBuf> = rd
                .flatten()
                .filter_map(|e| {
                    let n = e.file_name().to_string_lossy().into_owned();
                    ((!n.starts_with('.') || name.starts_with('.')) && glob_match(&name, &n, true)).then(|| e.path())
                })
                .collect();
            hits.sort();
            next.extend(hits);
        }
        cur = next;
    }
    cur.retain(|p| p.is_file());
    cur
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_wildcards_and_classes() {
        assert!(glob_match("*.example.com", "a.example.com", false));
        assert!(!glob_match("*.example.com", "example.com", false));
        assert!(glob_match("192.0.2.?", "192.0.2.7", false));
        assert!(!glob_match("192.0.2.?", "192.0.2.17", false));
        assert!(glob_match("*", "", false));
        assert!(glob_match("a*b*c", "aXXbYYc", false));
        assert!(!glob_match("a*b*c", "aXXbYY", false));
        assert!(glob_match("conf[0-9].d", "conf7.d", true));
        assert!(!glob_match("conf[!0-9].d", "conf7.d", true));
        assert!(glob_match("[a]x", "ax", true));
        assert!(!glob_match("[ab", "x", true));
    }
}
