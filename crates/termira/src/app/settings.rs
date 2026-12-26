//! Settings window (logic): pages built from the configuration schema, changes written to the file with its comments kept
//! (`termira_config::edit_file`), then the configuration reloaded so the change shows at once. Drawing: `ui/settings.rs`.

use termira_config::keys::Action;
use termira_config::schema::{self, Category, Key, Kind};

use super::App;
use crate::ui::settings::{Page, Row, RowKind};
use crate::ui::{Cmd, Hit, Overlay, SettingsState};

/// Keys shown on the pages of the sections: no wildcard, no list of tables, no free subtree, no meta level.
fn plain(k: &Key) -> bool {
    !k.path.contains('*') && !k.path.contains("[]") && k.kind != Kind::Any && k.category != Category::Meta
}

/// Keys of one table entry (`profiles.*.font_size`): a single wildcard, a value that can be edited.
fn of_table(k: &Key, prefix: &str) -> bool {
    k.path.starts_with(prefix) && k.path.matches('*').count() == 1 && k.kind != Kind::Any && k.category != Category::Meta
}

/// Sections of a profile page: (heading, keys after `profiles.NAME.`), in display order. A profile key missing here goes
/// to "Other" at the end, so a new key is never hidden.
const PROFILE_SECTIONS: &[(&str, &[&str])] = &[
    ("Colours", &["color_mode", "dark_theme", "light_theme", "opacity", "opacity_cells", "minimum_contrast", "bold_is_bright", "unfocused_dim"]),
    ("Text and cursor", &["font_family", "font_size", "line_height", "cursor_shape", "cursor_blink"]),
    ("Inside the pane", &["padding", "scrollbar", "block_gutter", "block_timestamps", "line_timestamps", "ruler_column", "smooth_scroll", "horizontal_scroll_columns", "title_template", "badge", "badge_style"]),
    ("Background image", &["background_image", "background_layout", "background_opacity", "background_tint"]),
    ("Shell", &["shell", "shell_args", "login_shell", "cwd", "close_on_exit", "persistent"]),
    ("Scrolling", &["scrollback_lines", "scroll_on_output", "scroll_on_keystroke"]),
    ("Selection and clipboard", &["copy_on_select", "copy_rich", "paste_on_middle_click", "word_chars", "osc52_write", "osc52_read"]),
    ("Bell", &["bell"]),
    ("Script plugins", &["scripts"]),
];

/// Sections of the Window page (keys after `window.`).
const WINDOW_SECTIONS: &[(&str, &[&str])] = &[
    ("Tabs and panes", &["tab_bar", "tab_title_template", "pane_titlebars", "separator_width", "separator_color", "ui_font_size"]),
    ("Status bar", &["status_bar.enabled", "status_bar.position", "status_bar.left", "status_bar.right", "status_bar.refresh_ms", "status_bar.foreground", "status_bar.background"]),
    ("Window", &["width", "height", "borderless", "blur"]),
    ("Rendering", &["renderer", "gpu", "text_engine", "shader"]),
];

/// Settings read only when something starts: said in their help, so nobody waits for a change that comes later.
fn when_applied(path: &str) -> Option<&'static str> {
    match path {
        "window.renderer" | "window.gpu" => Some("Applies to windows opened after the change."),
        "window.text_engine" => Some("Applies after termira is restarted."),
        "window.width" | "window.height" => Some("Size of the windows opened after the change."),
        _ if path.starts_with("profiles.") && [".shell", ".shell_args", ".login_shell", ".cwd", ".persistent", ".scrollback_lines"].iter().any(|k| path.ends_with(k)) => {
            Some("Applies to panes opened after the change.")
        }
        _ => None,
    }
}

/// Page title of a configuration section, and its order among the pages (after the profiles and the window).
fn page_of(cat: Category) -> Option<(&'static str, usize)> {
    Some(match cat {
        Category::General => ("General", 0),
        Category::Keys => return None,
        Category::Agents => ("Agents", 2),
        Category::Session => ("Sessions", 3),
        Category::Broadcast => ("Broadcast", 4),
        Category::Hints => ("Links and hints", 5),
        Category::Quake => ("Drop-down window", 6),
        Category::Launcher => ("Launcher and plugins", 7),
        Category::Window | Category::Profile | Category::Colors | Category::Layouts | Category::Meta => return None,
    })
}

/// Section heading of a key on a page built from a category.
fn section_of(path: &str) -> String {
    match path.split('.').next() {
        Some("assistant") => "Built-in assistant".into(),
        Some("agents") => "Agent tracking".into(),
        Some("scripting") => "Script plugins".into(),
        Some("general") | Some("default_profile") => String::new(),
        Some("ssh_hosts_in_launcher") => "Launcher".into(),
        Some(seg) if path.contains('.') => human(seg),
        _ => String::new(),
    }
}

