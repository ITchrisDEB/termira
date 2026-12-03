//! Rasterization of outlines to an 8-bit coverage bitmap, with exact area antialiasing.
//!
//! Principle: curves are flattened into segments; each segment deposits into an accumulator
//! the signed coverage change it induces pixel by pixel (exact trapezoid area),
//! then a running sum per row yields the coverage (nonzero winding rule
//! approximated by `min(|sum|, 1)`).

use crate::error::{FontError, Result};
use crate::outline::{Outline, Point, Segment};

/// Maximum dimension (in pixels) of a glyph bitmap.
const MAX_DIM: usize = 4096;

/// Coverage bitmap (0 = empty, 255 = full), rows from top to bottom.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Bitmap {
    pub width: usize,
    pub height: usize,
    /// Abscissa of the left edge relative to the glyph origin (pixels, to the right).
    pub left: i32,
    /// Ordinate of the top edge relative to the baseline (pixels, upward).
    pub top: i32,
    pub data: Vec<u8>,
}

/// Rasterizes `outline` at scale `scale` (pixels per font unit) with a subpixel
/// offset `(ox, oy)` (oy upward).
pub fn rasterize(outline: &Outline, scale: f32, ox: f32, oy: f32) -> Result<Bitmap> {
    if !(scale.is_finite() && ox.is_finite() && oy.is_finite()) || scale <= 0.0 {
        return Err(FontError::Invalid("rasterization scale"));
    }
    let mut lines: Vec<(Point, Point)> = Vec::new();
    flatten(outline, scale, ox, oy, &mut lines)?;
    if lines.is_empty() {
        return Ok(Bitmap::default());
    }
    let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    for (a, b) in &lines {
        for p in [a, b] {
            x0 = x0.min(p.x);
            x1 = x1.max(p.x);
            y0 = y0.min(p.y);
            y1 = y1.max(p.y);
        }
    }
    let (left, right) = (x0.floor(), x1.ceil());
    let (bottom, top) = (y0.floor(), y1.ceil());
    let (w, h) = ((right - left) as usize, (top - bottom) as usize);
    if w > MAX_DIM || h > MAX_DIM {
        return Err(FontError::TooLarge("bitmap size"));
    }
    if w == 0 || h == 0 {
        return Ok(Bitmap::default());
    }
    let mut acc = Accum::new(w, h);
    for (a, b) in lines {
        // Switch to pixel space: y downward, origin at the top left.
        acc.line(
            Point::new(a.x - left, top - a.y),
            Point::new(b.x - left, top - b.y),
        );
    }
    Ok(Bitmap { width: w, height: h, left: left as i32, top: top as i32, data: acc.finish() })
}

fn flatten(
    o: &Outline,
    s: f32,
    ox: f32,
    oy: f32,
    out: &mut Vec<(Point, Point)>,
) -> Result<()> {
    let t = |p: Point| Point::new(p.x * s + ox, p.y * s + oy);
    let (mut cur, mut start) = (Point::default(), Point::default());
    fn push(out: &mut Vec<(Point, Point)>, a: Point, b: Point) {
        if a.x.is_finite() && a.y.is_finite() && b.x.is_finite() && b.y.is_finite() {
            out.push((a, b));
        }
    }
    for seg in &o.segments {
        match *seg {
            Segment::MoveTo(p) => {
                if cur != start {
                    push(out, cur, start);
                }
                cur = t(p);
                start = cur;
            }
            Segment::LineTo(p) => {
                let p = t(p);
                push(out, cur, p);
                cur = p;
            }
            Segment::QuadTo(c, p) => {
                let (c, p) = (t(c), t(p));
                let dev = (cur.x - 2.0 * c.x + p.x).hypot(cur.y - 2.0 * c.y + p.y);
                let n = ((dev / 0.08).sqrt().ceil() as usize).clamp(1, 64);
                let mut prev = cur;
                for i in 1..=n {
                    let u = i as f32 / n as f32;
                    let v = 1.0 - u;
                    let q = Point::new(
                        v * v * cur.x + 2.0 * v * u * c.x + u * u * p.x,
                        v * v * cur.y + 2.0 * v * u * c.y + u * u * p.y,
                    );
                    push(out, prev, q);
                    prev = q;
                }
                cur = p;
            }
            Segment::CubicTo(c1, c2, p) => {
                let (c1, c2, p) = (t(c1), t(c2), t(p));
                let d1 = (cur.x - 2.0 * c1.x + c2.x).hypot(cur.y - 2.0 * c1.y + c2.y);
                let d2 = (c1.x - 2.0 * c2.x + p.x).hypot(c1.y - 2.0 * c2.y + p.y);
                let n = ((0.75 * d1.max(d2) / 0.02).sqrt().ceil() as usize).clamp(1, 64);
                let mut prev = cur;
                for i in 1..=n {
                    let u = i as f32 / n as f32;
                    let v = 1.0 - u;
                    let (a, b, c, d) = (v * v * v, 3.0 * v * v * u, 3.0 * v * u * u, u * u * u);
                    let q = Point::new(
                        a * cur.x + b * c1.x + c * c2.x + d * p.x,
                        a * cur.y + b * c1.y + c * c2.y + d * p.y,
                    );
                    push(out, prev, q);
                    prev = q;
                }
                cur = p;
            }
            Segment::Close => {
                if cur != start {
                    push(out, cur, start);
                }
                cur = start;
            }
        }
        if out.len() > 4_000_000 {
            return Err(FontError::TooLarge("flattened segments"));
        }
    }
    if cur != start {
        push(out, cur, start);
    }
    Ok(())
}

