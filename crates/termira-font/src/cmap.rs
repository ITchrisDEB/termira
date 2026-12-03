//! `cmap` table: formats 4 (BMP), 12 (full Unicode), and 14 (variation selectors).

use crate::error::{FontError, Result};
use crate::reader::{u16_at, u32_at, Reader};

/// Result of a lookup with a variation selector.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VarGlyph {
    /// Use the default glyph of the base character.
    UseDefault,
    /// Glyph specific to the sequence.
    Glyph(u16),
}

/// Index of the useful subtables (offsets into the `cmap` table), sorted by preference.
#[derive(Debug, Clone, Default)]
pub struct CmapIndex {
    /// (format, subtable offset).
    subs: Vec<(u16, usize)>,
    var: Option<usize>,
}

impl CmapIndex {
    /// Parses the header and keeps the Unicode subtables of formats 4, 12, and 14.
    pub fn parse(t: &[u8]) -> Result<Self> {
        let mut r = Reader::new(t);
        r.skip(2)?;
        let n = r.u16()?;
        let mut cands: Vec<(u32, u16, usize)> = Vec::new(); // (priority, format, offset)
        let mut var = None;
        for _ in 0..n {
            let platform = r.u16()?;
            let encoding = r.u16()?;
            let off = r.u32()? as usize;
            let Ok(format) = u16_at(t, off) else { continue };
            let unicode = platform == 0 || (platform == 3 && (encoding == 1 || encoding == 10));
            if !unicode {
                continue;
            }
            match format {
                14 => var = Some(off),
                4 | 12 => {
                    let prio = match (platform, encoding, format) {
                        (3, 10, 12) => 0,
                        (0, _, 12) => 1,
                        (3, 1, 4) => 2,
                        _ => 3,
                    };
                    cands.push((prio, format, off));
                }
                _ => {}
            }
        }
        if cands.is_empty() {
            return Err(FontError::Unsupported("cmap without a Unicode 4/12 subtable"));
        }
        cands.sort_by_key(|c| c.0);
        Ok(Self { subs: cands.into_iter().map(|c| (c.1, c.2)).collect(), var })
    }

    /// Glyph of `c` (never 0).
    pub fn lookup(&self, t: &[u8], c: char) -> Option<u16> {
        let cp = c as u32;
        for &(format, off) in &self.subs {
            let g = match format {
                4 => lookup4(t, off, cp),
                _ => lookup12(t, off, cp),
            };
            if let Some(g) = g.filter(|&g| g != 0) {
                return Some(g);
            }
        }
        None
    }

    /// Glyph of the sequence `base` + variation selector `vs` (format 14).
    pub fn lookup_variation(&self, t: &[u8], base: char, vs: char) -> Option<VarGlyph> {
        lookup14(t, self.var?, base as u32, vs as u32).ok().flatten()
    }
}

fn lookup4(t: &[u8], off: usize, cp: u32) -> Option<u16> {
    if cp > 0xFFFF {
        return None;
    }
    let cp = cp as u16;
    let seg_count = (u16_at(t, off + 6).ok()? / 2) as usize;
    let end_base = off + 14;
    let start_base = end_base + seg_count * 2 + 2;
    let delta_base = start_base + seg_count * 2;
    let range_base = delta_base + seg_count * 2;
    // Binary search for the first segment whose endCode >= cp.
    let (mut lo, mut hi) = (0usize, seg_count);
    while lo < hi {
        let mid = (lo + hi) / 2;
        if u16_at(t, end_base + mid * 2).ok()? < cp {
            lo = mid + 1;
        } else {
            hi = mid;
        }
    }
    if lo >= seg_count {
        return None;
    }
    let start = u16_at(t, start_base + lo * 2).ok()?;
    if start > cp {
        return None;
    }
    let delta = u16_at(t, delta_base + lo * 2).ok()?;
    let ro_pos = range_base + lo * 2;
    let ro = u16_at(t, ro_pos).ok()?;
    if ro == 0 {
        return Some(cp.wrapping_add(delta));
    }
    let addr = ro_pos + ro as usize + 2 * (cp - start) as usize;
    let g = u16_at(t, addr).ok()?;
    (g != 0).then_some(g.wrapping_add(delta))
}

