//! Colour theme importers: Ghostty, Alacritty (TOML), kitty (.conf), iTerm2
//! (`.itermcolors`, XML plist), and simple base16.
//!
//! Only the format DOCUMENTATIONS were used as reference. No third-party theme is embedded
//! in this crate (see `docs/IMPORT.md`, licences section).

use super::report::Report;
use super::value::{parse_plist, Val};
use crate::theme::{builtin, Rgb, Theme};

/// Result of a theme import.
#[derive(Debug, Clone)]
pub struct ThemeImport {
    /// Name found in the file (base16: `scheme:` / `name:`), otherwise `None`.
    pub name: Option<String>,
    pub theme: Theme,
    pub report: Report,
}

/// Normalise and read a colour: `#rgb`, `#rrggbb`, `#rrggbbaa` (alpha ignored), `0xrrggbb`,
/// `rrggbb`, `rgb:rr/gg/bb` (X11), and a few basic names.
pub fn parse_color(s: &str) -> Option<Rgb> {
    let t = s.trim().trim_matches(|c| c == '"' || c == '\'').trim();
    if t.is_empty() {
        return None;
    }
    if let Some(x) = t.strip_prefix("rgb:") {
        let parts: Vec<&str> = x.split('/').collect();
        if parts.len() != 3 {
            return None;
        }
        let mut c = [0u8; 3];
        for (i, p) in parts.iter().enumerate() {
            if p.is_empty() || p.len() > 4 {
                return None;
            }
            let v = u32::from_str_radix(p, 16).ok()?;
            let max = (1u32 << (4 * p.len())) - 1;
            c[i] = ((v * 255 + max / 2) / max) as u8;
        }
        return Some(Rgb(c[0], c[1], c[2]));
    }
    let h = t.strip_prefix('#').or_else(|| t.strip_prefix("0x")).or_else(|| t.strip_prefix("0X")).unwrap_or(t);
    if h.chars().all(|c| c.is_ascii_hexdigit()) && matches!(h.len(), 3 | 6 | 8) {
        let h = if h.len() == 8 { &h[..6] } else { h };
        return Rgb::parse(h);
    }
    let named = match t.to_lowercase().as_str() {
        "black" => (0, 0, 0),
        "white" => (255, 255, 255),
        "red" => (255, 0, 0),
        "green" => (0, 128, 0),
        "blue" => (0, 0, 255),
        "yellow" => (255, 255, 0),
        "cyan" | "aqua" => (0, 255, 255),
        "magenta" | "fuchsia" => (255, 0, 255),
        "gray" | "grey" => (128, 128, 128),
        _ => return None,
    };
    Some(Rgb(named.0, named.1, named.2))
}

/// Accumulate the colours of a source format, then fill in what is missing.
#[derive(Debug, Default, Clone)]
pub struct ThemeBuilder {
    pub foreground: Option<Rgb>,
    pub background: Option<Rgb>,
    pub cursor: Option<Rgb>,
    pub selection_bg: Option<Rgb>,
    pub selection_fg: Option<Rgb>,
    pub palette: [Option<Rgb>; 16],
}

impl ThemeBuilder {
    /// At least one colour was read.
    pub fn touched(&self) -> bool {
        self.foreground.is_some()
            || self.background.is_some()
            || self.cursor.is_some()
            || self.selection_bg.is_some()
            || self.selection_fg.is_some()
            || self.palette.iter().any(|p| p.is_some())
    }

    /// Build the theme; gaps are filled and reported as approximated.
    pub fn finish(&self, rep: &mut Report) -> Theme {
        let base = builtin("default-dark").expect("builtin");
        let fg = self.foreground.unwrap_or(base.foreground);
        let bg = self.background.unwrap_or(base.background);
        if self.foreground.is_none() || self.background.is_none() {
            rep.approximated("colors.primary", "foreground/background missing, default-dark values used");
        }
        let cursor = self.cursor.unwrap_or_else(|| {
            rep.approximated("colors.cursor", "no cursor colour: foreground used");
            fg
        });
        let selection_bg = self.selection_bg.unwrap_or_else(|| {
            rep.approximated("colors.selection", "no selection colour: mix of background and foreground");
            bg.mix(fg, 0.25)
        });
        let mut missing = 0;
        let palette = (0..16)
            .map(|i| {
                self.palette[i].unwrap_or_else(|| {
                    missing += 1;
                    base.palette[i]
                })
            })
            .collect();
        if missing > 0 {
            rep.approximated("colors.palette", format!("{missing} of 16 ANSI colours missing, default-dark values used"));
        }
        Theme { foreground: fg, background: bg, cursor, selection_bg, selection_fg: self.selection_fg, palette, background_image: None, background_layout: None, background_opacity: None, background_tint: None, status_bar_foreground: None, status_bar_background: None }
    }

