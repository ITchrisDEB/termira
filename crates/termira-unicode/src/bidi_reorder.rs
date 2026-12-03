//! Visual ordering of a bidi line: rules L1 (trailing whitespace) and L2 (reversal by level),
//! L4 mirroring, and grapheme-cluster variants for a terminal.

use crate::bidi::{resolve_levels, BaseDirection};
use crate::bidi_class::{bidi_class, mirror, BidiClass as C, Level};
use crate::grapheme::grapheme_indices;

/// L1: separators and whitespace/isolates that precede them or end the line take the base level.
fn apply_l1(text: &str, levels: &mut [Level], base: Level) {
    let classes: Vec<C> = text.chars().map(bidi_class).collect();
    let mut trailing = true;
    for i in (0..classes.len()).rev() {
        match classes[i] {
            C::S | C::B => {
                levels[i] = base;
                trailing = true;
            }
            c if matches!(c, C::WS | C::FSI | C::LRI | C::RLI | C::PDI) || c.is_removed_by_x9() => {
                if trailing {
                    levels[i] = base;
                }
            }
            _ => trailing = false,
        }
    }
}

/// L2: visual order of the elements, from left to right. `result[v]` = logical index of
/// the element displayed at position `v`.
pub fn reorder_levels(levels: &[Level]) -> Vec<usize> {
    let mut order: Vec<usize> = (0..levels.len()).collect();
    let max = levels.iter().map(|l| l.0).max().unwrap_or(0);
    let min_odd = levels.iter().map(|l| l.0).filter(|l| l % 2 == 1).min();
    let Some(min_odd) = min_odd else { return order };
    for lvl in (min_odd..=max).rev() {
        let mut i = 0;
        while i < order.len() {
            if levels[order[i]].0 >= lvl {
                let mut j = i;
                while j < order.len() && levels[order[j]].0 >= lvl {
                    j += 1;
                }
                order[i..j].reverse();
                i = j;
            } else {
                i += 1;
            }
        }
    }
    order
}

/// Character-by-character visual order of a line: `(byte offset, resolved level)` in display
/// order, base direction detected automatically. Characters removed by X9 (LRE, PDF, BN…)
/// stay present: it is up to the caller to ignore them.
pub fn bidi_reorder(text: &str) -> Vec<(usize, Level)> {
    bidi_reorder_with(text, BaseDirection::Auto)
}

/// Like [`bidi_reorder`], with an imposed base direction.
pub fn bidi_reorder_with(text: &str, base: BaseDirection) -> Vec<(usize, Level)> {
    let (mut levels, para) = resolve_levels(text, base);
    apply_l1(text, &mut levels, para);
    let offsets: Vec<usize> = text.char_indices().map(|(i, _)| i).collect();
    reorder_levels(&levels)
        .into_iter()
        .map(|i| (offsets[i], levels[i]))
        .collect()
}

/// Visual order by grapheme cluster (what terminal cells need):
/// `(byte offset of the cluster, level of the cluster)`, a cluster's level being that of its
/// first character. Characters within a cluster are not reversed among themselves.
pub fn bidi_reorder_clusters(text: &str, base: BaseDirection) -> Vec<(usize, Level)> {
    let (mut levels, para) = resolve_levels(text, base);
    apply_l1(text, &mut levels, para);
    let mut char_pos = 0;
    let mut starts = Vec::new();
    let mut cl_levels = Vec::new();
    for (off, g) in grapheme_indices(text) {
        starts.push(off);
        cl_levels.push(levels[char_pos]);
        char_pos += g.chars().count();
    }
    reorder_levels(&cl_levels)
        .into_iter()
        .map(|i| (starts[i], cl_levels[i]))
        .collect()
}

/// String in visual order: clusters reordered, mirror characters substituted (L4) in
/// odd-level clusters, invisible formatting characters removed. Useful for tests and
/// simple display.
pub fn visual_string(text: &str, base: BaseDirection) -> String {
    let mut out = String::with_capacity(text.len());
    for (off, lvl) in bidi_reorder_clusters(text, base) {
        let n = crate::grapheme::next_grapheme_len(&text[off..]);
        for c in text[off..off + n].chars() {
            if bidi_class(c).is_removed_by_x9() && c != '\u{200D}' {
                continue;
            }
            out.push(if lvl.is_rtl() {
                mirror(c).unwrap_or(c)
            } else {
                c
            });
        }
    }
    out
}
