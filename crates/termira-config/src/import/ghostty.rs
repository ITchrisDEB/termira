//! Ghostty configuration importer (text format `key = value`, from its documentation).

use super::themes::{ghostty_color_key, split_kv};
use super::{make_chord, parse_bool, Ctx, Imported, Resolver, MAX_INCLUDE_DEPTH};
use crate::{BellMode, ColorMode, CursorShape};

/// Ghostty actions (with no parameter, or with `name:param`) to termira actions.
pub const ACTIONS: &[(&str, &str)] = &[
    ("copy_to_clipboard", "copy"),
    ("paste_from_clipboard", "paste"),
    ("paste_from_selection", "paste-selection"),
    ("select_all", "select-all"),
    ("new_window", "new-window"),
    ("new_tab", "new-tab"),
    ("close_surface", "close-pane"),
    ("close_tab", "close-tab"),
    ("new_split:right", "split-vertical"),
    ("new_split:left", "split-vertical"),
    ("new_split:down", "split-horizontal"),
    ("new_split:up", "split-horizontal"),
    ("new_split:auto", "split-vertical"),
    ("goto_split:previous", "focus-prev"),
    ("goto_split:next", "focus-next"),
    ("goto_split:up", "focus-up"),
    ("goto_split:down", "focus-down"),
    ("goto_split:left", "focus-left"),
    ("goto_split:right", "focus-right"),
    ("toggle_split_zoom", "zoom-pane"),
    ("equalize_splits", "equalize-panes"),
    ("resize_split:up", "resize-up"),
    ("resize_split:down", "resize-down"),
    ("resize_split:left", "resize-left"),
    ("resize_split:right", "resize-right"),
    ("next_tab", "next-tab"),
    ("previous_tab", "prev-tab"),
    ("last_tab", "last-tab"),
    ("move_tab:-1", "move-tab-left"),
    ("move_tab:1", "move-tab-right"),
    ("increase_font_size", "font-bigger"),
    ("decrease_font_size", "font-smaller"),
    ("reset_font_size", "font-reset"),
    ("toggle_fullscreen", "toggle-fullscreen"),
    ("scroll_page_up", "scroll-page-up"),
    ("scroll_page_down", "scroll-page-down"),
    ("scroll_to_top", "scroll-top"),
    ("scroll_to_bottom", "scroll-bottom"),
    ("clear_screen", "clear-scrollback"),
    ("reset", "reset-terminal"),
    ("reload_config", "reload-config"),
    ("open_config", "open-config"),
    ("quit", "quit"),
    ("toggle_command_palette", "command-palette"),
    ("jump_to_prompt:-1", "prev-prompt"),
    ("jump_to_prompt:1", "next-prompt"),
    ("toggle_quick_terminal", "toggle-window"),
];

fn lookup_action(a: &str) -> Option<&'static str> {
    if let Some(n) = a.strip_prefix("goto_tab:") {
        return match n.parse::<u8>() {
            Ok(1) => Some("goto-tab-1"),
            Ok(2) => Some("goto-tab-2"),
            Ok(3) => Some("goto-tab-3"),
            Ok(4) => Some("goto-tab-4"),
            Ok(5) => Some("goto-tab-5"),
            Ok(6) => Some("goto-tab-6"),
            Ok(7) => Some("goto-tab-7"),
            Ok(8) => Some("goto-tab-8"),
            Ok(9) => Some("goto-tab-9"),
            _ => None,
        };
    }
    // `increase_font_size:2`: the step is not configurable.
    let a = match a.split_once(':') {
        Some((h, _)) if matches!(h, "increase_font_size" | "decrease_font_size" | "scroll_page_up" | "scroll_page_down") => h,
        _ => a,
    };
    ACTIONS.iter().find(|(g, _)| *g == a).map(|(_, o)| *o)
}

