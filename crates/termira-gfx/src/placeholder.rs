//! Kitty graphics, Unicode placeholders: cells holding U+10EEEE whose foreground colour carries the
//! image id (24 bits, or the 8-bit palette index), the underline colour the placement id, and
//! whose combining marks encode the row, the column and the high byte of the image id.
//!
//! The terminal decodes the cells ([`decode`]) and asks [`Graphics::placeholder_items`] for the
//! pieces of the virtual placement (`U=1`) to draw. The image is scaled to fit the `c` x `r` cells of
//! the placement and centred; each cell shows the matching slice.

use crate::graphics::{Graphics, RenderItem};
use crate::sink::Geometry;

/// The placeholder character.
pub const PLACEHOLDER: char = '\u{10EEEE}';

/// Combining marks (class 230) that number rows and columns: the mark at position `n` of this
/// list (ranges, inclusive) stands for `n`. The list is the one of the Kitty documentation (297 entries).
const RANGES: &[(u32, u32)] = &[
    (0x305, 0x305),
    (0x30D, 0x30D),
    (0x30E, 0x30E),
    (0x310, 0x310),
    (0x312, 0x312),
    (0x33D, 0x33F),
    (0x346, 0x346),
    (0x34A, 0x34C),
    (0x350, 0x352),
    (0x357, 0x357),
    (0x35B, 0x35B),
    (0x363, 0x36F),
    (0x483, 0x487),
    (0x592, 0x595),
    (0x597, 0x599),
    (0x59C, 0x5A1),
    (0x5A8, 0x5A8),
    (0x5A9, 0x5A9),
    (0x5AB, 0x5AB),
    (0x5AC, 0x5AC),
    (0x5AF, 0x5AF),
    (0x5C4, 0x5C4),
    (0x610, 0x617),
    (0x657, 0x65B),
    (0x65D, 0x65D),
    (0x65E, 0x65E),
    (0x6D6, 0x6DC),
    (0x6DF, 0x6E2),
    (0x6E4, 0x6E4),
    (0x6E7, 0x6E7),
    (0x6E8, 0x6E8),
    (0x6EB, 0x6EB),
    (0x6EC, 0x6EC),
    (0x730, 0x730),
    (0x732, 0x732),
    (0x733, 0x733),
    (0x735, 0x735),
    (0x736, 0x736),
    (0x73A, 0x73A),
    (0x73D, 0x73D),
    (0x73F, 0x741),
    (0x743, 0x743),
    (0x745, 0x745),
    (0x747, 0x747),
    (0x749, 0x749),
    (0x74A, 0x74A),
    (0x7EB, 0x7F1),
    (0x7F3, 0x7F3),
    (0x816, 0x819),
    (0x81B, 0x823),
    (0x825, 0x827),
    (0x829, 0x82D),
    (0x951, 0x951),
    (0x953, 0x953),
    (0x954, 0x954),
    (0xF82, 0xF82),
    (0xF83, 0xF83),
    (0xF86, 0xF86),
    (0xF87, 0xF87),
    (0x135D, 0x135F),
    (0x17DD, 0x17DD),
    (0x193A, 0x193A),
    (0x1A17, 0x1A17),
    (0x1A75, 0x1A7C),
    (0x1B6B, 0x1B6B),
    (0x1B6D, 0x1B73),
    (0x1CD0, 0x1CD2),
    (0x1CDA, 0x1CDA),
    (0x1CDB, 0x1CDB),
    (0x1CE0, 0x1CE0),
    (0x1DC0, 0x1DC0),
    (0x1DC1, 0x1DC1),
    (0x1DC3, 0x1DC9),
    (0x1DCB, 0x1DCB),
    (0x1DCC, 0x1DCC),
    (0x1DD1, 0x1DE6),
    (0x1DFE, 0x1DFE),
    (0x20D0, 0x20D0),
    (0x20D1, 0x20D1),
    (0x20D4, 0x20D7),
    (0x20DB, 0x20DB),
    (0x20DC, 0x20DC),
    (0x20E1, 0x20E1),
    (0x20E7, 0x20E7),
    (0x20E9, 0x20E9),
    (0x20F0, 0x20F0),
    (0x2CEF, 0x2CF1),
    (0x2DE0, 0x2DFF),
    (0xA66F, 0xA66F),
    (0xA67C, 0xA67C),
    (0xA67D, 0xA67D),
    (0xA6F0, 0xA6F0),
    (0xA6F1, 0xA6F1),
    (0xA8E0, 0xA8F1),
    (0xAAB0, 0xAAB0),
    (0xAAB2, 0xAAB2),
    (0xAAB3, 0xAAB3),
    (0xAAB7, 0xAAB7),
    (0xAAB8, 0xAAB8),
    (0xAABE, 0xAABE),
    (0xAABF, 0xAABF),
    (0xAAC1, 0xAAC1),
    (0xFE20, 0xFE26),
    (0x10A0F, 0x10A0F),
    (0x10A38, 0x10A38),
    (0x1D185, 0x1D189),
    (0x1D1AA, 0x1D1AD),
    (0x1D242, 0x1D244),
];

