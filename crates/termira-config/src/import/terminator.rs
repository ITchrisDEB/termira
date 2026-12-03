//! Terminator configuration importer (Python, `ConfigObj` format): profiles, shortcuts,
//! global options, and layouts.

use std::collections::BTreeMap;

use termira_layout::{LayoutSpec, Orientation, PaneSpec, Spec, TabSpec};

use super::themes::{parse_color, ThemeBuilder};
use super::{parse_bool, Ctx, Imported};
use crate::theme::Rgb;
use crate::{BellMode, CloseOnExit, CursorShape, Profile, ScrollbarMode, TabBar};

#[derive(Debug, Default, Clone)]
struct Section {
    name: String,
    values: BTreeMap<String, String>,
    children: Vec<Section>,
}

impl Section {
    fn child(&self, n: &str) -> Option<&Section> {
        self.children.iter().find(|c| c.name == n)
    }
    fn flag(&self, k: &str) -> Option<bool> {
        self.values.get(k).and_then(|v| parse_bool(v))
    }
}

fn unquote(v: &str) -> String {
    let v = v.trim();
    if v.len() >= 2 && ((v.starts_with('"') && v.ends_with('"')) || (v.starts_with('\'') && v.ends_with('\''))) {
        v[1..v.len() - 1].to_string()
    } else {
        v.to_string()
    }
}

fn parse_tree(text: &str) -> Section {
    let mut root = Section::default();
    let mut path: Vec<usize> = Vec::new();
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') {
            let depth = line.chars().take_while(|c| *c == '[').count();
            let name = line.trim_matches(|c| c == '[' || c == ']').trim().to_string();
            path.truncate(depth - 1);
            let mut cur = &mut root;
            for i in &path {
                cur = &mut cur.children[*i];
            }
            cur.children.push(Section { name, ..Default::default() });
            path.push(cur.children.len() - 1);
            continue;
        }
        if let Some((k, v)) = line.split_once('=') {
            let mut cur = &mut root;
            for i in &path {
                cur = &mut cur.children[*i];
            }
            cur.values.insert(k.trim().to_string(), unquote(v));
        }
    }
    root
}

fn translate_chord(s: &str) -> Option<String> {
    let s = s.trim();
    let mut mods = Vec::new();
    let mut rest = s;
    while let Some(r) = rest.strip_prefix('<') {
        let (m, after) = r.split_once('>')?;
        mods.push(match m.to_lowercase().as_str() {
            "primary" | "control" | "ctrl" => "ctrl",
            "shift" => "shift",
            "alt" | "mod1" => "alt",
            "super" | "mod4" => "super",
            _ => return None,
        });
        rest = after;
    }
    let key = match rest.to_lowercase().as_str() {
        "page_up" => "pageup".to_string(),
        "page_down" => "pagedown".to_string(),
        "return" => "enter".to_string(),
        "iso_left_tab" => "tab".to_string(),
        "plus" | "kp_add" => "plus".to_string(),
        "minus" | "kp_subtract" => "minus".to_string(),
        "equal" => "equal".to_string(),
        "comma" => "comma".to_string(),
        "period" => "period".to_string(),
        "bracketleft" => "bracketleft".to_string(),
        "bracketright" => "bracketright".to_string(),
        "" => return None,
        k => k.to_string(),
    };
    let mut out = mods.join("+");
    if !out.is_empty() {
        out.push('+');
    }
    out.push_str(&key);
    crate::keys::Chord::parse(&out).ok().map(|c| c.to_string())
}