/// `font_size` → `Font size`.
fn human(seg: &str) -> String {
    const UPPER: &[&str] = &["ui", "gpu", "url", "urls", "ssh", "osc", "ime", "id", "tty", "dpi", "mcp", "api"];
    let words: Vec<String> = seg
        .split('_')
        .enumerate()
        .map(|(i, w)| {
            if UPPER.contains(&w) {
                w.to_uppercase()
            } else if i == 0 {
                let mut c = w.chars();
                c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
            } else {
                w.to_string()
            }
        })
        .collect();
    words.join(" ")
}

/// The window opacity of a profile (`profiles.NAME.opacity`).
fn is_opacity_key(path: &str) -> bool {
    path.starts_with("profiles.") && path.ends_with(".opacity")
}

/// Step of the ‹ › arrows of a number from its bounds: about a thousandth of the range for integers, round values for decimals.
pub(crate) fn num_step(int: bool, min: f64, max: f64) -> f64 {
    let range = (max - min).abs();
    if int {
        return 10f64.powi((range.max(1.0).log10().floor() as i32 - 3).max(0));
    }
    match range {
        r if r <= 1.0 => 0.05,
        r if r <= 5.0 => 0.1,
        r if r <= 50.0 => 0.5,
        _ => 1.0,
    }
}

/// Number after `steps` steps, kept in the bounds and rounded to the step (no 0.30000000000000004).
pub(crate) fn num_next(v: f64, steps: i32, int: bool, min: f64, max: f64, step: f64) -> f64 {
    let n = ((v + steps as f64 * step) / step).round() * step;
    let n = n.clamp(min, max);
    if int { n.round() } else { (n * 1000.0).round() / 1000.0 }
}

/// TOML text of a number.
fn num_text(v: f64, int: bool) -> String {
    if int {
        format!("{}", v as i64)
    } else {
        let s = format!("{v:.3}");
        let s = s.trim_end_matches('0');
        if s.ends_with('.') { format!("{s}0") } else { s.to_string() }
    }
}

/// Is this key a theme name (to choose from the list of themes)?
fn is_theme_key(path: &str) -> bool {
    path.ends_with(".theme") || path.ends_with("_theme")
}

/// Formats offered by `Import from …` (`config import` names, label).
const IMPORT_FORMATS: &[(&str, &str)] = &[("wezterm", "WezTerm"), ("alacritty", "Alacritty"), ("ghostty", "Ghostty"), ("kitty", "kitty"), ("terminator", "Terminator")];

/// One line for an error from writing `key`: the key once, even when the message already starts with it.
pub(crate) fn error_text(key: &str, e: &str) -> String {
    let first = e.lines().next().unwrap_or("invalid value").trim();
    if first.trim_start_matches('`').starts_with(key) { first.to_string() } else { format!("{key}: {first}") }
}

impl App {
    fn setting_now(&self, path: &str) -> Option<termira_toml::Value> {
        termira_toml::parse(&self.cfg.to_toml()).ok()?.get_path(path).cloned()
    }

    fn setting_in_file(&self, path: &str) -> bool {
        termira_config::edit_file::is_set(&self.cfg_path, path)
    }

    /// Themes offered for `path`: only the dark ones for a `dark_theme`, only the light ones for a `light_theme` (by the
    /// brightness of their background), every theme otherwise. The current value stays in the list even if it does not fit.
    fn theme_names(&self, path: &str, current: &str) -> Vec<String> {
        let want_dark = if path.ends_with("dark_theme") {
            Some(true)
        } else if path.ends_with("light_theme") {
            Some(false)
        } else {
            None
        };
        let mut custom: Vec<String> = self.cfg.themes.keys().cloned().collect();
        custom.sort();
        termira_config::theme::BUILTIN
            .iter()
            .map(|s| s.to_string())
            .chain(custom)
            .filter(|n| {
                let Some(dark) = want_dark else { return true };
                let theme = self.cfg.themes.get(n).cloned().or_else(|| termira_config::theme::builtin(n));
                n == current || theme.is_none_or(|t| (t.background.luminance() < 0.4) == dark)
            })
            .collect()
    }

    /// Monospace font families installed, read once.
    fn mono_fonts(&mut self) -> Vec<String> {
        if self.mono_fonts.is_none() {
            let mut names: Vec<String> = termira_font::discover::scan_dirs(&termira_font::discover::font_dirs()).into_iter().filter(|f| f.monospaced).map(|f| f.names.family).collect();
            names.sort();
            names.dedup();
            names.insert(0, "monospace".into());
            self.mono_fonts = Some(names);
        }
        self.mono_fonts.clone().unwrap_or_default()
    }

