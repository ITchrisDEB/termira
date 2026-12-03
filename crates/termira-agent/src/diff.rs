//! Text view of a unified diff (`git diff` output).

use crate::text::strip_controls;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineKind {
    File,
    Meta,
    Hunk,
    Add,
    Del,
    Context,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiffLine {
    pub kind: LineKind,
    pub text: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct DiffStat {
    pub files: usize,
    pub added: usize,
    pub deleted: usize,
}

impl DiffStat {
    pub fn summary(&self) -> String {
        format!("{} file(s), +{} -{}", self.files, self.added, self.deleted)
    }
}

pub fn parse_diff(raw: &str) -> (Vec<DiffLine>, DiffStat) {
    let mut lines = Vec::new();
    let mut stat = DiffStat::default();
    let mut in_hunk = false;
    for l in raw.lines() {
        let text = strip_controls(l);
        let kind = if l.starts_with("diff --git ") {
            in_hunk = false;
            stat.files += 1;
            LineKind::File
        } else if l.starts_with("@@") {
            in_hunk = true;
            LineKind::Hunk
        } else if in_hunk {
            match l.chars().next() {
                Some('+') => {
                    stat.added += 1;
                    LineKind::Add
                }
                Some('-') => {
                    stat.deleted += 1;
                    LineKind::Del
                }
                Some('\\') => LineKind::Meta,
                _ => LineKind::Context,
            }
        } else {
            LineKind::Meta
        };
        lines.push(DiffLine { kind, text });
    }
    (lines, stat)
}

/// Text rendering, with markers readable without color, limited to `max_lines`.
pub fn render(lines: &[DiffLine], max_lines: usize) -> String {
    let mut out = String::new();
    for l in lines.iter().take(max_lines) {
        match l.kind {
            LineKind::File => {
                out.push_str("== ");
                out.push_str(l.text.trim_start_matches("diff --git "));
            }
            _ => out.push_str(&l.text),
        }
        out.push('\n');
    }
    if lines.len() > max_lines {
        out.push_str(&format!("… {} more line(s)\n", lines.len() - max_lines));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: [&str; 17] = [
        "diff --git a/src/lib.rs b/src/lib.rs",
        "index 1111111..2222222 100644",
        "--- a/src/lib.rs",
        "+++ b/src/lib.rs",
        "@@ -1,3 +1,4 @@",
        " fn a() {}",
        "-fn b() {}",
        "-- old sql comment",
        "+fn b() { 1 }",
        "+fn c() {}",
        "\\ No newline at end of file",
        "diff --git a/Cargo.toml b/Cargo.toml",
        "new file mode 100644",
        "--- /dev/null",
        "+++ b/Cargo.toml",
        "@@ -0,0 +1 @@",
        "+[package]",
    ];

    #[test]
    fn counts_and_kinds() {
        let (lines, st) = parse_diff(&SAMPLE.join("\n"));
        assert_eq!(st, DiffStat { files: 2, added: 3, deleted: 2 });
        assert_eq!(lines[0].kind, LineKind::File);
        assert_eq!(lines[2].kind, LineKind::Meta); // --- a/...
        assert_eq!(lines[3].kind, LineKind::Meta); // +++ b/...
        assert_eq!(lines[4].kind, LineKind::Hunk);
        assert_eq!(lines[5].kind, LineKind::Context);
        assert_eq!(lines[7].kind, LineKind::Del); // "-- old" is indeed a deletion
        assert_eq!(lines[10].kind, LineKind::Meta);
    }

    #[test]
    fn empty_diff() {
        let (l, s) = parse_diff("");
        assert!(l.is_empty());
        assert_eq!(s.summary(), "0 file(s), +0 -0");
    }

    #[test]
    fn render_truncates_and_sanitizes() {
        let (l, _) = parse_diff("diff --git a/x b/x\n@@ -1 +1 @@\n+\x1b[31mred\n+b\n");
        let r = render(&l, 3);
        assert!(r.starts_with("== a/x b/x\n"));
        assert!(!r.contains('\x1b'));
        assert!(r.ends_with("… 1 more line(s)\n"));
    }
}
