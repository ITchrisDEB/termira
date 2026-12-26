//! Window chrome: tab bar, pane title bars, overlays (menu, palette, prompt, confirm, hints).

use std::time::Instant;

use termira_config::keys::Action;
use termira_config::theme::Rgb;
use termira_config::Theme;
use termira_term::hints::Hint;

use crate::render::{Frame, Painter, Px};

mod agents;
mod replay;
mod global_search;
pub mod settings;
pub use agents::{draw_sidebar, AgentRow};
pub use replay::ReplayState;
pub use global_search::{GlobalHit, GlobalSearchState};
pub use settings::SettingsState;

/// Colours derived from the active theme for the chrome.
#[derive(Clone, Copy)]
pub struct Chrome {
    pub bg: Rgb,
    pub fg: Rgb,
    pub bar: Rgb,
    pub bar_active: Rgb,
    pub muted: Rgb,
    pub accent: Rgb,
    pub border: Rgb,
    pub warn: Rgb,
}

impl Chrome {
    pub fn from_theme(t: &Theme) -> Chrome {
        let dark = t.background.luminance() < 0.4;
        let toward = if dark { Rgb(255, 255, 255) } else { Rgb(0, 0, 0) };
        Chrome {
            bg: t.background,
            fg: t.foreground,
            bar: t.background.mix(toward, 0.07),
            bar_active: t.background.mix(toward, 0.16),
            muted: t.foreground.mix(t.background, 0.45),
            accent: t.indexed(4).mix(t.foreground, 0.15),
            border: t.background.mix(toward, 0.22),
            warn: t.indexed(1),
        }
    }
}

/// Text on an accent background.
pub const WHITE: Rgb = Rgb(255, 255, 255);

pub fn group_color(name: &str) -> Rgb {
    let mut h: u32 = 2166136261;
    for b in name.bytes() {
        h = (h ^ b as u32).wrapping_mul(16777619);
    }
    // golden-angle hue, fixed saturation/lightness
    let hue = (h % 360) as f32;
    hsl(hue, 0.55, 0.55)
}

fn hsl(h: f32, s: f32, l: f32) -> Rgb {
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let x = c * (1.0 - ((h / 60.0) % 2.0 - 1.0).abs());
    let m = l - c / 2.0;
    let (r, g, b) = match (h / 60.0) as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    Rgb(((r + m) * 255.0) as u8, ((g + m) * 255.0) as u8, ((b + m) * 255.0) as u8)
}

/// Case-insensitive subsequence match; lower score is better.
pub fn fuzzy(query: &str, text: &str) -> Option<i32> {
    if query.is_empty() {
        return Some(0);
    }
    let t: Vec<char> = text.to_lowercase().chars().collect();
    let mut score = 0;
    let mut pos = 0;
    let mut last: Option<usize> = None;
    for qc in query.to_lowercase().chars() {
        let found = t[pos..].iter().position(|c| *c == qc)? + pos;
        score += match last {
            Some(l) if found == l + 1 => 0,
            Some(l) => (found - l) as i32,
            None => found as i32,
        };
        last = Some(found);
        pos = found + 1;
    }
    Some(score)
}

#[derive(Debug, Clone, PartialEq)]
pub enum Cmd {
    Action(Action),
    Layout(String),
    NewTabProfile(String),
    Theme(String),
    /// Attach a persistent session in a new tab.
    Attach(String),
    /// Run a command in a new tab (launcher entries, SSH hosts).
    Run { command: String, cwd: Option<String>, profile: Option<String>, persistent: bool },
    /// Open a remote mux domain (`[[domains]]`) in a new tab.
    Domain(String),
    /// Remove a guest (or invite) of a shared session (identifier of the daemon).
    ShareRevoke(u64),
    /// Paste text (clipboard history).
    Paste(String),
    /// Copy text to the clipboard (captured outputs).
    CopyText(String),
    GotoTab(usize),
    /// Go to a command block of a pane (block filter).
    GotoBlock(u64, termira_blocks::BlockId),
    /// Preferences: create a profile.
    NewProfile,
    /// Preferences: create a theme (copy of the active theme).
    NewTheme,
    /// Preferences: delete a profile.
    DeleteProfile(String),
    /// Settings: convert another terminal's configuration (format name) into a file next to config.toml.
    ImportConfig(String),
    /// Answer to a first-run wizard question (step, value).
    Wizard(u8, String),
    /// Edit the shortcuts of an action.
    EditShortcut(termira_config::keys::Action),
    /// Launch a plugin: its command, and where it runs (background, split, tab or floating pane).
    Plugin(String, termira_config::PluginTerminal),
    /// Open a saved connection (title, what to launch).
    Connect(String, termira_conn::model::Launch),
    /// Put the focused pane in a group (`None`: out of any group).
    SetGroup(Option<String>),
    /// Move a pane into a new window (its program and scrollback kept).
    DetachPane(u64),
    /// Settings: write `key = value` (value in TOML) and come back to the settings.
    PrefSet(String, String),
    /// Group list entry created from what is typed: a new group with that name (empty: ask for the name).
    NewGroup(String),
    /// Agent menu: start an agent command (`installed`: found in the search path).
    LaunchAgent { command: String, installed: bool },
    /// Agent menu: where the next launched agent opens.
    SetAgentPlace(termira_agent::launch::Place),
    /// Agent menu: copy a summary of the focused pane's agent and its last lines.
    CopyAgentContext,
    /// Agent menu: focus the next agent that waits for the user.
    NextWaitingAgent,
    /// Agent menu: flip a boolean `[agents]` setting in the configuration file.
    ToggleAgentSetting(&'static str),
    /// Agent menu: open the settings window on the "Agents" page.
    AgentSettings,
}

#[derive(Debug, Clone)]
pub struct Item {
    pub label: String,
    pub hint: String,
    pub cmd: Option<Cmd>,
    /// Entries of the submenu opened by this one (context menu); empty for a plain entry.
    pub sub: Vec<Item>,
    /// `Some(on)`: the entry shows a check mark when `on`.
    pub checked: Option<bool>,
}

impl Item {
    pub fn new(label: impl Into<String>, hint: impl Into<String>, cmd: Cmd) -> Item {
        Item { label: label.into(), hint: hint.into(), cmd: Some(cmd), sub: Vec::new(), checked: None }
    }
    pub fn separator() -> Item {
        Item::heading("")
    }
    /// A line that cannot be chosen (section title in lists, separator when the label is empty).
    pub fn heading(label: impl Into<String>) -> Item {
        Item { label: label.into(), hint: String::new(), cmd: None, sub: Vec::new(), checked: None }
    }
    /// An entry that opens a submenu.
    pub fn submenu(label: impl Into<String>, sub: Vec<Item>) -> Item {
        Item { label: label.into(), hint: String::new(), cmd: None, sub, checked: None }
    }
    pub fn checked(mut self, on: bool) -> Item {
        self.checked = Some(on);
        self
    }
    /// Can the selection stop on this entry?
    pub fn selectable(&self) -> bool {
        self.cmd.is_some() || !self.sub.is_empty()
    }
}

/// Entries of a list that match `query`, best first. A `NewGroup` entry is a free entry: it takes the typed text as its name
/// and comes last, shown only when the text is not already the name of a group of the list.
pub fn palette_filter(query: &str, items: &mut [Item]) -> Vec<usize> {
    let is_free = |it: &Item| matches!(it.cmd, Some(Cmd::NewGroup(_)));
    let mut scored: Vec<(i32, usize)> = items.iter().enumerate().filter(|(_, it)| !is_free(it)).filter_map(|(i, it)| fuzzy(query, &it.label).map(|s| (s, i))).collect();
    scored.sort();
    let mut out: Vec<usize> = scored.into_iter().map(|(_, i)| i).collect();
    if let Some(i) = items.iter().position(is_free) {
        let q = query.trim();
        let exists = items.iter().any(|it| matches!(&it.cmd, Some(Cmd::SetGroup(Some(g))) if g == q));
        if q.is_empty() {
            items[i].label = NEW_GROUP_LABEL.into();
            items[i].cmd = Some(Cmd::NewGroup(String::new()));
            out.push(i);
        } else if !exists {
            items[i].label = format!("+ New group \u{201c}{q}\u{201d}");
            items[i].cmd = Some(Cmd::NewGroup(q.to_string()));
            out.push(i);
        }
    }
    out
}

/// Label of the free entry of the group list before anything is typed.
pub const NEW_GROUP_LABEL: &str = "+ New group… (type its name)";

/// Keys that drive the context menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuKey {
    Escape,
    Enter,
    Down,
    Up,
    Right,
    Left,
}