    /// Row of the setting `path` (described by `k`).
    fn setting_row(&self, k: &Key, path: String, label: String, section: String) -> Row {
        // Two settings are called "opacity": say which is which, so nobody looks for the window transparency in the wrong one.
        let label = if path.ends_with(".background_opacity") {
            "Background image weight".to_string()
        } else if is_opacity_key(&path) {
            "Window opacity".to_string()
        } else if path.ends_with(".opacity_cells") {
            "Coloured cells transparent too".to_string()
        } else {
            label
        };
        let now = self.setting_now(&path).or_else(|| k.default.to_value());
        let value = match &now {
            Some(termira_toml::Value::String(s)) => s.clone(),
            Some(v) => termira_toml::inline_value(v),
            None => String::new(),
        };
        let kind = match &k.kind {
            Kind::Bool => RowKind::Bool(matches!(now, Some(termira_toml::Value::Boolean(true)))),
            Kind::Enum(v) => RowKind::Choice(v.iter().map(|s| s.to_string()).collect()),
            Kind::Str if is_theme_key(&path) => RowKind::Choice(self.theme_names(&path, &value)),
            Kind::Str if path == "default_profile" => {
                let mut v: Vec<String> = self.cfg.profiles.keys().cloned().collect();
                v.sort();
                RowKind::Choice(v)
            }
            Kind::Str if path.ends_with(".font_family") => RowKind::Choice(self.mono_fonts.clone().unwrap_or_else(|| vec![value.clone()])),
            Kind::Int | Kind::Float => {
                let int = k.kind == Kind::Int;
                let (min, max) = (k.min.unwrap_or(0.0), k.max.unwrap_or(1_000_000.0));
                RowKind::Num { int, min, max, step: num_step(int, min, max) }
            }
            _ => RowKind::Text,
        };
        let mut help = k.description.to_string();
        if (is_opacity_key(&path) || path.ends_with(".opacity_cells") || path == "window.blur")
            && let Err(why) = self.can_be_translucent()
        {
            help = format!("Not available here: {why}. {help}");
        }
        if let Some(when) = when_applied(&path) {
            help = format!("{help} {when}");
        }
        Row { modified: self.setting_in_file(&path), key: path, label, section, value, default: k.default.display(), help, kind }
    }

    fn button(label: &str, help: &str, cmd: Cmd) -> Row {
        Row { key: String::new(), label: label.into(), section: String::new(), value: String::new(), default: String::new(), modified: false, help: help.into(), kind: RowKind::Button(cmd) }
    }

    /// Rows of `keys` (paths under `prefix`, e.g. `window.` or `profiles.work.`) grouped in `sections`; leftovers under "Other".
    fn sectioned_rows(&self, prefix: &str, pattern: &str, sections: &[(&str, &[&str])]) -> Vec<Row> {
        let keys: Vec<&Key> = schema::KEYS.iter().filter(|k| of_table(k, pattern) || (k.path.starts_with(pattern) && plain(k))).collect();
        // Path under the page (`font_size`, `status_bar.enabled`): a nested table keeps its name, so two keys with the same
        // last word never take each other's place.
        let last = |k: &Key| k.path.strip_prefix(pattern).unwrap_or(k.path).to_string();
        let mut rows = Vec::new();
        let mut placed: Vec<String> = Vec::new();
        for (title, names) in sections {
            for n in *names {
                if let Some(k) = keys.iter().find(|k| last(k) == *n) {
                    rows.push(self.setting_row(k, format!("{prefix}{n}"), human(&n.replace('.', "_")), (*title).to_string()));
                    placed.push(n.to_string());
                }
            }
        }
        for k in keys {
            let n = last(k);
            if !placed.contains(&n) {
                rows.push(self.setting_row(k, format!("{prefix}{n}"), human(&n.replace('.', "_")), "Other".into()));
            }
        }
        rows
    }

