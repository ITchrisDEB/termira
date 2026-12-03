//! Image placements anchored to absolute rows (stable across scrolling),
//! with z-index, virtual placements, and relative placements (parent/child).

use std::collections::BTreeMap;

use crate::sink::Geometry;

/// Maximum depth of a parent chain.
pub const MAX_PARENT_DEPTH: usize = 8;

/// Key of a placement: image, placement id, and origin of the id
/// (`auto`: assigned by the terminal when `p=` is absent).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PlacementKey {
    pub image: u32,
    pub auto: bool,
    pub id: u32,
}

/// Errors resolving a parent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParentError {
    ImageNotFound,
    PlacementNotFound,
    SelfParent,
    Cycle,
    TooDeep,
}

/// A placement. `row`/`col` are the origin cell (for a relative placement, the effective
/// position is computed with [`PlacementTable::position`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Placement {
    pub key: PlacementKey,
    /// Absolute anchor row.
    pub row: i64,
    pub col: u32,
    /// Offset in pixels within the origin cell.
    pub x_off: u32,
    pub y_off: u32,
    /// Source rectangle in pixels (width or height 0 = up to the edge).
    pub src_x: u32,
    pub src_y: u32,
    pub src_w: u32,
    pub src_h: u32,
    /// Occupied cells, computed at creation (never 0).
    pub cols: u32,
    pub rows: u32,
    pub z: i32,
    /// Virtual placement (`U=1`): tracked but not positioned on the grid.
    pub virtual_: bool,
    /// Parent (relative placement) and cell offset relative to it.
    pub parent: Option<PlacementKey>,
    pub dh: i32,
    pub dv: i32,
    pub(crate) seq: u64,
}

impl Placement {
    pub fn new(key: PlacementKey, row: i64, col: u32) -> Placement {
        Placement {
            key,
            row,
            col,
            x_off: 0,
            y_off: 0,
            src_x: 0,
            src_y: 0,
            src_w: 0,
            src_h: 0,
            cols: 1,
            rows: 1,
            z: 0,
            virtual_: false,
            parent: None,
            dh: 0,
            dv: 0,
            seq: 0,
        }
    }
}

/// Computes the cell size of a placement. `want_cols`/`want_rows` at 0 = automatic;
/// if only one is given, the other keeps the source aspect ratio.
#[allow(clippy::too_many_arguments)]
pub fn grid_size(
    img_w: u32,
    img_h: u32,
    src: (u32, u32, u32, u32),
    offs: (u32, u32),
    want: (u32, u32),
    geom: &Geometry,
) -> (u32, u32) {
    let (cw, ch) = geom.cell();
    let sx = src.0.min(img_w);
    let sy = src.1.min(img_h);
    let w = if src.2 == 0 { img_w - sx } else { src.2.min(img_w - sx) }.max(1) as u64;
    let h = if src.3 == 0 { img_h - sy } else { src.3.min(img_h - sy) }.max(1) as u64;
    let (cw, ch) = (cw as u64, ch as u64);
    let cl = |v: u64| v.clamp(1, 1 << 20) as u32;
    match want {
        (0, 0) => (cl((w + offs.0 as u64).div_ceil(cw)), cl((h + offs.1 as u64).div_ceil(ch))),
        (c, 0) => (cl(c as u64), cl((h * c as u64 * cw).div_ceil(w * ch))),
        (0, r) => (cl((w * r as u64 * ch).div_ceil(h * cw)), cl(r as u64)),
        (c, r) => (cl(c as u64), cl(r as u64)),
    }
}

/// Placement table.
#[derive(Debug, Default)]
pub struct PlacementTable {
    map: BTreeMap<PlacementKey, Placement>,
    next_auto: u32,
    seq: u64,
}

