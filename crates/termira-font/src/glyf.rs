//! `loca` and `glyf` tables: simple and composite TrueType glyphs.

use crate::error::{FontError, Result};
use crate::outline::{Outline, Point, Segment};
use crate::reader::{u16_at, u32_at, Reader};

/// Maximum nesting depth of composite glyphs.
const MAX_DEPTH: u32 = 6;
/// Maximum number of accumulated components for a glyph.
const MAX_COMPONENTS: u32 = 128;

/// Access to TrueType outlines (borrows the table bytes).
pub struct Glyf<'a> {
    pub loca: &'a [u8],
    pub glyf: &'a [u8],
    pub long_loca: bool,
    pub num_glyphs: u16,
}

#[derive(Clone, Copy)]
struct Pt {
    x: i32,
    y: i32,
    on: bool,
}

impl<'a> Glyf<'a> {
    /// Outline of glyph `gid` in font units (empty for a glyph with no contour).
    pub fn outline(&self, gid: u16) -> Result<Outline> {
        let mut budget = MAX_COMPONENTS;
        self.build(gid, 0, &mut budget)
    }

    fn range(&self, gid: u16) -> Result<Option<&'a [u8]>> {
        if gid >= self.num_glyphs {
            return Err(FontError::Invalid("glyph id out of range"));
        }
        let i = gid as usize;
        let (a, b) = if self.long_loca {
            (u32_at(self.loca, i * 4)? as usize, u32_at(self.loca, i * 4 + 4)? as usize)
        } else {
            (
                u16_at(self.loca, i * 2)? as usize * 2,
                u16_at(self.loca, i * 2 + 2)? as usize * 2,
            )
        };
        if b <= a {
            return Ok(None);
        }
        self.glyf.get(a..b).map(Some).ok_or(FontError::Truncated("glyf"))
    }

    fn build(&self, gid: u16, depth: u32, budget: &mut u32) -> Result<Outline> {
        let Some(data) = self.range(gid)? else {
            return Ok(Outline::default());
        };
        let mut r = Reader::new(data);
        let contours = r.i16()?;
        r.skip(8)?; // bounding box
        if contours >= 0 {
            simple(&mut r, contours as usize)
        } else if contours == -1 {
            if depth >= MAX_DEPTH {
                return Err(FontError::TooLarge("composite depth"));
            }
            self.composite(&mut r, depth, budget)
        } else {
            Err(FontError::Invalid("numberOfContours"))
        }
    }

    fn composite(&self, r: &mut Reader<'a>, depth: u32, budget: &mut u32) -> Result<Outline> {
        let mut out = Outline::default();
        loop {
            if *budget == 0 {
                return Err(FontError::TooLarge("components"));
            }
            *budget -= 1;
            let flags = r.u16()?;
            let gid = r.u16()?;
            let (dx, dy) = if flags & 1 != 0 {
                if flags & 2 != 0 {
                    (r.i16()? as f32, r.i16()? as f32)
                } else {
                    // Point matching: unsupported, zero offset.
                    r.skip(4)?;
                    (0.0, 0.0)
                }
            } else if flags & 2 != 0 {
                (r.i8()? as f32, r.i8()? as f32)
            } else {
                r.skip(2)?;
                (0.0, 0.0)
            };
            let f14 = |v: i16| v as f32 / 16384.0;
            let m = if flags & 0x08 != 0 {
                let s = f14(r.i16()?);
                [s, 0.0, 0.0, s]
            } else if flags & 0x40 != 0 {
                let (sx, sy) = (f14(r.i16()?), f14(r.i16()?));
                [sx, 0.0, 0.0, sy]
            } else if flags & 0x80 != 0 {
                let (a, b, c, d) = (f14(r.i16()?), f14(r.i16()?), f14(r.i16()?), f14(r.i16()?));
                [a, b, c, d]
            } else {
                [1.0, 0.0, 0.0, 1.0]
            };
            let mut sub = self.build(gid, depth + 1, budget)?;
            sub.transform(m, dx, dy);
            out.append(sub);
            if flags & 0x20 == 0 {
                break;
            }
        }
        Ok(out)
    }
}