    /// Assign a generically named colour. Returns `false` when the colour cannot be parsed.
    fn set(&mut self, slot: Slot, text: &str, key: &str, rep: &mut Report) -> bool {
        let Some(c) = parse_color(text) else {
            rep.unmapped(key, format!("unreadable colour `{}`", text.trim()));
            return false;
        };
        match slot {
            Slot::Fg => self.foreground = Some(c),
            Slot::Bg => self.background = Some(c),
            Slot::Cursor => self.cursor = Some(c),
            Slot::SelBg => self.selection_bg = Some(c),
            Slot::SelFg => self.selection_fg = Some(c),
            Slot::Ansi(i) => self.palette[i] = Some(c),
        }
        rep.converted(key, c.hex());
        true
    }
}

#[derive(Clone, Copy)]
enum Slot {
    Fg,
    Bg,
    Cursor,
    SelBg,
    SelFg,
    Ansi(usize),
}

const ANSI_NAMES: [&str; 8] = ["black", "red", "green", "yellow", "blue", "magenta", "cyan", "white"];

fn need_colors(b: &ThemeBuilder, fmt: &str) -> Result<(), String> {
    if b.touched() {
        Ok(())
    } else {
        Err(format!("no colour found: not a {fmt} theme"))
    }
}

// ---------------------------------------------------------------------------
// Ghostty
// ---------------------------------------------------------------------------

/// Read a Ghostty colour key. Returns `true` when the key is a colour key.
pub(crate) fn ghostty_color_key(b: &mut ThemeBuilder, key: &str, val: &str, rep: &mut Report) -> bool {
    match key {
        "background" => b.set(Slot::Bg, val, key, rep),
        "foreground" => b.set(Slot::Fg, val, key, rep),
        "cursor-color" => b.set(Slot::Cursor, val, key, rep),
        "selection-background" => b.set(Slot::SelBg, val, key, rep),
        "selection-foreground" => b.set(Slot::SelFg, val, key, rep),
        "cursor-text" => {
            rep.unmapped(key, "cursor text colour has no equivalent");
            true
        }
        "palette" => {
            let ok = val.split_once('=').and_then(|(n, c)| Some((n.trim().parse::<usize>().ok()?, c)));
            match ok {
                Some((n, c)) if n < 16 => b.set(Slot::Ansi(n), c, &format!("palette[{n}]"), rep),
                Some((n, _)) => {
                    rep.unmapped(&format!("palette[{n}]"), "only the 16 ANSI colours are supported");
                    true
                }
                None => {
                    rep.unmapped(key, format!("expected `N=#rrggbb`, got `{val}`"));
                    true
                }
            }
        }
        _ => return false,
    };
    true
}

/// Split `key = value` (Ghostty): the value may be quoted.
pub(crate) fn split_kv(line: &str) -> Option<(&str, String)> {
    let (k, v) = line.split_once('=')?;
    let v = v.trim();
    let v = if v.len() >= 2 && v.starts_with('"') && v.ends_with('"') { &v[1..v.len() - 1] } else { v };
    Some((k.trim(), v.to_string()))
}

pub fn from_ghostty_theme(text: &str) -> Result<ThemeImport, String> {
    let mut b = ThemeBuilder::default();
    let mut rep = Report::new("ghostty-theme");
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((k, v)) = split_kv(line) else { continue };
        if !ghostty_color_key(&mut b, k, &v, &mut rep) {
            rep.unmapped(k, "not a colour key");
        }
    }
    need_colors(&b, "Ghostty")?;
    let theme = b.finish(&mut rep);
    Ok(ThemeImport { name: None, theme, report: rep })
}

// ---------------------------------------------------------------------------
// Alacritty (TOML)
// ---------------------------------------------------------------------------