fn key_name(k: &str) -> String {
    let k = k.trim().to_lowercase();
    let k = k.strip_prefix("physical:").unwrap_or(&k);
    if let Some(l) = k.strip_prefix("key_") {
        return l.to_string();
    }
    if let Some(d) = k.strip_prefix("digit_") {
        return d.to_string();
    }
    match k {
        "arrow_up" => "up".into(),
        "arrow_down" => "down".into(),
        "arrow_left" => "left".into(),
        "arrow_right" => "right".into(),
        "page_up" => "pageup".into(),
        "page_down" => "pagedown".into(),
        "bracket_left" => "bracketleft".into(),
        "bracket_right" => "bracketright".into(),
        "backquote" => "grave".into(),
        other => other.to_string(),
    }
}

fn convert_keybind(c: &mut Ctx, value: &str) {
    let label = format!("keybind {value}");
    let mut v = value.trim();
    // Prefixes: `global:`, `all:`, `unconsumed:`, `performable:`.
    let mut global = false;
    loop {
        let mut stripped = false;
        for p in ["global:", "all:", "unconsumed:", "performable:"] {
            if let Some(r) = v.strip_prefix(p) {
                if p == "global:" || p == "all:" {
                    global = true;
                }
                v = r;
                stripped = true;
            }
        }
        if !stripped {
            break;
        }
    }
    if v == "clear" {
        c.rep.unmapped("keybind", "`clear` (drop all default bindings) has no equivalent");
        return;
    }
    // The last `=` separates chord and action, except for the `=` key itself (`ctrl+==...`).
    let Some(idx) = v.find('=').filter(|i| *i > 0).map(|i| if v[i..].starts_with("==") { i + 1 } else { i }) else {
        c.rep.unmapped(&label, "expected `chord=action`");
        return;
    };
    let (chord, action) = (&v[..idx], &v[idx + 1..]);
    if chord.contains('>') {
        c.rep.unmapped(&label, "key sequences (a>b) are not supported; use [leader]");
        return;
    }
    let mut parts: Vec<&str> = chord.split('+').collect();
    let key = parts.pop().unwrap_or("");
    let key = if key.is_empty() && chord.ends_with('+') { "plus".to_string() } else { key_name(key) };
    let ours = match action {
        "unbind" | "ignore" => {
            c.rep.unmapped(&label, "unbinding a default key is not representable");
            return;
        }
        a => lookup_action(a),
    };
    let Some(ours) = ours else {
        c.rep.unmapped(&label, format!("action `{action}` has no equivalent"));
        return;
    };
    let Some(ch) = make_chord(&parts, &key) else {
        c.rep.unmapped(&label, format!("key `{chord}` is not representable"));
        return;
    };
    if c.bind(&label, ours, &ch) && global {
        c.rep.approximated(&label, "global shortcut: bound inside the window only");
    }
    if action.starts_with("new_split:left") || action.starts_with("new_split:up") {
        c.rep.approximated(&label, "splits always open on the right/below");
    }
}

pub fn from_ghostty(text: &str) -> Imported {
    from_ghostty_with(text, None)
}