/// Number encoded by `c`, if it is one of the marks.
pub fn diacritic_index(c: char) -> Option<u32> {
    let c = c as u32;
    let mut base = 0;
    for &(a, b) in RANGES {
        if c < a {
            return None;
        }
        if c <= b {
            return Some(base + c - a);
        }
        base += b - a + 1;
    }
    None
}

/// The mark standing for `n` (inverse of [`diacritic_index`]).
pub fn diacritic(n: u32) -> Option<char> {
    let mut n = n;
    for &(a, b) in RANGES {
        let len = b - a + 1;
        if n < len {
            return char::from_u32(a + n);
        }
        n -= len;
    }
    None
}

/// What the terminal reads in one placeholder cell.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Raw {
    /// Colour code of the foreground: low 24 bits of the image id.
    pub fg: Option<u32>,
    /// Colour code of the underline: placement id.
    pub underline: Option<u32>,
    /// Marks following the placeholder, as numbers (at most 3 are used).
    pub marks: [Option<u32>; 3],
}

/// A decoded cell.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PhCell {
    /// Absolute row and screen column of the cell.
    pub row: i64,
    pub col: u32,
    pub image: u32,
    pub placement: u32,
    /// Row and column inside the image grid.
    pub img_row: u32,
    pub img_col: u32,
}

/// Decodes a line of cells (`None` = not a placeholder). A cell without marks continues the previous
/// one (same row, next column) when it follows it with the same colours; a cell with the row only
/// continues the column; a missing third mark is taken from the previous cell.
pub fn decode(row: i64, line: &[Option<Raw>]) -> Vec<PhCell> {
    let mut out: Vec<PhCell> = Vec::new();
    let mut prev: Option<(Raw, u32, u32, u32)> = None; // raw, row, col, msb
    for (col, cell) in line.iter().enumerate() {
        let Some(raw) = cell else {
            prev = None;
            continue;
        };
        let Some(fg) = raw.fg else {
            prev = None;
            continue;
        };
        let same = prev.filter(|(p, ..)| p.fg == raw.fg && p.underline == raw.underline);
        let (r, c, msb) = match (raw.marks[0], raw.marks[1], raw.marks[2]) {
            (None, ..) => match same {
                Some((_, r, c, m)) => (r, c + 1, m),
                None => (0, 0, 0),
            },
            (Some(r), None, _) => match same {
                Some((_, pr, pc, m)) if pr == r => (r, pc + 1, m),
                _ => (r, 0, 0),
            },
            (Some(r), Some(c), None) => (r, c, same.map_or(0, |s| s.3)),
            (Some(r), Some(c), Some(m)) => (r, c, m),
        };
        prev = Some((*raw, r, c, msb));
        out.push(PhCell {
            row,
            col: col as u32,
            image: (fg & 0xff_ffff) | (msb.min(255) << 24),
            placement: raw.underline.unwrap_or(0),
            img_row: r,
            img_col: c,
        });
    }
    out
}

impl Graphics {
    /// True when at least one virtual placement exists (otherwise the cells need not be read).
    pub fn has_virtual(&self) -> bool {
        self.core.table.iter().any(|p| p.virtual_)
    }

