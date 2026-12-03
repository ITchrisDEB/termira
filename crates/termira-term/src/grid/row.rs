// [termira] File taken from the alacritty_terminal 0.26.0 project (https://github.com/alacritty/alacritty, alacritty_terminal directory)
// Upstream commit: 94e7c8874e526b1e67b349d9ba30ddf81669119e
// Original license: Apache-2.0 (see third_party/ and VENDORED.md)
// Copyright The Alacritty Project Contributors
// Changes for termira: serde removed; packable history lines (`packed` field, see pack.rs).
// This file keeps its original license; the rest of the project is under the MIT license.

//! Defines the Row type which makes up lines in the grid.

use std::cmp::{max, min};
use std::mem;
use std::ops::{Index, IndexMut, Range, RangeFrom, RangeFull, RangeTo, RangeToInclusive};
use std::{ptr, slice};

#[cfg(feature = "serde")]
use serde::{Deserialize, Serialize};

use crate::grid::GridCell;
use crate::grid::pack::{Packable, get_varint, put_varint};
use crate::index::Column;
use crate::term::cell::ResetDiscriminant;

/// A row in the grid.
#[derive(Default, Clone, Debug)]
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
pub struct Row<T> {
    inner: Vec<T>,

    /// Maximum number of occupied entries.
    ///
    /// This is the upper bound on the number of elements in the row, which have been modified
    /// since the last reset. All cells after this point are guaranteed to be equal.
    pub(crate) occ: usize,

    /// Packed history line (see `grid/pack.rs`). When this field is present, `inner` is
    /// empty and only `Storage` knows how to expand it: the rest of the code never sees a packed line.
    pub(crate) packed: Option<Box<[u8]>>,

    /// Line size (VT100): 0 normal, 1 double width (DECDWL), 2 top half and 3 bottom half of double height (DECDHL).
    /// Reset to 0 when the line is cleared; not kept in the packed history.
    pub line_size: u8,
}

/// Maximum number of cell buffers kept for reuse by expanded lines.
pub(crate) const POOL_MAX: usize = 64;

impl<T: Packable> PartialEq for Row<T> {
    fn eq(&self, other: &Self) -> bool {
        if self.packed.is_none() && other.packed.is_none() {
            return self.inner == other.inner;
        }
        let a = if self.packed.is_some() { self.decoded() } else { self.clone() };
        let b = if other.packed.is_some() { other.decoded() } else { other.clone() };
        a.inner == b.inner
    }
}

impl<T: Packable> Row<T> {
    /// Packed blank line: costs only a few bytes until it is first used.
    pub(crate) fn blank(columns: usize) -> Row<T> {
        let mut blob = Vec::with_capacity(2);
        put_varint(&mut blob, columns);
        put_varint(&mut blob, 0);
        Row { inner: Vec::new(), occ: 0, packed: Some(blob.into_boxed_slice()), line_size: 0 }
    }

    /// Packs the line when possible; the freed cell buffer joins `pool`.
    pub(crate) fn try_pack(&mut self, pool: &mut Vec<Vec<T>>) {
        if self.packed.is_some() || self.inner.is_empty() {
            return;
        }
        let cols = self.inner.len();
        let occ = min(self.occ, cols);
        let default = T::default();
        // Invariant of `occ`: every cell after `occ` is equal to the others.
        let n = if occ == cols || self.inner[occ] == default { occ } else { cols };
        let mut buf = Vec::with_capacity(n + 24);
        put_varint(&mut buf, cols);
        if n == 0 {
            put_varint(&mut buf, 0);
        } else if !T::pack(&self.inner[..n], &mut buf) {
            return;
        }
        self.packed = Some(buf.into_boxed_slice());
        let mut cells = mem::take(&mut self.inner);
        self.occ = 0;
        if pool.len() < POOL_MAX {
            // The kept buffer is full width and entirely default: `fresh` serves it as is.
            for c in &mut cells[..n] {
                *c = T::default();
            }
            pool.push(cells);
        }
    }

