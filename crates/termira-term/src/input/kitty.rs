// [termira] Partial port of Ghostty (faithful Rust rewrite of the Zig code), https://github.com/ghostty-org/ghostty
// Original files: src/input/key_encode.zig (kitty function) and src/input/kitty.zig (code table)
// Upstream commit: 19da8d4c75b0f37d3cf53c3718d4538049c3f214
// License: MIT, Copyright (c) 2024 Mitchell Hashimoto, Ghostty contributors (see VENDORED.md)

//! Kitty keyboard protocol, progressive enhancement.
//!
//! Written from the public specification (https://sw.kovidgoyal.net/kitty/keyboard-protocol/),
//! without reading kitty's code (GPLv3). The fallback rules (Enter/Tab/Backspace, raw
//! text without a modifier, associated text) follow `kitty()` in Ghostty's `src/input/key_encode.zig`
//! (MIT, Copyright (c) 2024 Mitchell Hashimoto, Ghostty contributors), rewritten in Rust.
//!
//! General form: `CSI code[:shifted-key[:base-key]] ; modifiers[:event] ; text u`.
//! Functional keys with a final letter (arrows, F1, F2, F4, Home, End) keep their
//! letter: `CSI 1 ; modifiers[:event] letter`.

use super::{Key, KeyAction, KeyEvent, Keypad, Media, ModKey, Mods, Named};
use crate::term::TermMode;

/// (code, final letter) of a named key according to the functional-key table.
pub(super) fn named_code(n: Named) -> Option<(u32, char)> {
    Some(match n {
        Named::Escape => (27, 'u'),
        Named::Enter => (13, 'u'),
        Named::Tab => (9, 'u'),
        Named::Backspace => (127, 'u'),
        Named::Insert => (2, '~'),
        Named::Delete => (3, '~'),
        Named::Left => (1, 'D'),
        Named::Right => (1, 'C'),
        Named::Up => (1, 'A'),
        Named::Down => (1, 'B'),
        Named::PageUp => (5, '~'),
        Named::PageDown => (6, '~'),
        Named::Home => (1, 'H'),
        Named::End => (1, 'F'),
        Named::CapsLock => (57358, 'u'),
        Named::ScrollLock => (57359, 'u'),
        Named::NumLock => (57360, 'u'),
        Named::PrintScreen => (57361, 'u'),
        Named::Pause => (57362, 'u'),
        Named::Menu => (57363, 'u'),
        Named::F(1) => (1, 'P'),
        Named::F(2) => (1, 'Q'),
        Named::F(3) => (13, '~'),
        Named::F(4) => (1, 'S'),
        Named::F(n @ 5..=12) => (([15, 17, 18, 19, 20, 21, 23, 24])[n as usize - 5], '~'),
        Named::F(n @ 13..=35) => (57376 + (n as u32 - 13), 'u'),
        Named::F(_) => return None,
        Named::Keypad(k) => (keypad_code(k), 'u'),
        Named::Media(m) => (media_code(m), 'u'),
        Named::Modifier(m) => (modifier_code(m), 'u'),
    })
}

fn keypad_code(k: Keypad) -> u32 {
    match k {
        Keypad::Digit(d) => 57399 + d.min(9) as u32,
        Keypad::Decimal => 57409,
        Keypad::Divide => 57410,
        Keypad::Multiply => 57411,
        Keypad::Subtract => 57412,
        Keypad::Add => 57413,
        Keypad::Enter => 57414,
        Keypad::Equal => 57415,
        Keypad::Separator => 57416,
        Keypad::Left => 57417,
        Keypad::Right => 57418,
        Keypad::Up => 57419,
        Keypad::Down => 57420,
        Keypad::PageUp => 57421,
        Keypad::PageDown => 57422,
        Keypad::Home => 57423,
        Keypad::End => 57424,
        Keypad::Insert => 57425,
        Keypad::Delete => 57426,
        Keypad::Begin => 57427,
    }
}

fn media_code(m: Media) -> u32 {
    57428
        + match m {
            Media::Play => 0,
            Media::Pause => 1,
            Media::PlayPause => 2,
            Media::Reverse => 3,
            Media::Stop => 4,
            Media::FastForward => 5,
            Media::Rewind => 6,
            Media::TrackNext => 7,
            Media::TrackPrevious => 8,
            Media::Record => 9,
            Media::VolumeDown => 10,
            Media::VolumeUp => 11,
            Media::Mute => 12,
        }
}

fn modifier_code(m: ModKey) -> u32 {
    57441
        + match m {
            ModKey::LeftShift => 0,
            ModKey::LeftControl => 1,
            ModKey::LeftAlt => 2,
            ModKey::LeftSuper => 3,
            ModKey::LeftHyper => 4,
            ModKey::LeftMeta => 5,
            ModKey::RightShift => 6,
            ModKey::RightControl => 7,
            ModKey::RightAlt => 8,
            ModKey::RightSuper => 9,
            ModKey::RightHyper => 10,
            ModKey::RightMeta => 11,
            ModKey::IsoLevel3Shift => 12,
            ModKey::IsoLevel5Shift => 13,
        }
}

fn is_control(c: char) -> bool {
    (c as u32) < 0x20 || c as u32 == 0x7f
}

