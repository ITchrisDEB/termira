//! Traceability check for vendored code (replaces the old shell script).
//!
//! Each vendored file starts with a `// [termira] File taken …` block; it must contain the
//! lines "Upstream commit", "Original license", and "Changes for termira", and its name
//! must appear in VENDORED.md.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

pub fn workspace_root() -> PathBuf {
    let here = Path::new(env!("CARGO_MANIFEST_DIR"));
    here.parent().and_then(Path::parent).map(Path::to_path_buf).unwrap_or_else(|| PathBuf::from("."))
}

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            if p.file_name().is_some_and(|n| n == "target" || n == ".git") {
                continue;
            }
            rust_files(&p, out);
        } else if p.extension().is_some_and(|x| x == "rs") {
            out.push(p);
        }
    }
}

const MARKER: &str = "// [termira] File taken";
const REQUIRED: [&str; 3] = ["Upstream commit", "Original license", "Changes for termira"];

/// Return the problems found for one source file.
pub fn problems(content: &str, file_name: &str, vendored_md: &str) -> Vec<String> {
    if !content.starts_with(MARKER) {
        return vec![];
    }
    let head: String = content.lines().take(10).collect::<Vec<_>>().join("\n");
    let mut out = Vec::new();
    for k in REQUIRED {
        if !head.contains(k) {
            out.push(format!("{file_name}: incomplete header ({k})"));
        }
    }
    if !vendored_md.contains(file_name) {
        out.push(format!("{file_name}: missing from VENDORED.md"));
    }
    out
}

pub fn check(root: &Path) -> ExitCode {
    let vendored_md = std::fs::read_to_string(root.join("VENDORED.md")).unwrap_or_default();
    let mut files = Vec::new();
    rust_files(&root.join("crates"), &mut files);
    let mut bad = 0;
    let mut seen = 0;
    for f in files {
        let Ok(content) = std::fs::read_to_string(&f) else { continue };
        if content.starts_with(MARKER) {
            seen += 1;
        }
        let name = f.file_name().and_then(|n| n.to_str()).unwrap_or("");
        for p in problems(&content, name, &vendored_md) {
            eprintln!("{p}");
            bad += 1;
        }
    }
    if bad == 0 {
        println!("{seen} vendored files; headers and VENDORED.md agree");
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GOOD: &str = "// [termira] File taken from project x\n// Upstream commit: abc\n// Original license: MIT\n// Changes for termira: none.\n";

    #[test]
    fn complete_header_passes() {
        assert!(problems(GOOD, "cell.rs", "| cell.rs |").is_empty());
    }

    #[test]
    fn missing_pieces_are_reported() {
        let p = problems("// [termira] File taken from project x\n", "cell.rs", "");
        assert_eq!(p.len(), 4);
    }

    #[test]
    fn ordinary_files_are_ignored() {
        assert!(problems("fn main() {}", "main.rs", "").is_empty());
    }
}
