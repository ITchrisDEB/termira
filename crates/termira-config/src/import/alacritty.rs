//! Importer of `alacritty.toml` (format documented by `man 5 alacritty`).

use super::themes::alacritty_colors;
use super::{make_chord, Ctx, Imported, Resolver, MAX_INCLUDE_DEPTH};
use crate::{BellMode, CursorShape};

/// Map of Alacritty actions (`action = "..."`) to termira actions.
pub const ACTIONS: &[(&str, &str)] = &[
    ("Copy", "copy"),
    ("Paste", "paste"),
    ("PasteSelection", "paste-selection"),
    ("IncreaseFontSize", "font-bigger"),
    ("DecreaseFontSize", "font-smaller"),
    ("ResetFontSize", "font-reset"),
    ("ScrollPageUp", "scroll-page-up"),
    ("ScrollPageDown", "scroll-page-down"),
    ("ScrollLineUp", "scroll-line-up"),
    ("ScrollLineDown", "scroll-line-down"),
    ("ScrollToTop", "scroll-top"),
    ("ScrollToBottom", "scroll-bottom"),
    ("ClearHistory", "clear-scrollback"),
    ("ToggleFullscreen", "toggle-fullscreen"),
    ("SpawnNewInstance", "new-window"),
    ("CreateNewWindow", "new-window"),
    ("Quit", "quit"),
    ("CreateNewTab", "new-tab"),
    ("SelectNextTab", "next-tab"),
    ("SelectPreviousTab", "prev-tab"),
    ("SearchForward", "search"),
    ("SearchBackward", "search"),
];

fn action_for(name: &str) -> Option<&'static str> {
    // `ReceiveChar` and `None` disable a binding: not representable.
    if name == "ReceiveChar" || name == "None" {
        return None;
    }
    ACTIONS.iter().find(|(a, _)| *a == name).map(|(_, b)| *b)
}

fn merge(base: &mut termira_toml::Table, over: termira_toml::Table) {
    for (k, v) in over {
        match (base.get_mut(&k), v) {
            (Some(termira_toml::Value::Table(b)), termira_toml::Value::Table(o)) => merge(b, o),
            (_, v) => {
                base.insert(k, v);
            }
        }
    }
}

fn flatten(prefix: &str, t: &termira_toml::Table, out: &mut Vec<(String, termira_toml::Value)>) {
    for (k, v) in t {
        let p = if prefix.is_empty() { k.to_string() } else { format!("{prefix}.{k}") };
        match v {
            termira_toml::Value::Table(inner) if p != "colors" => flatten(&p, inner, out),
            _ => out.push((p, v.clone())),
        }
    }
}

fn load(text: &str, resolve: Option<Resolver>, depth: usize, rep: &mut super::Report) -> Result<termira_toml::Table, String> {
    let mut doc: termira_toml::Table = super::parse_table(text)?;
    // `import` is documented in the `[general]` table (alacritty.5.scd).
    let mut imports: Vec<String> = Vec::new();
    if let Some(termira_toml::Value::Table(g)) = doc.get_mut("general") {
        if let Some(termira_toml::Value::Array(a)) = g.remove("import") {
            imports.extend(a.iter().filter_map(|v| v.as_str().map(str::to_string)));
        }
    }
    let mut base = termira_toml::Table::new();
    for name in imports {
        let key = format!("import {name}");
        match (resolve, depth < MAX_INCLUDE_DEPTH) {
            (Some(r), true) => match r(&name) {
                Some(t) => match load(&t, resolve, depth + 1, rep) {
                    Ok(sub) => {
                        merge(&mut base, sub);
                        rep.converted(&key, "file merged");
                    }
                    Err(e) => rep.unmapped(&key, format!("unreadable: {e}")),
                },
                None => rep.unmapped(&key, "file not found"),
            },
            (Some(_), false) => rep.unmapped(&key, "too many nested imports"),
            (None, _) => rep.unmapped(&key, "no resolver: file not read"),
        }
    }
    merge(&mut base, doc);
    Ok(base)
}

/// Import an `alacritty.toml` without following `import`s.
pub fn from_alacritty(text: &str) -> Result<Imported, String> {
    from_alacritty_with(text, None)
}

