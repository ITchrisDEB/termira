//! Import report: what was converted, approximated, or has no match.

use std::fmt::Write as _;

/// Fate of a key from the source file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    /// Translated exactly.
    Converted,
    /// Translated with a loss or a value conversion.
    Approximated,
    /// No match in termira: ignored.
    Unmapped,
}

impl Status {
    pub fn label(self) -> &'static str {
        match self {
            Status::Converted => "converted",
            Status::Approximated => "approximated",
            Status::Unmapped => "unmapped",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    pub status: Status,
    /// Key (or directive) from the source file.
    pub key: String,
    /// Readable explanation: resulting value, reason for the approximation, and so on.
    pub detail: String,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Report {
    /// Name of the source format (`alacritty`, `ghostty`...).
    pub source: String,
    pub entries: Vec<Entry>,
}

impl Report {
    pub fn new(source: &str) -> Report {
        Report { source: source.to_string(), entries: vec![] }
    }
    fn push(&mut self, status: Status, key: &str, detail: impl Into<String>) {
        self.entries.push(Entry { status, key: key.to_string(), detail: detail.into() });
    }
    pub fn converted(&mut self, key: &str, detail: impl Into<String>) {
        self.push(Status::Converted, key, detail);
    }
    pub fn approximated(&mut self, key: &str, detail: impl Into<String>) {
        self.push(Status::Approximated, key, detail);
    }
    pub fn unmapped(&mut self, key: &str, detail: impl Into<String>) {
        self.push(Status::Unmapped, key, detail);
    }
    pub fn count(&self, s: Status) -> usize {
        self.entries.iter().filter(|e| e.status == s).count()
    }
    pub fn of(&self, s: Status) -> impl Iterator<Item = &Entry> {
        self.entries.iter().filter(move |e| e.status == s)
    }
    pub fn has(&self, s: Status, key: &str) -> bool {
        self.entries.iter().any(|e| e.status == s && e.key == key)
    }
    /// Warnings "to read": everything that was not converted exactly.
    pub fn warnings(&self) -> Vec<String> {
        self.entries
            .iter()
            .filter(|e| e.status != Status::Converted)
            .map(|e| format!("{} `{}`: {}", e.status.label(), e.key, e.detail))
            .collect()
    }
    /// Text report in three sections.
    pub fn render(&self) -> String {
        let mut out = String::new();
        let _ = writeln!(out, "Import report ({})", self.source);
        for s in [Status::Converted, Status::Approximated, Status::Unmapped] {
            let _ = writeln!(out, "\n{} ({}):", s.label(), self.count(s));
            for e in self.of(s) {
                let _ = writeln!(out, "  {:<28} {}", e.key, e.detail);
            }
        }
        out
    }
}
