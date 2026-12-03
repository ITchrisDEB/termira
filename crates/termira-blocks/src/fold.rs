//! Output folding: computation of hidden rows.

use crate::blocks::Blocks;
use crate::book::BlockBook;
use crate::model::BlockId;

/// Range of hidden rows for a folded block (stable identifiers, bounds inclusive).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Hidden {
    pub id: BlockId,
    pub first_row: i64,
    pub last_row: i64,
}

impl Hidden {
    pub fn count(&self) -> usize {
        (self.last_row - self.first_row + 1) as usize
    }

    /// Replacement text shown in place of the output.
    pub fn placeholder(&self) -> String {
        match self.count() {
            1 => "▸ 1 line hidden".to_string(),
            n => format!("▸ {n} lines hidden"),
        }
    }
}

/// Hidden ranges, sorted and disjoint.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FoldMap {
    pub ranges: Vec<Hidden>,
}

impl FoldMap {
    /// Computes the ranges to hide. Only finished commands (with `D`) fold: folding a
    /// running command would hide what it is currently writing. The command stays visible; only the
    /// output is hidden.
    pub fn compute<T>(blocks: &Blocks<'_, T>, book: &BlockBook) -> FoldMap {
        let ranges = blocks
            .all()
            .iter()
            .filter(|b| b.end.is_some() && book.is_folded(b.id))
            .filter_map(|b| {
                let (first_row, last_row) = b.output_rows()?;
                Some(Hidden { id: b.id, first_row, last_row })
            })
            .collect();
        FoldMap { ranges }
    }

    fn find(&self, row: i64) -> Result<usize, usize> {
        self.ranges.binary_search_by(|h| {
            if row < h.first_row {
                std::cmp::Ordering::Greater
            } else if row > h.last_row {
                std::cmp::Ordering::Less
            } else {
                std::cmp::Ordering::Equal
            }
        })
    }

    pub fn is_hidden(&self, row: i64) -> bool {
        self.find(row).is_ok()
    }

    /// Hidden range that contains `row`.
    pub fn hidden_at(&self, row: i64) -> Option<&Hidden> {
        self.find(row).ok().map(|i| &self.ranges[i])
    }

    /// Total number of hidden rows.
    pub fn total_hidden(&self) -> usize {
        self.ranges.iter().map(Hidden::count).sum()
    }

    /// Number of hidden rows strictly before `row`.
    pub fn hidden_before(&self, row: i64) -> usize {
        self.ranges
            .iter()
            .take_while(|h| h.first_row < row)
            .map(|h| (h.last_row.min(row - 1) - h.first_row + 1) as usize)
            .sum()
    }

    /// Display rank of a row once hidden ranges are removed (`None` if it is hidden).
    /// `top` is the first row counted (for example the first row of the scrollback).
    pub fn visible_index(&self, row: i64, top: i64) -> Option<usize> {
        if self.is_hidden(row) || row < top {
            return None;
        }
        Some((row - top) as usize - (self.hidden_before(row) - self.hidden_before(top)))
    }

    /// Visible rows in `[first, last]`: hidden ranges are removed from it.
    pub fn visible_rows(&self, first: i64, last: i64) -> Vec<i64> {
        (first..=last).filter(|r| !self.is_hidden(*r)).collect()
    }
}