    /// Every page of the window: the profiles first (what is seen in a pane), then the window, then the rest.
    pub(crate) fn settings_pages(&mut self) -> Vec<Page> {
        self.mono_fonts();
        let mut pages = Vec::new();
        // One page per profile, the default one first.
        let mut names: Vec<String> = self.cfg.profiles.keys().cloned().collect();
        names.sort_by_key(|n| (*n != self.cfg.default_profile, n.clone()));
        for name in names {
            let mut rows = self.sectioned_rows(&format!("profiles.{name}."), "profiles.*.", PROFILE_SECTIONS);
            let file = termira_config::edit_file::profile_file(&self.cfg_path, &name);
            for r in rows.iter_mut() {
                r.help = match &file {
                    Some(f) => format!("{} (saved in {})", r.help, f.display()),
                    None => r.help.clone(),
                };
            }
            if name != self.cfg.default_profile {
                rows.push(Self::button(&format!("Delete profile {name}"), "Removes the profile from the configuration file (asks first).", Cmd::DeleteProfile(name.clone())));
            }
            pages.push(Page { title: format!("Profile: {name}"), rows });
        }
        pages.push(Page { title: "Window".into(), rows: self.sectioned_rows("window.", "window.", WINDOW_SECTIONS) });
        let mut rest: Vec<(usize, Page)> = Vec::new();
        for (cat, keys) in schema::by_category() {
            let Some((title, order)) = page_of(cat) else { continue };
            let rows: Vec<Row> = keys
                .into_iter()
                .filter(|k| plain(k))
                .map(|k| {
                    let last = k.path.rsplit('.').next().unwrap_or(k.path);
                    self.setting_row(k, k.path.to_string(), human(last), section_of(k.path))
                })
                .collect();
            if !rows.is_empty() {
                rest.push((order, Page { title: title.to_string(), rows }));
            }
        }
        rest.sort_by_key(|(o, _)| *o);
        let mut rest = rest.into_iter().map(|(_, p)| p);
        // General, then the shortcuts (with the leader key), then the other sections.
        pages.extend(rest.next());
        // Shortcuts: every action with its keys.
        let mut rows: Vec<Row> = Action::ALL
            .iter()
            .map(|a| {
                let chords = self.keymap.chords_for(*a).join(", ");
                let path = format!("keybindings.{}", a.name());
                Row {
                    modified: self.setting_in_file(&path),
                    key: path,
                    label: a.name().to_string(),
                    section: "Actions".into(),
                    value: if chords.is_empty() { "(none)".into() } else { chords },
                    default: String::new(),
                    help: a.doc().to_string(),
                    kind: RowKind::Button(Cmd::EditShortcut(*a)),
                }
            })
            .collect();
        let leader: Vec<Row> = schema::KEYS
            .iter()
            .filter(|k| k.category == Category::Keys && plain(k))
            .map(|k| self.setting_row(k, k.path.to_string(), human(k.path.rsplit('.').next().unwrap_or(k.path)), "Leader key".into()))
            .collect();
        rows.splice(0..0, leader);
        pages.push(Page { title: "Shortcuts".into(), rows });
        pages.extend(rest);
        // Custom themes.
        let mut themes: Vec<String> = self.cfg.themes.keys().cloned().collect();
        themes.sort();
        for name in themes {
            let rows = schema::KEYS
                .iter()
                .filter(|k| of_table(k, "themes.*."))
                .map(|k| {
                    let path = k.path.replacen('*', &name, 1);
                    let last = k.path.rsplit('.').next().unwrap_or(k.path);
                    self.setting_row(k, path, human(last), String::new())
                })
                .collect();
            pages.push(Page { title: format!("Theme: {name}"), rows });
        }
        // Profiles, themes and the file itself.
        let mut rows = vec![
            Self::button("New profile…", "Creates a profile that inherits the default one; it gets a page of its own.", Cmd::NewProfile),
            Self::button("New theme…", "Copies the active theme under a new name; its colours get a page of their own.", Cmd::NewTheme),
            Self::button("Open the configuration file", "Opens config.toml in the default editor; changes are reloaded automatically.", Cmd::Action(Action::OpenConfig)),
        ];
        // Another terminal's configuration, where it is usually found (same search as `termira config import`).
        for (fmt, name) in IMPORT_FORMATS {
            if let Some(src) = crate::config_cmd::default_source(fmt) {
                let mut r = Self::button(
                    &format!("Import from {name}"),
                    &format!(
                        "Imports {} into config.toml (comments kept, previous file saved as config.toml.bak-import-{fmt}); what has no equivalent is listed in imported-{fmt}.toml.",
                        src.display()
                    ),
                    Cmd::ImportConfig(fmt.to_string()),
                );
                r.value = src.file_name().map(|f| f.to_string_lossy().into_owned()).unwrap_or_default();
                rows.push(r);
            }
        }
        pages.push(Page { title: "Create and import".into(), rows });
        pages
    }