/// Terminator actions to termira actions.
pub const ACTIONS: &[(&str, &str)] = &[
    ("new_window", "new-window"),
    ("new_tab", "new-tab"),
    ("close_term", "close-pane"),
    ("close_window", "quit"),
    ("split_horiz", "split-horizontal"),
    ("split_vert", "split-vertical"),
    ("go_next", "focus-next"),
    ("go_prev", "focus-prev"),
    ("go_up", "focus-up"),
    ("go_down", "focus-down"),
    ("go_left", "focus-left"),
    ("go_right", "focus-right"),
    ("cycle_next", "focus-next"),
    ("cycle_prev", "focus-prev"),
    ("resize_up", "resize-up"),
    ("resize_down", "resize-down"),
    ("resize_left", "resize-left"),
    ("resize_right", "resize-right"),
    ("rotate_cw", "rotate-split"),
    ("rotate_ccw", "rotate-split"),
    ("toggle_zoom", "zoom-pane"),
    ("scaled_zoom", "zoom-pane"),
    ("zoom_in", "font-bigger"),
    ("zoom_out", "font-smaller"),
    ("zoom_normal", "font-reset"),
    ("copy", "copy"),
    ("paste_selection", "paste-selection"),
    ("paste", "paste"),
    ("search", "search"),
    ("next_tab", "next-tab"),
    ("prev_tab", "prev-tab"),
    ("move_tab_left", "move-tab-left"),
    ("move_tab_right", "move-tab-right"),
    ("full_screen", "toggle-fullscreen"),
    ("broadcast_all", "broadcast-all"),
    ("broadcast_group", "broadcast-group"),
    ("broadcast_off", "broadcast-off"),
    ("reset", "reset-terminal"),
    ("reset_clear", "clear-scrollback"),
    ("edit_terminal_title", "rename-pane"),
    ("edit_window_title", "rename-window"),
    ("edit_tab_title", "rename-tab"),
    ("layout_launcher", "layout-launcher"),
    ("toggle_scrollbar", "toggle-scrollbar"),
    ("hide_window", "toggle-window"),
    ("group_all", "group-all"),
    ("group_tab", "group-tab"),
    ("ungroup_all", "ungroup-all"),
    ("ungroup_tab", "ungroup-tab"),
    ("insert_number", "insert-number"),
    ("insert_padded", "insert-padded-number"),
    ("next_profile", "next-profile"),
    ("previous_profile", "prev-profile"),
    ("line_up", "scroll-line-up"),
    ("line_down", "scroll-line-down"),
    ("page_up", "scroll-page-up"),
    ("page_down", "scroll-page-down"),
    ("help", "help"),
    ("preferences", "open-config"),
    ("switch_to_tab_1", "goto-tab-1"),
    ("switch_to_tab_2", "goto-tab-2"),
    ("switch_to_tab_3", "goto-tab-3"),
    ("switch_to_tab_4", "goto-tab-4"),
    ("switch_to_tab_5", "goto-tab-5"),
    ("switch_to_tab_6", "goto-tab-6"),
    ("switch_to_tab_7", "goto-tab-7"),
    ("switch_to_tab_8", "goto-tab-8"),
    ("switch_to_tab_9", "goto-tab-9"),
];

fn action_for(name: &str) -> Option<&'static str> {
    ACTIONS.iter().find(|(a, _)| *a == name).map(|(_, b)| *b)
}

/// GTK colour: `#rrggbb` or `#rrrrggggbbbb`.
fn color(s: &str) -> Option<Rgb> {
    let t = s.trim();
    let h = t.strip_prefix('#')?;
    if h.len() == 12 && h.chars().all(|c| c.is_ascii_hexdigit()) {
        return Rgb::parse(&format!("{}{}{}", &h[0..2], &h[4..6], &h[8..10]));
    }
    parse_color(t)
}

