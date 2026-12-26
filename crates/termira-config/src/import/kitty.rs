//! Importer of `kitty.conf` (format `directive value`, from kitty's documentation).

use super::themes::kitty_color_key;
use super::{make_chord, parse_bool, Ctx, Imported, Resolver, MAX_INCLUDE_DEPTH};
use crate::{BellMode, CursorShape, TabBar};

/// Kitty actions (the first word of the action, possibly with an argument) to termira.
pub const ACTIONS: &[(&str, &str)] = &[
    ("copy_to_clipboard", "copy"),
    ("paste_from_clipboard", "paste"),
    ("paste_from_selection", "paste-selection"),
    ("copy_and_clear_or_interrupt", "copy"),
    ("copy_or_interrupt", "copy"),
    ("new_os_window", "new-window"),
    ("new_window", "split-vertical"),
    ("new_window_with_cwd", "split-vertical"),
    ("new_tab", "new-tab"),
    ("new_tab_with_cwd", "new-tab"),
    ("close_tab", "close-tab"),
    ("close_window", "close-pane"),
    ("close_os_window", "quit"),
    ("next_tab", "next-tab"),
    ("previous_tab", "prev-tab"),
    ("move_tab_forward", "move-tab-right"),
    ("move_tab_backward", "move-tab-left"),
    ("next_window", "focus-next"),
    ("previous_window", "focus-prev"),
    ("neighboring_window left", "focus-left"),
    ("neighboring_window right", "focus-right"),
    ("neighboring_window top", "focus-up"),
    ("neighboring_window bottom", "focus-down"),
    ("scroll_line_up", "scroll-line-up"),
    ("scroll_line_down", "scroll-line-down"),
    ("scroll_page_up", "scroll-page-up"),
    ("scroll_page_down", "scroll-page-down"),
    ("scroll_home", "scroll-top"),
    ("scroll_end", "scroll-bottom"),
    ("scroll_to_prompt -1", "prev-prompt"),
    ("scroll_to_prompt 1", "next-prompt"),
    ("change_font_size all +2.0", "font-bigger"),
    ("change_font_size all -2.0", "font-smaller"),
    ("change_font_size all 0", "font-reset"),
    ("toggle_fullscreen", "toggle-fullscreen"),
    ("clear_terminal reset active", "reset-terminal"),
    ("clear_terminal scrollback active", "clear-scrollback"),
    ("load_config_file", "reload-config"),
    ("edit_config_file", "open-config"),
    ("set_tab_title", "rename-tab"),
    ("toggle_layout stack", "zoom-pane"),
    ("quit", "quit"),
];

fn lookup_action(a: &str) -> Option<&'static str> {
    let a = a.split_whitespace().collect::<Vec<_>>().join(" ");
    if let Some(n) = a.strip_prefix("goto_tab ").and_then(|n| n.trim().parse::<u8>().ok()) {
        return match n {
            1 => Some("goto-tab-1"),
            2 => Some("goto-tab-2"),
            3 => Some("goto-tab-3"),
            4 => Some("goto-tab-4"),
            5 => Some("goto-tab-5"),
            6 => Some("goto-tab-6"),
            7 => Some("goto-tab-7"),
            8 => Some("goto-tab-8"),
            9 => Some("goto-tab-9"),
            _ => None,
        };
    }
    // `change_font_size all +1.0` and similar: only the direction is kept.
    if let Some(r) = a.strip_prefix("change_font_size ") {
        let v = r.split_whitespace().last().unwrap_or("");
        return if v == "0" {
            Some("font-reset")
        } else if v.starts_with('-') {
            Some("font-smaller")
        } else if v.starts_with('+') {
            Some("font-bigger")
        } else {
            None
        };
    }
    ACTIONS.iter().find(|(k, _)| *k == a).map(|(_, v)| *v)
}