    /// `Import from …`: converts the other terminal's file and writes the result into config.toml (comments kept, backup
    /// `config.toml.bak-import-FORMAT` first), then reloads. The full report goes to `imported-FORMAT.toml` next to it.
    pub(crate) fn settings_import(&mut self, fmt: &str) {
        let name = IMPORT_FORMATS.iter().find(|(f, _)| *f == fmt).map_or(fmt, |(_, n)| *n);
        let Some(src) = crate::config_cmd::default_source(fmt) else {
            return self.settings_show(format!("no {name} configuration found"));
        };
        let text = match std::fs::read_to_string(&src) {
            Ok(t) => t,
            Err(e) => return self.settings_show(format!("cannot read {}: {e}", src.display())),
        };
        let r = match crate::config_cmd::convert(fmt, &src, &text) {
            Ok(r) => r,
            Err(e) => return self.settings_show(format!("{name}: {}", e.lines().next().unwrap_or("conversion failed"))),
        };
        use termira_config::import::Status;
        let (ok, approx, none) = (r.report.count(Status::Converted), r.report.count(Status::Approximated), r.report.count(Status::Unmapped));
        let mut out = format!(
            "# Converted from {} ({name}) by termira {}.\n# Report of the import; the values below were written into config.toml (previous file kept as\n# config.toml.bak-import-{fmt}). termira does not read this file.\n#\n",
            src.display(),
            env!("CARGO_PKG_VERSION")
        );
        for l in r.report.render().lines() {
            out.push_str(&format!("# {l}\n").replace("# \n", "#\n"));
        }
        out.push('\n');
        out.push_str(&r.config.to_toml());
        let dest = self.cfg_path.parent().map(|d| d.join(format!("imported-{fmt}.toml"))).unwrap_or_else(|| format!("imported-{fmt}.toml").into());
        if let Err(e) = std::fs::write(&dest, out) {
            return self.settings_show(format!("cannot write {}: {e}", dest.display()));
        }
        let applied = crate::config_cmd::apply_import(&self.cfg_path, fmt, &r.config);
        let report = dest.file_name().map(|f| f.to_string_lossy().into_owned()).unwrap_or_default();
        match applied {
            Ok((keys, _)) if keys.is_empty() => self.settings_show(format!("{name}: nothing differs from the defaults, config.toml unchanged (report: {report})")),
            Ok((keys, skipped)) => {
                self.reload_config(false);
                let extra = if skipped.is_empty() { String::new() } else { format!(", {} list entries not written", skipped.len()) };
                self.settings_show(format!(
                    "{name} imported: {} settings written to config.toml ({ok} converted, {approx} approximated, {none} not translated{extra}); backup config.toml.bak-import-{fmt}, report {report}",
                    keys.len()
                ));
            }
            Err(e) => self.settings_show(format!("{name}: not imported, config.toml unchanged: {} (report: {report})", e.lines().next().unwrap_or("error"))),
        }
    }

    /// Opens (or reopens, after a change) the settings window, on the page and row where it was.
    pub(crate) fn settings_show(&mut self, status: String) {
        let pages = self.settings_pages();
        let mut st = self.settings_saved.take().unwrap_or_else(|| Box::new(SettingsState::new(Vec::new())));
        // Pages can be added or removed (new profile, theme, import): stay on the same page by its title, and on the same
        // setting by its key, rather than on the same numbers.
        let title = st.pages.get(st.page).map(|p| p.title.clone());
        let key = st.selected().map(|r| r.key.clone()).unwrap_or_default();
        st.pages = pages;
        st.status = status;
        if let Some(goto) = self.settings_goto.take()
            && let Some(i) = st.pages.iter().position(|p| p.title == goto)
        {
            let status = std::mem::take(&mut st.status);
            st.set_page(i);
            st.status = status;
        } else if let Some(i) = title.and_then(|t| st.pages.iter().position(|p| p.title == t)) {
            st.page = i;
            if !st.select_key(&key) {
                st.follow();
            }
        } else {
            st.page = st.page.min(st.pages.len().saturating_sub(1));
            st.follow();
        }
        self.overlay = Overlay::Settings(st);
        self.request_redraw();
    }

    /// Writes `key = value` (TOML text; empty = back to the default), reloads, and comes back to the window.
    pub(crate) fn settings_write(&mut self, key: &str, value: &str) {
        // The delay of the leader key belongs to the `[leader]` table, which needs its key: say so instead of the
        // validator's "missing required key".
        if key == "leader.timeout_ms" && self.cfg.leader.is_none() && !value.is_empty() {
            return self.settings_show("leader.timeout_ms: choose the leader key first (Leader key › Key, e.g. ctrl+a), then its delay".into());
        }
        // A value set back to its default leaves the file, rather than being written out (`= false`).
        let value = if self.is_schema_default(key, value) { "" } else { value };
        let r = if value.is_empty() {
            termira_config::edit_file::reset_setting(&self.cfg_path, key).map(|_| format!("{key}: default restored"))
        } else {
            termira_config::edit_file::set_setting(&self.cfg_path, key, value).map(|_| format!("{key} = {value}"))
        };
        let status = match r {
            Ok(s) => {
                self.reload_config(false);
                s
            }
            Err(e) => error_text(key, &e),
        };
        self.settings_show(status);
    }

