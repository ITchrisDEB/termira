//! Global search: searches the scrollback of every pane of every tab,
//! shows a list (tab › pane :line) and jumps to the chosen result.
//! State and drawing are in `ui/global_search.rs`.

use termira_term::grid::Dimensions;
use termira_term::index::{Column, Line, Point};
use termira_term::search::{self, MAX_MATCHES};

use super::App;
use crate::ui::{self, GlobalHit, GlobalSearchState, Overlay};

/// Maximum number of results kept (the rest is reported as "truncated").
const MAX_HITS: usize = 500;
/// Width of context kept on each side of the found text.
const CONTEXT: usize = 60;

/// Input of the global search overlay, independent of winit (also driven by `termira msg overlay-key`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GsKey {
    Escape,
    Enter,
    Down,
    Up,
    Right,
    Left,
    PageDown,
    PageUp,
    Backspace,
    ToggleCase,
    ToggleRegex,
    Text(String),
}

impl GsKey {
    /// Parses a `msg overlay-key` argument: `text:abc`, `enter`, `escape`, `down`, `up`, `pagedown`, `pageup`, `backspace`, `alt+c`, `alt+r`.
    pub fn parse(s: &str) -> Option<GsKey> {
        if let Some(t) = s.strip_prefix("text:") {
            return Some(GsKey::Text(t.to_string()));
        }
        Some(match s.to_ascii_lowercase().as_str() {
            "escape" | "esc" => GsKey::Escape,
            "enter" | "return" => GsKey::Enter,
            "down" => GsKey::Down,
            "up" => GsKey::Up,
            "right" => GsKey::Right,
            "left" => GsKey::Left,
            "pagedown" => GsKey::PageDown,
            "pageup" => GsKey::PageUp,
            "backspace" => GsKey::Backspace,
            "alt+c" => GsKey::ToggleCase,
            "alt+r" => GsKey::ToggleRegex,
            _ => return None,
        })
    }
}

/// Applies a key to the search state. Returns what to do afterwards.
pub(crate) struct GsOutcome {
    pub rerun: bool,
    pub keep: bool,
    pub go: bool,
}

pub(crate) fn gs_apply(st: &mut GlobalSearchState, k: GsKey) -> GsOutcome {
    let last = st.hits.len().saturating_sub(1);
    let mut o = GsOutcome { rerun: false, keep: true, go: false };
    match k {
        GsKey::Escape => o.keep = false,
        GsKey::Enter => {
            o.go = !st.hits.is_empty();
            o.keep = false;
        }
        GsKey::Down => st.sel = (st.sel + 1).min(last),
        GsKey::Up => st.sel = st.sel.saturating_sub(1),
        GsKey::Right | GsKey::Left => {}
        GsKey::PageDown => st.sel = (st.sel + 10).min(last),
        GsKey::PageUp => st.sel = st.sel.saturating_sub(10),
        GsKey::Backspace => {
            st.query.pop();
            o.rerun = true;
        }
        GsKey::ToggleCase => {
            st.opts.case_sensitive = !st.opts.case_sensitive;
            o.rerun = true;
        }
        GsKey::ToggleRegex => {
            st.opts.regex = !st.opts.regex;
            o.rerun = true;
        }
        GsKey::Text(t) => {
            st.query.push_str(&t);
            o.rerun = true;
        }
    }
    o
}

impl App {
    /// Handles one key of the global search overlay (the state `st` was taken out of `self.overlay`).
    pub fn global_search_input(&mut self, mut st: Box<GlobalSearchState>, k: GsKey) {
        let o = gs_apply(&mut st, k);
        if o.rerun {
            self.global_search_run(&mut st);
        }
        let go = if o.go { st.hits.get(st.sel).cloned() } else { None };
        if o.keep {
            self.overlay = Overlay::GlobalSearch(st);
        }
        if let Some(h) = go {
            self.global_search_go(&h);
        }
        self.request_redraw();
    }

