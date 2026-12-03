//! Sharing a block: export as plain text or Markdown.

use crate::blocks::{BlockError, Blocks};
use crate::book::BlockBook;
use crate::model::{Block, BlockId, BlockStatus};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExportOptions {
    pub include_output: bool,
    /// Keeps at most this many output lines (start and end); the middle becomes “ … N lines omitted ”.
    pub max_output_lines: Option<usize>,
    /// Status and duration line.
    pub include_meta: bool,
    /// Label and annotations (requires a [`BlockBook`]).
    pub include_notes: bool,
}

impl Default for ExportOptions {
    fn default() -> Self {
        ExportOptions { include_output: true, max_output_lines: None, include_meta: true, include_notes: true }
    }
}

/// Human-readable duration: `250 ms`, `1.2 s`, `2 min 03 s`.
pub fn format_duration(ms: u64) -> String {
    if ms < 1000 {
        format!("{ms} ms")
    } else if ms < 60_000 {
        format!("{}.{} s", ms / 1000, (ms % 1000) / 100)
    } else {
        format!("{} min {:02} s", ms / 60_000, (ms % 60_000) / 1000)
    }
}

fn status_text(b: &Block) -> String {
    match b.status {
        BlockStatus::Failed(c) => format!("failed (code {c})"),
        BlockStatus::Succeeded => "succeeded (code 0)".to_string(),
        s => s.label().to_string(),
    }
}

/// Cuts in the middle if the output exceeds `max` lines.
fn clip(output: &str, max: Option<usize>) -> String {
    let Some(max) = max else { return output.to_string() };
    let lines: Vec<&str> = output.split('\n').collect();
    if lines.len() <= max {
        return output.to_string();
    }
    let head = max.div_ceil(2);
    let tail = max - head;
    let omitted = lines.len() - head - tail;
    let mut v: Vec<String> = lines[..head].iter().map(|s| s.to_string()).collect();
    v.push(format!("… {omitted} lines omitted"));
    v.extend(lines[lines.len() - tail..].iter().map(|s| s.to_string()));
    v.join("\n")
}

/// Markdown fence long enough not to be closed by the content.
fn fence_for(content: &str) -> String {
    let mut longest = 0;
    let mut run = 0;
    for c in content.chars() {
        if c == '`' {
            run += 1;
            longest = longest.max(run);
        } else {
            run = 0;
        }
    }
    "`".repeat((longest + 1).max(3))
}

struct Parts {
    command: String,
    output: Option<String>,
    meta: Option<String>,
    label: Option<String>,
    notes: Vec<String>,
}

impl<T> Blocks<'_, T> {
    fn parts(&self, id: BlockId, book: Option<&BlockBook>, o: &ExportOptions) -> Result<Parts, BlockError> {
        let b = self.get(id).ok_or(BlockError::NotFound)?;
        let command = self.command_text(id)?;
        let output = if o.include_output && b.is_command() {
            let t = self.output_text(id)?;
            (!t.is_empty()).then(|| clip(&t, o.max_output_lines))
        } else {
            None
        };
        let meta = o.include_meta.then(|| {
            let mut s = status_text(b);
            if let Some(d) = b.duration_ms(self.now_ms()) {
                s.push_str(&format!(", duration {}", format_duration(d)));
            }
            s
        });
        let (label, notes) = match (o.include_notes, book) {
            (true, Some(bk)) => (bk.label(id).map(str::to_string), bk.notes(id).to_vec()),
            _ => (None, Vec::new()),
        };
        Ok(Parts { command, output, meta, label, notes })
    }

    /// Plain-text export: `$ command`, output, then `[status]` and annotations.
    pub fn export_text(&self, id: BlockId, book: Option<&BlockBook>, o: &ExportOptions) -> Result<String, BlockError> {
        let p = self.parts(id, book, o)?;
        let mut s = String::new();
        if let Some(l) = &p.label {
            s.push_str(&format!("# {l}\n"));
        }
        for (i, line) in p.command.split('\n').enumerate() {
            s.push_str(if i == 0 { "$ " } else { "> " });
            s.push_str(line);
            s.push('\n');
        }
        if let Some(out) = &p.output {
            s.push_str(out);
            s.push('\n');
        }
        if let Some(m) = &p.meta {
            s.push_str(&format!("[{m}]\n"));
        }
        for n in &p.notes {
            s.push_str(&format!("# note: {n}\n"));
        }
        Ok(s)
    }

    /// Markdown export: title, command (code block), status, output (code block), annotations.
    pub fn export_markdown(&self, id: BlockId, book: Option<&BlockBook>, o: &ExportOptions) -> Result<String, BlockError> {
        let p = self.parts(id, book, o)?;
        let title = match &p.label {
            Some(l) => l.clone(),
            None => {
                let first = p.command.lines().next().unwrap_or("");
                let t: String = first.chars().take(80).collect();
                if first.chars().count() > 80 { format!("{t}…") } else { t }
            }
        };
        let title = title.replace('\n', " ");
        let mut s = format!("### {title}\n\n");
        let f = fence_for(&p.command);
        s.push_str(&format!("{f}sh\n{}\n{f}\n", p.command));
        if let Some(m) = &p.meta {
            s.push_str(&format!("\n*Status: {m}*\n"));
        }
        if let Some(out) = &p.output {
            let f = fence_for(out);
            s.push_str(&format!("\n{f}text\n{out}\n{f}\n"));
        }
        for n in &p.notes {
            s.push('\n');
            for (i, l) in n.lines().enumerate() {
                s.push_str(if i == 0 { "> **Note:** " } else { "> " });
                s.push_str(l);
                s.push('\n');
            }
        }
        Ok(s)
    }

    /// Several blocks in a single Markdown document (separated by `---`); blocks that are not found or
    /// unreadable are ignored.
    pub fn export_markdown_many(&self, ids: &[BlockId], book: Option<&BlockBook>, o: &ExportOptions) -> String {
        let parts: Vec<String> = ids.iter().filter_map(|id| self.export_markdown(*id, book, o).ok()).collect();
        parts.join("\n---\n\n")
    }
}