    /// Is `value` (TOML text) the schema default of `key`, in a place where removing the key gives that default back? Not in
    /// a profile other than the default one: there a missing key means "inherit", which can be something else.
    fn is_schema_default(&self, key: &str, value: &str) -> bool {
        let inherits = key.starts_with("profiles.") && !key.starts_with(&format!("profiles.{}.", self.cfg.default_profile));
        let in_default_with_parent = key.starts_with(&format!("profiles.{}.", self.cfg.default_profile))
            && self.setting_in_file(&format!("profiles.{}.extends", self.cfg.default_profile));
        if value.is_empty() || inherits || in_default_with_parent || key.starts_with("themes.") {
            return false;
        }
        let Some(def) = schema::find(key).and_then(|k| k.default.to_value()) else { return false };
        termira_toml::parse(&format!("v = {value}")).ok().and_then(|t| t.get_path("v").cloned()).is_some_and(|v| v == def)
    }

    /// ← / → or the ‹ › arrows: previous or next value of a choice, a step on a number, a toggle on a check box.
    fn settings_change(&mut self, st: Box<SettingsState>, dir: i32) {
        let Some(row) = st.selected().cloned() else { return self.settings_keep(st) };
        let value = match &row.kind {
            RowKind::Bool(on) => (!on).to_string(),
            RowKind::Choice(list) if !list.is_empty() => {
                let i = list.iter().position(|v| *v == row.value);
                let n = list.len() as i32;
                let j = match i {
                    Some(i) => (i as i32 + dir).rem_euclid(n),
                    None => if dir > 0 { 0 } else { n - 1 },
                } as usize;
                format!("{:?}", list[j])
            }
            RowKind::Num { int, min, max, step } => {
                let v = row.value.parse::<f64>().unwrap_or_else(|_| row.default.parse().unwrap_or(*min));
                num_text(num_next(v, dir, *int, *min, *max, *step), *int)
            }
            _ => return self.settings_keep(st),
        };
        self.settings_saved = Some(st);
        self.settings_write(&row.key, &value);
    }

    /// Enter, or a click on the value: toggles, opens the list of choices, the prompt, or runs the button.
    fn settings_activate(&mut self, st: Box<SettingsState>) {
        let Some(row) = st.selected().cloned() else { return self.settings_keep(st) };
        match row.kind {
            RowKind::Bool(_) => self.settings_change(st, 1),
            RowKind::Choice(list) => {
                let mut items: Vec<crate::ui::Item> = list
                    .iter()
                    .map(|v| crate::ui::Item::new(v.clone(), if *v == row.value { "current" } else { "" }, Cmd::PrefSet(row.key.clone(), format!("{v:?}"))))
                    .collect();
                items.push(crate::ui::Item::new("(default)", row.default.clone(), Cmd::PrefSet(row.key.clone(), String::new())));
                let filtered: Vec<usize> = (0..items.len()).collect();
                let sel = list.iter().position(|v| *v == row.value).unwrap_or(0);
                self.settings_saved = Some(st);
                self.overlay = Overlay::Palette { title: format!("{} (type to filter, Esc back)", row.key), query: String::new(), items, filtered, sel };
                self.request_redraw();
            }
            RowKind::Num { .. } | RowKind::Text => {
                self.settings_saved = Some(st);
                self.pref_edit(row.key);
            }
            RowKind::Button(cmd) => {
                self.settings_saved = Some(st);
                self.run_cmd(cmd);
            }
        }
    }

    /// Pointer at `x` while a slider is dragged: the row shows the value and the window previews it (nothing written yet).
    pub(crate) fn slider_move(&mut self, x: f32) {
        let Overlay::Settings(st) = &mut self.overlay else { return };
        let Some(track) = st.slider else { return };
        let Some((pi, ri)) = st.visible().get(st.sel).copied() else { return };
        let row = &mut st.pages[pi].rows[ri];
        let Some((min, max)) = crate::ui::settings::slider_of(&row.kind) else { return };
        let v = crate::ui::settings::slider_value(track, x, min, max);
        let text = num_text(v, false);
        if row.value == text {
            return;
        }
        row.value = text.clone();
        let key = row.key.clone();
        if is_opacity_key(&key) {
            self.cli.opacity = None;
        }
        if let Some(base) = self.pref_backup.as_ref()
            && let Ok(c) = termira_config::edit_file::preview(base, &key, &text)
        {
            self.cfg = c;
            self.refresh_theme();
            self.apply_translucency();
        }
        self.request_redraw();
    }