/// Signed coverage accumulator (width + 2 guard columns per row).
struct Accum {
    w: usize,
    h: usize,
    stride: usize,
    a: Vec<f32>,
}

impl Accum {
    fn new(w: usize, h: usize) -> Self {
        let stride = w + 2;
        Self { w, h, stride, a: vec![0.0; stride * h] }
    }

    fn line(&mut self, p0: Point, p1: Point) {
        if p0.y == p1.y {
            return;
        }
        let (dir, p0, p1) = if p0.y < p1.y { (1.0, p0, p1) } else { (-1.0, p1, p0) };
        let dxdy = (p1.x - p0.x) / (p1.y - p0.y);
        let mut x = p0.x;
        let y_start = p0.y.max(0.0);
        if p0.y < 0.0 {
            x -= p0.y * dxdy;
        }
        let y_end = (p1.y.ceil().max(0.0) as usize).min(self.h);
        let wf = self.w as f32;
        for y in (y_start as usize)..y_end {
            let ls = y * self.stride;
            let dy = ((y + 1) as f32).min(p1.y) - (y as f32).max(p0.y);
            let xnext = x + dxdy * dy;
            let d = dy * dir;
            let (a, b) = if x < xnext { (x, xnext) } else { (xnext, x) };
            let (x0, x1) = (a.clamp(0.0, wf), b.clamp(0.0, wf));
            let x0floor = x0.floor();
            let x0i = x0floor as usize;
            let x1ceil = x1.ceil();
            let x1i = x1ceil as usize;
            if x1i <= x0i + 1 {
                let xmf = 0.5 * (x0 + x1) - x0floor;
                self.a[ls + x0i] += d - d * xmf;
                self.a[ls + x0i + 1] += d * xmf;
            } else {
                let s = 1.0 / (x1 - x0);
                let x0f = x0 - x0floor;
                let a0 = 0.5 * s * (1.0 - x0f) * (1.0 - x0f);
                let x1f = x1 - x1ceil + 1.0;
                let am = 0.5 * s * x1f * x1f;
                self.a[ls + x0i] += d * a0;
                if x1i == x0i + 2 {
                    self.a[ls + x0i + 1] += d * (1.0 - a0 - am);
                } else {
                    let a1 = s * (1.5 - x0f);
                    self.a[ls + x0i + 1] += d * (a1 - a0);
                    for xi in x0i + 2..x1i - 1 {
                        self.a[ls + xi] += d * s;
                    }
                    let a2 = a1 + (x1i - x0i - 3) as f32 * s;
                    self.a[ls + x1i - 1] += d * (1.0 - a2 - am);
                }
                self.a[ls + x1i] += d * am;
            }
            x = xnext;
        }
    }

    fn finish(self) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.w * self.h);
        for row in self.a.chunks(self.stride) {
            let mut sum = 0.0f32;
            for &v in &row[..self.w] {
                sum += v;
                out.push((sum.abs().min(1.0) * 255.0 + 0.5) as u8);
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x0: f32, y0: f32, x1: f32, y1: f32) -> Outline {
        let p = Point::new;
        Outline {
            segments: vec![
                Segment::MoveTo(p(x0, y0)),
                Segment::LineTo(p(x1, y0)),
                Segment::LineTo(p(x1, y1)),
                Segment::LineTo(p(x0, y1)),
                Segment::Close,
            ],
        }
    }

    #[test]
    fn rectangle_aligne_et_demi_pixel() {
        let b = rasterize(&rect(0.0, 0.0, 3.0, 2.0), 1.0, 0.0, 0.0).unwrap();
        assert_eq!((b.width, b.height, b.left, b.top), (3, 2, 0, 2));
        assert!(b.data.iter().all(|&v| v == 255));
        // 2.5 px wide: last column half covered.
        let b = rasterize(&rect(0.0, 0.0, 2.5, 1.0), 1.0, 0.0, 0.0).unwrap();
        assert_eq!(b.data, vec![255, 255, 128]);
    }

    #[test]
    fn disque_cubique_aire() {
        // Circle of radius 10 from four cubics: expected area ~ pi r^2.
        let k = 0.552_284_8 * 10.0;
        let p = Point::new;
        let o = Outline {
            segments: vec![
                Segment::MoveTo(p(10.0, 0.0)),
                Segment::CubicTo(p(10.0, k), p(k, 10.0), p(0.0, 10.0)),
                Segment::CubicTo(p(-k, 10.0), p(-10.0, k), p(-10.0, 0.0)),
                Segment::CubicTo(p(-10.0, -k), p(-k, -10.0), p(0.0, -10.0)),
                Segment::CubicTo(p(k, -10.0), p(10.0, -k), p(10.0, 0.0)),
                Segment::Close,
            ],
        };
        let b = rasterize(&o, 1.0, 0.3, 0.7).unwrap();
        let area: f32 = b.data.iter().map(|&v| v as f32 / 255.0).sum();
        assert!((area - 314.16).abs() < 1.5, "area {area}");
    }

    #[test]
    fn entrees_degenerees() {
        assert!(rasterize(&Outline::default(), 1.0, 0.0, 0.0).unwrap().data.is_empty());
        assert!(rasterize(&rect(0.0, 0.0, 1.0, 1.0), f32::NAN, 0.0, 0.0).is_err());
        assert!(rasterize(&rect(0.0, 0.0, 1e9, 1.0), 1.0, 0.0, 0.0).is_err());
        assert!(rasterize(&rect(0.0, 0.0, f32::INFINITY, 1.0), 1.0, 0.0, 0.0).is_ok());
    }
}