/// `resolve` supplies the `config-file` files and the `theme = name` themes (called with the raw
/// name or the path; a theme is looked up as `themes/NAME` then `NAME`).
pub fn from_ghostty_with(text: &str, resolve: Option<Resolver>) -> Imported {
    let mut c = Ctx::new("ghostty");
    let mut lines: Vec<(String, String)> = Vec::new();
    collect(text, resolve, 0, &mut lines, &mut c);
    let mut cell_w: Option<u32> = None;
    let mut cell_h: Option<u32> = None;
    let mut pad = (None::<f32>, None::<f32>);
    let mut theme_name: Option<String> = None;
    let mut seen_family = false;

    for (k, v) in &lines {
        let (k, v) = (k.as_str(), v.as_str());
        if ghostty_color_key(&mut c.theme, k, v, &mut c.rep) {
            continue;
        }
        let num = v.trim().parse::<f64>().ok();
        let flag = parse_bool(v);
        match k {
            "font-family" => {
                if v.is_empty() {
                    seen_family = false;
                } else if !seen_family {
                    c.profile().font_family = v.to_string();
                    seen_family = true;
                    c.rep.converted(k, v);
                } else {
                    c.rep.approximated(k, format!("fallback family `{v}` ignored (fallbacks are automatic)"));
                }
            }
            "font-family-bold" | "font-family-italic" | "font-family-bold-italic" | "font-style" | "font-style-bold"
            | "font-style-italic" | "font-style-bold-italic" | "font-synthetic-style" | "font-feature" | "font-variation"
            | "font-variation-bold" | "font-variation-italic" | "font-variation-bold-italic" | "font-codepoint-map"
            | "font-thicken" | "font-thicken-strength" | "font-shaping-break" | "freetype-load-flags" | "grapheme-width-method" => {
                c.rep.unmapped(k, "no equivalent")
            }
            "font-size" => {
                if let Some(x) = num {
                    c.profile().font_size = x as f32;
                    c.rep.converted(k, v);
                }
            }
            "adjust-cell-height" => {
                let size = c.profile().font_size;
                let lh = if let Some(p) = v.strip_suffix('%') {
                    p.parse::<f32>().ok().map(|p| 1.0 + p / 100.0)
                } else {
                    v.parse::<f32>().ok().map(|px| 1.0 + px / (size * 1.25))
                };
                if let Some(lh) = lh {
                    c.profile().line_height = lh.clamp(0.5, 3.0);
                    c.rep.approximated(k, format!("line height factor {lh:.2}"));
                } else {
                    c.rep.unmapped(k, format!("unreadable value `{v}`"));
                }
            }
            k if k.starts_with("adjust-") => c.rep.unmapped(k, "cell metrics other than the height have no equivalent"),
            "theme" => theme_name = Some(v.to_string()),
            "background-opacity" => {
                if let Some(x) = num {
                    c.profile().opacity = (x as f32).clamp(0.0, 1.0);
                    c.rep.converted(k, v);
                }
            }
            "background-opacity-cells" | "background-blur" | "background-image"
            | "background-image-opacity" | "background-image-position" | "background-image-fit" | "background-image-repeat" => {
                c.rep.unmapped(k, "no equivalent")
            }
            "cursor-style" => {
                let (shape, exact) = match v {
                    "block" => (CursorShape::Block, true),
                    "bar" => (CursorShape::Beam, true),
                    "underline" => (CursorShape::Underline, true),
                    "block_hollow" => (CursorShape::Block, false),
                    _ => {
                        c.rep.unmapped(k, format!("unknown style `{v}`"));
                        continue;
                    }
                };
                c.profile().cursor_shape = shape;
                if exact {
                    c.rep.converted(k, v);
                } else {
                    c.rep.approximated(k, "hollow block shown as block");
                }
            }
            "cursor-style-blink" => {
                if v.is_empty() {
                    c.rep.approximated(k, "unset (follows DEC mode 12): blink off");
                } else if let Some(f) = flag {
                    c.profile().cursor_blink = f;
                    c.rep.converted(k, v);
                }
            }
            "cursor-opacity" | "cursor-click-to-move" => c.rep.unmapped(k, "no equivalent"),
            "scrollback-limit-lines" => {
                if let Some(x) = num {
                    c.profile().scrollback_lines = x.max(0.0) as usize;
                    c.rep.converted(k, v);
                }
            }
            // `scrollback-limit` is the old name of `scrollback-limit-bytes` (Config.zig, a rename).
            "scrollback-limit-bytes" | "scrollback-limit" => {
                if let Some(x) = num {
                    // Limit in bytes: an estimate of about 1000 bytes per line (an assumption).
                    c.profile().scrollback_lines = (x / 1000.0).max(0.0) as usize;
                    c.rep.approximated(k, format!("{x} bytes estimated as {} lines (1000 bytes/line assumed)", (x / 1000.0) as usize));
                }
            }
            "command" => {
                if v.is_empty() {
                    c.rep.approximated(k, "empty: default shell");
                } else {
                    let v = v.strip_prefix("direct:").or_else(|| v.strip_prefix("shell:")).unwrap_or(v);
                    c.profile().shell = Some(v.to_string());
                    c.rep.converted(k, v);
                }
            }
            "working-directory" => match v {
                "inherit" => {
                    c.profile().cwd = "inherit".into();
                    c.rep.converted(k, v);
                }
                "home" | "" => {
                    c.profile().cwd = "~".into();
                    c.rep.approximated(k, "`home` written as ~");
                }
                p => {
                    c.profile().cwd = p.to_string();
                    c.rep.converted(k, p);
                }
            },
            "env" => match v.split_once('=') {
                Some((n, val)) => {
                    c.profile().env.insert(n.to_string(), val.to_string());
                    c.rep.converted(k, v);
                }
                None => c.rep.unmapped(k, "expected NAME=VALUE"),
            },
            "copy-on-select" => {
                // Documented values: true, false, none, primary, clipboard, both.
                let on = !matches!(v, "false" | "none");
                c.profile().copy_on_select = on;
                match v {
                    "true" | "false" | "none" | "clipboard" => c.rep.converted(k, v),
                    _ => c.rep.approximated(k, format!("`{v}`: the target selection/clipboard cannot be chosen")),
                }
            }
            "clipboard-read" | "clipboard-write" => {
                let allow = v == "allow";
                if k == "clipboard-read" {
                    c.profile().osc52_read = allow;
                } else {
                    c.profile().osc52_write = allow;
                }
                if v == "ask" {
                    c.rep.approximated(k, "`ask` is treated as deny");
                } else {
                    c.rep.converted(k, v);
                }
            }
            "clipboard-paste-protection" => {
                c.cfg.broadcast.paste_confirm = if flag == Some(false) { crate::PasteConfirm::Never } else { crate::PasteConfirm::Multiline };
                c.rep.approximated(k, "maps to broadcast.paste_confirm");
            }
            "bold-color" => {
                if v == "bright" {
                    c.profile().bold_is_bright = true;
                    c.rep.converted(k, v);
                } else {
                    c.rep.unmapped(k, "custom bold colour has no equivalent");
                }
            }
            "window-width" => cell_w = v.parse().ok(),
            "window-height" => cell_h = v.parse().ok(),
            "window-padding-x" => pad.0 = first_number(v),
            "window-padding-y" => pad.1 = first_number(v),
            "window-padding-balance" | "window-padding-color" | "window-inherit-working-directory" | "window-inherit-font-size"
            | "window-save-state" | "window-position-x" | "window-position-y" | "window-vsync" | "window-new-tab-position"
            | "window-step-resize" | "window-colorspace" | "window-subtitle" | "window-titlebar-background"
            | "window-titlebar-foreground" => c.rep.unmapped(k, "no equivalent"),
            "window-decoration" => match v {
                "false" | "none" => {
                    c.cfg.appearance.borderless = true;
                    c.rep.converted(k, v);
                }
                _ => c.rep.approximated(k, "client/server decorations: termira picks the native one"),
            },
            "window-theme" => {
                let m = match v {
                    "light" => Some(ColorMode::Light),
                    "dark" => Some(ColorMode::Dark),
                    "auto" | "system" => Some(ColorMode::Auto),
                    "ghostty" => None,
                    _ => None,
                };
                match m {
                    Some(m) => {
                        c.cfg.appearance.color_mode = m;
                        c.rep.approximated(k, "maps to appearance.color_mode");
                    }
                    None => c.rep.unmapped(k, format!("`{v}` has no equivalent")),
                }
            }
            "gtk-tabs-location" | "gtk-titlebar" | "gtk-toolbar-style" | "gtk-wide-tabs" | "gtk-single-instance" => {
                match (k, v) {
                    ("gtk-single-instance", "true") => {
                        c.cfg.general.single_instance = true;
                        c.rep.converted(k, v);
                    }
                    ("gtk-single-instance", _) => c.rep.approximated(k, "`detect` treated as off"),
                    ("gtk-titlebar", "false") => {
                        c.cfg.appearance.borderless = true;
                        c.rep.approximated(k, "no title bar shown as borderless window");
                    }
                    _ => c.rep.unmapped(k, "toolkit option without equivalent"),
                }
            }
            "confirm-close-surface" => {
                c.cfg.general.confirm_close = v != "false";
                c.rep.converted(k, v);
            }
            "quit-after-last-window-closed" | "quit-after-last-window-closed-delay" | "initial-window" | "maximize"
            | "fullscreen" => c.rep.unmapped(k, "no equivalent"),
            "scroll-to-bottom" => {
                // Comma-separated list; a `no-` prefix disables; default `keystroke, no-output`.
                let opts: Vec<&str> = v.split(',').map(str::trim).collect();
                let get = |name: &str, default: bool| {
                    if opts.contains(&name) {
                        true
                    } else if opts.iter().any(|o| o.strip_prefix("no-") == Some(name)) {
                        false
                    } else {
                        default
                    }
                };
                c.profile().scroll_on_keystroke = get("keystroke", true);
                c.profile().scroll_on_output = get("output", false);
                c.rep.converted(k, v);
            }
            "bell-features" => {
                // Documented options: system, audio, attention, title, border (`no-` prefix).
                let opts: Vec<&str> = v.split(',').map(str::trim).collect();
                let visual = ["attention", "title", "border"].iter().any(|n| opts.contains(n));
                let all_off = ["attention", "title", "border"].iter().all(|n| opts.iter().any(|o| o.strip_prefix("no-") == Some(n)));
                if visual {
                    c.profile().bell = BellMode::Visual;
                    c.rep.approximated(k, "attention/title/border shown as the visual bell");
                } else if all_off {
                    c.profile().bell = BellMode::None;
                    c.rep.approximated(k, "visual bell disabled; audio/system features are not supported");
                } else {
                    c.rep.unmapped(k, "audio/system bell features have no equivalent");
                }
            }
            "keybind" => convert_keybind(&mut c, v),
            "config-file" => {} // already handled by `collect`
            "link-url" | "link" => c.rep.unmapped(k, "port link rules to [hints.rules] by hand"),
            "shell-integration" | "shell-integration-features" | "term" | "enquiry-response" | "title" | "class" | "x11-instance-name"
            | "image-storage-limit" | "mouse-hide-while-typing" | "mouse-scroll-multiplier" | "mouse-shift-capture"
            | "right-click-action" | "focus-follows-mouse" | "click-repeat-interval" | "osc-color-report-format"
            | "vt-kam-allowed" | "desktop-notifications" | "notify-on-command-finish" | "resize-overlay"
            | "resize-overlay-position" | "resize-overlay-duration" | "undo-timeout" | "auto-update" | "auto-update-channel"
            | "language" | "async-backend" | "custom-shader" | "custom-shader-animation" | "faint-opacity"
            | "minimum-contrast" | "unfocused-split-opacity" | "unfocused-split-fill" | "split-divider-color"
            | "selection-clear-on-typing" | "selection-clear-on-copy" | "selection-word-chars" | "macos-option-as-alt" => {
                handle_misc(&mut c, k, v)
            }
            other => c.rep.unmapped(other, "unknown or unsupported key"),
        }
    }

    match pad {
        (Some(x), Some(y)) => {
            c.cfg.appearance.padding = x.max(y);
            c.rep.approximated("window-padding", format!("x={x} y={y}: the larger one is used"));
        }
        (Some(p), None) | (None, Some(p)) => {
            c.cfg.appearance.padding = p;
            c.rep.approximated("window-padding", "one axis given: used on all sides");
        }
        _ => {}
    }
    if let (Some(w), Some(h)) = (cell_w, cell_h) {
        c.set_window_cells("window-width/height", w, h);
    }
    if let Some(t) = theme_name {
        apply_theme(&mut c, &t, resolve);
    }
    c.finish()
}