    /// Replaces a packed line with a full-width blank line, without decoding its contents
    /// (the line is about to be cleared anyway).
    pub(crate) fn fresh(&mut self, pool: &mut Vec<Vec<T>>) {
        let Some(blob) = self.packed.take() else { return };
        let cols = get_varint(&blob, &mut 0);
        let mut cells = pool.pop().unwrap_or_default();
        if cells.len() != cols {
            cells.clear();
            cells.resize_with(cols, T::default);
        }
        self.inner = cells;
        self.occ = 0;
    }

    /// Expands a packed line to full width (no effect otherwise).
    pub(crate) fn revive(&mut self, pool: &mut Vec<Vec<T>>) {
        let Some(blob) = self.packed.take() else { return };
        let mut pos = 0;
        let cols = get_varint(&blob, &mut pos);
        let n = get_varint(&blob, &mut pos);
        let mut cells = pool.pop().unwrap_or_default();
        cells.clear();
        T::unpack(&blob[pos..], n, &mut cells);
        cells.resize_with(cols, T::default);
        self.inner = cells;
        self.occ = n;
    }

    /// Expanded copy of a packed line.
    pub(crate) fn decoded(&self) -> Row<T> {
        let mut row = self.clone();
        row.revive(&mut Vec::new());
        row
    }
}

impl<T: Default> Row<T> {
    /// Create a new terminal row.
    ///
    /// Ideally the `template` should be `Copy` in all performance sensitive scenarios.
    pub fn new(columns: usize) -> Row<T> {
        debug_assert!(columns >= 1);

        let mut inner: Vec<T> = Vec::with_capacity(columns);

        // This is a slightly optimized version of `std::vec::Vec::resize`.
        unsafe {
            let mut ptr = inner.as_mut_ptr();

            for _ in 1..columns {
                ptr::write(ptr, T::default());
                ptr = ptr.offset(1);
            }
            ptr::write(ptr, T::default());

            inner.set_len(columns);
        }

        Row { inner, occ: 0, packed: None, line_size: 0 }
    }

    /// Increase the number of columns in the row.
    #[inline]
    pub fn grow(&mut self, columns: usize) {
        if self.inner.len() >= columns {
            return;
        }

        self.inner.resize_with(columns, T::default);
    }

    /// Reduce the number of columns in the row.
    ///
    /// This will return all non-empty cells that were removed.
    pub fn shrink(&mut self, columns: usize) -> Option<Vec<T>>
    where
        T: GridCell,
    {
        if self.inner.len() <= columns {
            return None;
        }

        // Split off cells for a new row.
        let mut new_row = self.inner.split_off(columns);
        let index = new_row.iter().rposition(|c| !c.is_empty()).map_or(0, |i| i + 1);
        new_row.truncate(index);

        self.occ = min(self.occ, columns);

        if new_row.is_empty() { None } else { Some(new_row) }
    }

    /// Reset all cells in the row to the `template` cell.
    #[inline]
    pub fn reset<D>(&mut self, template: &T)
    where
        T: ResetDiscriminant<D> + GridCell,
        D: PartialEq,
    {
        debug_assert!(!self.inner.is_empty());

        // Mark all cells as dirty if template cell changed.
        let len = self.inner.len();
        if self.inner[len - 1].discriminant() != template.discriminant() {
            self.occ = len;
        }

        // Reset every dirty cell in the row.
        for item in &mut self.inner[0..self.occ] {
            item.reset(template);
        }

        self.occ = 0;
        self.line_size = 0;
    }
}

#[allow(clippy::len_without_is_empty)]
impl<T> Row<T> {
    #[inline]
    pub fn from_vec(vec: Vec<T>, occ: usize) -> Row<T> {
        Row { inner: vec, occ, packed: None, line_size: 0 }
    }

    #[inline]
    pub fn len(&self) -> usize {
        match &self.packed {
            Some(blob) => get_varint(blob, &mut 0),
            None => self.inner.len(),
        }
    }

    #[inline]
    pub fn last(&self) -> Option<&T> {
        self.inner.last()
    }

    #[inline]
    pub fn last_mut(&mut self) -> Option<&mut T> {
        self.occ = self.inner.len();
        self.inner.last_mut()
    }

    #[inline]
    pub fn append(&mut self, vec: &mut Vec<T>)
    where
        T: GridCell,
    {
        self.occ += vec.len();
        self.inner.append(vec);
    }

