//! Representation of glyph contours (quadratic and cubic curves).

/// Point in font units (y axis upward).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Point {
    pub x: f32,
    pub y: f32,
}

impl Point {
    pub const fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }
}

/// Contour segment.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Segment {
    MoveTo(Point),
    LineTo(Point),
    /// Quadratic curve (control, end).
    QuadTo(Point, Point),
    /// Cubic curve (control 1, control 2, end).
    CubicTo(Point, Point, Point),
    Close,
}

/// Set of contours of a glyph.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Outline {
    pub segments: Vec<Segment>,
}

impl Outline {
    /// True if the glyph has no contour (a space, for example).
    pub fn is_empty(&self) -> bool {
        self.segments.is_empty()
    }

    /// Applies x' = a·x + c·y + dx, y' = b·x + d·y + dy to every point.
    pub fn transform(&mut self, m: [f32; 4], dx: f32, dy: f32) {
        let t = |p: &mut Point| {
            let (x, y) = (p.x, p.y);
            p.x = m[0] * x + m[2] * y + dx;
            p.y = m[1] * x + m[3] * y + dy;
        };
        for s in &mut self.segments {
            match s {
                Segment::MoveTo(a) | Segment::LineTo(a) => t(a),
                Segment::QuadTo(a, b) => {
                    t(a);
                    t(b);
                }
                Segment::CubicTo(a, b, c) => {
                    t(a);
                    t(b);
                    t(c);
                }
                Segment::Close => {}
            }
        }
    }

    /// Appends the contours of `other`.
    pub fn append(&mut self, other: Outline) {
        self.segments.extend(other.segments);
    }
}