fn lookup12(t: &[u8], off: usize, cp: u32) -> Option<u16> {
    let declared = u32_at(t, off + 12).ok()? as usize;
    let avail = t.len().saturating_sub(off + 16) / 12;
    let n = declared.min(avail);
    let base = off + 16;
    let (mut lo, mut hi) = (0usize, n);
    while lo < hi {
        let mid = (lo + hi) / 2;
        let end = u32_at(t, base + mid * 12 + 4).ok()?;
        if end < cp {
            lo = mid + 1;
        } else {
            hi = mid;
        }
    }
    if lo >= n {
        return None;
    }
    let start = u32_at(t, base + lo * 12).ok()?;
    if start > cp {
        return None;
    }
    let sg = u32_at(t, base + lo * 12 + 8).ok()?;
    u16::try_from(sg.checked_add(cp - start)?).ok()
}

fn lookup14(t: &[u8], off: usize, base: u32, vs: u32) -> Result<Option<VarGlyph>> {
    let n = u32_at(t, off + 6)? as usize;
    let n = n.min(t.len().saturating_sub(off + 10) / 11);
    for i in 0..n {
        let mut r = Reader::at(t, off + 10 + i * 11);
        if r.u24()? != vs {
            continue;
        }
        let def = r.u32()? as usize;
        let non = r.u32()? as usize;
        if non != 0 {
            let o = off + non;
            let cnt = (u32_at(t, o)? as usize).min(t.len().saturating_sub(o + 4) / 5);
            for k in 0..cnt {
                let mut m = Reader::at(t, o + 4 + k * 5);
                if m.u24()? == base {
                    return Ok(Some(VarGlyph::Glyph(m.u16()?)));
                }
            }
        }
        if def != 0 {
            let o = off + def;
            let cnt = (u32_at(t, o)? as usize).min(t.len().saturating_sub(o + 4) / 4);
            for k in 0..cnt {
                let mut m = Reader::at(t, o + 4 + k * 4);
                let start = m.u24()?;
                let extra = m.u8()? as u32;
                if (start..=start + extra).contains(&base) {
                    return Ok(Some(VarGlyph::UseDefault));
                }
            }
        }
        return Ok(None);
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Synthetic cmap: format 4 (A-C -> 5..7 via delta) and format 12 (U+1F600 -> 9).
    fn synth() -> Vec<u8> {
        let mut t = vec![0, 0, 0, 2];
        // two records: (3,1) offset 20, (3,10) offset 20+len4
        let f4: Vec<u8> = {
            let mut v = vec![0, 4, 0, 32, 0, 0, 0, 4, 0, 0, 0, 0, 0, 0]; // 2 segments
            v.extend([0, 0x43, 0xFF, 0xFF]); // end
            v.extend([0, 0]); // pad
            v.extend([0, 0x41, 0xFF, 0xFF]); // start
            v.extend([0xFF, 0xC4, 0, 1]); // delta: 0x41 + 0xFFC4 = 5
            v.extend([0, 0, 0, 0]); // idRangeOffset
            v
        };
        let f12: Vec<u8> = {
            let mut v = vec![0, 12, 0, 0, 0, 0, 0, 28, 0, 0, 0, 0, 0, 0, 0, 1];
            v.extend([0, 1, 0xF6, 0, 0, 1, 0xF6, 0, 0, 0, 0, 9]);
            v
        };
        t.extend([0, 3, 0, 1, 0, 0, 0, 20]);
        t.extend([0, 3, 0, 10]);
        t.extend(((20 + f4.len()) as u32).to_be_bytes());
        t.extend(f4);
        t.extend(f12);
        t
    }

    #[test]
    fn formats_4_et_12() {
        let t = synth();
        let idx = CmapIndex::parse(&t).unwrap();
        assert_eq!(idx.lookup(&t, 'A'), Some(5));
        assert_eq!(idx.lookup(&t, 'C'), Some(7));
        assert_eq!(idx.lookup(&t, 'D'), None);
        assert_eq!(idx.lookup(&t, '\u{1F600}'), Some(9));
    }

    #[test]
    fn tronque_sans_panique() {
        let t = synth();
        for n in 0..t.len() {
            if let Ok(idx) = CmapIndex::parse(&t[..n]) {
                for c in ['A', 'z', '\u{1F600}', '\u{10FFFF}'] {
                    let _ = idx.lookup(&t[..n], c);
                    let _ = idx.lookup_variation(&t[..n], c, '\u{FE0F}');
                }
            }
        }
    }
}