fn convert_profile(name: &str, s: &Section, c: &mut Ctx) -> Profile {
    let mut p = Profile::default();
    let v = &s.values;
    let key = |k: &str| format!("profiles.{name}.{k}");
    let mut done: Vec<String> = Vec::new();
    macro_rules! seen {
        ($($k:literal),*) => { $(done.push($k.to_string());)* };
    }

    if let Some(f) = v.get("font") {
        seen!("font");
        if let Some((fam, size)) = f.rsplit_once(' ') {
            if let Ok(sz) = size.parse::<f32>() {
                p.font_family = fam.trim().to_string();
                p.font_size = sz;
            } else {
                p.font_family = f.clone();
            }
        } else {
            p.font_family = f.clone();
        }
        c.rep.converted(&key("font"), format!("{} {}", p.font_family, p.font_size));
    }
    if s.flag("use_system_font") == Some(true) {
        seen!("use_system_font");
        p.font_family = "monospace".into();
        c.rep.converted(&key("use_system_font"), "monospace");
    }
    if let Some(n) = v.get("scrollback_lines").and_then(|x| x.parse().ok()) {
        seen!("scrollback_lines");
        p.scrollback_lines = n;
        c.rep.converted(&key("scrollback_lines"), format!("{n}"));
    }
    if s.flag("scrollback_infinite") == Some(true) {
        seen!("scrollback_infinite");
        p.scrollback_lines = 1_000_000;
        c.rep.approximated(&key("scrollback_infinite"), "limited to 1 000 000 lines");
    }
    if let Some(cs) = v.get("cursor_shape") {
        seen!("cursor_shape");
        p.cursor_shape = match cs.as_str() {
            "ibeam" => CursorShape::Beam,
            "underline" => CursorShape::Underline,
            _ => CursorShape::Block,
        };
        c.rep.converted(&key("cursor_shape"), cs.clone());
    }
    if let Some(b) = s.flag("cursor_blink") {
        seen!("cursor_blink");
        p.cursor_blink = b;
        c.rep.converted(&key("cursor_blink"), b.to_string());
    }
    if v.get("background_type").map(|x| x == "transparent").unwrap_or(false) {
        seen!("background_type");
        if let Some(d) = v.get("background_darkness").and_then(|x| x.parse::<f32>().ok()) {
            seen!("background_darkness");
            p.opacity = d.clamp(0.0, 1.0);
            c.rep.converted(&key("background_darkness"), format!("opacity {d}"));
        }
    } else if let Some(t) = v.get("background_type") {
        seen!("background_type");
        if t == "image" {
            c.rep.unmapped(&key("background_type"), "background images are not supported");
        }
    }
    if s.flag("use_custom_command") == Some(true) {
        seen!("use_custom_command");
        if let Some(sh) = v.get("custom_command") {
            seen!("custom_command");
            p.shell = Some(sh.clone());
            c.rep.converted(&key("custom_command"), sh.clone());
        }
    }
    if let Some(b) = s.flag("login_shell") {
        seen!("login_shell");
        p.login_shell = b;
        c.rep.converted(&key("login_shell"), b.to_string());
    }
    if let Some(b) = s.flag("copy_on_selection") {
        seen!("copy_on_selection");
        p.copy_on_select = b;
        c.rep.converted(&key("copy_on_selection"), b.to_string());
    }
    if let Some(b) = s.flag("scroll_on_output") {
        seen!("scroll_on_output");
        p.scroll_on_output = b;
        c.rep.converted(&key("scroll_on_output"), b.to_string());
    }
    if let Some(b) = s.flag("scroll_on_keystroke") {
        seen!("scroll_on_keystroke");
        p.scroll_on_keystroke = b;
        c.rep.converted(&key("scroll_on_keystroke"), b.to_string());
    }
    if let Some(w) = v.get("word_chars") {
        seen!("word_chars");
        p.word_chars = w.clone();
        c.rep.converted(&key("word_chars"), w.clone());
    }
    if let Some(b) = s.flag("bold_is_bright") {
        seen!("bold_is_bright");
        p.bold_is_bright = b;
        c.rep.converted(&key("bold_is_bright"), b.to_string());
    }
    if let Some(e) = v.get("exit_action") {
        seen!("exit_action");
        match e.as_str() {
            "close" => {
                p.close_on_exit = CloseOnExit::Always;
                c.rep.converted(&key("exit_action"), "close");
            }
            "hold" => {
                p.close_on_exit = CloseOnExit::Never;
                c.rep.converted(&key("exit_action"), "hold -> never");
            }
            "restart" => {
                p.close_on_exit = CloseOnExit::Never;
                c.rep.approximated(&key("exit_action"), "restart: the pane is kept (use respawn-pane to restart)");
            }
            other => c.rep.unmapped(&key("exit_action"), format!("unknown value `{other}`")),
        }
    }
    // Sonnerie : audible_bell / visible_bell / urgent_bell / icon_bell.
    let (vis, urg) = (s.flag("visible_bell"), s.flag("urgent_bell"));
    if s.flag("audible_bell").is_some() || vis.is_some() || urg.is_some() {
        seen!("audible_bell", "visible_bell", "urgent_bell");
        p.bell = match (vis.unwrap_or(false), urg.unwrap_or(false)) {
            (true, true) => BellMode::Both,
            (true, false) => BellMode::Visual,
            (false, true) => BellMode::Urgent,
            (false, false) => BellMode::None,
        };
        let detail = if s.flag("audible_bell") == Some(true) { "audible bell dropped (visual/urgent only)" } else { "bell mode" };
        if s.flag("audible_bell") == Some(true) {
            c.rep.approximated(&key("audible_bell"), detail);
        } else {
            c.rep.converted(&key("bell"), format!("{:?}", p.bell));
        }
    }
    if s.flag("icon_bell").is_some() {
        seen!("icon_bell");
        c.rep.unmapped(&key("icon_bell"), "no equivalent");
    }
    if let Some(pos) = v.get("scrollbar_position") {
        seen!("scrollbar_position");
        if pos == "hidden" {
            c.cfg.appearance.scrollbar = ScrollbarMode::Never;
            c.rep.approximated(&key("scrollbar_position"), "hidden: appearance.scrollbar = never (global)");
        } else {
            c.rep.approximated(&key("scrollbar_position"), "side is chosen by the toolkit");
        }
    }

    // Colours.
    let mut tb = ThemeBuilder::default();
    if s.flag("use_theme_colors") == Some(true) {
        seen!("use_theme_colors");
        c.rep.converted(&key("use_theme_colors"), "colours follow the light/dark theme");
    } else {
        // The cursor has its own colour only when `cursor_color_default` is False.
        let own_cursor = s.flag("cursor_color_default") == Some(false);
        if v.contains_key("cursor_color_default") {
            seen!("cursor_color_default");
        }
        for (k, slot) in [("foreground_color", 0), ("background_color", 1), ("cursor_bg_color", 2)] {
            if slot == 2 && !own_cursor {
                continue;
            }
            if let Some(val) = v.get(k) {
                seen!("foreground_color", "background_color", "cursor_bg_color");
                match color(val) {
                    Some(col) => {
                        match slot {
                            0 => tb.foreground = Some(col),
                            1 => tb.background = Some(col),
                            _ => tb.cursor = Some(col),
                        }
                        c.rep.converted(&key(k), col.hex());
                    }
                    None => c.rep.unmapped(&key(k), format!("unreadable colour `{val}`")),
                }
            }
        }
        if let Some(pal) = v.get("palette") {
            seen!("palette");
            let cols: Vec<Option<Rgb>> = pal.split(':').map(color).collect();
            if cols.len() == 16 && cols.iter().all(Option::is_some) {
                for (i, col) in cols.into_iter().enumerate() {
                    tb.palette[i] = col;
                }
                c.rep.converted(&key("palette"), "16 colours");
            } else {
                c.rep.unmapped(&key("palette"), "does not contain 16 readable colours");
            }
        }
    }
    if tb.touched() {
        let tname = format!("imported-{name}");
        let th = tb.finish(&mut c.rep);
        c.cfg.themes.insert(tname.clone(), th);
        p.theme = Some(tname);
    }

    // Known keys with no equivalent, then the rest.
    for k in [
        // Profile keys documented in terminator_config.adoc with no equivalent here.
        "background_image", "background_image_span_window", "background_image_mode", "background_image_align_horiz",
        "background_image_align_vert", "backspace_binding", "delete_binding", "term", "colorterm", "allow_bold",
        "force_no_bell", "title_hide_sizetext", "title_use_system_font", "title_font", "title_transmit_fg_color",
        "title_transmit_bg_color", "title_receive_fg_color", "title_receive_bg_color", "title_inactive_fg_color",
        "title_inactive_bg_color", "split_to_group", "autoclean_groups", "mouse_autohide", "disable_mousewheel_zoom",
        "cursor_fg_color",
    ] {
        if v.contains_key(k) {
            c.rep.unmapped(&key(k), "no equivalent");
            done.push(k.to_string());
        }
    }
    if let Some(b) = s.flag("show_titlebar") {
        done.push("show_titlebar".to_string());
        c.cfg.appearance.pane_titlebars = b;
        c.rep.approximated(&key("show_titlebar"), "global setting appearance.pane_titlebars");
    }
    let unknown: Vec<&String> = v.keys().filter(|k| !done.iter().any(|d| d == *k)).collect();
    for k in unknown {
        if k == "parent" || k == "order" || k == "type" {
            continue;
        }
        c.rep.unmapped(&key(k), "unknown profile key");
    }
    p
}