fn key_name(k: &str) -> String {
    let k = k.to_lowercase();
    match k.as_str() {
        "page_up" => "pageup".into(),
        "page_down" => "pagedown".into(),
        // Names seen in the documentation's default `map`s: kp_add, kp_subtract, plus,
        // minus, equal, enter, page_up...; symbols are written as themselves (`,` `.` `[` `` ` ``).
        "kp_add" => "plus".into(),
        "kp_subtract" => "minus".into(),
        _ => k,
    }
}

fn lines_with_includes(text: &str, resolve: Option<Resolver>, depth: usize, out: &mut Vec<String>, c: &mut Ctx) {
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let (head, rest) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
        let rest = rest.trim();
        match head {
            "include" => {
                let label = format!("include {rest}");
                match (resolve, depth < MAX_INCLUDE_DEPTH) {
                    (Some(r), true) => match r(rest) {
                        Some(t) => {
                            c.rep.converted(&label, "file merged");
                            lines_with_includes(&t, resolve, depth + 1, out, c);
                        }
                        None => c.rep.unmapped(&label, "file not found"),
                    },
                    (Some(_), false) => c.rep.unmapped(&label, "too many nested includes"),
                    (None, _) => c.rep.unmapped(&label, "no resolver: file not read"),
                }
            }
            "globinclude" | "envinclude" | "geninclude" => c.rep.unmapped(head, "dynamic includes are not followed"),
            _ => out.push(line.to_string()),
        }
    }
}

pub fn from_kitty(text: &str) -> Imported {
    from_kitty_with(text, None)
}

