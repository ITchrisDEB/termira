// [termira] Port of Ghostty (faithful Rust rewrite of the Zig code), https://github.com/ghostty-org/ghostty
// Original files: src/input/function_keys.zig and src/input/key_encode.zig (legacy function)
// Upstream commit: 19da8d4c75b0f37d3cf53c3718d4538049c3f214
// License: MIT, Copyright (c) 2024 Mitchell Hashimoto, Ghostty contributors (see VENDORED.md)

//! Legacy encoding: xterm "PC" keys, numeric keypad, Alt = ESC prefix, Ctrl = C0.
//!
//! The sequence tables (function keys, keypad in application mode, Enter/Tab/Backspace
//! with modifiers) are a Rust rewrite of `src/input/function_keys.zig` and
//! of the `legacy` function of Ghostty's `src/input/key_encode.zig`
//! (MIT, Copyright (c) 2024 Mitchell Hashimoto, Ghostty contributors).

use super::modifyother::{applies_to_char, applies_to_special, csi27};
use super::{Key, KeyAction, KeyEvent, Keypad, Mods, Named, modify_other_level};
use crate::term::TermMode;

pub(super) fn encode(ev: &KeyEvent, mode: TermMode) -> Option<Vec<u8>> {
    if ev.action == KeyAction::Release {
        return None;
    }
    match &ev.key {
        Key::Text(t) => text(t, ev.mods, mode),
        Key::Named(n) => named(*n, ev.mods, mode),
    }
}

/// C0 byte of Ctrl + character (xterm's classic table).
pub(super) fn ctrl_c0(c: char) -> Option<u8> {
    Some(match c.to_ascii_lowercase() {
        l @ 'a'..='z' => l as u8 - b'a' + 1,
        ' ' | '2' | '@' => 0,
        '[' | '3' => 0x1b,
        '\\' | '4' => 0x1c,
        ']' | '5' => 0x1d,
        '^' | '6' | '~' => 0x1e,
        '_' | '7' | '-' | '/' => 0x1f,
        '8' | '?' => 0x7f,
        _ => return None,
    })
}

fn text(t: &str, m: Mods, mode: TermMode) -> Option<Vec<u8>> {
    let mut chars = t.chars();
    let c = chars.next()?;
    let single = chars.next().is_none();
    let alt = m.has(Mods::ALT);
    let level = modify_other_level(mode);
    if single {
        let c0 = if m.has(Mods::CTRL) { ctrl_c0(c) } else { None };
        if level > 0 && applies_to_char(c, m, level, c0.is_some()) {
            return Some(csi27(m, c as u32));
        }
        if let Some(b) = c0 {
            return Some(if alt { vec![0x1b, b] } else { vec![b] });
        }
    }
    let mut out = Vec::with_capacity(t.len() + 1);
    if alt {
        out.push(0x1b);
    }
    out.extend_from_slice(t.as_bytes());
    Some(out)
}

fn csi_final(final_byte: char, m: Mods, ss3: bool) -> Vec<u8> {
    if m.any_xterm() {
        format!("\x1b[1;{}{}", m.xterm_param(), final_byte).into_bytes()
    } else if ss3 {
        format!("\x1bO{final_byte}").into_bytes()
    } else {
        format!("\x1b[{final_byte}").into_bytes()
    }
}

fn csi_tilde(n: u8, m: Mods) -> Vec<u8> {
    if m.any_xterm() {
        format!("\x1b[{};{}~", n, m.xterm_param()).into_bytes()
    } else {
        format!("\x1b[{n}~").into_bytes()
    }
}

/// `~` code of keys F5 through F25 (F1 through F4 use SS3 or `CSI 1 ; m P-S`).
fn f_tilde(n: u8) -> Option<u8> {
    Some(match n {
        5 => 15,
        6 => 17,
        7 => 18,
        8 => 19,
        9 => 20,
        10 => 21,
        11 => 23,
        12 => 24,
        13 => 25,
        14 => 26,
        15 => 28,
        16 => 29,
        17 => 31,
        18 => 32,
        19 => 33,
        20 => 34,
        21 => 42,
        22 => 43,
        23 => 44,
        24 => 45,
        25 => 46,
        _ => return None,
    })
}

/// "Navigation" equivalent of a keypad key (Left, Home, Delete…).
fn keypad_nav(k: Keypad) -> Option<Named> {
    Some(match k {
        Keypad::Left => Named::Left,
        Keypad::Right => Named::Right,
        Keypad::Up => Named::Up,
        Keypad::Down => Named::Down,
        Keypad::PageUp => Named::PageUp,
        Keypad::PageDown => Named::PageDown,
        Keypad::Home => Named::Home,
        Keypad::End => Named::End,
        Keypad::Insert => Named::Insert,
        Keypad::Delete => Named::Delete,
        _ => return None,
    })
}