struct Conv<'a> {
    nodes: &'a Section,
    notes: std::cell::RefCell<Vec<String>>,
}

impl Conv<'_> {
    fn children_of(&self, parent: &str) -> Vec<&Section> {
        let mut v: Vec<&Section> =
            self.nodes.children.iter().filter(|c| c.values.get("parent").map(String::as_str).unwrap_or("") == parent).collect();
        v.sort_by_key(|c| c.values.get("order").and_then(|o| o.parse::<i32>().ok()).unwrap_or(0));
        v
    }

    fn spec(&self, n: &Section) -> Spec {
        let ty = n.values.get("type").map(String::as_str).unwrap_or("Terminal");
        match ty {
            "HPaned" | "VPaned" => {
                let kids: Vec<Spec> = self.children_of(&n.name).into_iter().map(|c| self.spec(c)).collect();
                Spec::Split {
                    split: if ty == "HPaned" { Orientation::Vertical } else { Orientation::Horizontal },
                    ratio: n.values.get("ratio").and_then(|r| r.parse().ok()).map(|r: f32| r.clamp(0.05, 0.95)).unwrap_or(0.5),
                    children: kids,
                }
            }
            "Notebook" => {
                // A notebook nested in a split has no equivalent: keep the first tab.
                self.notes.borrow_mut().push(format!("nested notebook `{}` flattened to its first tab", n.name));
                match self.children_of(&n.name).first() {
                    Some(f) => self.spec(f),
                    None => Spec::pane(),
                }
            }
            _ => {
                let g = |k: &str| n.values.get(k).filter(|s| !s.is_empty()).cloned();
                Spec::Pane(PaneSpec {
                    command: g("command"),
                    cwd: g("directory"),
                    profile: g("profile"),
                    title: g("title"),
                    group: g("group"),
                    send: None,
                    focus: None,
                })
            }
        }
    }
}