/// Import, resolving `import`s through `resolve`.
pub fn from_alacritty_with(text: &str, resolve: Option<Resolver>) -> Result<Imported, String> {
    let mut c = Ctx::new("alacritty");
    let doc = load(text, resolve, 0, &mut c.rep)?;
    let mut leaves = Vec::new();
    flatten("", &doc, &mut leaves);
    let (mut cols, mut rows) = (None, None);
    let mut size_pad: (Option<f32>, Option<f32>) = (None, None);
    let mut offset_y: Option<f32> = None;
    let mut shell_prog: Option<String> = None;
    let mut shell_args: Vec<String> = vec![];
    let mut bell_duration: Option<i64> = None;

    for (k, v) in &leaves {
        let s = v.as_str();
        let n = v.as_float().or_else(|| v.as_integer().map(|i| i as f64));
        let b = v.as_bool();
        match k.as_str() {
            "colors" => {
                if let Some(t) = v.as_table() {
                    alacritty_colors(t, &mut c.theme, &mut c.rep);
                    if let Some(x) = t.get("draw_bold_text_with_bright_colors").and_then(|x| x.as_bool()) {
                        c.profile().bold_is_bright = x;
                        c.rep.converted("colors.draw_bold_text_with_bright_colors", x.to_string());
                    }
                    if t.contains_key("transparent_background_colors") {
                        c.rep.unmapped("colors.transparent_background_colors", "no equivalent");
                    }
                }
            }
            "general.working_directory" => match s {
                Some("None") | None => c.rep.approximated(k, "`None` keeps the default behaviour"),
                Some(p) => {
                    c.profile().cwd = p.to_string();
                    c.rep.converted(k, p);
                }
            },
            "general.live_config_reload" => {
                if let Some(x) = b {
                    c.cfg.general.watch_config = x;
                    c.rep.converted(k, x.to_string());
                }
            }
            "general.ipc_socket" => c.rep.unmapped(k, "termira uses its own control socket"),
            "env.WINIT_X11_SCALE_FACTOR" => c.rep.unmapped(k, "toolkit-specific variable"),
            k if k.starts_with("env.") => {
                let name = &k[4..];
                let val = match v {
                    termira_toml::Value::String(s) => s.clone(),
                    other => other.to_string(),
                };
                c.profile().env.insert(name.to_string(), val);
                c.rep.converted(k, "profile environment");
            }
            "window.dimensions.columns" => cols = n.map(|x| x as u32),
            "window.dimensions.lines" => rows = n.map(|x| x as u32),
            "window.padding.x" => size_pad.0 = n.map(|x| x as f32),
            "window.padding.y" => size_pad.1 = n.map(|x| x as f32),
            "window.dynamic_padding" => c.rep.unmapped(k, "no equivalent"),
            "window.position.x" | "window.position.y" => c.rep.unmapped(k, "window position is managed by the compositor"),
            "window.opacity" => {
                if let Some(x) = n {
                    c.profile().opacity = (x as f32).clamp(0.0, 1.0);
                    c.rep.converted(k, format!("{x}"));
                }
            }
            "window.blur" => c.rep.unmapped(k, "no equivalent"),
            "window.decorations" => match s {
                Some("None") | Some("none") => {
                    c.cfg.appearance.borderless = true;
                    c.rep.converted(k, "borderless");
                }
                Some(other) => c.rep.approximated(k, format!("`{other}` handled as normal decorations")),
                None => {}
            },
            "window.decorations_theme_variant" => match s {
                Some("Dark") => {
                    c.cfg.appearance.color_mode = crate::ColorMode::Dark;
                    c.rep.approximated(k, "forces the dark colour mode");
                }
                Some("Light") => {
                    c.cfg.appearance.color_mode = crate::ColorMode::Light;
                    c.rep.approximated(k, "forces the light colour mode");
                }
                _ => c.rep.converted(k, "follows the system"),
            },
            "window.startup_mode" => match s {
                Some("Windowed") => c.rep.converted(k, "windowed"),
                _ => c.rep.unmapped(k, "start maximised/fullscreen is not configurable yet"),
            },
            "window.title" => {
                if let Some(t) = s {
                    c.profile().title_template = t.to_string();
                    c.rep.approximated(k, "used as title template");
                }
            }
            "window.dynamic_title" => c.rep.unmapped(k, "titles are always dynamic"),
            "window.class.instance" | "window.class.general" | "window.class" | "window.option_as_alt" | "window.level"
            | "window.resize_increments" | "window.identity" | "window.tabbing_id" => c.rep.unmapped(k, "no equivalent"),
            "scrolling.history" => {
                if let Some(x) = n {
                    c.profile().scrollback_lines = x as usize;
                    c.rep.converted(k, format!("{}", x as u64));
                }
            }
            "scrolling.multiplier" => c.rep.unmapped(k, "no equivalent"),
            "font.normal.family" => {
                if let Some(f) = s {
                    c.profile().font_family = f.to_string();
                    c.rep.converted(k, f);
                }
            }
            "font.normal.style" | "font.bold.family" | "font.bold.style" | "font.italic.family" | "font.italic.style"
            | "font.bold_italic.family" | "font.bold_italic.style" => c.rep.unmapped(k, "font styles are chosen automatically"),
            "font.size" => {
                if let Some(x) = n {
                    c.profile().font_size = x as f32;
                    c.rep.converted(k, format!("{x}"));
                }
            }
            "font.offset.y" => offset_y = n.map(|x| x as f32),
            "font.offset.x" | "font.glyph_offset.x" | "font.glyph_offset.y" | "font.builtin_box_drawing" => {
                c.rep.unmapped(k, "no equivalent")
            }
            "bell.duration" => bell_duration = v.as_integer(),
            "bell.animation" | "bell.color" => c.rep.approximated(k, "the visual bell flash has a fixed shape"),
            "bell.command" => c.rep.unmapped(k, "bell commands are not supported"),
            "selection.save_to_clipboard" => {
                if let Some(x) = b {
                    c.profile().copy_on_select = x;
                    c.rep.converted(k, x.to_string());
                }
            }
            "selection.semantic_escape_chars" => {
                c.rep.unmapped(k, "lists separator characters, the opposite of word_chars: not converted");
            }
            "cursor.style.shape" => {
                c.profile().cursor_shape = match s.map(str::to_lowercase).as_deref() {
                    Some("beam") => CursorShape::Beam,
                    Some("underline") => CursorShape::Underline,
                    Some("block") => CursorShape::Block,
                    _ => CursorShape::Block,
                };
                c.rep.converted(k, s.unwrap_or("block"));
            }
            "cursor.style.blinking" => {
                let on = matches!(s.map(str::to_lowercase).as_deref(), Some("on") | Some("always"));
                c.profile().cursor_blink = on;
                c.rep.converted(k, on.to_string());
            }
            "cursor.vi_mode_style" | "cursor.unfocused_hollow" | "cursor.thickness" | "cursor.blink_interval" | "cursor.blink_timeout" => {
                c.rep.unmapped(k, "no equivalent")
            }
            "terminal.shell.program" => shell_prog = s.map(str::to_string),
            "terminal.shell.args" => {
                if let Some(a) = v.as_array() {
                    shell_args = a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect();
                }
            }
            "terminal.shell" => shell_prog = s.map(str::to_string),
            "terminal.osc52" => {
                let m = s.map(str::to_lowercase);
                let (w, r) = match m.as_deref() {
                    Some("disabled") => (false, false),
                    Some("onlycopy") => (true, false),
                    Some("onlypaste") => (false, true),
                    Some("copypaste") => (true, true),
                    _ => (true, false),
                };
                c.profile().osc52_write = w;
                c.profile().osc52_read = r;
                c.rep.converted(k, format!("write={w} read={r}"));
            }
            "mouse.hide_when_typing" => c.rep.unmapped(k, "no equivalent"),
            "mouse.bindings" => c.rep.unmapped(k, "custom mouse bindings are not supported"),
            "mouse.double_click" | "mouse.triple_click" => c.rep.unmapped(k, "click timing is fixed"),
            "hints.enabled" | "hints.alphabet" => c.rep.unmapped(k, "Alacritty hint rules differ from [hints.rules]; port them by hand"),
            "keyboard.bindings" => {
                if let Some(a) = v.as_array() {
                    for (i, e) in a.iter().enumerate() {
                        convert_binding(&mut c, i, e);
                    }
                }
            }
            "keyboard.chain" => c.rep.unmapped(k, "no equivalent"),
            "debug.render_timer" | "debug.persistent_logging" | "debug.log_level" | "debug.print_events" | "debug.highlight_damage"
            | "debug.renderer" | "debug.prefer_egl" | "debug.ref_test" => c.rep.unmapped(k, "debug option"),
            other => c.rep.unmapped(other, "unknown or unsupported key"),
        }
    }

    // Compound values.
    if let (Some(co), Some(ro)) = (cols, rows) {
        if co > 0 && ro > 0 {
            c.set_window_cells("window.dimensions", co, ro);
        }
    }
    match size_pad {
        (Some(x), Some(y)) => {
            c.cfg.appearance.padding = x.max(y);
            if (x - y).abs() > f32::EPSILON {
                c.rep.approximated("window.padding", format!("x={x} y={y}: the larger one is used on all sides"));
            } else {
                c.rep.converted("window.padding", format!("{x}"));
            }
        }
        (Some(x), None) | (None, Some(x)) => {
            c.cfg.appearance.padding = x;
            c.rep.approximated("window.padding", "only one axis given, used on all sides");
        }
        _ => {}
    }
    if let Some(y) = offset_y {
        let size = c.profile().font_size;
        c.profile().line_height = (1.0 + y / (size * 1.25)).clamp(0.5, 3.0);
        c.rep.approximated("font.offset.y", format!("{y} px converted to a line-height factor"));
    }
    if let Some(d) = bell_duration {
        if d == 0 {
            c.profile().bell = BellMode::None;
            c.rep.approximated("bell.duration", "0 disables the visual bell");
        } else {
            c.profile().bell = BellMode::Visual;
            c.rep.converted("bell.duration", "visual bell (duration not configurable)");
        }
    }
    if let Some(p) = shell_prog {
        c.profile().shell = Some(p.clone());
        c.profile().shell_args = shell_args;
        c.rep.converted("terminal.shell", p);
    }
    Ok(c.finish())
}