    #[inline]
    pub fn append_front(&mut self, mut vec: Vec<T>) {
        self.occ += vec.len();

        vec.append(&mut self.inner);
        self.inner = vec;
    }

    /// Check if all cells in the row are empty.
    #[inline]
    pub fn is_clear(&self) -> bool
    where
        T: GridCell,
    {
        self.inner.iter().all(GridCell::is_empty)
    }

    #[inline]
    pub fn front_split_off(&mut self, at: usize) -> Vec<T> {
        self.occ = self.occ.saturating_sub(at);

        let mut split = self.inner.split_off(at);
        std::mem::swap(&mut split, &mut self.inner);
        split
    }
}

impl<'a, T> IntoIterator for &'a Row<T> {
    type IntoIter = slice::Iter<'a, T>;
    type Item = &'a T;

    #[inline]
    fn into_iter(self) -> slice::Iter<'a, T> {
        self.inner.iter()
    }
}

impl<'a, T> IntoIterator for &'a mut Row<T> {
    type IntoIter = slice::IterMut<'a, T>;
    type Item = &'a mut T;

    #[inline]
    fn into_iter(self) -> slice::IterMut<'a, T> {
        self.occ = self.len();
        self.inner.iter_mut()
    }
}

impl<T> Index<Column> for Row<T> {
    type Output = T;

    #[inline]
    fn index(&self, index: Column) -> &T {
        &self.inner[index.0]
    }
}

impl<T> IndexMut<Column> for Row<T> {
    #[inline]
    fn index_mut(&mut self, index: Column) -> &mut T {
        self.occ = max(self.occ, *index + 1);
        &mut self.inner[index.0]
    }
}

impl<T> Index<Range<Column>> for Row<T> {
    type Output = [T];

    #[inline]
    fn index(&self, index: Range<Column>) -> &[T] {
        &self.inner[(index.start.0)..(index.end.0)]
    }
}

impl<T> IndexMut<Range<Column>> for Row<T> {
    #[inline]
    fn index_mut(&mut self, index: Range<Column>) -> &mut [T] {
        self.occ = max(self.occ, *index.end);
        &mut self.inner[(index.start.0)..(index.end.0)]
    }
}

impl<T> Index<RangeTo<Column>> for Row<T> {
    type Output = [T];

    #[inline]
    fn index(&self, index: RangeTo<Column>) -> &[T] {
        &self.inner[..(index.end.0)]
    }
}

impl<T> IndexMut<RangeTo<Column>> for Row<T> {
    #[inline]
    fn index_mut(&mut self, index: RangeTo<Column>) -> &mut [T] {
        self.occ = max(self.occ, *index.end);
        &mut self.inner[..(index.end.0)]
    }
}

impl<T> Index<RangeFrom<Column>> for Row<T> {
    type Output = [T];

    #[inline]
    fn index(&self, index: RangeFrom<Column>) -> &[T] {
        &self.inner[(index.start.0)..]
    }
}

impl<T> IndexMut<RangeFrom<Column>> for Row<T> {
    #[inline]
    fn index_mut(&mut self, index: RangeFrom<Column>) -> &mut [T] {
        self.occ = self.len();
        &mut self.inner[(index.start.0)..]
    }
}

impl<T> Index<RangeFull> for Row<T> {
    type Output = [T];

    #[inline]
    fn index(&self, _: RangeFull) -> &[T] {
        &self.inner[..]
    }
}

impl<T> IndexMut<RangeFull> for Row<T> {
    #[inline]
    fn index_mut(&mut self, _: RangeFull) -> &mut [T] {
        self.occ = self.len();
        &mut self.inner[..]
    }
}

impl<T> Index<RangeToInclusive<Column>> for Row<T> {
    type Output = [T];

    #[inline]
    fn index(&self, index: RangeToInclusive<Column>) -> &[T] {
        &self.inner[..=(index.end.0)]
    }
}

impl<T> IndexMut<RangeToInclusive<Column>> for Row<T> {
    #[inline]
    fn index_mut(&mut self, index: RangeToInclusive<Column>) -> &mut [T] {
        self.occ = max(self.occ, *index.end + 1);
        &mut self.inner[..=(index.end.0)]
    }
}