/// What a key did to the context menu.
#[derive(Debug, Clone, PartialEq)]
pub enum MenuOutcome {
    /// The menu stays open (selection or submenu changed).
    Keep,
    /// The menu is closed with nothing to run.
    Close,
    /// The menu is closed and the command runs.
    Run(Cmd),
}

/// Applies a key to the context menu state (`sel`, `open`, `sub_sel`). Pure, so it is tested without a window.
pub fn menu_key(items: &[Item], sel: &mut usize, open: &mut Option<usize>, sub_sel: &mut usize, key: MenuKey) -> MenuOutcome {
    fn step(list: &[Item], from: usize, fwd: bool) -> usize {
        let n = list.len();
        let mut s = from;
        for _ in 0..n {
            s = if fwd { (s + 1) % n } else { (s + n - 1) % n };
            if list[s].selectable() {
                return s;
            }
        }
        from
    }
    let first = |list: &[Item]| list.iter().position(|i| i.selectable()).unwrap_or(0);
    let Some(cur) = items.get(*sel) else { return MenuOutcome::Close };
    match key {
        MenuKey::Escape if open.is_some() => *open = None,
        MenuKey::Escape => return MenuOutcome::Close,
        MenuKey::Down | MenuKey::Up => {
            let fwd = key == MenuKey::Down;
            match open.and_then(|o| items.get(o)) {
                Some(it) => *sub_sel = step(&it.sub, *sub_sel, fwd),
                None => *sel = step(items, *sel, fwd),
            }
        }
        MenuKey::Right if open.is_none() && !cur.sub.is_empty() => {
            *open = Some(*sel);
            *sub_sel = first(&cur.sub);
        }
        MenuKey::Right => {}
        MenuKey::Left => *open = None,
        MenuKey::Enter => match open.and_then(|o| items.get(o)) {
            Some(it) => return it.sub.get(*sub_sel).and_then(|i| i.cmd.clone()).map_or(MenuOutcome::Close, MenuOutcome::Run),
            None if !cur.sub.is_empty() => {
                *open = Some(*sel);
                *sub_sel = first(&cur.sub);
            }
            None => return cur.cmd.clone().map_or(MenuOutcome::Close, MenuOutcome::Run),
        },
    }
    MenuOutcome::Keep
}

/// Splits `text` into lines no wider than `max_px` (at spaces; a word wider than the line is cut). At most 4 lines.
pub fn wrap_text(p: &Painter, text: &str, max_px: i32) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    let mut cur = String::new();
    for word in text.split(' ') {
        let cand = if cur.is_empty() { word.to_string() } else { format!("{cur} {word}") };
        if p.text_width(&cand) <= max_px || cur.is_empty() {
            cur = cand;
        } else {
            lines.push(std::mem::take(&mut cur));
            cur = word.to_string();
        }
    }
    lines.push(cur);
    if lines.len() > 4 {
        lines.truncate(4);
    }
    lines.into_iter().map(|l| p.fit(&l, max_px)).collect()
}

/// Editing of a one-line field (prompts): the cursor is kept as a count of characters after it, so a field filled
/// elsewhere starts with the cursor at the end.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FieldEdit {
    Insert(String),
    Backspace,
    Delete,
    Left,
    Right,
    Home,
    End,
    /// Ctrl+U: removes everything before the cursor.
    KillToStart,
    /// Ctrl+K: removes everything after the cursor.
    KillToEnd,
    /// Ctrl+W: removes the word before the cursor (and the spaces after it).
    KillWord,
}