    /// Slider released: the value is written once.
    pub(crate) fn slider_end(&mut self) {
        self.pref_backup = None;
        let Overlay::Settings(mut st) = std::mem::replace(&mut self.overlay, Overlay::None) else { return };
        st.slider = None;
        let Some(row) = st.selected().cloned() else { return self.settings_keep(st) };
        self.settings_saved = Some(st);
        self.settings_write(&row.key, &row.value);
    }

    fn settings_reset(&mut self, st: Box<SettingsState>) {
        let Some(row) = st.selected().cloned().filter(|r| r.modified && !r.key.is_empty()) else { return self.settings_keep(st) };
        self.settings_saved = Some(st);
        self.settings_write(&row.key, "");
    }

    fn settings_keep(&mut self, st: Box<SettingsState>) {
        self.overlay = Overlay::Settings(st);
        self.request_redraw();
    }

    /// Keyboard in the window.
    pub(crate) fn settings_key(&mut self, mut st: Box<SettingsState>, key: Option<winit::keyboard::NamedKey>, text: Option<String>) {
        use winit::keyboard::NamedKey as K;
        let shift = self.mods.shift_key();
        match key {
            Some(K::Escape) if !st.query.is_empty() => {
                st.query.clear();
                st.sel = 0;
                st.scroll = 0;
            }
            Some(K::Escape) => {
                self.overlay = Overlay::None;
                self.request_redraw();
                return;
            }
            Some(K::ArrowUp) => st.move_sel(-1),
            Some(K::ArrowDown) => st.move_sel(1),
            Some(K::PageUp) if !st.query.is_empty() => st.move_sel(-(st.capacity.get() as i32)),
            Some(K::PageDown) if !st.query.is_empty() => st.move_sel(st.capacity.get() as i32),
            Some(K::PageUp) => {
                let p = st.page.saturating_sub(1);
                st.set_page(p);
            }
            Some(K::PageDown) => {
                let p = (st.page + 1).min(st.pages.len().saturating_sub(1));
                st.set_page(p);
            }
            Some(K::Tab) => {
                let n = st.pages.len().max(1);
                let p = if shift { (st.page + n - 1) % n } else { (st.page + 1) % n };
                st.set_page(p);
            }
            Some(K::Home) => st.move_sel(-(i32::MAX / 2)),
            Some(K::End) => st.move_sel(i32::MAX / 2),
            Some(K::ArrowLeft) => return self.settings_change(st, -1),
            Some(K::ArrowRight) => return self.settings_change(st, 1),
            Some(K::Enter) => return self.settings_activate(st),
            Some(K::Delete) => return self.settings_reset(st),
            Some(K::Backspace) => {
                st.query.pop();
                st.sel = 0;
                st.scroll = 0;
            }
            _ => {
                if let Some(t) = text.filter(|t| !t.chars().any(char::is_control)) {
                    st.query.push_str(&t);
                    st.sel = 0;
                    st.scroll = 0;
                }
            }
        }
        self.settings_keep(st);
    }