/// Read Alacritty's `colors.*` tables from an already parsed document.
pub(crate) fn alacritty_colors(colors: &termira_toml::Table, b: &mut ThemeBuilder, rep: &mut Report) {
    let get = |t: &termira_toml::Table, k: &str| t.get(k).and_then(|v| v.as_str()).map(str::to_string);
    for (sect, v) in colors {
        let Some(t) = v.as_table() else {
            if sect == "draw_bold_text_with_bright_colors" || sect == "transparent_background_colors" {
                continue; // handled by the caller
            }
            rep.unmapped(&format!("colors.{sect}"), "unexpected value");
            continue;
        };
        match sect {
            "primary" => {
                for (k, v) in t {
                    let key = format!("colors.primary.{k}");
                    match (k, v.as_str()) {
                        ("foreground", Some(s)) => {
                            b.set(Slot::Fg, s, &key, rep);
                        }
                        ("background", Some(s)) => {
                            b.set(Slot::Bg, s, &key, rep);
                        }
                        _ => rep.unmapped(&key, "dim/bright primary colours have no equivalent"),
                    }
                }
            }
            "cursor" => {
                if let Some(s) = get(t, "cursor") {
                    b.set(Slot::Cursor, &s, "colors.cursor.cursor", rep);
                }
                if t.contains_key("text") {
                    rep.unmapped("colors.cursor.text", "cursor text colour has no equivalent");
                }
            }
            "selection" => {
                if let Some(s) = get(t, "background") {
                    b.set(Slot::SelBg, &s, "colors.selection.background", rep);
                }
                if let Some(s) = get(t, "text") {
                    b.set(Slot::SelFg, &s, "colors.selection.text", rep);
                }
            }
            "normal" | "bright" => {
                let off = if sect == "bright" { 8 } else { 0 };
                for (k, v) in t {
                    let key = format!("colors.{sect}.{k}");
                    match (ANSI_NAMES.iter().position(|n| *n == k), v.as_str()) {
                        (Some(i), Some(s)) => {
                            b.set(Slot::Ansi(i + off), s, &key, rep);
                        }
                        _ => rep.unmapped(&key, "unknown colour name"),
                    }
                }
            }
            "dim" | "search" | "hints" | "footer_bar" | "line_indicator" | "vi_mode_cursor" => {
                rep.unmapped(&format!("colors.{sect}"), "no equivalent in termira themes")
            }
            "indexed_colors" => rep.unmapped("colors.indexed_colors", "indexed colours above 15 are not supported"),
            other => rep.unmapped(&format!("colors.{other}"), "unknown section"),
        }
    }
}

pub fn from_alacritty_theme(text: &str) -> Result<ThemeImport, String> {
    let doc: termira_toml::Table = super::parse_table(text)?;
    let mut b = ThemeBuilder::default();
    let mut rep = Report::new("alacritty-theme");
    // `[colors]` table documented by alacritty.5.scd.
    if let Some(c) = doc.get("colors").and_then(|v| v.as_table()) {
        alacritty_colors(c, &mut b, &mut rep);
    }
    need_colors(&b, "Alacritty")?;
    let theme = b.finish(&mut rep);
    Ok(ThemeImport { name: None, theme, report: rep })
}

// ---------------------------------------------------------------------------
// kitty
// ---------------------------------------------------------------------------

pub(crate) fn kitty_color_key(b: &mut ThemeBuilder, key: &str, val: &str, rep: &mut Report) -> bool {
    match key {
        "foreground" => b.set(Slot::Fg, val, key, rep),
        "background" => b.set(Slot::Bg, val, key, rep),
        "cursor" => {
            if val.trim() == "none" {
                rep.approximated(key, "`none` (cursor follows text colour) replaced by the foreground");
                true
            } else {
                b.set(Slot::Cursor, val, key, rep)
            }
        }
        "selection_background" => b.set(Slot::SelBg, val, key, rep),
        "selection_foreground" => {
            if val.trim() == "none" {
                rep.approximated(key, "`none` ignored");
                true
            } else {
                b.set(Slot::SelFg, val, key, rep)
            }
        }
        "cursor_text_color" | "url_color" | "active_border_color" | "inactive_border_color" | "bell_border_color"
        | "mark1_foreground" | "mark1_background" | "active_tab_foreground" | "active_tab_background"
        | "inactive_tab_foreground" | "inactive_tab_background" | "tab_bar_background" | "tab_bar_margin_color"
        | "wayland_titlebar_color" | "macos_titlebar_color" | "visual_bell_color" | "scrollbar_handle_color"
        | "scrollbar_track_color" => {
            rep.unmapped(key, "interface colour without equivalent");
            true
        }
        k => {
            if let Some(n) = k.strip_prefix("color").and_then(|n| n.parse::<usize>().ok()) {
                if n < 16 {
                    return b.set(Slot::Ansi(n), val, k, rep);
                }
                rep.unmapped(k, "only the 16 ANSI colours are supported");
                return true;
            }
            false
        }
    }
}

