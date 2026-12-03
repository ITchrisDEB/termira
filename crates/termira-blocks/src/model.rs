//! Block model and construction from OSC 133 marks.
//!
//! Automaton: `A` opens a block (and closes the previous one), `B` sets the start of input, `C` the start of
//! output, `D` the end and the exit code. Any incomplete sequence (shell without `B`, without `A`, abandoned
//! prompt, lost `D`) still yields a block, with a status that says what is missing.

use termira_term::term::ShellMark;

/// Identifier of a block, stable across scrolling, reflow, and scrollback truncation.
///
/// It is derived from the arrival timestamp of the block's first mark (line numbers change
/// on reflow, the arrival time does not); `n` distinguishes blocks that arrived in the same millisecond.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct BlockId {
    pub time_ms: u64,
    pub n: u32,
}

/// Grid point: stable row identifier (`scrolled_total + Line`) and column.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Pt {
    pub row: i64,
    pub col: usize,
}

/// A mark retained in a block.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct At {
    pub pt: Pt,
    pub time_ms: u64,
}

/// State of a block.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlockStatus {
    /// Prompt displayed, command being typed (last block only).
    Editing,
    /// Output started (`C`), no `D` yet.
    Running,
    /// `D;0`.
    Succeeded,
    /// `D;n` with `n != 0`.
    Failed(i32),
    /// `D` with no exit code: finished, result unknown.
    Finished,
    /// A new prompt arrived with no `D` after output had started (shell killed, `D` lost).
    Interrupted,
    /// Prompt abandoned before execution (Ctrl-C or Enter on an empty line).
    Aborted,
}

/// Gutter badge.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Gutter {
    Success,
    Failure,
    Running,
    Neutral,
}

impl BlockStatus {
    pub fn gutter(self) -> Gutter {
        match self {
            BlockStatus::Succeeded => Gutter::Success,
            BlockStatus::Failed(_) | BlockStatus::Interrupted => Gutter::Failure,
            BlockStatus::Running => Gutter::Running,
            BlockStatus::Editing | BlockStatus::Finished | BlockStatus::Aborted => Gutter::Neutral,
        }
    }

    /// Short label.
    pub fn label(self) -> &'static str {
        match self {
            BlockStatus::Editing => "editing",
            BlockStatus::Running => "running",
            BlockStatus::Succeeded => "succeeded",
            BlockStatus::Failed(_) => "failed",
            BlockStatus::Finished => "finished",
            BlockStatus::Interrupted => "interrupted",
            BlockStatus::Aborted => "aborted",
        }
    }
}

/// A command block.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Block {
    pub id: BlockId,
    /// Rank in the full list returned by [`crate::Blocks::all`].
    pub index: usize,
    /// Mark `A` (start of the prompt).
    pub prompt: Option<At>,
    /// Mark `B` (start of input).
    pub input: Option<At>,
    /// Mark `C` (start of output).
    pub output: Option<At>,
    /// Marque `D` (fin).
    pub end: Option<At>,
    pub exit: Option<i32>,
    pub status: BlockStatus,
    /// First point of the block (the oldest mark).
    pub first: Pt,
    /// Exclusive point where the block ends: `D`, start of the next block, or the cursor for the last one.
    pub close: Pt,
    /// Mark `A` is missing: the start of the block was lost (truncated scrollback) or the shell does not emit it.
    pub partial: bool,
}

impl Block {
    /// The command was launched (output started).
    pub fn is_command(&self) -> bool {
        self.output.is_some()
    }

    /// Ended by code 130 (SIGINT), or a new prompt arrived with no `D` after output had started.
    pub fn was_interrupted(&self) -> bool {
        matches!(self.status, BlockStatus::Failed(130) | BlockStatus::Interrupted)
    }

    /// Duration in milliseconds: from `C` to `D`, or until `now_ms` if the command is still running.
    pub fn duration_ms(&self, now_ms: u64) -> Option<u64> {
        let start = self.output.as_ref()?.time_ms;
        let stop = match (&self.end, self.status) {
            (Some(e), _) => e.time_ms,
            (None, BlockStatus::Running) => now_ms,
            _ => return None,
        };
        Some(stop.saturating_sub(start))
    }