fn simple(r: &mut Reader<'_>, contours: usize) -> Result<Outline> {
    if contours == 0 {
        return Ok(Outline::default());
    }
    let mut ends = Vec::with_capacity(contours);
    for _ in 0..contours {
        ends.push(r.u16()? as usize);
    }
    if ends.windows(2).any(|w| w[1] < w[0]) {
        return Err(FontError::Invalid("contour end points not increasing"));
    }
    let n = ends[contours - 1] + 1;
    let ilen = r.u16()? as usize;
    r.skip(ilen)?;
    let mut flags = Vec::with_capacity(n);
    while flags.len() < n {
        let f = r.u8()?;
        flags.push(f);
        if f & 8 != 0 {
            let rep = r.u8()? as usize;
            if flags.len() + rep > n {
                return Err(FontError::Invalid("flag repeat"));
            }
            flags.extend(std::iter::repeat_n(f, rep));
        }
    }
    let mut pts: Vec<Pt> = flags.iter().map(|f| Pt { x: 0, y: 0, on: f & 1 != 0 }).collect();
    let mut v = 0i32;
    for (p, &f) in pts.iter_mut().zip(&flags) {
        if f & 2 != 0 {
            let d = r.u8()? as i32;
            v += if f & 16 != 0 { d } else { -d };
        } else if f & 16 == 0 {
            v += r.i16()? as i32;
        }
        p.x = v;
    }
    v = 0;
    for (p, &f) in pts.iter_mut().zip(&flags) {
        if f & 4 != 0 {
            let d = r.u8()? as i32;
            v += if f & 32 != 0 { d } else { -d };
        } else if f & 32 == 0 {
            v += r.i16()? as i32;
        }
        p.y = v;
    }
    let mut out = Outline::default();
    let mut start = 0;
    for &end in &ends {
        contour(&pts[start..=end], &mut out);
        start = end + 1;
    }
    Ok(out)
}

/// Converts a TrueType on/off-curve point contour into segments (implicit points included).
fn contour(p: &[Pt], out: &mut Outline) {
    let n = p.len();
    if n < 2 {
        return;
    }
    let pt = |q: Pt| Point::new(q.x as f32, q.y as f32);
    let mid = |a: Pt, b: Pt| Point::new((a.x + b.x) as f32 / 2.0, (a.y + b.y) as f32 / 2.0);
    // Start point: first on-curve point, otherwise the midpoint of the first two.
    let (start, first) = match p.iter().position(|q| q.on) {
        Some(i) => (pt(p[i]), i + 1),
        None => (mid(p[n - 1], p[0]), 0),
    };
    out.segments.push(Segment::MoveTo(start));
    let count = if p.iter().any(|q| q.on) { n - 1 } else { n };
    let mut ctrl: Option<Point> = None;
    for k in 0..count {
        let q = p[(first + k) % n];
        if q.on {
            match ctrl.take() {
                Some(c) => out.segments.push(Segment::QuadTo(c, pt(q))),
                None => out.segments.push(Segment::LineTo(pt(q))),
            }
        } else {
            if let Some(c) = ctrl {
                let m = Point::new((c.x + q.x as f32) / 2.0, (c.y + q.y as f32) / 2.0);
                out.segments.push(Segment::QuadTo(c, m));
            }
            ctrl = Some(pt(q));
        }
    }
    if let Some(c) = ctrl {
        out.segments.push(Segment::QuadTo(c, start));
    }
    out.segments.push(Segment::Close);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn glyphe_simple_carre() {
        // Square 0..100, four on-curve points, a single contour.
        let mut g = vec![0, 1, 0, 0, 0, 0, 0, 100, 0, 100]; // 1 contour + bbox
        g.extend([0, 3, 0, 0]); // endPts, instructionLength
        g.extend([0x01, 0x01, 0x01, 0x01]); // flags: on, i16 coordinates
        for x in [0i16, 100, 100, 0] {
            g.extend(x.to_be_bytes());
        }
        for y in [0i16, 0, 100, 100] {
            g.extend(y.to_be_bytes());
        }
        let loca = [0u8, 0, 0, (g.len() / 2) as u8];
        let gl = Glyf { loca: &loca, glyf: &g, long_loca: false, num_glyphs: 1 };
        let o = gl.outline(0).unwrap();
        assert_eq!(o.segments.len(), 5);
        assert!(gl.outline(1).is_err());
        for n in 0..g.len() {
            let gl = Glyf { loca: &loca, glyf: &g[..n], long_loca: false, num_glyphs: 1 };
            let _ = gl.outline(0);
        }
    }

    #[test]
    fn composite_recursif_borne() {
        // Composite glyph 0 that references itself.
        let g = vec![0xFF, 0xFF, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x22, 0, 0, 0, 0];
        let loca = [0u8, 0, 0, 8];
        let gl = Glyf { loca: &loca, glyf: &g, long_loca: false, num_glyphs: 1 };
        assert!(gl.outline(0).is_err());
    }
}