    /// Pieces to draw for the decoded cells, one item per cell, with the letterboxing of the fit.
    pub fn placeholder_items(&self, cells: &[PhCell], geom: &Geometry) -> Vec<RenderItem> {
        let (cw, ch) = geom.cell();
        let mut out = Vec::new();
        for pc in cells {
            let Some(img) = self.core.store.get(pc.image) else { continue };
            let p = self
                .core
                .table
                .iter()
                .find(|p| p.virtual_ && p.key.image == pc.image && (pc.placement == 0 || p.key.id == pc.placement));
            let Some(p) = p else { continue };
            if pc.img_row >= p.rows || pc.img_col >= p.cols {
                continue;
            }
            let sx = p.src_x.min(img.width.saturating_sub(1));
            let sy = p.src_y.min(img.height.saturating_sub(1));
            let sw = if p.src_w == 0 { img.width - sx } else { p.src_w.min(img.width - sx) }.max(1);
            let sh = if p.src_h == 0 { img.height - sy } else { p.src_h.min(img.height - sy) }.max(1);
            let (area_w, area_h) = (p.cols as f64 * cw as f64, p.rows as f64 * ch as f64);
            let s = (area_w / sw as f64).min(area_h / sh as f64);
            let (dw, dh) = (sw as f64 * s, sh as f64 * s);
            let (ox, oy) = ((area_w - dw) / 2.0, (area_h - dh) / 2.0);
            let (x0, y0) = (pc.img_col as f64 * cw as f64, pc.img_row as f64 * ch as f64);
            let (ix0, ix1) = (x0.max(ox), (x0 + cw as f64).min(ox + dw));
            let (iy0, iy1) = (y0.max(oy), (y0 + ch as f64).min(oy + dh));
            if ix1 - ix0 < 1.0 || iy1 - iy0 < 1.0 {
                continue;
            }
            let src = (
                sx + ((ix0 - ox) / s).round() as u32,
                sy + ((iy0 - oy) / s).round() as u32,
                (((ix1 - ix0) / s).round() as u32).max(1),
                (((iy1 - iy0) / s).round() as u32).max(1),
            );
            out.push(RenderItem {
                key: p.key,
                image_id: img.id,
                row: pc.row,
                col: pc.col as i64,
                x_off: (ix0 - x0).round() as u32,
                y_off: (iy0 - y0).round() as u32,
                src,
                cols: 1,
                rows: 1,
                dst: ((ix1 - ix0).round() as u32, (iy1 - iy0).round() as u32),
                z: p.z,
                img_w: img.width,
                img_h: img.height,
                rgba: img.current_rgba().clone(),
            });
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn raw(fg: u32, marks: &[u32]) -> Option<Raw> {
        let mut m = [None; 3];
        for (i, v) in marks.iter().enumerate() {
            m[i] = Some(*v);
        }
        Some(Raw { fg: Some(fg), underline: None, marks: m })
    }

    #[test]
    fn marks_table() {
        let n = RANGES.iter().map(|(a, b)| b - a + 1).sum::<u32>();
        assert_eq!(n, 297);
        assert_eq!(diacritic_index('\u{305}'), Some(0));
        assert_eq!(diacritic_index('\u{30D}'), Some(1));
        assert_eq!(diacritic_index('\u{30E}'), Some(2));
        assert_eq!(diacritic_index('\u{33D}'), Some(5));
        assert_eq!(diacritic_index('\u{1D244}'), Some(296));
        assert_eq!(diacritic_index('a'), None);
        for i in 0..297 {
            assert_eq!(diacritic_index(diacritic(i).unwrap()), Some(i));
        }
    }

    /// Recomputes the rule from the public Unicode data when `UnicodeData.txt` is available (env
    /// `UNICODE_DATA`, or a few usual paths); skipped otherwise. Rule: combining class 230, no
    /// decomposition, and not a component of any canonical decomposition (so U+0300..U+0304 etc. are
    /// out and the list starts at U+0305). The list is frozen at an older Unicode version, so the
    /// check is: every entry satisfies the rule, strictly ascending, and every character of the rule
    /// that is missing is outside the frozen set (reported, not failed).
    #[test]
    fn marks_table_matches_unicode_rule() {
        let paths = [
            std::env::var("UNICODE_DATA").unwrap_or_default(),
            "/usr/share/unicode/UnicodeData.txt".into(),
            "/usr/share/unicode-data/UnicodeData.txt".into(),
            "/usr/local/share/catapult/catapult/plugins/unicode/UnicodeData.txt".into(),
        ];
        let Some(text) = paths.iter().find_map(|p| std::fs::read_to_string(p).ok()) else {
            eprintln!("UnicodeData.txt not available: rule check skipped");
            return;
        };
        let mut comp = std::collections::HashSet::new();
        let mut rule = std::collections::BTreeSet::new();
        for l in text.lines() {
            let f: Vec<&str> = l.split(';').collect();
            if f.len() < 6 {
                continue;
            }
            let cp = u32::from_str_radix(f[0], 16).unwrap();
            if !f[5].is_empty() && !f[5].starts_with('<') {
                for x in f[5].split(' ') {
                    comp.insert(u32::from_str_radix(x, 16).unwrap());
                }
            }
            if f[3] == "230" && f[5].is_empty() {
                rule.insert(cp);
            }
        }
        let mut prev = 0;
        for &(a, b) in RANGES {
            assert!(a > prev && a <= b);
            prev = b;
            for c in a..=b {
                assert!(rule.contains(&c) && !comp.contains(&c), "U+{c:04X} breaks the rule");
            }
        }
        let missing = rule.iter().filter(|c| !comp.contains(c) && **c <= 0x1D244 && diacritic_index(char::from_u32(**c).unwrap()).is_none()).count();
        eprintln!("{missing} characters of the rule (recent Unicode) are not in the frozen 297 list");
    }

    #[test]
    fn inheritance() {
        let cells = decode(7, &[raw(5, &[1, 2]), raw(5, &[]), raw(5, &[1]), None, raw(5, &[]), raw(9, &[0, 0, 1])]);
        let v: Vec<_> = cells.iter().map(|c| (c.col, c.img_row, c.img_col, c.image)).collect();
        assert_eq!(v, [(0, 1, 2, 5), (1, 1, 3, 5), (2, 1, 4, 5), (4, 0, 0, 5), (5, 0, 0, 9 | 1 << 24)]);
    }
}