pub fn from_kitty_with(text: &str, resolve: Option<Resolver>) -> Imported {
    let mut c = Ctx::new("kitty");
    let mut lines = Vec::new();
    lines_with_includes(text, resolve, 0, &mut lines, &mut c);
    let mut kitty_mod = "ctrl+shift".to_string();
    // `kitty_mod` must be known before the `map`s that use it.
    for l in &lines {
        if let Some(v) = l.strip_prefix("kitty_mod ") {
            kitty_mod = v.trim().to_string();
            c.rep.converted("kitty_mod", kitty_mod.clone());
        }
    }
    let mut family_set = false;
    let mut win_w: Option<(u32, bool)> = None;
    let mut win_h: Option<(u32, bool)> = None;
    let mut visual_bell: Option<bool> = None;
    let mut alert_bell: Option<bool> = None;
    for l in &lines {
        let (k, v) = l.split_once(char::is_whitespace).map(|(a, b)| (a, b.trim())).unwrap_or((l.as_str(), ""));
        if kitty_color_key(&mut c.theme, k, v, &mut c.rep) {
            continue;
        }
        let num = v.parse::<f64>().ok();
        let flag = parse_bool(v);
        match k {
            "kitty_mod" => {}
            "font_family" => {
                if !family_set {
                    let fam = family_of(v);
                    c.profile().font_family = fam.clone();
                    c.rep.converted(k, fam);
                    family_set = true;
                }
            }
            "bold_font" | "italic_font" | "bold_italic_font" | "font_features" | "symbol_map"
            | "narrow_symbols" | "disable_ligatures" | "text_composition_strategy" | "text_fg_override_threshold"
            | "force_ltr" | "box_drawing_scale" | "undercurl_style" | "underline_hyperlinks" => c.rep.unmapped(k, "no equivalent"),
            "font_size" => {
                if let Some(x) = num {
                    c.profile().font_size = x as f32;
                    c.rep.converted(k, v);
                }
            }
            "modify_font" => {
                // Documentation: `modify_font cell_height 80%` (percentage of the original value),
                // `-2px`, or no suffix (points): an offset.
                let mut it = v.split_whitespace();
                match (it.next(), it.next()) {
                    (Some("cell_height"), Some(val)) => {
                        let size = c.profile().font_size;
                        let lh = if let Some(p) = val.strip_suffix('%') {
                            p.parse::<f32>().ok().map(|p| p / 100.0)
                        } else {
                            val.trim_end_matches("px").parse::<f32>().ok().map(|d| 1.0 + d / (size * 1.25))
                        };
                        match lh {
                            Some(lh) if lh > 0.0 => {
                                c.profile().line_height = lh.clamp(0.5, 3.0);
                                c.rep.approximated(k, format!("cell_height {val}: line height factor {lh:.2}"));
                            }
                            _ => c.rep.unmapped(k, format!("unreadable value `{val}`")),
                        }
                    }
                    _ => c.rep.unmapped(k, "only `cell_height` has an equivalent"),
                }
            }
            "cursor_shape" => {
                c.profile().cursor_shape = match v {
                    "beam" => CursorShape::Beam,
                    "underline" => CursorShape::Underline,
                    _ => CursorShape::Block,
                };
                c.rep.converted(k, v);
            }
            "cursor_shape_unfocused" => c.rep.unmapped(k, "no equivalent"),
            "cursor_blink_interval" => {
                // 0 = no blinking; any other value enables blinking.
                let first = v.split_whitespace().next().and_then(|n| n.parse::<f64>().ok());
                match first {
                    Some(x) => {
                        c.profile().cursor_blink = x != 0.0;
                        c.rep.approximated(k, "interval is not configurable: on/off only");
                    }
                    None => c.rep.unmapped(k, format!("unreadable value `{v}`")),
                }
            }
            "cursor_stop_blinking_after" | "cursor_beam_thickness" | "cursor_underline_thickness" | "cursor_trail"
            | "cursor_trail_decay" | "cursor_trail_start_threshold" => c.rep.unmapped(k, "no equivalent"),
            "scrollback_lines" => match v.parse::<i64>() {
                Ok(n) if n < 0 => {
                    c.profile().scrollback_lines = 1_000_000;
                    c.rep.approximated(k, "unlimited scrollback limited to 1 000 000 lines");
                }
                Ok(n) => {
                    c.profile().scrollback_lines = n as usize;
                    c.rep.converted(k, v);
                }
                Err(_) => c.rep.unmapped(k, format!("unreadable value `{v}`")),
            },
            "scrollback_pager" | "scrollback_pager_history_size" | "scrollback_fill_enlarged_window" | "wheel_scroll_multiplier"
            | "touch_scroll_multiplier" | "wheel_scroll_min_lines" => c.rep.unmapped(k, "no equivalent"),
            "background_opacity" => {
                if let Some(x) = num {
                    c.profile().opacity = (x as f32).clamp(0.0, 1.0);
                    c.rep.converted(k, v);
                }
            }
            "dynamic_background_opacity" | "background_blur" | "background_image" | "background_image_layout"
            | "background_tint" | "background_tint_gaps" | "transparent_background_colors" | "dim_opacity" => {
                c.rep.unmapped(k, "no equivalent")
            }
            "shell" => {
                if v == "." || v.is_empty() {
                    c.rep.converted(k, "default shell");
                } else {
                    c.profile().shell = Some(v.to_string());
                    c.rep.converted(k, v);
                }
            }
            "env" => match v.split_once('=') {
                Some((n, val)) => {
                    c.profile().env.insert(n.trim().to_string(), val.to_string());
                    c.rep.converted(k, v);
                }
                None => c.rep.unmapped(k, "removing a variable (`env NAME`) is not supported"),
            },
            "copy_on_select" => {
                // Documentation: `no`, `clipboard`, or a private buffer name (e.g. `a1`).
                match v {
                    "no" => {
                        c.profile().copy_on_select = false;
                        c.rep.converted(k, v);
                    }
                    "clipboard" => {
                        c.profile().copy_on_select = true;
                        c.rep.converted(k, v);
                    }
                    other => c.rep.unmapped(k, format!("private buffer `{other}` is not supported")),
                }
            }
            "select_by_word_characters" => {
                c.profile().word_chars = v.to_string();
                c.rep.converted(k, v);
            }
            "select_by_word_characters_forward" | "strip_trailing_spaces" | "click_interval" | "focus_follows_mouse" | "pointer_shape_when_grabbed"
            | "default_pointer_shape" | "pointer_shape_when_dragging" | "mouse_hide_wait" | "url_prefixes"
            | "detect_urls" | "show_hyperlink_targets" | "url_excluded_characters" | "paste_actions" => c.rep.unmapped(k, "no equivalent"),
            "open_url_with" => {
                if v == "default" {
                    c.rep.converted(k, "xdg-open");
                } else {
                    c.cfg.hints.opener = v.to_string();
                    c.rep.converted(k, v);
                }
            }
            "url_style" => c.rep.unmapped(k, "link underline style is fixed"),
            "enable_audio_bell" => c.rep.unmapped(k, "the audible bell is not supported"),
            "visual_bell_duration" => {
                // Documentation: duration in seconds, 0 = off (default 0.0).
                let d = v.split_whitespace().next().and_then(|n| n.parse::<f64>().ok()).unwrap_or(0.0);
                visual_bell = Some(d > 0.0);
                c.rep.approximated(k, "duration is not configurable");
            }
            "window_alert_on_bell" => {
                alert_bell = flag;
                c.rep.converted(k, v);
            }
            "bell_on_tab" | "command_on_bell" | "bell_path" => c.rep.unmapped(k, "no equivalent"),
            "window_padding_width" => {
                let first = v.split_whitespace().next().and_then(|n| n.parse::<f32>().ok());
                if let Some(p) = first {
                    c.profile().padding = p;
                    if v.split_whitespace().count() > 1 {
                        c.rep.approximated(k, "several values: the first one is used on all sides");
                    } else {
                        c.rep.converted(k, v);
                    }
                }
            }
            "single_window_padding_width" | "placement_strategy" | "window_margin_width" | "single_window_margin_width"
            | "window_border_width" | "draw_minimal_borders" | "inactive_text_alpha" | "resize_in_steps" =>c.rep.unmapped(k, "no equivalent"),
            "hide_window_decorations" => match v {
                "yes" | "true" | "titlebar-only" | "titlebar-and-corners" => {
                    c.cfg.window.borderless = true;
                    c.rep.converted(k, v);
                }
                _ => c.rep.converted(k, v),
            },
            "remember_window_size" => {
                if flag == Some(false) {
                    c.rep.converted(k, "uses initial_window_*");
                } else {
                    c.rep.unmapped(k, "window size is stored by the session feature");
                }
            }
            "initial_window_width" => win_w = size_value(v),
            "initial_window_height" => win_h = size_value(v),
            "tab_bar_style" => {
                if v == "hidden" {
                    c.cfg.window.tab_bar = TabBar::Never;
                    c.rep.converted(k, v);
                } else {
                    c.rep.approximated(k, "tab bar style is fixed");
                }
            }
            "tab_bar_min_tabs" => {
                if v == "1" {
                    c.cfg.window.tab_bar = TabBar::Always;
                    c.rep.converted(k, v);
                } else {
                    c.rep.converted(k, "default behaviour (auto)");
                }
            }
            "tab_title_template" => match kitty_tab_template(v) {
                (t, true) => {
                    c.cfg.window.tab_title_template = t;
                    c.rep.converted(k, v);
                }
                (t, false) => {
                    c.cfg.window.tab_title_template = t;
                    c.rep.approximated(k, "styling ({fmt...}, symbols) and Python expressions dropped; fields mapped to {index} {title} {panes} {cwd} {command}");
                }
            },
            "active_tab_title_template" => c.rep.unmapped(k, "one template for every tab (window.tab_title_template)"),
            "tab_bar_edge" | "tab_bar_margin_width" | "tab_bar_margin_height" | "tab_bar_align" | "tab_switch_strategy" | "tab_fade" | "tab_separator" | "tab_powerline_style"
            | "tab_activity_symbol" | "tab_title_max_length" | "active_tab_font_style" | "inactive_tab_font_style" => {
                c.rep.unmapped(k, "tab bar styling is not configurable")
            }
            "confirm_os_window_close" => {
                c.cfg.general.confirm_close = v != "0";
                c.rep.approximated(k, "number of windows threshold reduced to on/off");
            }
            "close_on_child_death" => {
                if flag == Some(true) {
                    c.rep.converted(k, "closes the pane when the shell exits");
                } else {
                    c.rep.unmapped(k, "default behaviour already closes the pane");
                }
            }
            "clipboard_control" => {
                let has = |w: &str| v.split_whitespace().any(|x| x == w);
                c.profile().osc52_write = has("write-clipboard") || has("write-primary");
                c.profile().osc52_read = has("read-clipboard") || has("read-primary");
                c.rep.converted(k, v);
            }
            "startup_session" | "allow_remote_control" | "listen_on" | "shell_integration" | "term" | "editor" | "update_check_interval"
            | "watcher" | "exe_search_path" | "linux_display_server" | "wayland_titlebar_color" | "allow_hyperlinks"
            | "clear_all_shortcuts" | "clear_all_mouse_actions" | "action_alias" | "kitten_alias" | "mouse_map" | "macos_option_as_alt"
            | "input_delay" | "repaint_delay" | "sync_to_monitor" | "notify_on_cmd_finish"
            | "remote_control_password" | "forward_stdio" | "wayland_enable_ime" => {
                handle_unmapped(&mut c, k, v)
            }
            "enabled_layouts" => c.rep.approximated(k, "layouts are split trees: use [layouts.*]"),
            "map" => convert_map(&mut c, v, &kitty_mod),
            other => c.rep.unmapped(other, "unknown or unsupported directive"),
        }
    }
    match (win_w, win_h) {
        (Some((w, false)), Some((h, false))) => {
            c.cfg.window.width = w.clamp(100, 16384);
            c.cfg.window.height = h.clamp(100, 16384);
            c.rep.converted("initial_window_width/height", format!("{w}x{h} px"));
        }
        (Some((w, true)), Some((h, true))) => c.set_window_cells("initial_window_width/height", w, h),
        (Some(_), Some(_)) => c.rep.unmapped("initial_window_width/height", "mixed cells and pixels"),
        (None, None) => {}
        _ => c.rep.unmapped("initial_window_width/height", "both dimensions are needed"),
    }
    // Bell: visual duration > 0 -> visual; 0 -> no flash (audible does not exist here).
    let mut bell = match visual_bell {
        Some(true) => BellMode::Visual,
        Some(false) => BellMode::None,
        None => c.profile().bell,
    };
    if alert_bell == Some(true) {
        bell = if bell == BellMode::Visual { BellMode::Both } else { BellMode::Urgent };
    }
    c.profile().bell = bell;
    c.finish()
}