/// Applies `op` to `text` with the cursor `back` characters from the end. Returns whether the text changed.
pub fn field_edit(text: &mut String, back: &mut usize, op: FieldEdit) -> bool {
    let n = text.chars().count();
    *back = (*back).min(n);
    let at = n - *back;
    let byte = |i: usize, t: &str| t.char_indices().nth(i).map_or(t.len(), |(b, _)| b);
    match op {
        FieldEdit::Insert(s) => {
            // A pasted text is a single line: line breaks become spaces.
            let s: String = s.chars().map(|c| if c == '\n' || c == '\r' || c == '\t' { ' ' } else { c }).filter(|c| !c.is_control()).collect();
            if s.is_empty() {
                return false;
            }
            let b = byte(at, text);
            text.insert_str(b, &s);
            true
        }
        FieldEdit::Backspace if at > 0 => {
            let b = byte(at - 1, text);
            text.remove(b);
            true
        }
        FieldEdit::Delete if *back > 0 => {
            let b = byte(at, text);
            text.remove(b);
            *back -= 1;
            true
        }
        FieldEdit::Left => {
            *back = (*back + 1).min(n);
            false
        }
        FieldEdit::Right => {
            *back = back.saturating_sub(1);
            false
        }
        FieldEdit::Home => {
            *back = n;
            false
        }
        FieldEdit::End => {
            *back = 0;
            false
        }
        FieldEdit::KillToStart if at > 0 => {
            let b = byte(at, text);
            text.replace_range(..b, "");
            true
        }
        FieldEdit::KillToEnd if *back > 0 => {
            let b = byte(at, text);
            text.truncate(b);
            *back = 0;
            true
        }
        FieldEdit::KillWord if at > 0 => {
            let chars: Vec<char> = text.chars().collect();
            let mut i = at;
            while i > 0 && chars[i - 1].is_whitespace() {
                i -= 1;
            }
            while i > 0 && !chars[i - 1].is_whitespace() {
                i -= 1;
            }
            let (a, b) = (byte(i, text), byte(at, text));
            text.replace_range(a..b, "");
            true
        }
        _ => false,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PromptKind {
    RenameWindow,
    RenamePane,
    RenameTab,
    GroupPane,
    BlockLabel,
    BlockNote,
    /// Name of the tmux session to attach.
    Tmux,
    /// Task name of a new git worktree.
    Worktree,
    /// Shortcuts of an action (the action is in `App::shortcut_action`).
    Shortcut,
    /// Name of a new profile.
    NewProfile,
    /// Name of a new theme.
    NewTheme,
    /// Name under which to save the current layout.
    SaveLayout,
    /// Value of a preference setting (the key is in `App::pref_key`).
    Pref,
}

#[derive(Debug, Clone)]
pub enum Pending {
    ClosePane(u64),
    CloseTab(usize),
    Quit,
    /// Delete a profile from the configuration file.
    DeleteProfile(String),
    Paste(String),
    /// Static text of a trigger `send` rule, to send to the pane after confirmation.
    TriggerSend(u64, String),
    /// Command block to type (without running it) into an agent's pane.
    SendToAgent(u64, String),
    /// Approval request for a file transfer (OSC 5113) of the given pane.
    FileTransfer(u64),
    /// Create the git worktree of the task (repository, task) after confirmation.
    WorktreeCreate(std::path::PathBuf, String),
    /// Remove the git worktree of the task (repository, task) after confirmation.
    WorktreeRemove(std::path::PathBuf, String),
    /// Send this (already redacted) context to the assistant after confirmation.
    AskAssistant(u64, String),
    /// A guest asks to join a shared session: the answer of the host (daemon that sent the request, request number of that daemon).
    ShareJoin(HubKey, u64),
}

/// Which daemon a request or guest id belongs to (those ids are per-daemon counters).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HubKey {
    Local,
    Domain(String),
}

pub enum Overlay {
    None,
    /// Context menu; `open` is the entry of `items` whose submenu is shown, `sub_sel` the selection inside it.
    Menu { items: Vec<Item>, sel: usize, x: i32, y: i32, open: Option<usize>, sub_sel: usize },
    Palette { title: String, query: String, items: Vec<Item>, filtered: Vec<usize>, sel: usize },
    /// One-line text field; `back` is the number of characters after the cursor (0: the cursor is at the end).
    Prompt { label: String, text: String, kind: PromptKind, back: usize },
    Confirm { message: String, then: Pending },
    Hints { hints: Vec<(String, Hint)>, typed: String },
    PaneSelect { labels: Vec<(String, u64)>, typed: String, swap: bool },
    Message { text: String, until: Instant },
    /// Search in the scrollback of every pane of every tab.
    GlobalSearch(Box<GlobalSearchState>),
    /// Instant Replay: playback of a pane's snapshots.
    Replay(Box<ReplayState>),
    /// Read-only answer of the assistant, scrollable.
    Answer { title: String, lines: Vec<String>, scroll: usize },
    /// Settings window.
    Settings(Box<SettingsState>),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Hit {
    Tab(usize),
    TabClose(usize),
    NewTab,
    PaneTitle(u64),
    PaneClose(u64),
    MenuItem(usize),
    /// Entry of the open submenu of the context menu.
    SubItem(usize),
    PaletteItem(usize),
    Search(u64, SearchBtn),
    /// Agent sidebar row: go to the pane.
    AgentRow(u64),
    /// Settings window: a page, a row, its value, its ‹ › arrows, its reset button, the close button.
    SettingsPage(usize),
    SettingsRow(usize),
    SettingsValue(usize),
    SettingsPrev(usize),
    SettingsNext(usize),
    SettingsReset(usize),
    /// Slider of a row: its index and its track.
    SettingsSlider(usize, Px),
    SettingsClose,
    /// The search field: typing already searches, a click only must not close the window.
    SettingsSearch,
    /// Anywhere else inside the window (pushed last): a click there keeps the window open.
    SettingsPanel,
    /// Text of a template variable in the status bar that has an `on_click` action (index in `template::VARIABLES`).
    StatusVar(usize),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SearchBtn {
    Prev,
    Next,
    Case,
    Regex,
    Close,
}

pub fn tab_bar_height(p: &Painter) -> i32 {
    p.ui_ch as i32 + 8
}

pub fn pane_title_height(p: &Painter) -> i32 {
    p.ui_ch as i32 + 4
}

pub struct TabInfo {
    pub label: String,
    /// Put the tab number before the label (no `window.tab_title_template`: the template decides, `{index}` included).
    pub numbered: bool,
    /// Something happened in a background pane (bell, notice, exit).
    pub activity: bool,
}

/// Draw the tab bar; registers hit rectangles.
pub fn draw_tab_bar(f: &mut Frame, p: &mut Painter, c: &Chrome, area: Px, tabs: &[TabInfo], active: usize, label: Option<&str>, hits: &mut Vec<(Px, Hit)>) {
    f.fill(area, c.bar, 255);
    let new_w = p.ui_cw as i32 * 3;
    let right_label = label.map(|b| format!(" {b} ")).unwrap_or_default();
    let right_w = p.text_width(&right_label);
    let avail = (area.w - new_w - right_w).max(40);
    let n = tabs.len().max(1) as i32;
    let tab_w = (avail / n).clamp(p.ui_cw as i32 * 8, p.ui_cw as i32 * 28);
    let mut x = area.x;
    for (i, t) in tabs.iter().enumerate() {
        let r = Px::new(x, area.y, tab_w.min(area.x + avail - x).max(10), area.h);
        let is_active = i == active;
        f.fill(r, if is_active { c.bar_active } else { c.bar }, 255);
        if is_active {
            f.fill(Px::new(r.x, r.y + r.h - 2, r.w, 2), c.accent, 255);
        }
        let close_w = p.ui_cw as i32 * 2;
        let label = if t.numbered { format!("{} {}", i + 1, t.label) } else { t.label.clone() };
        let label = p.fit(&label, r.w - close_w - 8);
        let col = if is_active { c.fg } else { c.muted };
        p.text(f, r.x + 6, r.y + 4, &label, col, r);
        if t.activity && !is_active {
            p.text(f, r.x + r.w - close_w - p.ui_cw as i32, r.y + 4, "●", c.accent, r);
        }
        p.text(f, r.x + r.w - close_w, r.y + 4, "×", c.muted, r);
        hits.push((Px::new(r.x + r.w - close_w - 2, r.y, close_w + 2, r.h), Hit::TabClose(i)));
        hits.push((r, Hit::Tab(i)));
        f.fill(Px::new(r.x + r.w - 1, r.y + 4, 1, r.h - 8), c.border, 255);
        x += r.w;
    }
    let nb = Px::new(x, area.y, new_w, area.h);
    p.text(f, nb.x + p.ui_cw as i32, nb.y + 4, "+", c.muted, nb);
    hits.push((nb, Hit::NewTab));
    if !right_label.is_empty() {
        let rr = Px::new(area.x + area.w - right_w, area.y + 2, right_w, area.h - 4);
        f.fill(rr, c.warn, 255);
        p.text(f, rr.x, rr.y + 2, &right_label, Rgb(255, 255, 255), rr);
    }
}

/// Width in pixels given to the left and right texts of the status bar: the right one first (it holds the short facts: branch,
/// time), the left one gets what remains, less a gap of two characters when both are shown.
pub fn status_split(avail: i32, left_w: i32, right_w: i32, gap: i32) -> (i32, i32) {
    let avail = avail.max(0);
    let right = right_w.min(avail);
    let left = if right > 0 { (avail - right - gap).max(0) } else { avail };
    (left.min(left_w.max(0)).max(0).min(avail), right)
}

/// What the status bar shows: both texts with the place of their template variables, its colours (`None` = from the chrome),
/// and the variables that do something when clicked.
pub struct StatusView<'a> {
    pub left: &'a str,
    pub right: &'a str,
    pub left_spans: &'a [termira_config::template::Span],
    pub right_spans: &'a [termira_config::template::Span],
    pub fg: Option<Rgb>,
    pub bg: Option<Rgb>,
    pub clickable: &'a dyn Fn(&str) -> bool,
    pub top: bool,
}

#[cfg(test)]
const NOT_CLICKABLE: &dyn Fn(&str) -> bool = &|_| false;

#[cfg(test)]
impl<'a> StatusView<'a> {
    /// Two plain texts, theme colours, nothing clickable.
    pub fn plain(left: &'a str, right: &'a str, top: bool) -> StatusView<'a> {
        StatusView { left, right, left_spans: &[], right_spans: &[], fg: None, bg: None, clickable: NOT_CLICKABLE, top }
    }
}

/// Rectangles of the clickable variables of `text` drawn at `x` as `shown` (`text` possibly cut with "…"): the visible part
/// of each span only.
pub fn span_rects(p: &Painter, text: &str, shown: &str, spans: &[termira_config::template::Span], x: i32, y: i32, h: i32) -> Vec<(Px, &'static str)> {
    let visible = if shown == text { text.chars().count() } else { shown.chars().count().saturating_sub(1) };
    let width_of = |n: usize| p.text_width(&text.chars().take(n).collect::<String>());
    spans
        .iter()
        .filter(|s| s.start < visible)
        .map(|s| {
            let (a, b) = (width_of(s.start), width_of(s.end.min(visible)));
            (Px::new(x + a, y, (b - a).max(1), h), s.name)
        })
        .collect()
}

/// Status bar: `left` from the left edge, `right` against the right edge, cut with "…" when they do not fit (left first).
/// Same colours as the tab bar unless the theme or `[window.status_bar]` gives some. The text of a variable that has an
/// `on_click` action is underlined and registered as a hit ([`Hit::StatusVar`]).
pub fn draw_status_bar(f: &mut Frame, p: &mut Painter, c: &Chrome, area: Px, v: &StatusView<'_>, hits: &mut Vec<(Px, Hit)>) {
    if area.w <= 0 || area.h <= 0 {
        return;
    }
    let bg = v.bg.unwrap_or(c.bar);
    let (fg_left, fg_right) = match v.fg {
        Some(fg) => (fg, fg),
        None => (c.fg, c.muted),
    };
    f.fill(area, bg, 255);
    // Separation line on the side facing the panes.
    let line_y = if v.top { area.y + area.h - 1 } else { area.y };
    f.fill(Px::new(area.x, line_y, area.w, 1), c.border, 255);
    let pad = p.ui_cw as i32;
    let ty = area.y + (area.h - p.ui_ch as i32) / 2;
    let (lw, rw) = status_split(area.w - pad * 2, p.text_width(v.left), p.text_width(v.right), p.ui_cw as i32 * 2);
    let mut zones = Vec::new();
    if rw > 0 {
        let r = p.fit(v.right, rw);
        let x = area.x + area.w - pad - p.text_width(&r);
        p.text(f, x, ty, &r, fg_right, area);
        zones.extend(span_rects(p, v.right, &r, v.right_spans, x, area.y, area.h).into_iter().map(|z| (z, fg_right)));
    }
    if lw >= p.ui_cw as i32 && !v.left.is_empty() {
        let l = p.fit(v.left, lw);
        p.text(f, area.x + pad, ty, &l, fg_left, area);
        zones.extend(span_rects(p, v.left, &l, v.left_spans, area.x + pad, area.y, area.h).into_iter().map(|z| (z, fg_left)));
    }
    for ((r, name), col) in zones {
        if !(v.clickable)(name) {
            continue;
        }
        f.fill(Px::new(r.x, ty + p.ui_ch as i32 - 1, r.w, 1), col, 160);
        if let Some(i) = termira_config::template::VARIABLES.iter().position(|(n, _)| *n == name) {
            hits.push((r, Hit::StatusVar(i)));
        }
    }
}

pub struct TitleInfo<'a> {
    pub title: &'a str,
    pub group: Option<&'a str>,
    pub readonly: bool,
    pub broadcasting: bool,
    pub exited: Option<Option<i32>>,
    pub focused: bool,
    pub zoomed: bool,
    /// State of the agent running in this pane.
    pub agent: Option<termira_agent::AgentState>,
    /// Remote mux pane: link state text and whether it is healthy.
    pub link: Option<(&'a str, bool)>,
    /// Guests attached to the shared session of this pane ("2 guests, 1 rw").
    pub shared: Option<&'a str>,
}

pub fn draw_pane_title(f: &mut Frame, p: &mut Painter, c: &Chrome, area: Px, id: u64, t: &TitleInfo<'_>, hits: &mut Vec<(Px, Hit)>) {
    let bg = if t.focused { c.bar_active } else { c.bar };
    f.fill(area, bg, 255);
    if let Some(g) = t.group {
        f.fill(Px::new(area.x, area.y, 4, area.h), group_color(g), 255);
    }
    let mut right = area.x + area.w - 4;
    let close_w = p.ui_cw as i32 * 2;
    p.text(f, right - close_w, area.y + 2, "×", c.muted, area);
    hits.push((Px::new(right - close_w - 2, area.y, close_w + 2, area.h), Hit::PaneClose(id)));
    // A small gap so that the badges never touch the close cross.
    right -= close_w + 4;
    let badge = |p: &mut Painter, f: &mut Frame, s: &str, col: Rgb, right: &mut i32| {
        let w = p.text_width(s) + 6;
        let r = Px::new(*right - w, area.y + 2, w, area.h - 4);
        f.fill(r, col, 255);
        p.text(f, r.x + 3, r.y + 1, s, Rgb(255, 255, 255), r);
        *right -= w + 3;
    };
    if let Some(a) = t.agent {
        let (col, word) = agents::state_look(a);
        badge(p, f, word, col, &mut right);
    }
    if let Some((text, ok)) = t.link {
        badge(p, f, text, if ok { c.accent } else { c.warn }, &mut right);
    }
    if let Some(sh) = t.shared {
        badge(p, f, sh, c.warn, &mut right);
    }
    if t.broadcasting {
        badge(p, f, "BC", c.warn, &mut right);
    }
    if t.readonly {
        badge(p, f, "RO", c.muted, &mut right);
    }
    if t.zoomed {
        badge(p, f, "ZOOM", c.accent, &mut right);
    }
    if let Some(g) = t.group {
        let s = p.fit(g, p.ui_cw as i32 * 14);
        badge(p, f, &s, group_color(g), &mut right);
    }
    let mut title = t.title.to_string();
    if let Some(code) = t.exited {
        title = match code {
            Some(c) => format!("[exited with status {c}: press Enter to close] {title}"),
            None => format!("[exited: press Enter to close] {title}"),
        };
    }
    let left = area.x + if t.group.is_some() { 8 } else { 4 };
    let shown = p.fit(&title, right - left - 4);
    p.text(f, left, area.y + 2, &shown, if t.focused { c.fg } else { c.muted }, area);
    hits.push((area, Hit::PaneTitle(id)));
}

/// Search bar at the bottom of a pane.
#[allow(clippy::too_many_arguments)]
pub fn draw_search_bar(f: &mut Frame, p: &mut Painter, c: &Chrome, area: Px, pane: u64, query: &str, cur: usize, total: usize, case: bool, regex: bool, err: Option<&str>, hits: &mut Vec<(Px, Hit)>) {
    let h = p.ui_ch as i32 + 6;
    let bar = Px::new(area.x, area.y + area.h - h, area.w, h);
    f.fill(bar, c.bar_active, 255);
    f.fill(Px::new(bar.x, bar.y, bar.w, 1), c.border, 255);
    let mut x = bar.x + 6;
    x += p.text(f, x, bar.y + 3, "Find: ", c.muted, bar);
    let q = format!("{query}▏");
    x += p.text(f, x, bar.y + 3, &q, c.fg, bar);
    let status = match err {
        Some(e) => format!("  {}", p.fit(e, p.ui_cw as i32 * 30)),
        None if total == 0 && !query.is_empty() => "  no match".to_string(),
        None if total > 0 => format!("  {}/{}", cur + 1, total),
        None => String::new(),
    };
    p.text(f, x, bar.y + 3, &status, if err.is_some() { c.warn } else { c.muted }, bar);
    // buttons on the right
    let mut rx = bar.x + bar.w - 6;
    for (lab, btn, on) in [("×", SearchBtn::Close, false), (".*", SearchBtn::Regex, regex), ("Aa", SearchBtn::Case, case), ("▼", SearchBtn::Next, false), ("▲", SearchBtn::Prev, false)] {
        let w = p.text_width(lab) + 10;
        let r = Px::new(rx - w, bar.y + 2, w, bar.h - 4);
        f.fill(r, if on { c.accent } else { c.bar }, 255);
        p.text(f, r.x + 5, r.y + 1, lab, if on { Rgb(255, 255, 255) } else { c.fg }, r);
        hits.push((r, Hit::Search(pane, btn)));
        rx -= w + 4;
    }
}

fn panel(f: &mut Frame, c: &Chrome, r: Px) {
    f.fill(Px::new(r.x + 3, r.y + 4, r.w, r.h), Rgb(0, 0, 0), 70);
    f.fill(r, c.bar_active, 255);
    f.outline(r, c.border, 255);
}

/// Size of a menu panel (width, height) for `items`.
fn menu_size(p: &Painter, lh: i32, items: &[Item]) -> (i32, i32) {
    let mark = if items.iter().any(|i| i.checked.is_some()) { p.ui_cw as i32 * 2 } else { 0 };
    let w = items
        .iter()
        .map(|i| {
            let right = if i.sub.is_empty() { p.text_width(&i.hint) } else { p.ui_cw as i32 * 2 };
            p.text_width(&i.label) + right + mark + p.ui_cw as i32 * 6
        })
        .max()
        .unwrap_or(100)
        .max(160);
    let h = items.iter().map(|i| if i.selectable() { lh } else { 7 }).sum::<i32>() + 8;
    (w, h)
}

/// Rectangle of the main panel and the y of each of its rows.
fn menu_geometry(p: &Painter, lh: i32, win: Px, items: &[Item], x: i32, y: i32) -> (Px, Vec<i32>) {
    let (w, h) = menu_size(p, lh, items);
    let r = Px::new(x.min(win.w - w - 2).max(0), y.min(win.h - h - 2).max(0), w, h);
    let mut yy = r.y + 4;
    let rows = items
        .iter()
        .map(|i| {
            let at = yy;
            yy += if i.selectable() { lh } else { 7 };
            at
        })
        .collect();
    (r, rows)
}

#[allow(clippy::too_many_arguments)]
fn draw_menu_panel(f: &mut Frame, p: &mut Painter, c: &Chrome, lh: i32, r: Px, items: &[Item], sel: usize, active: bool, hits: &mut Vec<(Px, Hit)>, hit: fn(usize) -> Hit) {
    panel(f, c, r);
    let mark = if items.iter().any(|i| i.checked.is_some()) { p.ui_cw as i32 * 2 } else { 0 };
    let mut yy = r.y + 4;
    for (i, it) in items.iter().enumerate() {
        if !it.selectable() {
            f.fill(Px::new(r.x + 6, yy + 3, r.w - 12, 1), c.border, 255);
            yy += 7;
            continue;
        }
        let row = Px::new(r.x + 2, yy, r.w - 4, lh);
        let on = i == sel && active;
        if on {
            f.fill(row, c.accent, 255);
        }
        let fg = if on { Rgb(255, 255, 255) } else { c.fg };
        if it.checked == Some(true) {
            p.text(f, row.x + 8, row.y + 2, "✓", fg, row);
        }
        p.text(f, row.x + 8 + mark, row.y + 2, &it.label, fg, row);
        let (txt, col) = if it.sub.is_empty() { (it.hint.as_str(), if on { Rgb(235, 235, 235) } else { c.muted }) } else { ("▸", fg) };
        let hw = p.text_width(txt);
        p.text(f, row.x + row.w - hw - 8, row.y + 2, txt, col, row);
        hits.push((row, hit(i)));
        yy += lh;
    }
}

/// Draw the active overlay. Returns nothing; registers hits for clickable entries.
pub fn draw_overlay(f: &mut Frame, p: &mut Painter, c: &Chrome, win: Px, ov: &Overlay, hits: &mut Vec<(Px, Hit)>) {
    let lh = p.ui_ch as i32 + 4;
    match ov {
        Overlay::None => {}
        Overlay::Menu { items, sel, x, y, open, sub_sel } => {
            // The submenu is drawn first: its hits win over the ones of the main panel they may overlap.
            let (top, rows) = menu_geometry(p, lh, win, items, *x, *y);
            if let Some(it) = open.and_then(|oi| items.get(oi).map(|it| (oi, it))) {
                let (oi, it) = it;
                let (w, h) = menu_size(p, lh, &it.sub);
                let row_y = rows.get(oi).copied().unwrap_or(top.y);
                let sx = if top.x + top.w + w - 2 <= win.w { top.x + top.w - 2 } else { (top.x - w + 2).max(0) };
                let sr = Px::new(sx, (row_y - 4).min(win.h - h - 2).max(0), w, h);
                draw_menu_panel(f, p, c, lh, sr, &it.sub, *sub_sel, true, hits, Hit::SubItem);
            }
            draw_menu_panel(f, p, c, lh, top, items, *sel, true, hits, Hit::MenuItem);
        }
        Overlay::Palette { title, query, items, filtered, sel } => {
            let w = (win.w - 40).clamp(200, p.ui_cw as i32 * 80);
            let visible = filtered.len().min(14) as i32;
            let h = lh * (visible + 2) + 12;
            let r = Px::new((win.w - w) / 2, (win.h / 6).min(win.h - h - 4).max(0), w, h);
            panel(f, c, r);
            let head = format!("{title}: {query}▏");
            p.text(f, r.x + 10, r.y + 6, &head, c.fg, r);
            f.fill(Px::new(r.x + 6, r.y + lh + 6, r.w - 12, 1), c.border, 255);
            let start = sel.saturating_sub(13).min(filtered.len().saturating_sub(visible as usize));
            for (row_i, idx) in filtered.iter().enumerate().skip(start).take(visible as usize) {
                let it = &items[*idx];
                let row = Px::new(r.x + 2, r.y + lh + 10 + (row_i - start) as i32 * lh, r.w - 4, lh);
                let selected = row_i == *sel;
                if selected {
                    f.fill(row, c.accent, 255);
                }
                let fg = if selected { Rgb(255, 255, 255) } else { c.fg };
                let lab = p.fit(&it.label, row.w - p.text_width(&it.hint) - 30);
                p.text(f, row.x + 8, row.y + 2, &lab, fg, row);
                let hw = p.text_width(&it.hint);
                p.text(f, row.x + row.w - hw - 8, row.y + 2, &it.hint, if selected { Rgb(235, 235, 235) } else { c.muted }, row);
                hits.push((row, Hit::PaletteItem(row_i)));
            }
            if filtered.is_empty() {
                p.text(f, r.x + 10, r.y + lh + 12, "no match", c.muted, r);
            }
        }
        Overlay::Prompt { label, text, back, .. } => {
            let w = (win.w - 40).clamp(200, p.ui_cw as i32 * 72);
            // The label is wrapped, not cut: an error or a conflict added to it must be read in full.
            let lines = wrap_text(p, label, w - 20);
            let r = Px::new((win.w - w) / 2, win.h / 4, w, lh * (lines.len() as i32 + 1) + 8);
            panel(f, c, r);
            for (i, l) in lines.iter().enumerate() {
                p.text(f, r.x + 10, r.y + 6 + i as i32 * lh, l, c.muted, r);
            }
            let y = r.y + lines.len() as i32 * lh + 6;
            let n = text.chars().count();
            let at = n - (*back).min(n);
            let before: String = text.chars().take(at).collect();
            let after: String = text.chars().skip(at).collect();
            // Long text: show the end around the cursor.
            let field = r.w - 20;
            let mut shown_before = before.clone();
            while p.text_width(&shown_before) > field - p.ui_cw as i32 * 2 && !shown_before.is_empty() {
                shown_before.remove(0);
            }
            let x = r.x + 10 + p.text_width(&shown_before);
            p.text(f, r.x + 10, y, &shown_before, c.fg, r);
            p.text(f, x, y, "▏", c.accent, r);
            p.text(f, x + p.ui_cw as i32 / 2, y, &p.fit(&after, r.x + r.w - 10 - x - p.ui_cw as i32 / 2), c.fg, r);
        }
        Overlay::Confirm { message, .. } => {
            let lines: Vec<&str> = message.lines().collect();
            let w = (lines.iter().map(|l| p.text_width(l)).max().unwrap_or(100) + 40).clamp(240, win.w - 20);
            let r = Px::new((win.w - w) / 2, win.h / 4, w, lh * (lines.len() as i32 + 2) + 12);
            panel(f, c, r);
            for (i, l) in lines.iter().enumerate() {
                p.text(f, r.x + 14, r.y + 8 + i as i32 * lh, l, c.fg, r);
            }
            p.text(f, r.x + 14, r.y + 10 + lines.len() as i32 * lh + lh / 2, "Enter / y: yes      Esc / n: no", c.muted, r);
        }
        Overlay::Hints { .. } | Overlay::PaneSelect { .. } => {}
        Overlay::GlobalSearch(st) => global_search::draw(f, p, c, win, st),
        Overlay::Replay(st) => replay::draw(f, p, c, win, st),
        Overlay::Settings(st) => settings::draw(f, p, c, win, st, hits),
        Overlay::Answer { title, lines, scroll } => {
            let rows = (((win.h - 40) / lh.max(1)) - 3).clamp(3, 30) as usize;
            let w = (win.w - 40).clamp(240, p.ui_cw as i32 * 104);
            let shown = lines.len().saturating_sub(*scroll).min(rows);
            let r = Px::new((win.w - w) / 2, 20, w, lh * (shown as i32 + 3) + 16);
            panel(f, c, r);
            p.text(f, r.x + 12, r.y + 8, title, c.accent, r);
            for (i, l) in lines.iter().skip(*scroll).take(rows).enumerate() {
                p.text(f, r.x + 12, r.y + 10 + (i as i32 + 1) * lh, l, c.fg, r);
            }
            p.text(f, r.x + 12, r.y + 12 + (shown as i32 + 1) * lh, "Up/Down/PageUp/PageDown: scroll      Esc / q / Enter: close", c.muted, r);
        }
        Overlay::Message { text, .. } => {
            let w = p.text_width(text) + 24;
            let r = Px::new((win.w - w) / 2, win.h - lh * 3, w, lh + 8);
            panel(f, c, r);
            p.text(f, r.x + 12, r.y + 6, text, c.fg, r);
        }
    }
}

/// Labels for hints: home-row letters first, then pairs.
pub fn hint_labels(n: usize) -> Vec<String> {
    let keys: Vec<char> = "asdfghjklqwertyuiopzxcvbnm".chars().collect();
    let mut out = Vec::new();
    if n <= keys.len() {
        out.extend(keys.iter().take(n).map(|c| c.to_string()));
    } else {
        'outer: for a in &keys {
            for b in &keys {
                out.push(format!("{a}{b}"));
                if out.len() == n {
                    break 'outer;
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_bar_draws_right_text_against_the_edge_and_cuts_the_left() {
        let Ok(mut p) = Painter::new("monospace", 12.0, 11.0, 1.0, 1.0) else { return };
        let theme = termira_config::theme::builtin("default-dark").unwrap();
        let c = Chrome::from_theme(&theme);
        let (w, h) = (p.ui_cw as i32 * 30, tab_bar_height(&p));
        let mut f = Frame::new(w as usize, h as usize);
        let long = "L".repeat(100);
        draw_status_bar(&mut f, &mut p, &c, Px::new(0, 0, w, h), &StatusView::plain(&long, "RIGHT", false), &mut Vec::new());
        let ink = |x0: i32, x1: i32, col: Rgb| (0..h).any(|y| (x0..x1).any(|x| f.pix[(y * w + x) as usize] & 0xffffff == ((col.0 as u32) << 16 | (col.1 as u32) << 8 | col.2 as u32)));
        let cw = p.ui_cw as i32;
        // The right text ends one character before the edge and is drawn whole (5 cells) in the muted colour…
        assert!(ink(w - cw * 6, w - cw, c.muted), "right text missing");
        // …the left one starts after the padding, in the text colour, and stops before the gap.
        assert!(ink(cw, cw * 3, c.fg), "left text missing");
        assert!(!ink(w - cw * 8, w - cw * 6, c.fg), "left text runs into the right one");
        // The separation line faces the panes: at the top for a bottom bar.
        assert!((0..w).all(|x| f.pix[x as usize] & 0xffffff == ((c.border.0 as u32) << 16 | (c.border.1 as u32) << 8 | c.border.2 as u32)));
        // Nothing drawn in an empty rectangle.
        let mut g = Frame::new(4, 4);
        draw_status_bar(&mut g, &mut p, &c, Px::new(0, 0, 0, 0), &StatusView::plain("a", "b", true), &mut Vec::new());
        assert!(g.pix.iter().all(|x| *x == 0));
    }

    #[test]
    fn status_bar_colours_and_clickable_variables() {
        let Ok(mut p) = Painter::new("monospace", 12.0, 11.0, 1.0, 1.0) else { return };
        let theme = termira_config::theme::builtin("default-dark").unwrap();
        let c = Chrome::from_theme(&theme);
        let (w, h) = (p.ui_cw as i32 * 40, tab_bar_height(&p));
        let cw = p.ui_cw as i32;
        let (fg, bg) = (Rgb(0x10, 0x20, 0x30), Rgb(0xf0, 0xe0, 0xd0));
        let (left, ls) = termira_config::template::expand_spans("dir {cwd}", |_| Some("src".into()));
        let (right, rs) = termira_config::template::expand_spans("{git_branch} {time}", |n| Some(if n == "time" { "10:25".into() } else { "main".into() }));
        let clickable = |n: &str| n == "git_branch" || n == "cwd";
        let v = StatusView { left: &left, right: &right, left_spans: &ls, right_spans: &rs, fg: Some(fg), bg: Some(bg), clickable: &clickable, top: false };
        let mut f = Frame::new(w as usize, h as usize);
        let mut hits = Vec::new();
        draw_status_bar(&mut f, &mut p, &c, Px::new(0, 0, w, h), &v, &mut hits);
        let px = |x: i32, y: i32| f.pix[(y * w + x) as usize] & 0xffffff;
        let rgb = |c: Rgb| (c.0 as u32) << 16 | (c.1 as u32) << 8 | c.2 as u32;
        assert_eq!(px(w / 2, h / 2), rgb(bg), "background colour");
        assert!((0..h).any(|y| (cw..cw * 4).any(|x| px(x, y) == rgb(fg))), "text colour");
        // `{cwd}` is the 3 cells after "dir ", `{git_branch}` the 4 cells starting 10 cells before the right edge.
        let zones: Vec<(i32, i32, &str)> = hits
            .iter()
            .map(|(r, h)| match h {
                Hit::StatusVar(i) => (r.x, r.w, termira_config::template::VARIABLES[*i].0),
                _ => panic!("{h:?}"),
            })
            .collect();
        assert!(zones.contains(&(cw * 5, cw * 3, "cwd")), "{zones:?}");
        assert!(zones.contains(&(w - cw - cw * 10, cw * 4, "git_branch")), "{zones:?}");
        assert_eq!(zones.len(), 2, "{{time}} is not clickable");
        // A cut text keeps only the visible part of a zone.
        let shown = p.fit("abcdefghij", cw * 5);
        let spans = [termira_config::template::Span { name: "title", start: 2, end: 9 }, termira_config::template::Span { name: "cwd", start: 9, end: 10 }];
        let r = span_rects(&p, "abcdefghij", &shown, &spans, 0, 0, 10);
        assert_eq!(r.len(), 1, "the second span is cut away");
        assert_eq!((r[0].0.x, r[0].0.w), (cw * 2, cw * 2), "\"ab\" + 2 visible cells, then the ellipsis");
    }

    #[test]
    fn status_bar_gives_the_right_part_first() {
        // Both fit.
        assert_eq!(status_split(100, 30, 20, 4), (30, 20));
        // Short of room: the left is cut, the right is whole.
        assert_eq!(status_split(50, 80, 20, 4), (26, 20));
        // Right wider than the bar: it takes everything, the left nothing.
        assert_eq!(status_split(50, 80, 70, 4), (0, 50));
        // No right part: no gap.
        assert_eq!(status_split(50, 80, 0, 4), (50, 0));
        assert_eq!(status_split(50, 0, 0, 4), (0, 0));
        // Negative space (tiny window) never gives negative widths.
        assert_eq!(status_split(-10, 30, 20, 4), (0, 0));
    }

    #[test]
    fn fuzzy_matching() {
        assert!(fuzzy("spl", "split-vertical").is_some());
        assert!(fuzzy("xyz", "split-vertical").is_none());
        assert!(fuzzy("sv", "split-vertical").unwrap() > fuzzy("spl", "split-vertical").unwrap());
        assert_eq!(fuzzy("", "anything"), Some(0));
    }

    #[test]
    fn group_list_offers_a_new_group_only_for_a_new_name() {
        let mut items = vec![
            Item::new("web", "", Cmd::SetGroup(Some("web".into()))),
            Item::new("db", "", Cmd::SetGroup(Some("db".into()))),
            Item::new(NEW_GROUP_LABEL, "", Cmd::NewGroup(String::new())),
        ];
        // Nothing typed: every group, then the entry that asks for a name.
        assert_eq!(palette_filter("", &mut items), vec![0, 1, 2]);
        // An existing name: no new group offered.
        assert_eq!(palette_filter("db", &mut items), vec![1]);
        // A new name: the free entry carries it.
        assert_eq!(palette_filter("prod", &mut items), vec![2]);
        assert!(matches!(&items[2].cmd, Some(Cmd::NewGroup(n)) if n == "prod"));
        // A prefix of an existing group: the group first, the new name last.
        assert_eq!(palette_filter("we", &mut items), vec![0, 2]);
    }

    #[test]
    fn hint_label_uniqueness() {
        for n in [3, 26, 40, 200] {
            let l = hint_labels(n);
            assert_eq!(l.len(), n);
            let set: std::collections::HashSet<_> = l.iter().collect();
            assert_eq!(set.len(), n);
        }
        // single-letter labels are never a prefix of another label
        let l = hint_labels(30);
        assert!(l.iter().all(|a| l.iter().all(|b| a == b || !b.starts_with(a.as_str()))));
    }

    #[test]
    fn group_colours_stable_and_distinct() {
        assert_eq!(group_color("web"), group_color("web"));
        assert_ne!(group_color("web"), group_color("db"));
    }
}

#[cfg(test)]
mod menu_tests {
    use super::*;
    use termira_config::keys::Action;

    fn it(label: &str, a: Action) -> Item {
        Item::new(label, "", Cmd::Action(a))
    }

    fn menu() -> Vec<Item> {
        vec![
            Item::submenu("Copy", vec![it("Copy", Action::Copy), Item::separator(), it("Copy as HTML", Action::CopyHtml)]),
            Item::separator(),
            Item::submenu("Pane", vec![it("Zoom", Action::ZoomPane), it("Close", Action::ClosePane)]),
            it("Command palette", Action::CommandPalette),
        ]
    }

    #[test]
    fn a_separator_is_not_selectable_and_a_submenu_is() {
        let m = menu();
        assert!(m[0].selectable() && !m[1].selectable() && m[2].selectable() && m[3].selectable());
    }

    #[test]
    fn down_skips_separators_and_wraps() {
        let m = menu();
        let (mut sel, mut open, mut sub) = (0, None, 0);
        assert_eq!(menu_key(&m, &mut sel, &mut open, &mut sub, MenuKey::Down), MenuOutcome::Keep);
        assert_eq!(sel, 2);
        menu_key(&m, &mut sel, &mut open, &mut sub, MenuKey::Down);
        menu_key(&m, &mut sel, &mut open, &mut sub, MenuKey::Down);
        assert_eq!(sel, 0, "wraps around");
        menu_key(&m, &mut sel, &mut open, &mut sub, MenuKey::Up);
        assert_eq!(sel, 3);
    }

    #[test]
    fn right_opens_the_submenu_and_left_or_escape_closes_it() {
        let m = menu();
        let (mut sel, mut open, mut sub) = (0, None, 0);
        menu_key(&m, &mut sel, &mut open, &mut sub, MenuKey::Right);
        assert_eq!(open, Some(0));
        menu_key(&m, &mut sel, &mut open, &mut sub, MenuKey::Down);
        assert_eq!(sub, 2, "skips the separator inside the submenu");
        assert_eq!(menu_key(&m, &mut sel, &mut open, &mut sub, MenuKey::Escape), MenuOutcome::Keep, "first Escape closes the submenu only");
        assert_eq!(open, None);
        assert_eq!(menu_key(&m, &mut sel, &mut open, &mut sub, MenuKey::Escape), MenuOutcome::Close);
        menu_key(&m, &mut sel, &mut open, &mut sub, MenuKey::Right);
        menu_key(&m, &mut sel, &mut open, &mut sub, MenuKey::Left);
        assert_eq!(open, None);
    }

    #[test]
    fn enter_opens_a_submenu_then_runs_its_entry() {
        let m = menu();
        let (mut sel, mut open, mut sub) = (0, None, 0);
        assert_eq!(menu_key(&m, &mut sel, &mut open, &mut sub, MenuKey::Enter), MenuOutcome::Keep);
        assert_eq!(open, Some(0));
        menu_key(&m, &mut sel, &mut open, &mut sub, MenuKey::Down);
        assert_eq!(menu_key(&m, &mut sel, &mut open, &mut sub, MenuKey::Enter), MenuOutcome::Run(Cmd::Action(Action::CopyHtml)));
    }

    #[test]
    fn enter_on_a_plain_entry_runs_it() {
        let m = menu();
        let (mut sel, mut open, mut sub) = (3, None, 0);
        assert_eq!(menu_key(&m, &mut sel, &mut open, &mut sub, MenuKey::Enter), MenuOutcome::Run(Cmd::Action(Action::CommandPalette)));
        menu_key(&m, &mut sel, &mut open, &mut sub, MenuKey::Right);
        assert_eq!(open, None, "Right does nothing on a plain entry");
    }

    #[test]
    fn the_checked_flag_is_kept() {
        assert_eq!(it("Read-only", Action::ToggleReadonly).checked(true).checked, Some(true));
        assert_eq!(it("x", Action::Copy).checked, None);
    }
}

#[cfg(test)]
mod field_tests {
    use super::{FieldEdit as E, field_edit};

    fn run(start: &str, ops: Vec<E>) -> (String, usize) {
        let (mut t, mut b) = (start.to_string(), 0);
        for op in ops {
            field_edit(&mut t, &mut b, op);
        }
        (t, b)
    }

    #[test]
    fn the_cursor_moves_and_text_goes_where_it_is() {
        assert_eq!(run("ctrl", vec![E::Left, E::Left, E::Insert("X".into())]), ("ctXrl".into(), 2));
        assert_eq!(run("ctrl", vec![E::Home, E::Insert("é".into()), E::End, E::Insert("!".into())]), ("éctrl!".into(), 0));
        assert_eq!(run("aé€b", vec![E::Left, E::Backspace]), ("aéb".into(), 1), "characters, not bytes");
        assert_eq!(run("abc", vec![E::Home, E::Delete]), ("bc".into(), 2));
        assert_eq!(run("abc", vec![E::Left, E::Left, E::Left, E::Left, E::Right]), ("abc".into(), 2), "bounded");
    }

    #[test]
    fn kill_keys_and_paste() {
        assert_eq!(run("hello world", vec![E::Left, E::Left, E::KillToStart]), ("ld".into(), 2));
        assert_eq!(run("hello world", vec![E::Home, E::Right, E::KillToEnd]), ("h".into(), 0));
        assert_eq!(run("git commit  ", vec![E::KillWord]), ("git ".into(), 0));
        assert_eq!(run("", vec![E::Insert("a\nb\tc\r".into())]), ("a b c ".into(), 0), "a pasted text stays on one line");
        assert_eq!(run("x", vec![E::Insert("\u{1b}".into())]), ("x".into(), 0));
    }
}
