//! Packing of history lines (code written for termira, MIT license).
//!
//! A line that leaves the "hot" region of the scrollback is replaced by a small block of bytes:
//! width, occupied length, a style table local to the line, runs (style, length), then
//! UTF-8 text. Default cells at the end of the line are implicit. The block is expanded on
//! demand (access, resize, reflow); see `Storage`.

use crate::term::cell::{Cell, Flags};
use crate::vte::ansi::{Color, NamedColor, Rgb};

/// A cell that can be packed into a history line.
///
/// The default methods pack nothing: the line then stays stored at full width.
pub trait Packable: Sized + Default + Clone + PartialEq + Send {
    /// Writes `n`, then the cell payload, into `out`. Returns `false` when the line is
    /// not packable (the contents of `out` are then ignored).
    fn pack(_cells: &[Self], _out: &mut Vec<u8>) -> bool {
        false
    }

    /// Rereads `n` cells written by [`Packable::pack`] (after the `n` field) and appends them to `out`.
    fn unpack(_data: &[u8], n: usize, out: &mut Vec<Self>) {
        out.extend((0..n).map(|_| Self::default()));
    }
}

impl Packable for usize {}
impl Packable for char {}

pub(crate) fn put_varint(out: &mut Vec<u8>, mut v: usize) {
    while v >= 0x80 {
        out.push((v as u8 & 0x7f) | 0x80);
        v >>= 7;
    }
    out.push(v as u8);
}

pub(crate) fn get_varint(data: &[u8], pos: &mut usize) -> usize {
    let mut v = 0usize;
    let mut shift = 0;
    while let Some(&b) = data.get(*pos) {
        *pos += 1;
        v |= ((b & 0x7f) as usize) << shift;
        if b & 0x80 == 0 {
            break;
        }
        shift += 7;
    }
    v
}

const NAMED: [NamedColor; 29] = [
    NamedColor::Black,
    NamedColor::Red,
    NamedColor::Green,
    NamedColor::Yellow,
    NamedColor::Blue,
    NamedColor::Magenta,
    NamedColor::Cyan,
    NamedColor::White,
    NamedColor::BrightBlack,
    NamedColor::BrightRed,
    NamedColor::BrightGreen,
    NamedColor::BrightYellow,
    NamedColor::BrightBlue,
    NamedColor::BrightMagenta,
    NamedColor::BrightCyan,
    NamedColor::BrightWhite,
    NamedColor::Foreground,
    NamedColor::Background,
    NamedColor::Cursor,
    NamedColor::DimBlack,
    NamedColor::DimRed,
    NamedColor::DimGreen,
    NamedColor::DimYellow,
    NamedColor::DimBlue,
    NamedColor::DimMagenta,
    NamedColor::DimCyan,
    NamedColor::DimWhite,
    NamedColor::BrightForeground,
    NamedColor::DimForeground,
];

fn put_color(out: &mut Vec<u8>, c: Color) {
    match c {
        // A named color fits in one byte (0..=28).
        Color::Named(n) => out.push(NAMED.iter().position(|x| *x == n).unwrap_or(16) as u8),
        Color::Indexed(i) => out.extend_from_slice(&[0x80, i]),
        Color::Spec(Rgb { r, g, b }) => out.extend_from_slice(&[0x81, r, g, b]),
    }
}

fn get_color(data: &[u8], pos: &mut usize) -> Color {
    let tag = data[*pos];
    *pos += 1;
    match tag {
        0x80 => {
            *pos += 1;
            Color::Indexed(data[*pos - 1])
        },
        0x81 => {
            *pos += 3;
            Color::Spec(Rgb { r: data[*pos - 3], g: data[*pos - 2], b: data[*pos - 1] })
        },
        n => Color::Named(NAMED[(n as usize).min(NAMED.len() - 1)]),
    }
}

type Style = (Color, Color, Flags);

impl Packable for Cell {
    fn pack(cells: &[Cell], out: &mut Vec<u8>) -> bool {
        // Cells with rare content (combining marks, hyperlink, underline color)
        // keep the line at full width.
        let first = &cells[0];
        let mut uniform = true;
        for c in cells {
            if c.extra.is_some() {
                return false;
            }
            uniform &= c.fg == first.fg && c.bg == first.bg && c.flags == first.flags;
        }
        put_varint(out, cells.len());

        let mut buf = [0u8; 4];
        if uniform {
            // Common case: a single style, a single run.
            put_varint(out, 1);
            put_color(out, first.fg);
            put_color(out, first.bg);
            put_varint(out, first.flags.bits() as usize);
            put_varint(out, 1);
            put_varint(out, 0);
            put_varint(out, cells.len());
            for c in cells {
                put_char(out, c.c, &mut buf);
            }
            return true;
        }

        let mut styles: Vec<Style> = Vec::new();
        let mut runs: Vec<(usize, usize)> = Vec::new();
        for c in cells {
            let st = (c.fg, c.bg, c.flags);
            let idx = match styles.iter().position(|s| *s == st) {
                Some(i) => i,
                None => {
                    styles.push(st);
                    styles.len() - 1
                },
            };
            match runs.last_mut() {
                Some((i, len)) if *i == idx => *len += 1,
                _ => runs.push((idx, 1)),
            }
        }

        put_varint(out, styles.len());
        for (fg, bg, flags) in &styles {
            put_color(out, *fg);
            put_color(out, *bg);
            put_varint(out, flags.bits() as usize);
        }
        put_varint(out, runs.len());
        for (i, len) in runs {
            put_varint(out, i);
            put_varint(out, len);
        }
        for c in cells {
            put_char(out, c.c, &mut buf);
        }
        true
    }

    fn unpack(data: &[u8], n: usize, out: &mut Vec<Cell>) {
        let mut pos = 0;
        let nstyles = get_varint(data, &mut pos);
        let mut styles: Vec<Style> = Vec::with_capacity(nstyles);
        for _ in 0..nstyles {
            let fg = get_color(data, &mut pos);
            let bg = get_color(data, &mut pos);
            let flags = Flags::from_bits_truncate(get_varint(data, &mut pos) as u16);
            styles.push((fg, bg, flags));
        }
        let nruns = get_varint(data, &mut pos);
        let mut runs = Vec::with_capacity(nruns);
        for _ in 0..nruns {
            let i = get_varint(data, &mut pos);
            let len = get_varint(data, &mut pos);
            runs.push((i, len));
        }
        let text = String::from_utf8_lossy(&data[pos..]);
        let mut chars = text.chars();
        out.reserve(n);
        for (i, len) in runs {
            let (fg, bg, flags) = styles[i];
            for _ in 0..len {
                let c = chars.next().unwrap_or(' ');
                out.push(Cell { c, fg, bg, flags, extra: None });
            }
        }
    }
}

#[inline]
fn put_char(out: &mut Vec<u8>, c: char, buf: &mut [u8; 4]) {
    if c.is_ascii() {
        out.push(c as u8);
    } else {
        out.extend_from_slice(c.encode_utf8(buf).as_bytes());
    }
}