pub fn from_kitty_theme(text: &str) -> Result<ThemeImport, String> {
    let mut b = ThemeBuilder::default();
    let mut rep = Report::new("kitty-theme");
    for raw in text.lines() {
        let line = raw.trim();
        if line.starts_with('#') {
            continue;
        }
        if line.is_empty() {
            continue;
        }
        let Some((k, v)) = line.split_once(char::is_whitespace) else { continue };
        if !kitty_color_key(&mut b, k, v.trim(), &mut rep) {
            rep.unmapped(k, "not a colour key");
        }
    }
    need_colors(&b, "kitty")?;
    let theme = b.finish(&mut rep);
    Ok(ThemeImport { name: None, theme, report: rep })
}

// ---------------------------------------------------------------------------
// iTerm2
// ---------------------------------------------------------------------------

/// Convert an iTerm2 colour dictionary (components 0..1).
pub(crate) fn iterm_color(v: &Val) -> Option<(Rgb, bool)> {
    let comp = |k: &str| v.get(k).and_then(Val::as_f64);
    let (r, g, b) = (comp("Red Component")?, comp("Green Component")?, comp("Blue Component")?);
    let q = |x: f64| (x.clamp(0.0, 1.0) * 255.0).round() as u8;
    // Only sRGB is converted exactly; Calibrated/P3: components are taken as they are.
    let exact = !matches!(v.get("Color Space").and_then(Val::as_str), Some("P3") | Some("Calibrated"));
    Some((Rgb(q(r), q(g), q(b)), exact))
}

/// Read the colour keys of an iTerm2 dictionary (a profile or `.itermcolors`).
pub(crate) fn iterm_colors(d: &Val, b: &mut ThemeBuilder, rep: &mut Report) {
    let Some(items) = d.as_obj() else { return };
    for (k, v) in items {
        let slot = match k.as_str() {
            "Foreground Color" => Slot::Fg,
            "Background Color" => Slot::Bg,
            "Cursor Color" => Slot::Cursor,
            "Selection Color" => Slot::SelBg,
            "Selected Text Color" => Slot::SelFg,
            other => {
                let Some(n) = other.strip_prefix("Ansi ").and_then(|r| r.strip_suffix(" Color")).and_then(|n| n.parse::<usize>().ok()) else {
                    if other.ends_with(" Color") {
                        rep.unmapped(other, "colour without equivalent");
                    }
                    continue;
                };
                if n >= 16 {
                    continue;
                }
                Slot::Ansi(n)
            }
        };
        match iterm_color(v) {
            Some((c, exact)) => {
                match slot {
                    Slot::Fg => b.foreground = Some(c),
                    Slot::Bg => b.background = Some(c),
                    Slot::Cursor => b.cursor = Some(c),
                    Slot::SelBg => b.selection_bg = Some(c),
                    Slot::SelFg => b.selection_fg = Some(c),
                    Slot::Ansi(i) => b.palette[i] = Some(c),
                }
                if exact {
                    rep.converted(k, c.hex());
                } else {
                    rep.approximated(k, format!("{} (colour space not sRGB: components used as is)", c.hex()));
                }
            }
            None => rep.unmapped(k, "unreadable colour dictionary"),
        }
    }
}

pub fn from_iterm2_theme(text: &str) -> Result<ThemeImport, String> {
    let doc = parse_plist(text)?;
    let mut b = ThemeBuilder::default();
    let mut rep = Report::new("iterm2-theme");
    iterm_colors(&doc, &mut b, &mut rep);
    need_colors(&b, "iTerm2")?;
    let theme = b.finish(&mut rep);
    Ok(ThemeImport { name: None, theme, report: rep })
}

