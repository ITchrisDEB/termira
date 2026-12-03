// [termira] Port of Ghostty (faithful Rust rewrite of the Zig code), https://github.com/ghostty-org/ghostty
// Original file: src/input/mouse_encode.zig
// Upstream commit: 19da8d4c75b0f37d3cf53c3718d4538049c3f214
// License: MIT, Copyright (c) 2024 Mitchell Hashimoto, Ghostty contributors (see VENDORED.md)

//! Encoding of mouse events: X10 (mode 9), normal, button, any motion, with the
//! legacy, UTF-8 (1005), SGR (1006), and SGR-pixels (1016) formats.
//!
//! Rust rewrite of Ghostty's `src/input/mouse_encode.zig`
//! (MIT, Copyright (c) 2024 Mitchell Hashimoto, Ghostty contributors): button codes,
//! modifier bits, the legacy format's ceiling of 223, legacy release = button 3.

use super::Mods;
use crate::term::TermMode;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Button {
    Left,
    Middle,
    Right,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MouseEvent {
    Press(Button),
    Release(Button),
    /// Motion with a button possibly held.
    Motion(Option<Button>),
    WheelUp,
    WheelDown,
    WheelLeft,
    WheelRight,
}

/// Position of an event: cell (0-based) and, when known, pixel position in the terminal
/// space (origin at the top left of the grid) for SGR-pixels mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MousePos {
    pub col: usize,
    pub row: usize,
    pub pixel: Option<(i32, i32)>,
}

impl MousePos {
    pub fn cell(col: usize, row: usize) -> Self {
        MousePos {
            col,
            row,
            pixel: None,
        }
    }
}

/// Does the application want this kind of event?
pub fn mouse_wanted(ev: MouseEvent, mode: TermMode) -> bool {
    if !mode.intersects(TermMode::MOUSE_MODE) {
        return false;
    }
    if mode.contains(TermMode::MOUSE_X10) {
        // X10: presses of the three buttons only.
        return matches!(ev, MouseEvent::Press(_));
    }
    match ev {
        MouseEvent::Motion(Some(_)) => {
            mode.intersects(TermMode::MOUSE_DRAG | TermMode::MOUSE_MOTION)
        }
        MouseEvent::Motion(None) => mode.contains(TermMode::MOUSE_MOTION),
        _ => true,
    }
}

/// Encodes a mouse event (0-based cell coordinates).
pub fn encode_mouse(
    ev: MouseEvent,
    col: usize,
    row: usize,
    m: Mods,
    mode: TermMode,
) -> Option<Vec<u8>> {
    encode_mouse_at(ev, MousePos::cell(col, row), m, mode)
}

/// Like [`encode_mouse`], with the pixel position for SGR-pixels mode (1016).
/// Without pixels, that mode falls back to the SGR cell format.
pub fn encode_mouse_at(ev: MouseEvent, pos: MousePos, m: Mods, mode: TermMode) -> Option<Vec<u8>> {
    if !mouse_wanted(ev, mode) {
        return None;
    }
    let pixels = mode.contains(TermMode::SGR_PIXEL_MOUSE);
    let sgr = pixels || mode.contains(TermMode::SGR_MOUSE);
    let btn = |b: Button| match b {
        Button::Left => 0u16,
        Button::Middle => 1,
        Button::Right => 2,
    };
    let (mut code, release) = match ev {
        MouseEvent::Press(b) => (btn(b), false),
        MouseEvent::Release(b) => (if sgr { btn(b) } else { 3 }, true),
        MouseEvent::Motion(Some(b)) => (btn(b) + 32, false),
        MouseEvent::Motion(None) => (3 + 32, false),
        MouseEvent::WheelUp => (64, false),
        MouseEvent::WheelDown => (65, false),
        MouseEvent::WheelLeft => (66, false),
        MouseEvent::WheelRight => (67, false),
    };
    // X10 does not transmit modifiers.
    if !mode.contains(TermMode::MOUSE_X10) {
        if m.has(Mods::SHIFT) {
            code += 4;
        }
        if m.has(Mods::ALT) {
            code += 8;
        }
        if m.has(Mods::CTRL) {
            code += 16;
        }
    }
    let end = if release { 'm' } else { 'M' };
    if sgr {
        let (x, y) = match (pixels, pos.pixel) {
            (true, Some((px, py))) => (px as i64, py as i64),
            _ => (pos.col as i64 + 1, pos.row as i64 + 1),
        };
        return Some(format!("\x1b[<{code};{x};{y}{end}").into_bytes());
    }
    if mode.contains(TermMode::UTF8_MOUSE) {
        let mut out = b"\x1b[M".to_vec();
        for v in [32 + code as u32, 33 + pos.col as u32, 33 + pos.row as u32] {
            // Past 2015, the UTF-8 format cannot encode the value.
            let c = if v <= 0x7ff {
                char::from_u32(v)?
            } else {
                return None;
            };
            let mut buf = [0u8; 4];
            out.extend_from_slice(c.encode_utf8(&mut buf).as_bytes());
        }
        return Some(out);
    }
    if pos.col > 222 || pos.row > 222 {
        return None;
    }
    Some(vec![
        0x1b,
        b'[',
        b'M',
        (32 + code) as u8,
        (pos.col + 33) as u8,
        (pos.row + 33) as u8,
    ])
}