    /// `msg overlay-key KEY`: drives the global search overlay without a keyboard; reports the state.
    pub fn overlay_key_ipc(&mut self, key: &str) -> Result<String, String> {
        let k = GsKey::parse(key).ok_or_else(|| format!("unknown key `{key}`"))?;
        match std::mem::replace(&mut self.overlay, Overlay::None) {
            Overlay::GlobalSearch(st) => self.global_search_input(st, k),
            Overlay::Menu { items, mut sel, x, y, mut open, mut sub_sel } => {
                let mk = match k {
                    GsKey::Escape => ui::MenuKey::Escape,
                    GsKey::Enter => ui::MenuKey::Enter,
                    GsKey::Down => ui::MenuKey::Down,
                    GsKey::Up => ui::MenuKey::Up,
                    GsKey::Right => ui::MenuKey::Right,
                    GsKey::Left => ui::MenuKey::Left,
                    _ => {
                        self.overlay = Overlay::Menu { items, sel, x, y, open, sub_sel };
                        return Err("the context menu takes escape, enter, up, down, left and right".into());
                    }
                };
                match ui::menu_key(&items, &mut sel, &mut open, &mut sub_sel, mk) {
                    ui::MenuOutcome::Keep => self.overlay = Overlay::Menu { items, sel, x, y, open, sub_sel },
                    ui::MenuOutcome::Close => {}
                    ui::MenuOutcome::Run(c) => self.run_cmd(c),
                }
                self.request_redraw();
                return Ok(match &self.overlay {
                    Overlay::Menu { items, sel, open, sub_sel, .. } => format!(
                        "menu sel={:?} open={:?} sub={:?}",
                        items[*sel].label,
                        open.map(|o| items[o].label.clone()),
                        open.and_then(|o| items[o].sub.get(*sub_sel)).map(|i| i.label.clone())
                    ),
                    _ => "closed".into(),
                });
            }
            // The settings window: text goes to its search field, the named keys move and change values.
            Overlay::Settings(st) => {
                use winit::keyboard::NamedKey as K;
                let (named, text) = match k {
                    GsKey::Text(t) => (None, Some(t)),
                    GsKey::Escape => (Some(K::Escape), None),
                    GsKey::Enter => (Some(K::Enter), None),
                    GsKey::Down => (Some(K::ArrowDown), None),
                    GsKey::Up => (Some(K::ArrowUp), None),
                    GsKey::Right => (Some(K::ArrowRight), None),
                    GsKey::Left => (Some(K::ArrowLeft), None),
                    GsKey::PageDown => (Some(K::PageDown), None),
                    GsKey::PageUp => (Some(K::PageUp), None),
                    GsKey::Backspace => (Some(K::Backspace), None),
                    GsKey::ToggleCase | GsKey::ToggleRegex => {
                        self.overlay = Overlay::Settings(st);
                        return Err("the settings window takes text:…, enter, escape, arrows, pageup, pagedown and backspace".into());
                    }
                };
                self.settings_key(st, named, text);
                self.request_redraw();
                return Ok(match &self.overlay {
                    Overlay::Settings(st) => format!("settings page={:?} query={:?} status={:?}", st.pages.get(st.page).map(|p| p.title.as_str()).unwrap_or(""), st.query, st.status),
                    _ => "closed".into(),
                });
            }
            other => {
                self.overlay = other;
                return Err("neither the global search overlay, the context menu nor the settings window is open (`msg action global-search`, `context-menu` or `preferences` opens one)".into());
            }
        }
        Ok(match &self.overlay {
            Overlay::GlobalSearch(st) => {
                let sel = st.hits.get(st.sel).map(|h| format!(" sel={} tab={} pane={} row={} found={:?}", st.sel, h.tab, h.pane, h.abs_row, h.found)).unwrap_or_default();
                format!("open query={:?} hits={}{}", st.query, st.hits.len(), sel)
            }
            _ => "closed".into(),
        })
    }

    /// Action `global-search`.
    pub fn global_search_open(&mut self) {
        if matches!(self.overlay, Overlay::None) {
            self.overlay = Overlay::GlobalSearch(Box::new(GlobalSearchState::new()));
            self.request_redraw();
        }
    }

