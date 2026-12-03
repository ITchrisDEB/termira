// Code written for termira (MIT license): the time each line was first written (per-line timestamps).
//
// A line is stamped when the first character lands on it, keyed by its stable row id (`scrolled_total + Line`, the
// same id as the OSC 133 marks). The alternate screen is not stamped. Limit: after a reflow (resize) the ids of
// the lines that moved are not recomputed, so times may shift by a few lines until they scroll out.

use std::collections::VecDeque;

use super::Term;
use crate::term::TermMode;

/// Maximum number of lines remembered (the scrollback is shorter in practice).
const MAX_LINES: usize = 100_000;

/// Write times, indexed from row id `first`; 0 = never written.
#[derive(Debug, Default)]
pub(super) struct LineTimes {
    first: i64,
    times: VecDeque<u64>,
    /// Row id stamped last: the next character on the same row costs one comparison.
    last: Option<i64>,
}

impl LineTimes {
    fn stamp(&mut self, row: i64, now: impl FnOnce() -> u64) {
        if self.last == Some(row) {
            return;
        }
        self.last = Some(row);
        if self.times.is_empty() {
            self.first = row;
        }
        if row < self.first {
            return;
        }
        let i = (row - self.first) as usize;
        if i >= MAX_LINES * 2 {
            // Ids jumped (clear, reset): start over.
            self.times.clear();
            self.first = row;
            self.times.push_back(now());
            return;
        }
        while self.times.len() <= i {
            self.times.push_back(0);
        }
        if self.times[i] == 0 {
            self.times[i] = now();
        }
        while self.times.len() > MAX_LINES {
            self.times.pop_front();
            self.first += 1;
        }
    }

    fn get(&self, row: i64) -> Option<u64> {
        let i = usize::try_from(row.checked_sub(self.first)?).ok()?;
        self.times.get(i).copied().filter(|t| *t > 0)
    }
}

fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

impl<T> Term<T> {
    /// Records the write time of the line under the cursor (first character only).
    pub(super) fn stamp_cursor_line(&mut self) {
        if self.mode.contains(TermMode::ALT_SCREEN) {
            return;
        }
        let row = self.grid.scrolled_total as i64 + self.grid.cursor.point.line.0 as i64;
        self.line_times.stamp(row, now_ms);
    }

    /// Time (milliseconds since the Unix epoch) at which the line `row` (`scrolled_total + Line`) was first written.
    pub fn line_time(&self, row: i64) -> Option<u64> {
        self.line_times.get(row)
    }

    #[cfg(test)]
    pub(super) fn stamp_at(&mut self, row: i64, ms: u64) {
        self.line_times.stamp(row, || ms);
    }
}