    /// Click in the window (`hit` under the pointer, or none: outside, which closes it).
    pub(crate) fn settings_click(&mut self, mut st: Box<SettingsState>, hit: Option<Hit>) {
        match hit {
            // The search field and the empty parts of the window: nothing to do, the window stays (typing searches).
            Some(Hit::SettingsSearch | Hit::SettingsPanel) => self.settings_keep(st),
            Some(Hit::SettingsClose) | None => {
                self.overlay = Overlay::None;
                self.request_redraw();
            }
            Some(Hit::SettingsPage(i)) => {
                st.set_page(i);
                self.settings_keep(st);
            }
            Some(Hit::SettingsRow(i)) => {
                st.sel = i;
                self.settings_keep(st);
            }
            Some(Hit::SettingsValue(i)) => {
                st.sel = i;
                self.settings_activate(st);
            }
            Some(Hit::SettingsPrev(i)) => {
                st.sel = i;
                self.settings_change(st, -1);
            }
            Some(Hit::SettingsNext(i)) => {
                st.sel = i;
                self.settings_change(st, 1);
            }
            Some(Hit::SettingsReset(i)) => {
                st.sel = i;
                self.settings_reset(st);
            }
            Some(Hit::SettingsSlider(i, track)) => {
                st.sel = i;
                st.slider = Some(track);
                self.pref_backup = Some(self.cfg.clone());
                self.mouse.drag = crate::app::DragKind::Slider;
                self.overlay = Overlay::Settings(st);
                self.slider_move(self.mouse.pos.0);
            }
            Some(_) => self.settings_keep(st),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_follow_the_range() {
        assert_eq!(num_step(true, 0.0, 100.0), 1.0);
        assert_eq!(num_step(true, 100.0, 16384.0), 10.0);
        assert_eq!(num_step(true, 0.0, 10_000_000.0), 10_000.0);
        assert_eq!(num_step(false, 0.0, 1.0), 0.05);
        assert_eq!(num_step(false, 4.0, 72.0), 1.0);
        assert_eq!(num_step(false, 0.5, 3.0), 0.1);
    }

    #[test]
    fn opacity_rows_are_sliders() {
        use crate::render::Px;
        use crate::ui::settings::{slider_of, slider_text, slider_value};
        let k = RowKind::Num { int: false, min: 0.0, max: 1.0, step: 0.05 };
        assert_eq!(slider_of(&k), Some((0.0, 1.0)));
        assert_eq!(slider_of(&RowKind::Num { int: true, min: 0.0, max: 1.0, step: 1.0 }), None);
        assert_eq!(slider_of(&RowKind::Num { int: false, min: 4.0, max: 72.0, step: 1.0 }), None);
        let track = Px::new(100, 0, 200, 20);
        assert_eq!(slider_value(track, 50.0, 0.0, 1.0), 0.0);
        assert_eq!(slider_value(track, 200.0, 0.0, 1.0), 0.5);
        assert_eq!(slider_value(track, 999.0, 0.0, 1.0), 1.0);
        assert_eq!(slider_value(track, 233.0, 0.0, 1.0), 0.67);
        assert_eq!(slider_text(0.67, 0.0, 1.0), "67 %");
        assert!(is_opacity_key("profiles.default.opacity"));
        assert!(!is_opacity_key("profiles.default.background_opacity"));
        assert!(!is_opacity_key("profiles.default.opacity_cells"));
    }

    #[test]
    fn numbers_stay_in_bounds_and_round() {
        assert_eq!(num_next(0.95, 1, false, 0.0, 1.0, 0.05), 1.0);
        assert_eq!(num_next(1.0, 1, false, 0.0, 1.0, 0.05), 1.0, "upper bound");
        assert_eq!(num_next(0.1, 2, false, 0.0, 1.0, 0.1), 0.3);
        assert_eq!(num_next(10_000.0, 1, true, 0.0, 10_000_000.0, 10_000.0), 20_000.0);
        assert_eq!(num_next(5.0, -9, true, 0.0, 100.0, 1.0), 0.0, "lower bound");
        assert_eq!(num_text(11.0, false), "11.0");
        assert_eq!(num_text(0.35, false), "0.35");
        assert_eq!(num_text(42.0, true), "42");
    }

    #[test]
    fn an_error_names_the_key_once() {
        assert_eq!(error_text("themes.t.background", "themes.t.background: `x` is not a colour"), "themes.t.background: `x` is not a colour");
        assert_eq!(error_text("a.b", "`a.b` is unknown\nmore"), "`a.b` is unknown");
        assert_eq!(error_text("a.b", "out of range"), "a.b: out of range");
        assert_eq!(super::super::preferences::field_to_toml("hints.open_modifier", "alt"), "\"alt\"");
        assert_eq!(super::super::preferences::field_to_toml("profiles.default.font_size", "12"), "12");
        assert_eq!(super::super::preferences::field_to_toml("profiles.default.background_image", "C:\\a \"b\""), "\"C:\\\\a \\\"b\\\"\"");
    }

    #[test]
    fn labels_are_readable() {
        assert_eq!(human("font_size"), "Font size");
        assert_eq!(human("agents"), "Agents");
        assert_eq!(human("ui_font_size"), "UI font size");
        assert_eq!(human("scan_interval_ms"), "Scan interval ms");
        // A nested table keeps its name in the label (search results mix pages).
        assert_eq!(human(&"status_bar.left".replace('.', "_")), "Status bar left");
        assert!(is_theme_key("profiles.dev.dark_theme") && is_theme_key("profiles.dev.theme") && !is_theme_key("profiles.dev.padding"));
    }

    #[test]
    fn every_window_key_has_a_section() {
        let names: Vec<&str> = WINDOW_SECTIONS.iter().flat_map(|(_, n)| n.iter().copied()).collect();
        for k in schema::KEYS.iter().filter(|k| k.path.starts_with("window.") && plain(k)) {
            let rel = k.path.strip_prefix("window.").unwrap();
            assert!(names.contains(&rel), "{} is not placed on the Window page", k.path);
        }
        assert!(names.contains(&"status_bar.enabled") && names.contains(&"tab_title_template"));
    }
}