fn first_number(v: &str) -> Option<f32> {
    v.split(',').next().and_then(|n| n.trim().parse().ok())
}

fn handle_misc(c: &mut Ctx, k: &str, v: &str) {
    match k {
        "minimum-contrast" => match v.parse::<f32>() {
            Ok(x) => {
                c.profile().minimum_contrast = x.clamp(1.0, 21.0);
                c.rep.converted(k, v);
            }
            Err(_) => c.rep.unmapped(k, format!("unreadable value `{v}`")),
        },
        "unfocused-split-opacity" => match v.parse::<f32>() {
            Ok(x) => {
                c.profile().unfocused_dim = (1.0 - x).clamp(0.0, 1.0);
                c.rep.approximated(k, "converted to a dimming fraction");
            }
            Err(_) => c.rep.unmapped(k, format!("unreadable value `{v}`")),
        },
        "selection-word-chars" => {
            c.rep.unmapped(k, "lists boundary characters, the opposite of word_chars: not converted");
        }
        "title" => {
            c.profile().title_template = v.to_string();
            c.rep.approximated(k, "used as title template");
        }
        "focus-follows-mouse" => c.rep.unmapped(k, "focus follows mouse is planned"),
        _ => c.rep.unmapped(k, "no equivalent"),
    }
}

