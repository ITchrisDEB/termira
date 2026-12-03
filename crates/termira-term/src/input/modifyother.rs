// [termira] Port of Ghostty (faithful Rust rewrite of the Zig code), https://github.com/ghostty-org/ghostty
// Original file: src/input/key_encode.zig (modifyOtherKeys logic of the legacy function)
// Upstream commit: 19da8d4c75b0f37d3cf53c3718d4538049c3f214
// License: MIT, Copyright (c) 2024 Mitchell Hashimoto, Ghostty contributors (see VENDORED.md)

//! xterm `modifyOtherKeys` (`CSI > 4 ; n m`): levels 0, 1, and 2.
//!
//! Emitted form: `CSI 27 ; modifiers ; code ~` (xterm's historical form, which every
//! program that enables this mode knows how to read). The choice rules follow the logic of
//! xterm's `IsControlInput` / `ModifyOtherKeys` as Ghostty adopts it
//! (MIT, Copyright (c) 2024 Mitchell Hashimoto, Ghostty contributors; src/input/key_encode.zig).

use super::Mods;

/// Sequence `CSI 27 ; mods ; code ~`.
pub(super) fn csi27(m: Mods, code: u32) -> Vec<u8> {
    format!("\x1b[27;{};{}~", m.xterm_param(), code).into_bytes()
}

/// Enter, Tab, Backspace, Escape: level 2 for any modifier, level 1 only
/// with Ctrl or Super (the "well-defined" combinations stay classic).
pub(super) fn applies_to_special(m: Mods, level: u8) -> bool {
    match level {
        2 => m.any_xterm(),
        1 => m.has(Mods::CTRL | Mods::SUPER),
        _ => false,
    }
}

/// Ordinary character with modifiers.
///
/// `ctrl_has_c0` says whether Ctrl + this character has a classic C0 representation.
pub(super) fn applies_to_char(c: char, m: Mods, level: u8, ctrl_has_c0: bool) -> bool {
    if !m.any_xterm() {
        return false;
    }
    match level {
        2 => {
            if (0x40..=0x7f).contains(&(c as u32)) {
                return true;
            }
            if m.has(Mods::CTRL | Mods::ALT | Mods::SUPER) {
                return true;
            }
            // Shift alone: only space.
            c == ' '
        }
        1 => m.has(Mods::SUPER) || (m.has(Mods::CTRL) && (!ctrl_has_c0 || m.has(Mods::SHIFT))),
        _ => false,
    }
}
