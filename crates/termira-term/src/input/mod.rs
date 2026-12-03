//! Encoding of input (keyboard, mouse, paste) toward the child program.
//!
//! The module is split as follows:
//! - [`legacy`]: xterm legacy mode (PC keys, numeric keypad, Alt = ESC prefix);
//! - [`modifyother`]: `modifyOtherKeys` 0/1/2 (`CSI 27 ; mods ; code ~`);
//! - [`kitty`]: Kitty keyboard protocol (progressive enhancement, `CSI … u`);
//! - [`mouse`]: X10, UTF-8, SGR, SGR-pixels, motion, wheels;
//! - [`paste`]: secure bracketed paste.
//!
//! The parts that follow Ghostty (key tables, Ctrl/Alt rules, mouse encoding) are
//! Rust rewrites of Ghostty's MIT code; see `VENDORED.md` and the headers.
//! Terminal state (modes) arrives through [`TermMode`], which `Term` updates from the
//! sequences `CSI > u`, `CSI < u`, `CSI = u`, `CSI > 4 ; n m`, `CSI ? 1006 h`, and so on.

mod kitty;
mod legacy;
mod modifyother;
mod mouse;
mod paste;
#[cfg(test)]
mod tests_kitty;
#[cfg(test)]
mod tests_legacy;
#[cfg(test)]
mod tests_mouse;
#[cfg(test)]
mod tests_roundtrip;

use crate::term::TermMode;

pub use mouse::{Button, MouseEvent, MousePos, encode_mouse, encode_mouse_at, mouse_wanted};
pub use paste::{PasteWarning, SanitizedPaste, paste_bytes, sanitize_paste};

/// Modifier bits. The first four keep the layout of `termira_config::Mods`
/// (ctrl 1, shift 2, alt 4, super 8); the rest serve the Kitty protocol.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Mods(pub u8);

impl Mods {
    pub const CTRL: u8 = 1;
    pub const SHIFT: u8 = 2;
    pub const ALT: u8 = 4;
    pub const SUPER: u8 = 8;
    pub const HYPER: u8 = 16;
    pub const META: u8 = 32;
    pub const CAPS_LOCK: u8 = 64;
    pub const NUM_LOCK: u8 = 128;
    /// "Binding" modifiers: everything except the locks.
    const BINDING: u8 = 0x3f;

    pub fn has(self, m: u8) -> bool {
        self.0 & m != 0
    }

    /// The modifiers without the Caps/Num locks.
    pub fn binding(self) -> Mods {
        Mods(self.0 & Self::BINDING)
    }

    /// Modifier-parameter value of the Kitty protocol (bits + 1).
    /// Kitty order: shift 1, alt 2, ctrl 4, super 8, hyper 16, meta 32, caps 64, num 128.
    pub fn kitty_param(self) -> u16 {
        let b = |m: u8, v: u16| if self.has(m) { v } else { 0 };
        1 + b(Self::SHIFT, 1)
            + b(Self::ALT, 2)
            + b(Self::CTRL, 4)
            + b(Self::SUPER, 8)
            + b(Self::HYPER, 16)
            + b(Self::META, 32)
            + b(Self::CAPS_LOCK, 64)
            + b(Self::NUM_LOCK, 128)
    }

    /// xterm-style modifier parameter (shift, alt, ctrl, super; without locks).
    pub fn xterm_param(self) -> u16 {
        Mods(self.0 & (Self::SHIFT | Self::ALT | Self::CTRL | Self::SUPER)).kitty_param()
    }

    /// True when at least one xterm binding modifier is active.
    pub(crate) fn any_xterm(self) -> bool {
        self.0 & (Self::SHIFT | Self::ALT | Self::CTRL | Self::SUPER) != 0
    }
}

/// Numeric-keypad keys.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Keypad {
    /// Digit 0 through 9.
    Digit(u8),
    Decimal,
    Divide,
    Multiply,
    Subtract,
    Add,
    Enter,
    Equal,
    Separator,
    Left,
    Right,
    Up,
    Down,
    PageUp,
    PageDown,
    Home,
    End,
    Insert,
    Delete,
    Begin,
}

/// Media keys (Kitty codes 57428 through 57440).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Media {
    Play,
    Pause,
    PlayPause,
    Reverse,
    Stop,
    FastForward,
    Rewind,
    TrackNext,
    TrackPrevious,
    Record,
    VolumeDown,
    VolumeUp,
    Mute,
}

/// Modifier keys taken alone (Kitty codes 57441 through 57454).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModKey {
    LeftShift,
    LeftControl,
    LeftAlt,
    LeftSuper,
    LeftHyper,
    LeftMeta,
    RightShift,
    RightControl,
    RightAlt,
    RightSuper,
    RightHyper,
    RightMeta,
    IsoLevel3Shift,
    IsoLevel5Shift,
}