/// kitty `tab_title_template` (a Python format string) as a termira template, and whether nothing was lost. Fields with a
/// termira equivalent are kept, styling fields (`{fmt.fg.red}`, `{bell_symbol}`...) dropped, anything else (expressions,
/// slices) dropped and reported. kitty's default (`{title}` with styling only) gives "" (termira's default).
pub fn kitty_tab_template(v: &str) -> (String, bool) {
    let v = v.trim();
    let v = v.strip_prefix('"').and_then(|x| x.strip_suffix('"')).or_else(|| v.strip_prefix('\'').and_then(|x| x.strip_suffix('\''))).unwrap_or(v);
    let (mut out, mut exact) = (String::new(), true);
    let mut rest = v;
    while let Some(i) = rest.find('{') {
        out.push_str(&rest[..i]);
        let after = &rest[i + 1..];
        if let Some(stripped) = after.strip_prefix('{') {
            out.push('{');
            rest = stripped;
            continue;
        }
        let Some(j) = after.find('}') else {
            exact = false;
            rest = "";
            break;
        };
        let field = after[..j].trim();
        match field {
            "title" | "index" => {
                out.push('{');
                out.push_str(field);
                out.push('}');
            }
            "num_windows" | "num_window_groups" => out.push_str("{panes}"),
            "tab.active_wd" => out.push_str("{cwd}"),
            "tab.active_exe" => out.push_str("{command}"),
            f if f.starts_with("fmt.") || matches!(f, "bell_symbol" | "activity_symbol" | "keyboard_mode") => {}
            _ => exact = false,
        }
        rest = &after[j + 1..];
    }
    out.push_str(&rest.replace("}}", "}"));
    let out = crate::template::clean(out.trim());
    (if out == "{title}" { String::new() } else { out }, exact)
}