fn convert_binding(c: &mut Ctx, i: usize, e: &termira_toml::Value) {
    let Some(t) = e.as_table() else { return };
    let label = format!("keyboard.bindings[{i}]");
    let Some(key) = t.get("key").and_then(|k| k.as_str()) else {
        c.rep.unmapped(&label, "missing key");
        return;
    };
    let mods: Vec<&str> = t.get("mods").and_then(|m| m.as_str()).map(|m| m.split('|').collect()).unwrap_or_default();
    if t.contains_key("mode") {
        c.rep.unmapped(&label, "bindings restricted to a terminal mode (Alt, Vi, Search...) are not supported");
        return;
    }
    if t.contains_key("chars") {
        c.rep.unmapped(&label, "sending literal characters is not supported");
        return;
    }
    if t.contains_key("command") {
        c.rep.unmapped(&label, "running a command from a key is not supported (use [[launch_menu]])");
        return;
    }
    let Some(action) = t.get("action").and_then(|a| a.as_str()) else {
        c.rep.unmapped(&label, "no action");
        return;
    };
    let Some(ours) = action_for(action) else {
        c.rep.unmapped(&label, format!("action `{action}` has no equivalent"));
        return;
    };
    let name = match key {
        // The documentation cites ordinary keys (`"A"`, `"0"`), `NumpadAdd`/`NumpadSubtract`,
        // and the winit `NamedKey` names (page not re-read: the `Arrow*` names below are unverified).
        "NumpadAdd" => "plus".into(),
        "NumpadSubtract" => "minus".into(),
        k if k.len() > 5 && k.starts_with("Arrow") => k[5..].to_lowercase(),
        k => k.to_lowercase(),
    };
    match make_chord(&mods, &name) {
        Some(ch) => {
            c.bind(&label, ours, &ch);
        }
        None => c.rep.unmapped(&label, format!("key `{key}` with mods `{}` is not representable", mods.join("|"))),
    }
}