    /// Whole rows (stable identifiers) occupied by the output, bounds inclusive.
    pub fn output_rows(&self) -> Option<(i64, i64)> {
        let c = self.output?.pt;
        let first = if c.col > 0 { c.row + 1 } else { c.row };
        let last = if self.close.col == 0 { self.close.row - 1 } else { self.close.row };
        (first <= last).then_some((first, last))
    }

    /// Row range of the whole block, bounds inclusive.
    pub fn rows(&self) -> (i64, i64) {
        let last = if self.close.col == 0 { self.close.row - 1 } else { self.close.row };
        (self.first.row, last.max(self.first.row))
    }

    pub fn contains_row(&self, row: i64) -> bool {
        let (a, b) = self.rows();
        row >= a && row <= b
    }
}

fn at(m: &ShellMark) -> At {
    At { pt: Pt { row: m.row, col: m.col }, time_ms: m.time_ms }
}

#[derive(Default)]
struct Draft {
    prompt: Option<At>,
    input: Option<At>,
    output: Option<At>,
    end: Option<At>,
    exit: Option<i32>,
}

impl Draft {
    fn first(&self) -> Option<Pt> {
        [self.prompt, self.input, self.output, self.end].iter().flatten().map(|a| a.pt).min()
    }
    fn first_time(&self) -> u64 {
        [self.prompt, self.input, self.output, self.end]
            .iter()
            .flatten()
            .map(|a| a.time_ms)
            .next()
            .unwrap_or(0)
    }
}

/// Builds the block list from the marks (oldest first); `live` is the position of the
/// cursor on the primary grid, which closes the last block still open.
pub fn scan(marks: &[ShellMark], live: Pt) -> Vec<Block> {
    let mut drafts: Vec<Draft> = Vec::new();
    let mut open = false; // the last draft still accepts marks
    for m in marks {
        let a = at(m);
        match m.kind {
            b'A' => {
                drafts.push(Draft { prompt: Some(a), ..Draft::default() });
                open = true;
            }
            b'B' => {
                let fits = open && drafts.last().is_some_and(|d| d.input.is_none() && d.output.is_none());
                if !fits {
                    drafts.push(Draft::default());
                    open = true;
                }
                drafts.last_mut().unwrap().input = Some(a);
            }
            b'C' => {
                let fits = open && drafts.last().is_some_and(|d| d.output.is_none());
                if !fits {
                    drafts.push(Draft::default());
                    open = true;
                }
                drafts.last_mut().unwrap().output = Some(a);
            }
            b'D' if open => {
                let d = drafts.last_mut().unwrap();
                d.end = Some(a);
                d.exit = m.exit;
                open = false;
            }
            _ => {}
        }
    }
    let n = drafts.len();
    let mut out: Vec<Block> = Vec::with_capacity(n);
    let mut same_ms: Option<(u64, u32)> = None;
    for (i, d) in drafts.iter().enumerate() {
        let Some(first) = d.first() else { continue };
        let last = i + 1 == n;
        let next_first = drafts.get(i + 1).and_then(Draft::first);
        let close = match (d.end, next_first) {
            (Some(e), _) => e.pt,
            (None, Some(nf)) => nf,
            (None, None) => live.max(first),
        };
        let status = match (d.end, d.exit) {
            (Some(_), Some(0)) => BlockStatus::Succeeded,
            (Some(_), Some(c)) => BlockStatus::Failed(c),
            (Some(_), None) => BlockStatus::Finished,
            (None, _) if d.output.is_some() => {
                if last {
                    BlockStatus::Running
                } else {
                    BlockStatus::Interrupted
                }
            }
            (None, _) => {
                if last {
                    BlockStatus::Editing
                } else {
                    BlockStatus::Aborted
                }
            }
        };
        let t = d.first_time();
        let nth = match same_ms {
            Some((pt, k)) if pt == t => k + 1,
            _ => 0,
        };
        same_ms = Some((t, nth));
        out.push(Block {
            id: BlockId { time_ms: t, n: nth },
            index: out.len(),
            prompt: d.prompt,
            input: d.input,
            output: d.output,
            end: d.end,
            exit: d.exit,
            status,
            first,
            close,
            partial: d.prompt.is_none(),
        });
    }
    out
}