fn handle_unmapped(c: &mut Ctx, k: &str, _v: &str) {
    match k {
        "clear_all_shortcuts" => c.rep.unmapped(k, "default key bindings cannot be cleared; rebind them explicitly"),
        "allow_remote_control" => c.rep.unmapped(k, "see `termira msg` and the control socket"),
        _ => c.rep.unmapped(k, "no equivalent"),
    }
}

/// Documentation: pixels by default, suffix `c` for cells. Returns (value, cells?).
fn size_value(v: &str) -> Option<(u32, bool)> {
    match v.strip_suffix('c') {
        Some(n) => n.trim().parse().ok().map(|x| (x, true)),
        None => v.trim().parse().ok().map(|x| (x, false)),
    }
}

/// Extract the family from a `font_family`: `auto`/`monospace`, or `family="X" style=...`, or a bare name.
fn family_of(v: &str) -> String {
    let v = v.trim();
    if v == "auto" || v.is_empty() {
        return "monospace".into();
    }
    if let Some(i) = v.find("family=") {
        let r = &v[i + 7..];
        if let Some(q) = r.strip_prefix('"') {
            return q.split('"').next().unwrap_or("monospace").to_string();
        }
        return r.split_whitespace().next().unwrap_or("monospace").to_string();
    }
    if v.contains('=') {
        return "monospace".into();
    }
    v.trim_matches('"').to_string()
}