fn convert_layout(name: &str, l: &Section, c: &mut Ctx) -> LayoutSpec {
    let conv = Conv { nodes: l, notes: Default::default() };
    let windows: Vec<&Section> = l.children.iter().filter(|c| c.values.get("type").map(|t| t == "Window").unwrap_or(false)).collect();
    let root = windows.first().copied();
    for w in windows.iter().skip(1) {
        c.rep.unmapped(&format!("layouts.{name}.{}", w.name), "additional window: only the first window is imported");
    }
    if let Some(w) = root {
        for k in ["position", "size", "maximised", "fullscreen", "title"] {
            if w.values.contains_key(k) {
                c.rep.unmapped(&format!("layouts.{name}.{k}"), "window geometry/state is not part of a layout");
            }
        }
    }
    let top: Vec<&Section> = match root {
        Some(w) => conv.children_of(&w.name),
        None => conv.children_of(""),
    };
    let mut tabs = Vec::new();
    for t in top {
        if t.values.get("type").map(|x| x == "Notebook").unwrap_or(false) {
            let labels: Vec<String> = t.values.get("labels").map(|l| l.split(',').map(|s| s.trim().to_string()).collect()).unwrap_or_default();
            for (i, ch) in conv.children_of(&t.name).into_iter().enumerate() {
                let title = labels.get(i).filter(|s| !s.is_empty()).cloned();
                tabs.push(TabSpec { title, root: Some(conv.spec(ch)) });
            }
        } else {
            tabs.push(TabSpec { title: None, root: Some(conv.spec(t)) });
        }
    }
    for n in conv.notes.borrow().iter() {
        c.rep.approximated(&format!("layouts.{name}"), n.clone());
    }
    LayoutSpec { description: None, tabs }
}