    /// Runs the search again with the prompt and the options of `st`.
    pub fn global_search_run(&self, st: &mut GlobalSearchState) {
        st.hits.clear();
        st.error = None;
        st.truncated = false;
        st.panes_with_hits = 0;
        st.sel = 0;
        if st.query.is_empty() {
            return;
        }
        for (tab, t) in self.ws.tabs.iter().enumerate() {
            let tab_title = self.tab_label(t);
            for id in t.root.panes() {
                let Some(p) = self.panes.get(&id) else { continue };
                // Computed before locking the terminal: `display_title` locks it too (deadlock otherwise).
                let pane_title = self.display_title(id);
                let term = p.session.term();
                let matches = match search::find_all(&*term, &st.query, st.opts) {
                    Ok(m) => m,
                    Err(e) => {
                        st.error = Some(e.to_string());
                        st.hits.clear();
                        return;
                    }
                };
                if matches.is_empty() {
                    continue;
                }
                st.panes_with_hits += 1;
                let base = term.grid().scrolled_total as i64;
                let top = term.topmost_line();
                for m in matches.iter().take(MAX_MATCHES) {
                    if st.hits.len() >= MAX_HITS {
                        st.truncated = true;
                        break;
                    }
                    let line = m.start.line;
                    let text = term.bounds_to_string(Point::new(line, Column(0)), Point::new(line, term.last_column()));
                    let chars: Vec<char> = text.chars().collect();
                    let a = m.start.column.0.min(chars.len());
                    let b = if m.end.line == line { (m.end.column.0 + 1).clamp(a, chars.len()) } else { chars.len() };
                    let slice = |r: std::ops::Range<usize>| chars[r].iter().collect::<String>();
                    st.hits.push(GlobalHit {
                        tab,
                        pane: id,
                        abs_row: base + line.0 as i64,
                        col: a,
                        line_no: (line.0 - top.0) as i64 + 1,
                        tab_title: tab_title.clone(),
                        pane_title: pane_title.clone(),
                        before: slice(a.saturating_sub(CONTEXT)..a),
                        found: slice(a..b),
                        after: slice(b..(b + CONTEXT).min(chars.len())),
                    });
                }
            }
        }
    }

    /// Goes to the result: activates the tab, focuses the pane and scrolls to the line.
    pub fn global_search_go(&mut self, hit: &GlobalHit) {
        if !self.panes.contains_key(&hit.pane) {
            self.toast("That pane no longer exists");
            return;
        }
        self.focus_pane(hit.pane);
        if let Some(p) = self.panes.get(&hit.pane) {
            let base = p.session.term().grid().scrolled_total as i64;
            let line = (hit.abs_row - base) as i32;
            let rows = p.rows as i32;
            p.session.scroll_to_line(Line(line - rows / 2));
        }
        self.request_redraw();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::{GlobalHit, GlobalSearchState};

    fn hit(n: i64) -> GlobalHit {
        GlobalHit { tab: 0, pane: 1, abs_row: n, col: 0, line_no: n, tab_title: String::new(), pane_title: String::new(), before: String::new(), found: "x".into(), after: String::new() }
    }

    #[test]
    fn typing_and_backspace_edit_the_query_and_rerun() {
        let mut st = GlobalSearchState::new();
        for c in ["f", "o"] {
            assert!(gs_apply(&mut st, GsKey::Text(c.into())).rerun);
        }
        assert_eq!(st.query, "fo");
        assert!(gs_apply(&mut st, GsKey::Backspace).rerun);
        assert_eq!(st.query, "f");
    }

    #[test]
    fn navigation_enter_and_escape() {
        let mut st = GlobalSearchState::new();
        st.hits = vec![hit(1), hit(2), hit(3)];
        gs_apply(&mut st, GsKey::Down);
        gs_apply(&mut st, GsKey::Down);
        gs_apply(&mut st, GsKey::Down);
        assert_eq!(st.sel, 2);
        gs_apply(&mut st, GsKey::Up);
        assert_eq!(st.sel, 1);
        let o = gs_apply(&mut st, GsKey::Enter);
        assert!(o.go && !o.keep);
        let o = gs_apply(&mut GlobalSearchState::new(), GsKey::Enter);
        assert!(!o.go, "Enter with no result goes nowhere");
        assert!(!gs_apply(&mut st, GsKey::Escape).keep);
    }

    #[test]
    fn key_names_parse() {
        assert_eq!(GsKey::parse("text:a b"), Some(GsKey::Text("a b".into())));
        assert_eq!(GsKey::parse("Enter"), Some(GsKey::Enter));
        assert_eq!(GsKey::parse("alt+r"), Some(GsKey::ToggleRegex));
        assert_eq!(GsKey::parse("nope"), None);
    }
}