// ---------------------------------------------------------------------------
// base16
// ---------------------------------------------------------------------------

/// base16 "simple": lines `scheme: "Name"` / `name:` and `base00: "rrggbb"` ... `base0F`.
/// The old format (flat keys) and the new one (indented `palette:`) are both accepted.
///
/// Mapping (base16-shell specification): ANSI 0..7 = 00 08 0B 0A 0D 0E 0C 05;
/// 8..15 = 03 08 0B 0A 0D 0E 0C 07; background 00, text 05, cursor 05, selection 02.
pub fn from_base16(text: &str) -> Result<ThemeImport, String> {
    let mut base: [Option<Rgb>; 16] = [None; 16];
    let mut name = None;
    let mut rep = Report::new("base16");
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((k, v)) = line.split_once(':') else { continue };
        let v = v.split(" #").next().unwrap_or("").trim().trim_matches(|c| c == '"' || c == '\'');
        let k = k.trim();
        if k == "scheme" || k == "name" {
            if name.is_none() && !v.is_empty() {
                name = Some(v.to_string());
            }
            continue;
        }
        if let Some(h) = k.strip_prefix("base").filter(|h| h.len() == 2) {
            if let Ok(i) = usize::from_str_radix(h, 16) {
                if i < 16 {
                    // base16 values are hexadecimal without `#` (the new format accepts that).
                    match parse_color(v) {
                        Some(c) => base[i] = Some(c),
                        None => rep.unmapped(k, format!("unreadable colour `{v}`")),
                    }
                }
            }
        }
    }
    let found = base.iter().filter(|c| c.is_some()).count();
    if found == 0 {
        return Err("no baseXX colour found: not a base16 scheme".into());
    }
    if found < 16 {
        return Err(format!("base16 scheme incomplete: {found} of 16 colours"));
    }
    let g = |i: usize| base[i].unwrap();
    let mut b = ThemeBuilder { foreground: Some(g(5)), background: Some(g(0)), cursor: Some(g(5)), selection_bg: Some(g(2)), ..Default::default() };
    let map = [0, 8, 0xB, 0xA, 0xD, 0xE, 0xC, 5, 3, 8, 0xB, 0xA, 0xD, 0xE, 0xC, 7];
    for (i, m) in map.iter().enumerate() {
        b.palette[i] = Some(g(*m));
    }
    rep.converted("base00..base0F", "16 colours mapped to background, foreground, selection and ANSI palette");
    let theme = b.finish(&mut rep);
    Ok(ThemeImport { name, theme, report: rep })
}

/// Detect the format from the content and delegate.
pub fn detect_and_import(text: &str) -> Result<(&'static str, ThemeImport), String> {
    let t = text.trim_start();
    if t.starts_with("<?xml") || t.starts_with("<plist") || t.starts_with("<!DOCTYPE") {
        return from_iterm2_theme(text).map(|i| ("iterm2", i));
    }
    if t.lines().any(|l| l.trim_start().starts_with("base00")) {
        return from_base16(text).map(|i| ("base16", i));
    }
    if t.lines().any(|l| {
        let l = l.trim();
        l.starts_with('[') && (l.contains("colors.") || l == "[colors]")
    }) {
        return from_alacritty_theme(text).map(|i| ("alacritty", i));
    }
    if t.lines().any(|l| l.trim_start().starts_with("palette") && l.contains('=')) || t.lines().any(|l| l.trim_start().starts_with("cursor-color")) {
        return from_ghostty_theme(text).map(|i| ("ghostty", i));
    }
    if t.lines().any(|l| {
        let l = l.trim_start();
        l.starts_with("color0 ") || l.starts_with("foreground ") || l.starts_with("background ")
    }) {
        return from_kitty_theme(text).map(|i| ("kitty", i));
    }
    // Ghostty without `palette`: keys `background = ...`.
    if t.lines().any(|l| l.contains('=') && (l.trim_start().starts_with("background") || l.trim_start().starts_with("foreground"))) {
        return from_ghostty_theme(text).map(|i| ("ghostty", i));
    }
    Err("unrecognised theme format".into())
}