fn convert_map(c: &mut Ctx, v: &str, kitty_mod: &str) {
    let label = format!("map {v}");
    let (chord, action) = match v.split_once(char::is_whitespace) {
        Some((a, b)) => (a, b.trim()),
        None => {
            c.rep.unmapped(&label, "expected `map CHORD ACTION`");
            return;
        }
    };
    if chord.starts_with("--") {
        c.rep.unmapped(&label, "map options (--new-mode, --when-focus-on...) are not supported");
        return;
    }
    if chord.contains('>') {
        c.rep.unmapped(&label, "key sequences (a>b) are not supported; use [leader]");
        return;
    }
    if action == "no_op" {
        c.rep.unmapped(&label, "unbinding a default key is not representable");
        return;
    }
    let Some(ours) = lookup_action(action) else {
        c.rep.unmapped(&label, format!("action `{action}` has no equivalent"));
        return;
    };
    let mut parts: Vec<String> = Vec::new();
    for p in chord.split('+') {
        if p == "kitty_mod" {
            parts.extend(kitty_mod.split('+').map(str::to_string));
        } else {
            parts.push(p.to_string());
        }
    }
    let key = key_name(&parts.pop().unwrap_or_default());
    let mods: Vec<&str> = parts.iter().map(String::as_str).collect();
    match make_chord(&mods, &key) {
        Some(ch) => {
            c.bind(&label, ours, &ch);
            if action.starts_with("new_window") {
                c.rep.approximated(&label, "kitty `new_window` is a split in the current layout: split-vertical");
            }
        }
        None => c.rep.unmapped(&label, format!("key `{chord}` is not representable")),
    }
}