impl ModKey {
    /// [`Mods`] bit corresponding to this key (0 for the ISO level shifts).
    pub(crate) fn bit(self) -> u8 {
        use ModKey::*;
        match self {
            LeftShift | RightShift => Mods::SHIFT,
            LeftControl | RightControl => Mods::CTRL,
            LeftAlt | RightAlt => Mods::ALT,
            LeftSuper | RightSuper => Mods::SUPER,
            LeftHyper | RightHyper => Mods::HYPER,
            LeftMeta | RightMeta => Mods::META,
            IsoLevel3Shift | IsoLevel5Shift => 0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Named {
    Enter,
    Tab,
    Backspace,
    Escape,
    Up,
    Down,
    Left,
    Right,
    Home,
    End,
    PageUp,
    PageDown,
    Insert,
    Delete,
    /// Function keys F1 through F35.
    F(u8),
    Menu,
    PrintScreen,
    Pause,
    ScrollLock,
    CapsLock,
    NumLock,
    Keypad(Keypad),
    Media(Media),
    Modifier(ModKey),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Key {
    /// Text produced by the key (Shift and layout included), or the base character when Ctrl is held.
    Text(String),
    Named(Named),
}

/// Kind of keyboard event.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum KeyAction {
    #[default]
    Press,
    Repeat,
    Release,
}

/// Complete keyboard event, for the Kitty protocol.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyEvent {
    pub key: Key,
    pub mods: Mods,
    pub action: KeyAction,
    /// Code point of the key without Shift ("unshifted key"). Default: lowercase of the text.
    pub unshifted: Option<char>,
    /// Key of the base layout (for example `c` on a Cyrillic keyboard).
    pub base_layout: Option<char>,
    /// Associated text when it differs from that of `Key::Text` (default: the key's text).
    pub text: Option<String>,
}

impl KeyEvent {
    pub fn new(key: Key, mods: Mods) -> Self {
        KeyEvent {
            key,
            mods,
            action: KeyAction::Press,
            unshifted: None,
            base_layout: None,
            text: None,
        }
    }
    pub fn with_action(mut self, action: KeyAction) -> Self {
        self.action = action;
        self
    }
    pub fn with_unshifted(mut self, c: char) -> Self {
        self.unshifted = Some(c);
        self
    }
    pub fn with_base_layout(mut self, c: char) -> Self {
        self.base_layout = Some(c);
        self
    }
    pub fn with_text(mut self, t: &str) -> Self {
        self.text = Some(t.to_owned());
        self
    }
}

/// `modifyOtherKeys` level reported by the terminal (0, 1, or 2).
pub fn modify_other_level(mode: TermMode) -> u8 {
    if mode.contains(TermMode::MODIFY_OTHER_KEYS_2) {
        2
    } else {
        u8::from(mode.contains(TermMode::MODIFY_OTHER_KEYS_1))
    }
}

/// Bytes to send to the PTY for a key press, or `None` when the key produces nothing.
/// Adapter for the old API: equivalent to [`encode_key_event`] with a plain press.
pub fn encode_key(key: &Key, m: Mods, mode: TermMode) -> Option<Vec<u8>> {
    encode_key_event(&KeyEvent::new(key.clone(), m), mode)
}

/// Encodes a keyboard event according to the active modes: the Kitty protocol when at least one of its
/// flags is set, otherwise legacy mode (with `modifyOtherKeys` if any).
pub fn encode_key_event(ev: &KeyEvent, mode: TermMode) -> Option<Vec<u8>> {
    // DECARM reset: the keyboard does not auto-repeat.
    if ev.action == KeyAction::Repeat && mode.contains(TermMode::NO_AUTO_REPEAT) {
        return None;
    }
    let out = if mode.intersects(TermMode::KITTY_KEYBOARD_PROTOCOL) {
        kitty::encode(ev, mode)
    } else {
        legacy::encode(ev, mode)
    };
    out.filter(|v| !v.is_empty())
}

/// Wheel scrolling on the alternate screen without mouse mode: arrow keys.
pub fn alternate_scroll(up: bool, lines: usize, mode: TermMode) -> Vec<u8> {
    let seq: &[u8] = match (up, mode.contains(TermMode::APP_CURSOR)) {
        (true, true) => b"\x1bOA",
        (true, false) => b"\x1b[A",
        (false, true) => b"\x1bOB",
        (false, false) => b"\x1b[B",
    };
    seq.repeat(lines)
}