pub fn from_terminator(text: &str) -> Imported {
    let tree = parse_tree(text);
    let mut c = Ctx::new("terminator");

    if let Some(p) = tree.child("profiles") {
        for prof in &p.children {
            let converted = convert_profile(&prof.name, prof, &mut c);
            c.cfg.profiles.insert(prof.name.clone(), converted);
        }
    }
    if let Some(k) = tree.child("keybindings") {
        for (name, val) in &k.values {
            let key = format!("keybindings.{name}");
            let Some(action) = action_for(name) else {
                if !val.is_empty() && !val.eq_ignore_ascii_case("none") {
                    c.rep.unmapped(&key, "no equivalent, skipped");
                }
                continue;
            };
            if val.is_empty() || val.eq_ignore_ascii_case("none") || val == "disabled" {
                c.cfg.keybindings.entry(action.to_string()).or_default();
                c.rep.converted(&key, "unbound");
                continue;
            }
            for part in val.split(',') {
                match translate_chord(part) {
                    Some(ch) => {
                        c.bind(&key, action, &ch);
                    }
                    None => c.rep.unmapped(&key, format!("`{}` is not representable", part.trim())),
                }
            }
        }
    }
    if let Some(ls) = tree.child("layouts") {
        for l in &ls.children {
            let spec = convert_layout(&l.name, l, &mut c);
            if spec.tabs.is_empty() {
                c.rep.unmapped(&format!("layouts.{}", l.name), "no terminal found, layout skipped");
            } else {
                c.rep.converted(&format!("layouts.{}", l.name), format!("{} tab(s)", spec.tabs.len()));
                c.cfg.layouts.insert(l.name.clone(), spec);
            }
        }
    }
    if let Some(g) = tree.child("global_config") {
        convert_global(g, &mut c);
    }
    if let Some(pl) = tree.child("plugins") {
        for p in &pl.children {
            c.rep.unmapped(&format!("plugins.{}", p.name), "plugins are not supported");
        }
    }
    c.finish()
}

fn convert_global(g: &Section, c: &mut Ctx) {
    for (k, v) in &g.values {
        let key = format!("global_config.{k}");
        let on = parse_bool(v);
        match k.as_str() {
            "focus" => {
                // Documented values: click, sloppy, system.
                if v == "click" {
                    c.rep.converted(&key, "click to focus");
                } else {
                    c.rep.unmapped(&key, format!("`{v}`: focus follows mouse is not imported (planned)"));
                }
            }
            "borderless" => {
                if let Some(b) = on {
                    c.cfg.appearance.borderless = b;
                    c.rep.converted(&key, b.to_string());
                }
            }
            "tab_position" => match v.as_str() {
                "hidden" => {
                    c.cfg.appearance.tab_bar = TabBar::Never;
                    c.rep.converted(&key, "hidden");
                }
                "top" => c.rep.converted(&key, "top"),
                other => c.rep.unmapped(&key, format!("`{other}`: the tab bar is always on top")),
            },
            // Documentation: 0..=20, out of range = the theme's value.
            "handle_size" => match v.parse::<i32>() {
                Ok(h) if (1..=20).contains(&h) => {
                    c.cfg.appearance.separator_width = h as f32;
                    c.rep.converted(&key, v.clone());
                }
                _ => c.rep.approximated(&key, "0 or out of range 0-20 means the theme value: default kept"),
            },
            "inactive_color_offset" => match v.parse::<f32>() {
                Ok(o) => {
                    c.profile().unfocused_dim = (1.0 - o).clamp(0.0, 1.0);
                    c.rep.approximated(&key, "converted to an unfocused dimming fraction");
                }
                Err(_) => c.rep.unmapped(&key, "unreadable value"),
            },
            "ask_before_closing" => {
                // Documented values: always, multiple_terminals, never.
                c.cfg.general.confirm_close = v != "never";
                if v == "never" {
                    c.rep.converted(&key, v.clone());
                } else {
                    c.rep.approximated(&key, "always/multiple_terminals both map to confirm_close = true");
                }
            }
            "window_state" => {
                if v == "normal" {
                    c.rep.converted(&key, "normal");
                } else {
                    c.rep.unmapped(&key, "starting maximised/fullscreen/hidden is not configurable");
                }
            }
            "always_on_top" | "sticky" | "hide_on_lose_focus" | "hide_from_taskbar" | "geometry_hinting" | "smart_copy"
            | "scroll_tabbar" | "dbus" | "enabled_plugins" | "broadcast_default" | "putty_paste_style"
            | "putty_paste_style_source_clipboard" | "case_sensitive" | "invert_search" | "disable_mouse_paste"
            | "extra_styling" | "title_at_bottom" | "close_button_on_tab" | "always_split_with_profile"
            | "link_single_click" | "clear_select_on_copy" | "inactive_bg_color_offset" | "cell_width" | "cell_height"
            | "use_custom_url_handler" | "custom_url_handler" => {
                if k == "disable_mouse_paste" {
                    if let Some(b) = on {
                        c.profile().paste_on_middle_click = !b;
                        c.rep.converted(&key, b.to_string());
                    }
                } else {
                    c.rep.unmapped(&key, "no equivalent");
                }
            }
            _ => c.rep.unmapped(&key, "unknown global option"),
        }
    }
}


