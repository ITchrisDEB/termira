//! State chosen by the user: folding, labels, markers, annotations.
//!
//! It lives outside `Term` and is indexed by [`BlockId`] (stable across reflow and scrolling). It
//! contains no line number: a resize never desynchronizes it.

use crate::blocks::{Blocks, Dir};
use crate::model::{Block, BlockId};
use std::collections::HashMap;

/// Metadata of a block.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Meta {
    pub folded: bool,
    /// User marker (bookmark): target of “next marker”.
    pub marker: bool,
    pub label: Option<String>,
    pub notes: Vec<String>,
}

impl Meta {
    fn is_default(&self) -> bool {
        *self == Meta::default()
    }
}

#[derive(Debug, Clone, Default)]
pub struct BlockBook {
    map: HashMap<BlockId, Meta>,
}

impl BlockBook {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn meta(&self, id: BlockId) -> Option<&Meta> {
        self.map.get(&id)
    }

    fn entry(&mut self, id: BlockId) -> &mut Meta {
        self.map.entry(id).or_default()
    }

    fn tidy(&mut self, id: BlockId) {
        if self.map.get(&id).is_some_and(Meta::is_default) {
            self.map.remove(&id);
        }
    }

    /// At least one block is folded (fast path for rendering).
    pub fn has_folded(&self) -> bool {
        self.map.values().any(|m| m.folded)
    }

    pub fn is_folded(&self, id: BlockId) -> bool {
        self.map.get(&id).is_some_and(|m| m.folded)
    }

    pub fn set_folded(&mut self, id: BlockId, folded: bool) {
        self.entry(id).folded = folded;
        self.tidy(id);
    }

    /// Toggles the folded state; returns the new state.
    pub fn toggle_fold(&mut self, id: BlockId) -> bool {
        let v = !self.is_folded(id);
        self.set_folded(id, v);
        v
    }

    /// Folds (or unfolds) every finished command.
    pub fn fold_all<T>(&mut self, blocks: &Blocks<'_, T>, folded: bool) {
        for b in blocks.commands().filter(|b| b.end.is_some()) {
            self.set_folded(b.id, folded);
        }
    }

    pub fn label(&self, id: BlockId) -> Option<&str> {
        self.map.get(&id).and_then(|m| m.label.as_deref())
    }

    /// Sets the label; an empty or blank string removes it.
    pub fn set_label(&mut self, id: BlockId, label: &str) {
        let t = label.trim();
        self.entry(id).label = (!t.is_empty()).then(|| t.to_string());
        self.tidy(id);
    }

    pub fn is_marked(&self, id: BlockId) -> bool {
        self.map.get(&id).is_some_and(|m| m.marker)
    }

    pub fn set_marker(&mut self, id: BlockId, on: bool) {
        self.entry(id).marker = on;
        self.tidy(id);
    }

    pub fn toggle_marker(&mut self, id: BlockId) -> bool {
        let v = !self.is_marked(id);
        self.set_marker(id, v);
        v
    }

    pub fn notes(&self, id: BlockId) -> &[String] {
        self.map.get(&id).map_or(&[], |m| m.notes.as_slice())
    }

    /// Adds an annotation (blank text is ignored).
    pub fn add_note(&mut self, id: BlockId, note: &str) {
        let t = note.trim();
        if !t.is_empty() {
            self.entry(id).notes.push(t.to_string());
        }
    }

    /// Removes annotation `index`; `false` if it does not exist.
    pub fn remove_note(&mut self, id: BlockId, index: usize) -> bool {
        let ok = match self.map.get_mut(&id) {
            Some(m) if index < m.notes.len() => {
                m.notes.remove(index);
                true
            }
            _ => false,
        };
        self.tidy(id);
        ok
    }

    /// Marked blocks, in terminal order.
    pub fn markers<'b, T>(&self, blocks: &'b Blocks<'_, T>) -> Vec<&'b Block> {
        blocks.all().iter().filter(|b| self.is_marked(b.id)).collect()
    }

    /// Marker neighboring a row (same convention as [`Blocks::step_from_row`]).
    pub fn step_marker<'b, T>(&self, blocks: &'b Blocks<'_, T>, row: i64, dir: Dir) -> Option<&'b Block> {
        let lim = blocks.at_row(row).map_or(row, |b| if dir == Dir::Prev { b.rows().0 } else { b.rows().1 });
        let it = blocks.all().iter().filter(|b| self.is_marked(b.id));
        match dir {
            Dir::Prev => it.rev().find(|b| b.rows().0 < lim),
            Dir::Next => it.into_iter().find(|b| b.rows().0 > lim),
        }
    }

    /// Forgets metadata of blocks that have left the scrollback; returns the number removed.
    pub fn prune<T>(&mut self, blocks: &Blocks<'_, T>) -> usize {
        let n = self.map.len();
        self.map.retain(|id, _| blocks.get(*id).is_some());
        n - self.map.len()
    }

    pub fn len(&self) -> usize {
        self.map.len()
    }

    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }
}