/// Flatten the file and its `config-file`s into a (key, value) list in application order.
fn collect(text: &str, resolve: Option<Resolver>, depth: usize, out: &mut Vec<(String, String)>, c: &mut Ctx) {
    let mut deferred: Vec<String> = Vec::new();
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((k, v)) = split_kv(line) else {
            c.rep.unmapped(line, "line without `=`");
            continue;
        };
        if k == "config-file" {
            deferred.push(v);
        } else {
            out.push((k.to_string(), v));
        }
    }
    // Ghostty processes `config-file` entries after the current file.
    for f in deferred {
        let (optional, name) = match f.strip_prefix('?') {
            Some(n) => (true, n.to_string()),
            None => (false, f.clone()),
        };
        let label = format!("config-file {name}");
        match (resolve, depth < MAX_INCLUDE_DEPTH) {
            (Some(r), true) => match r(&name) {
                Some(t) => {
                    c.rep.converted(&label, "file merged");
                    collect(&t, resolve, depth + 1, out, c);
                }
                None if optional => c.rep.approximated(&label, "optional file not found"),
                None => c.rep.unmapped(&label, "file not found"),
            },
            (Some(_), false) => c.rep.unmapped(&label, "too many nested includes"),
            (None, _) => c.rep.unmapped(&label, "no resolver: file not read"),
        }
    }
}