/// Drapeaux Kitty actifs.
struct Flags {
    all: bool,
    events: bool,
    alternates: bool,
    text: bool,
}

pub(super) fn encode(ev: &KeyEvent, mode: TermMode) -> Option<Vec<u8>> {
    let fl = Flags {
        all: mode.contains(TermMode::REPORT_ALL_KEYS_AS_ESC),
        events: mode.contains(TermMode::REPORT_EVENT_TYPES),
        alternates: mode.contains(TermMode::REPORT_ALTERNATE_KEYS),
        text: mode.contains(TermMode::REPORT_ASSOCIATED_TEXT),
    };
    let release = ev.action == KeyAction::Release;
    if release {
        if !fl.events {
            return None;
        }
        // Enter, Tab, and Backspace do not report their release without "report all".
        if !fl.all
            && matches!(
                ev.key,
                Key::Named(Named::Enter | Named::Tab | Named::Backspace)
            )
        {
            return None;
        }
    }
    let mut mods = ev.mods;
    let bmods = mods.binding();

    // Key resolution.
    let (code, fin, is_text_key, mod_only) = match &ev.key {
        Key::Named(n) => {
            let (code, fin) = named_code(*n)?;
            let mod_only = matches!(n, Named::CapsLock | Named::NumLock | Named::Modifier(_));
            if let Named::Modifier(mk) = n {
                // The modifier key itself appears among its modifiers on press.
                mods = Mods(if release {
                    mods.0 & !mk.bit()
                } else {
                    mods.0 | mk.bit()
                });
            }
            (code, fin, false, mod_only)
        }
        Key::Text(t) => {
            let mut it = t.chars();
            let first = it.next()?;
            if it.next().is_some() || is_control(first) {
                // Composed text (input method): sent as is, never on release.
                return (!release).then(|| t.as_bytes().to_vec());
            }
            let unshifted = ev
                .unshifted
                .unwrap_or_else(|| first.to_lowercase().next().unwrap_or(first));
            (unshifted as u32, 'u', true, false)
        }
    };
    if mod_only && !fl.all {
        return None;
    }

    if !fl.all {
        if bmods.0 == 0 {
            match ev.key {
                Key::Named(Named::Enter) => return Some(b"\r".to_vec()),
                Key::Named(Named::Tab) => return Some(b"\t".to_vec()),
                Key::Named(Named::Backspace) => return Some(vec![0x7f]),
                _ => {}
            }
        }
        if !release {
            if let Key::Text(t) = &ev.key
                && bmods.0 & !Mods::SHIFT == 0
            {
                return Some(t.as_bytes().to_vec());
            }
            if let Key::Named(Named::Keypad(k)) = ev.key
                && bmods.0 == 0
                && let Some((_, plain)) = super::legacy::keypad_pair(k)
            {
                return Some(plain.as_bytes().to_vec());
            }
        }
    }

    let param = mods.kitty_param();
    let event = match ev.action {
        KeyAction::Repeat if fl.events => Some(2),
        KeyAction::Release => Some(3),
        _ => None,
    };

    if fin != 'u' && fin != '~' {
        return Some(
            match event {
                Some(e) => format!("\x1b[1;{param}:{e}{fin}"),
                None if param > 1 => format!("\x1b[1;{param}{fin}"),
                None => format!("\x1b[{fin}"),
            }
            .into_bytes(),
        );
    }

    let mut s = format!("\x1b[{code}");
    if fl.alternates && is_text_key && !is_control(char::from_u32(code).unwrap_or('\0')) {
        let first = match &ev.key {
            Key::Text(t) => t.chars().next(),
            _ => None,
        };
        let shifted = first.filter(|c| mods.has(Mods::SHIFT) && *c as u32 != code);
        let base = ev
            .base_layout
            .filter(|b| *b as u32 != code && Some(*b) != first);
        match (shifted, base) {
            (Some(sh), Some(b)) => s.push_str(&format!(":{}:{}", sh as u32, b as u32)),
            (Some(sh), None) => s.push_str(&format!(":{}", sh as u32)),
            (None, Some(b)) => s.push_str(&format!("::{}", b as u32)),
            (None, None) => {}
        }
    }

    // Associated text: absent on release and when an "action" modifier is held.
    let mut text_cps: Vec<u32> = Vec::new();
    if fl.text
        && !release
        && !mods.has(Mods::ALT | Mods::CTRL | Mods::SUPER | Mods::HYPER | Mods::META)
    {
        let src = match (&ev.text, &ev.key) {
            (Some(t), _) => Some(t.as_str()),
            (None, Key::Text(t)) => Some(t.as_str()),
            _ => None,
        };
        if let Some(t) = src {
            text_cps = t
                .chars()
                .filter(|c| !is_control(*c))
                .map(|c| c as u32)
                .collect();
        }
    }

    match event {
        Some(e) => s.push_str(&format!(";{param}:{e}")),
        None if param > 1 => s.push_str(&format!(";{param}")),
        None if !text_cps.is_empty() => s.push(';'),
        None => {}
    }
    if !text_cps.is_empty() {
        let joined: Vec<String> = text_cps.iter().map(u32::to_string).collect();
        s.push(';');
        s.push_str(&joined.join(":"));
    }
    s.push(fin);
    Some(s.into_bytes())
}