#[cfg(test)]
mod tests {
    use super::*;
    use crate::import::Status;

    const SAMPLE: &str = r##"
[global_config]
  focus = sloppy
[keybindings]
  split_horiz = <Primary><Shift>o
  split_vert = <Primary><Shift>e, <Super>d
  zoom_in = <Primary>plus
  toggle_scrollbar = <Primary><Shift>s
  close_term = None
  foo_bar = <Primary>q
[profiles]
  [[default]]
    font = Fira Code 13
    scrollback_lines = 5000
    cursor_shape = ibeam
    foreground_color = "#c0c0c0"
    background_color = "#101010"
    palette = "#2e3436:#cc0000:#4e9a06:#c4a000:#3465a4:#75507b:#06989a:#d3d7cf:#555753:#ef2929:#8ae234:#fce94f:#729fcf:#ad7fa8:#34e2e2:#eeeeec"
    background_type = transparent
    background_darkness = 0.8
[layouts]
  [[default]]
    [[[child0]]]
      type = Window
      parent = ""
    [[[child1]]]
      type = Notebook
      parent = child0
    [[[child2]]]
      type = HPaned
      parent = child1
      order = 0
    [[[term1]]]
      type = Terminal
      parent = child2
      order = 0
      command = htop
    [[[term2]]]
      type = Terminal
      parent = child2
      order = 1
      directory = /tmp
    [[[term3]]]
      type = Terminal
      parent = child1
      order = 1
"##;

    #[test]
    fn imports_profiles_keys_layouts() {
        let r = from_terminator(SAMPLE);
        let c = &r.config;
        let p = &c.profiles["default"];
        assert_eq!(p.font_family, "Fira Code");
        assert_eq!(p.font_size, 13.0);
        assert_eq!(p.scrollback_lines, 5000);
        assert_eq!(p.cursor_shape, CursorShape::Beam);
        assert!((p.opacity - 0.8).abs() < 1e-6);
        assert!(c.themes.contains_key("imported-default"));
        assert_eq!(c.keybindings["split-vertical"], vec!["ctrl+shift+e", "super+d"]);
        assert!(c.keybindings["close-pane"].is_empty());
        assert!(r.report.has(Status::Unmapped, "keybindings.foo_bar"));
        assert!(r.warnings.iter().any(|w| w.contains("focus")));
        let l = &c.layouts["default"];
        assert_eq!(l.tabs.len(), 2);
        match l.tabs[0].root.as_ref().unwrap() {
            Spec::Split { split, children, .. } => {
                assert_eq!(*split, Orientation::Vertical);
                assert_eq!(children.len(), 2);
            }
            _ => panic!("expected split"),
        }
        c.validate().unwrap();
    }

    #[test]
    fn gtk_twelve_digit_colours() {
        assert_eq!(color("#ffff00000000"), Some(Rgb(255, 0, 0)));
        assert_eq!(color("#102030"), Some(Rgb(0x10, 0x20, 0x30)));
        assert_eq!(color("nope"), None);
    }
}