/// (SS3 letter of application mode, text of numeric mode) for the keypad keys.
pub(super) fn keypad_pair(k: Keypad) -> Option<(char, &'static str)> {
    const DIGITS: [(char, &str); 10] = [
        ('p', "0"),
        ('q', "1"),
        ('r', "2"),
        ('s', "3"),
        ('t', "4"),
        ('u', "5"),
        ('v', "6"),
        ('w', "7"),
        ('x', "8"),
        ('y', "9"),
    ];
    Some(match k {
        Keypad::Digit(d) => *DIGITS.get(d as usize)?,
        Keypad::Decimal => ('n', "."),
        Keypad::Divide => ('o', "/"),
        Keypad::Multiply => ('j', "*"),
        Keypad::Subtract => ('m', "-"),
        Keypad::Add => ('k', "+"),
        Keypad::Enter => ('M', "\r"),
        Keypad::Equal => ('X', "="),
        Keypad::Separator => ('l', ","),
        _ => return None,
    })
}

/// VT52 key encodings (arrows, PF1-PF4, application keypad `ESC ? x`).
fn vt52_key(n: Named, mode: TermMode) -> Option<Vec<u8>> {
    let l = match n {
        Named::Up => 'A',
        Named::Down => 'B',
        Named::Right => 'C',
        Named::Left => 'D',
        Named::F(k @ 1..=4) => ['P', 'Q', 'R', 'S'][k as usize - 1],
        Named::Keypad(k) if mode.contains(TermMode::APP_KEYPAD) => {
            let (letter, _) = keypad_pair(k)?;
            return Some(format!("\x1b?{letter}").into_bytes());
        },
        _ => return None,
    };
    Some(format!("\x1b{l}").into_bytes())
}

fn named(n: Named, m: Mods, mode: TermMode) -> Option<Vec<u8>> {
    let app = mode.contains(TermMode::APP_CURSOR);
    let alt = m.has(Mods::ALT);
    let ctrl = m.has(Mods::CTRL);
    let level = modify_other_level(mode);
    let special = |code: u32| applies_to_special(m, level).then(|| csi27(m, code));
    if mode.contains(TermMode::VT52)
        && !m.any_xterm()
        && let Some(v) = vt52_key(n, mode)
    {
        return Some(v);
    }
    Some(match n {
        Named::Enter => {
            if let Some(s) = special(13) {
                s
            } else if mode.contains(TermMode::LINE_FEED_NEW_LINE) {
                b"\r\n".to_vec()
            } else if alt {
                b"\x1b\r".to_vec()
            } else {
                b"\r".to_vec()
            }
        }
        Named::Tab => {
            if let Some(s) = special(9) {
                s
            } else if m.has(Mods::SHIFT) {
                b"\x1b[Z".to_vec()
            } else if alt {
                b"\x1b\t".to_vec()
            } else {
                b"\t".to_vec()
            }
        }
        Named::Backspace => {
            if let Some(s) = special(127) {
                s
            } else {
                // DECBKM set swaps the plain key to BS and Ctrl+Backspace to DEL.
                let bs = mode.contains(TermMode::BACKARROW_BS);
                let b = if ctrl != bs { 0x08 } else { 0x7f };
                if alt { vec![0x1b, b] } else { vec![b] }
            }
        }
        Named::Escape => {
            if let Some(s) = special(27) {
                s
            } else if alt {
                b"\x1b\x1b".to_vec()
            } else {
                b"\x1b".to_vec()
            }
        }
        Named::Up => csi_final('A', m, app),
        Named::Down => csi_final('B', m, app),
        Named::Right => csi_final('C', m, app),
        Named::Left => csi_final('D', m, app),
        Named::Home => csi_final('H', m, app),
        Named::End => csi_final('F', m, app),
        Named::Insert => csi_tilde(2, m),
        Named::Delete => csi_tilde(3, m),
        Named::PageUp => csi_tilde(5, m),
        Named::PageDown => csi_tilde(6, m),
        Named::Menu => csi_tilde(29, m),
        Named::F(k) => match k {
            1 | 2 | 4 => csi_final(['P', 'Q', 'R', 'S'][k as usize - 1], m, true),
            3 => {
                if m.any_xterm() {
                    csi_tilde(13, m)
                } else {
                    b"\x1bOR".to_vec()
                }
            }
            _ => csi_tilde(f_tilde(k)?, m),
        },
        Named::Keypad(k) => {
            if let Some(nav) = keypad_nav(k) {
                return named(nav, m, mode);
            }
            if k == Keypad::Begin {
                return Some(csi_final('E', m, app));
            }
            let (letter, plain) = keypad_pair(k)?;
            if mode.contains(TermMode::APP_KEYPAD) {
                if m.any_xterm() {
                    format!("\x1bO{}{}", m.xterm_param(), letter).into_bytes()
                } else {
                    format!("\x1bO{letter}").into_bytes()
                }
            } else if alt {
                [b"\x1b".as_slice(), plain.as_bytes()].concat()
            } else {
                plain.as_bytes().to_vec()
            }
        }
        // No legacy representation.
        Named::PrintScreen
        | Named::Pause
        | Named::ScrollLock
        | Named::CapsLock
        | Named::NumLock
        | Named::Media(_)
        | Named::Modifier(_) => return None,
    })
}
