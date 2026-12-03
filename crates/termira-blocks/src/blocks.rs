//! View of a `Term`'s blocks: list, point -> block, copy, navigation.

use crate::model::{scan, Block, BlockId, BlockStatus, Pt};
use crate::text::{available_rows, extract, live_point, Extract, TextLine};
use std::collections::HashMap;
use termira_term::index::Line;
use termira_term::term::{Term, TermMode};

/// What is copied from a block.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CopyKind {
    Command,
    Output,
    /// Command, newline, output.
    Both,
}

/// Why an operation on a block could not complete.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlockError {
    NotFound,
    /// The shell does not emit OSC 133 (no marks): the caller must fall back to classic selection.
    NoIntegration,
    /// No mark `B` (nor `A` to fall back on): command text unknown.
    NoCommand,
    /// The command has not (yet) started producing output.
    NoOutput,
    /// All of the requested text has scrolled out of the scrollback.
    Scrolled,
}

impl std::fmt::Display for BlockError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            BlockError::NotFound => "block not found",
            BlockError::NoIntegration => "the shell does not emit OSC 133 marks",
            BlockError::NoCommand => "command text unknown (mark B missing)",
            BlockError::NoOutput => "no output",
            BlockError::Scrolled => "text has scrolled out of the scrollback",
        })
    }
}

impl std::error::Error for BlockError {}

/// Observed quality of shell integration.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Integration {
    /// No marks: shell without integration (or every mark has scrolled out of the scrollback).
    None,
    /// Marks present but incomplete (no `A`, `B`, or `D` on at least one block).
    Partial,
    Full,
}

/// Navigation direction.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dir {
    Prev,
    Next,
}

/// Snapshot of a terminal's blocks, with access to the text.
pub struct Blocks<'a, T> {
    pub(crate) term: &'a Term<T>,
    pub(crate) list: Vec<Block>,
    pub(crate) now_ms: u64,
    /// Command text known from elsewhere (title set by the shell before `C`): fallback when the `B`..`C` region is empty.
    pub(crate) hints: Option<&'a HashMap<BlockId, String>>,
}

impl<'a, T> Blocks<'a, T> {
    pub fn new(term: &'a Term<T>) -> Self {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0);
        Self::with_now(term, now)
    }

    /// Variant where the current time is supplied (durations of running commands, tests).
    pub fn with_now(term: &'a Term<T>, now_ms: u64) -> Self {
        let list = scan(&term.marks, live_point(term));
        Blocks { term, list, now_ms, hints: None }
    }

    pub fn now_ms(&self) -> u64 {
        self.now_ms
    }

    /// Supplies fallback command texts (per block): used when the `B`..`C` region is empty, for example
    /// with powerlevel10k's transient prompt, which rewrites the input line before `C`.
    pub fn with_hints(mut self, hints: &'a HashMap<BlockId, String>) -> Self {
        self.hints = Some(hints);
        self
    }

    /// Every block, including abandoned prompts and prompts being typed.
    pub fn all(&self) -> &[Block] {
        &self.list
    }

    /// Blocks whose command was launched.
    pub fn commands(&self) -> impl Iterator<Item = &Block> {
        self.list.iter().filter(|b| b.is_command())
    }

    pub fn get(&self, id: BlockId) -> Option<&Block> {
        self.list.iter().find(|b| b.id == id)
    }

    /// Last block whose command was launched.
    pub fn last_command(&self) -> Option<&Block> {
        self.commands().last()
    }

    pub fn integration(&self) -> Integration {
        if self.term.marks.is_empty() || self.list.is_empty() {
            return Integration::None;
        }
        let incomplete = self.list.iter().enumerate().any(|(i, b)| {
            b.partial
                || (b.is_command() && b.input.is_none())
                || (b.is_command() && b.end.is_none() && i + 1 != self.list.len())
        });
        if incomplete { Integration::Partial } else { Integration::Full }
    }

    /// The alternate screen is shown: visible rows belong to no block.
    pub fn in_alt_screen(&self) -> bool {
        self.term.mode().contains(TermMode::ALT_SCREEN)
    }

    /// Block containing the stable row identifier `row`.
    pub fn at_row(&self, row: i64) -> Option<&Block> {
        let i = self.list.partition_point(|b| b.rows().0 <= row);
        let b = self.list.get(i.checked_sub(1)?)?;
        b.contains_row(row).then_some(b)
    }

    /// Block under a row of the primary grid (grid numbering: negative = history).
    /// `None` if the alternate screen is shown (its rows are not in the blocks).
    pub fn at_line(&self, line: Line) -> Option<&Block> {
        if self.in_alt_screen() {
            return None;
        }
        self.at_row(self.term.primary_grid().scrolled_total as i64 + line.0 as i64)
    }

    /// Stable identifier of a primary-grid row.
    pub fn row_of(&self, line: Line) -> i64 {
        self.term.primary_grid().scrolled_total as i64 + line.0 as i64
    }

    /// Grid row corresponding to a stable identifier, if it is still in the scrollback.
    pub fn line_of(&self, row: i64) -> Option<Line> {
        let (top, bottom) = available_rows(self.term);
        (row >= top && row <= bottom).then(|| Line((row - self.term.primary_grid().scrolled_total as i64) as i32))
    }

    fn require_integration(&self) -> Result<(), BlockError> {
        if self.list.is_empty() { Err(BlockError::NoIntegration) } else { Ok(()) }
    }