impl PlacementTable {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn len(&self) -> usize {
        self.map.len()
    }
    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }
    pub fn iter(&self) -> impl Iterator<Item = &Placement> {
        self.map.values()
    }
    pub fn get(&self, key: &PlacementKey) -> Option<&Placement> {
        self.map.get(key)
    }

    /// Placement id assigned by the terminal.
    pub fn alloc_auto(&mut self, image: u32) -> PlacementKey {
        loop {
            self.next_auto = self.next_auto.wrapping_add(1).max(1);
            let k = PlacementKey { image, auto: true, id: self.next_auto };
            if !self.map.contains_key(&k) {
                return k;
            }
        }
    }

    /// Adds or replaces a placement. Returns `true` if this is a replacement.
    pub fn add(&mut self, mut p: Placement) -> bool {
        self.seq += 1;
        p.seq = self.seq;
        self.map.insert(p.key, p).is_some()
    }

    /// Does this image have at least one placement?
    pub fn image_in_use(&self, image: u32) -> bool {
        self.map.range(PlacementKey { image, auto: false, id: 0 }..=PlacementKey { image, auto: true, id: u32::MAX }).next().is_some()
    }

    /// Deletes a placement and, recursively, its children. Returns the number deleted.
    pub fn remove(&mut self, key: &PlacementKey) -> usize {
        if self.map.remove(key).is_none() {
            return 0;
        }
        let kids: Vec<PlacementKey> = self.map.values().filter(|p| p.parent == Some(*key)).map(|p| p.key).collect();
        1 + kids.iter().map(|k| self.remove(k)).sum::<usize>()
    }

    /// Removes the placements that satisfy `pred`.
    pub fn remove_where(&mut self, pred: impl Fn(&Placement) -> bool) -> usize {
        let keys: Vec<PlacementKey> = self.map.values().filter(|p| pred(p)).map(|p| p.key).collect();
        keys.iter().map(|k| self.remove(k)).sum()
    }

    pub fn remove_image(&mut self, image: u32) -> usize {
        self.remove_where(|p| p.key.image == image)
    }

    pub fn clear(&mut self) {
        self.map.clear();
    }

    /// Effective position (absolute row, column). Follows the parent chain.
    pub fn position(&self, key: &PlacementKey) -> Option<(i64, i64)> {
        let mut p = self.map.get(key)?;
        let (mut dr, mut dc) = (0i64, 0i64);
        for _ in 0..=MAX_PARENT_DEPTH {
            match p.parent {
                None => return Some((p.row + dr, p.col as i64 + dc)),
                Some(pk) => {
                    dr += p.dv as i64;
                    dc += p.dh as i64;
                    p = self.map.get(&pk)?;
                }
            }
        }
        None
    }

    /// Validates and resolves the parent of a new placement (`child` = its key if it is known).
    /// `parent_placement == 0` designates the first placement of the parent image.
    pub fn resolve_parent(
        &self,
        child: Option<PlacementKey>,
        parent_image: u32,
        parent_placement: u32,
        image_exists: bool,
    ) -> Result<PlacementKey, ParentError> {
        if !image_exists {
            return Err(ParentError::ImageNotFound);
        }
        let range = PlacementKey { image: parent_image, auto: false, id: 0 }..=PlacementKey { image: parent_image, auto: true, id: u32::MAX };
        let parent = if parent_placement == 0 {
            self.map.range(range).find(|(_, p)| !p.virtual_).map(|(k, _)| *k)
        } else {
            let k = PlacementKey { image: parent_image, auto: false, id: parent_placement };
            self.map.get(&k).map(|_| k)
        }
        .ok_or(ParentError::PlacementNotFound)?;
        if child == Some(parent) {
            return Err(ParentError::SelfParent);
        }
        let mut cur = parent;
        for _ in 0..=MAX_PARENT_DEPTH {
            match self.map.get(&cur).and_then(|p| p.parent) {
                None => return Ok(parent),
                Some(next) => {
                    if Some(next) == child {
                        return Err(ParentError::Cycle);
                    }
                    cur = next;
                }
            }
        }
        Err(ParentError::TooDeep)
    }

    /// Removes placements entirely above `row` (absolute row that has left the history).
    pub fn drop_before(&mut self, row: i64) -> usize {
        let pos: Vec<(PlacementKey, i64, u32)> = self
            .map
            .values()
            .filter(|p| !p.virtual_)
            .filter_map(|p| self.position(&p.key).map(|(r, _)| (p.key, r, p.rows)))
            .collect();
        let dead: Vec<PlacementKey> = pos.iter().filter(|(_, r, h)| r + *h as i64 <= row).map(|x| x.0).collect();
        dead.iter().map(|k| self.remove(k)).sum()
    }

    /// Placements (non-virtual) that touch the absolute-row range `[first, last]`.
    pub fn in_rows(&self, first: i64, last: i64) -> Vec<&Placement> {
        let mut v: Vec<&Placement> = self
            .map
            .values()
            .filter(|p| !p.virtual_)
            .filter(|p| self.position(&p.key).is_some_and(|(r, _)| r <= last && r + p.rows as i64 > first))
            .collect();
        // At equal z, the image with the lowest id is underneath (Kitty documentation).
        v.sort_by_key(|p| (p.z, p.key.image, p.seq));
        v
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(image: u32, id: u32) -> PlacementKey {
        PlacementKey { image, auto: false, id }
    }

    #[test]
    fn taille_en_cellules() {
        let g = Geometry { cell_w: 10, cell_h: 20, ..Geometry::default() };
        assert_eq!(grid_size(100, 100, (0, 0, 0, 0), (0, 0), (0, 0), &g), (10, 5));
        assert_eq!(grid_size(100, 100, (0, 0, 0, 0), (5, 0), (0, 0), &g), (11, 5));
        assert_eq!(grid_size(100, 100, (0, 0, 50, 50), (0, 0), (0, 0), &g), (5, 3));
        assert_eq!(grid_size(100, 100, (0, 0, 0, 0), (0, 0), (20, 0), &g), (20, 10));
        assert_eq!(grid_size(100, 100, (0, 0, 0, 0), (0, 0), (3, 4), &g), (3, 4));
    }

    #[test]
    fn parents_enfants_cycles() {
        let mut t = PlacementTable::new();
        t.add(Placement::new(key(1, 1), 10, 2));
        let k = t.resolve_parent(Some(key(2, 1)), 1, 1, true).unwrap();
        let mut c = Placement::new(key(2, 1), 0, 0);
        c.parent = Some(k);
        c.dh = 3;
        c.dv = -1;
        t.add(c);
        assert_eq!(t.position(&key(2, 1)), Some((9, 5)));
        assert_eq!(t.resolve_parent(Some(key(1, 1)), 2, 1, true), Err(ParentError::Cycle));
        assert_eq!(t.resolve_parent(Some(key(1, 1)), 1, 1, true), Err(ParentError::SelfParent));
        assert_eq!(t.resolve_parent(None, 9, 1, false), Err(ParentError::ImageNotFound));
        assert_eq!(t.resolve_parent(None, 1, 7, true), Err(ParentError::PlacementNotFound));
        // deleting the parent deletes the child
        assert_eq!(t.remove(&key(1, 1)), 2);
        assert!(t.is_empty());
    }

    #[test]
    fn profondeur_et_lignes() {
        let mut t = PlacementTable::new();
        t.add(Placement::new(key(1, 1), 0, 0));
        for i in 2..=12 {
            let mut p = Placement::new(key(i, 1), 0, 0);
            p.parent = Some(key(i - 1, 1));
            t.add(p);
        }
        assert_eq!(t.resolve_parent(None, 12, 1, true), Err(ParentError::TooDeep));
        let mut t = PlacementTable::new();
        let mut p = Placement::new(key(1, 1), 5, 0);
        p.rows = 3;
        t.add(p);
        assert_eq!(t.in_rows(7, 20).len(), 1);
        assert_eq!(t.in_rows(8, 20).len(), 0);
        assert_eq!(t.drop_before(8), 1);
    }

    #[test]
    fn auto_et_usage() {
        let mut t = PlacementTable::new();
        let a = t.alloc_auto(4);
        t.add(Placement::new(a, 0, 0));
        assert!(t.image_in_use(4) && !t.image_in_use(5));
        assert_ne!(a, t.alloc_auto(4));
    }
}