fn apply_theme(c: &mut Ctx, spec: &str, resolve: Option<Resolver>) {
    // `theme = light:A,dark:B` or `theme = A`.
    let pick = |s: &str| -> Option<String> {
        if s.contains(':') && (s.contains("dark:") || s.contains("light:")) {
            s.split(',').find_map(|p| p.trim().strip_prefix("dark:").map(str::to_string))
        } else {
            Some(s.to_string())
        }
    };
    let Some(name) = pick(spec) else {
        c.rep.unmapped("theme", format!("no dark variant in `{spec}`"));
        return;
    };
    if spec.contains("light:") {
        c.rep.approximated("theme", "only the dark variant is imported (use [appearance] light_theme for the other)");
    }
    let Some(r) = resolve else {
        c.rep.unmapped("theme", format!("`{name}`: no resolver, import the theme file separately"));
        return;
    };
    let text = r(&format!("themes/{name}")).or_else(|| r(&name));
    match text.map(|t| super::themes::from_ghostty_theme(&t)) {
        Some(Ok(t)) => {
            // Explicit keys of the configuration keep priority over the theme.
            let b = &mut c.theme;
            b.foreground = b.foreground.or(Some(t.theme.foreground));
            b.background = b.background.or(Some(t.theme.background));
            b.cursor = b.cursor.or(Some(t.theme.cursor));
            b.selection_bg = b.selection_bg.or(Some(t.theme.selection_bg));
            b.selection_fg = b.selection_fg.or(t.theme.selection_fg);
            for (i, col) in t.theme.palette.iter().enumerate() {
                b.palette[i] = b.palette[i].or(Some(*col));
            }
            c.rep.converted("theme", name);
        }
        Some(Err(e)) => c.rep.unmapped("theme", format!("`{name}` unreadable: {e}")),
        None => c.rep.unmapped("theme", format!("`{name}` not found")),
    }
}