    pub(crate) fn command_span(&self, b: &Block) -> Option<(Pt, Pt)> {
        match (b.input, b.output, b.prompt) {
            (Some(i), Some(o), _) => Some((i.pt, o.pt)),
            (Some(i), None, _) => Some((i.pt, b.close)),
            (None, Some(o), Some(p)) => Some((p.pt, o.pt)), // fallback: prompt included
            _ => None,
        }
    }

    pub(crate) fn command_extract(&self, b: &Block) -> Result<Extract, BlockError> {
        self.require_integration()?;
        let (s, e) = self.command_span(b).ok_or(BlockError::NoCommand)?;
        let ex = extract(self.term, s, e);
        if ex.lines.iter().any(|l| !l.text.trim().is_empty()) {
            return Ok(ex);
        }
        // Empty `B`..`C` region (input line rewritten by the prompt): fallback.
        let text = |t: String, row| Extract { lines: vec![TextLine { row, text: t }], truncated: ex.truncated };
        if let Some(h) = self.hints.and_then(|h| h.get(&b.id)).filter(|h| !h.trim().is_empty()) {
            return Ok(text(h.trim().to_string(), b.first.row));
        }
        if let (Some(p), Some(o)) = (b.prompt, b.output) {
            // Last resort: last non-empty row between `A` and `C` (also contains the prompt).
            let all = extract(self.term, p.pt, o.pt);
            if let Some(l) = all.lines.iter().rev().find(|l| !l.text.trim().is_empty()) {
                return Ok(text(l.text.clone(), l.row));
            }
        }
        Ok(ex)
    }

    pub(crate) fn output_extract(&self, b: &Block) -> Result<Extract, BlockError> {
        self.require_integration()?;
        let o = b.output.ok_or(BlockError::NoOutput)?;
        Ok(extract(self.term, o.pt, b.close))
    }

    /// Text of the typed command. Without mark `B`, fallback: prompt text included (from `A` to `C`).
    pub fn command_text(&self, id: BlockId) -> Result<String, BlockError> {
        self.require_integration()?;
        let b = self.get(id).ok_or(BlockError::NotFound)?;
        // The line the shell sent with mark C is the reliable source: rereading the screen fails when the
        // theme redraws the prompt (powerlevel10k “transient prompt”).
        if let Some(t) = b.output.and_then(|o| self.term.cmdline_at(o.time_ms)) {
            return Ok(t.trim().to_string());
        }
        let ex = self.command_extract(b)?;
        if ex.truncated && ex.lines.is_empty() {
            return Err(BlockError::Scrolled);
        }
        Ok(ex.text().trim().to_string())
    }

    /// Output text (empty if the command displayed nothing).
    pub fn output_text(&self, id: BlockId) -> Result<String, BlockError> {
        self.require_integration()?;
        let b = self.get(id).ok_or(BlockError::NotFound)?;
        let ex = self.output_extract(b)?;
        if ex.truncated && ex.lines.is_empty() {
            return Err(BlockError::Scrolled);
        }
        Ok(ex.text())
    }

    /// Text to copy to the clipboard.
    pub fn copy(&self, id: BlockId, kind: CopyKind) -> Result<String, BlockError> {
        match kind {
            CopyKind::Command => self.command_text(id),
            CopyKind::Output => self.output_text(id),
            CopyKind::Both => {
                let c = self.command_text(id)?;
                match self.output_text(id) {
                    Ok(o) if !o.is_empty() => Ok(format!("{c}\n{o}")),
                    Ok(_) | Err(BlockError::NoOutput) => Ok(c),
                    Err(e) => Err(e),
                }
            }
        }
    }

    /// Is the block's text incomplete because its start has scrolled out of the scrollback?
    pub fn is_truncated(&self, id: BlockId) -> bool {
        let Some(b) = self.get(id) else { return false };
        let (top, _) = available_rows(self.term);
        b.first.row <= top && b.partial
    }

    /// Neighbor of a given block among launched commands, filtered by `pred`.
    pub fn step(&self, from: BlockId, dir: Dir, pred: impl Fn(&Block) -> bool) -> Option<&Block> {
        let cur = self.get(from)?.index;
        let ok = |b: &&Block| b.is_command() && pred(b);
        match dir {
            Dir::Prev => self.list[..cur].iter().rev().find(ok),
            Dir::Next => self.list[cur + 1..].iter().find(ok),
        }
    }

    /// Navigation from a row (for example the top of the view): previous/next block strictly
    /// before/after the block containing `row` (or before/after the row if it is outside every block).
    pub fn step_from_row(&self, row: i64, dir: Dir, pred: impl Fn(&Block) -> bool) -> Option<&Block> {
        let ok = |b: &&Block| b.is_command() && pred(b);
        match dir {
            Dir::Prev => {
                let lim = self.at_row(row).map_or(row, |b| b.rows().0);
                self.list.iter().rev().filter(ok).find(|b| b.rows().0 < lim)
            }
            Dir::Next => {
                let lim = self.at_row(row).map_or(row, |b| b.rows().1);
                self.list.iter().filter(ok).find(|b| b.rows().0 > lim)
            }
        }
    }

    pub fn prev(&self, id: BlockId) -> Option<&Block> {
        self.step(id, Dir::Prev, |_| true)
    }

    pub fn next(&self, id: BlockId) -> Option<&Block> {
        self.step(id, Dir::Next, |_| true)
    }

    /// Previous/next failed block.
    pub fn step_failed(&self, from: BlockId, dir: Dir) -> Option<&Block> {
        self.step(from, dir, |b| b.status.gutter() == crate::model::Gutter::Failure)
    }

    /// Status of a block (shortcut for the gutter).
    pub fn status(&self, id: BlockId) -> Option<BlockStatus> {
        self.get(id).map(|b| b.status)
    }
}
