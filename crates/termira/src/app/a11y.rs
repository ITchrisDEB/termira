//! Accessibility: publishes the state of the active tab's terminals to screen readers (AT-SPI, crate `termira-a11y`).
//! The server starts according to `general.accessibility`: `auto` only if the desktop reports an active screen reader
//! (checked every 15 s, so a reader started after us is picked up), `always`, or `never`.

use std::time::{Duration, Instant};

use termira_a11y::atspi::{PaneSnap, Snapshot, UiNode, UiRole};
use termira_config::AccessibilityMode;

use super::App;
use crate::ui::{Cmd, Hit, Overlay};

const PUBLISH_EVERY: Duration = Duration::from_millis(150);
const RETRY_EVERY: Duration = Duration::from_secs(15);
/// Scrollback lines exposed in front of the screen (bounds the text, and so the memory, sent to the screen reader).
const SCROLLBACK_LINES: usize = 2000;

// Identifiers of the drawn elements (stable while the element exists, see `UiNode::id`).
const UI_TAB_LIST: u64 = 1;
const UI_TAB: u64 = 100;
const UI_STATUS_BAR: u64 = 2;
/// Clickable parts of the status bar: this id plus the index of the variable in `template::VARIABLES`.
const UI_STATUS_ZONE: u64 = 20_000;
const UI_OVERLAY: u64 = 10_000;
const UI_ENTRY: u64 = 10_100;
const UI_SUB_ENTRY: u64 = 10_600;
/// Entries of a list exposed at most (a palette can hold thousands of lines).
const UI_MAX_ENTRIES: usize = 60;

/// The text lines a screen reader sees: the last `SCROLLBACK_LINES` of scrollback, then the screen, one string per grid
/// row (trailing blanks trimmed, trailing empty rows dropped). Returns them with the index of the first screen row.
/// The reader's text does not move when the user scrolls the view: it always ends with the live screen.
fn a11y_rows<L: termira_term::event::EventListener>(t: &termira_term::Term<L>) -> (Vec<String>, usize) {
    use termira_term::grid::Dimensions;
    use termira_term::index::{Column, Line, Point};
    let top = t.history_size().min(SCROLLBACK_LINES);
    let last = t.last_column();
    let mut rows: Vec<String> = (-(top as i32)..t.screen_lines() as i32)
        .map(|l| t.bounds_to_string(Point::new(Line(l), Column(0)), Point::new(Line(l), last)).trim_end().to_string())
        .collect();
    while rows.len() > top + 1 && rows.last().is_some_and(|l| l.is_empty()) {
        rows.pop();
    }
    (rows, top)
}

/// Smallest rectangle that holds all `rects` (zero rectangles, not drawn, are ignored).
fn union_rect(rects: &[(i32, i32, i32, i32)]) -> (i32, i32, i32, i32) {
    let mut it = rects.iter().filter(|r| r.2 > 0 && r.3 > 0);
    let Some(first) = it.next() else { return (0, 0, 0, 0) };
    let (mut x0, mut y0, mut x1, mut y1) = (first.0, first.1, first.0 + first.2, first.1 + first.3);
    for r in it {
        x0 = x0.min(r.0);
        y0 = y0.min(r.1);
        x1 = x1.max(r.0 + r.2);
        y1 = y1.max(r.1 + r.3);
    }
    (x0, y0, x1 - x0, y1 - y0)
}

impl App {
    /// Call on every wakeup; returns the time of the next useful wakeup.
    pub(crate) fn a11y_tick(&mut self, now: Instant) -> Option<Instant> {
        let mode = self.cfg.general.accessibility;
        // Accessibility is exposed only by the first window of the process (one AT-SPI server per application).
        if mode == AccessibilityMode::Never || self.window_index != 0 {
            self.a11y = None;
            return None;
        }
        if self.a11y.is_none() {
            if now < self.a11y_next {
                return Some(self.a11y_next);
            }
            self.a11y_next = now + RETRY_EVERY;
            let wanted = mode == AccessibilityMode::Always || termira_a11y::server::screen_reader_active();
            if wanted {
                match termira_a11y::server::start(self.a11y_snapshot()) {
                    Ok(h) => self.a11y = Some(h),
                    Err(e) => eprintln!("termira: accessibility unavailable ({e})"),
                }
            }
            if self.a11y.is_none() {
                return Some(self.a11y_next);
            }
        }
        self.a11y_apply_requests();
        if now >= self.a11y_last + PUBLISH_EVERY {
            self.a11y_last = now;
            let snap = self.a11y_frozen(self.a11y_snapshot());
            self.a11y_prev = snap.clone();
            if let Some(h) = &self.a11y {
                h.update(snap);
            }
        }
        Some(self.a11y_last + PUBLISH_EVERY)
    }

    /// OSC 200 (spec #13666): a paused pane keeps the text and caret last published, so the screen reader hears
    /// nothing of the incoming output until OSC 201 or a key press.
    fn a11y_frozen(&self, mut snap: Snapshot) -> Snapshot {
        for p in &mut snap.panes {
            let paused = self.panes.get(&p.id).is_some_and(|x| x.session.term().sr_paused);
            if paused && let Some(old) = self.a11y_prev.panes.iter().find(|q| q.id == p.id) {
                p.text = old.text.clone();
                p.caret = old.caret;
                p.selection = old.selection;
            }
        }
        snap
    }

    /// The state of the visible terminals as AT-SPI describes it.
    pub(crate) fn a11y_snapshot(&self) -> Snapshot {
        let (cw, ch) = self.painter.as_ref().map(|p| (p.cw as i32, p.ch as i32)).unwrap_or((8, 16));
        let size = self.window.as_ref().map(|w| w.inner_size()).map(|s| (s.width as i32, s.height as i32)).unwrap_or((0, 0));
        let focus = self.focused_id();
        let ids = self.ws.tabs.get(self.ws.active).map(|t| t.panes()).unwrap_or_default();
        let mut panes = Vec::new();
        for id in ids {
            let (Some(pane), Some((_, content))) = (self.panes.get(&id), self.pane_boxes.get(&id)) else { continue };
            let (lines, top, row, col) = {
                let t = pane.session.term();
                let c = t.grid().cursor.point;
                let (lines, top) = a11y_rows(&t);
                (lines, top, top + c.line.0.max(0) as usize, c.column.0)
            };
            let mut lines = lines;
            // The text drops trailing blank lines: restore them up to the cursor line.
            while lines.len() <= row {
                lines.push(String::new());
            }
            let offset = |row: usize, col: usize| -> usize { lines.iter().take(row).map(|l| l.chars().count() + 1).sum::<usize>() + col.min(lines[row].chars().count()) };
            let caret = offset(row, col);
            // Selection (grid lines, negative in the scrollback), as offsets into `text`.
            let selection = {
                let t = pane.session.term();
                t.selection.as_ref().and_then(|s| s.to_range(&t)).map(|r| {
                    let at = |line: i32, col: usize| -> usize {
                        let row = (line + top as i32).max(0) as usize;
                        if row >= lines.len() { lines.iter().map(|l| l.chars().count() + 1).sum::<usize>().saturating_sub(1) } else { offset(row, col) }
                    };
                    let start = at(r.start.line.0, r.start.column.0);
                    (start, at(r.end.line.0, r.end.column.0 + 1).max(start))
                })
            };
            panes.push(PaneSnap {
                id,
                name: self.display_title(id),
                text: lines.join("\n"),
                caret,
                focused: focus == Some(id),
                selection,
                top_line: top,
                rect: (content.x, content.y, content.w, content.h),
            });
        }
        Snapshot {
            app_name: "termira".into(),
            version: env!("CARGO_PKG_VERSION").into(),
            window_title: self.compose_title(),
            window_active: self.focused,
            window: (0, 0, size.0, size.1),
            cell: (cw, ch),
            panes,
            ui: self.a11y_ui(),
        }
    }

    /// Rectangle of the drawn element hit by `want`, as `(x, y, w, h)`.
    fn a11y_hit_rect(&self, want: impl Fn(&Hit) -> bool) -> (i32, i32, i32, i32) {
        self.hits.iter().find(|(_, h)| want(h)).map(|(r, _)| (r.x, r.y, r.w, r.h)).unwrap_or((0, 0, 0, 0))
    }

    /// The drawn interface as AT-SPI sees it: the tab bar and the open overlay (menu, list, prompt, message).
    fn a11y_ui(&self) -> Vec<UiNode> {
        let mut out = Vec::new();
        let node = |id: u64, parent: Option<u64>, role: UiRole, name: String| UiNode {
            id,
            parent,
            role,
            name,
            description: String::new(),
            selected: false,
            checked: false,
            expanded: None,
            focused: false,
            activatable: false,
            rect: (0, 0, 0, 0),
        };
        // Tab bar.
        if self.tab_bar_visible() {
            let mut list = node(UI_TAB_LIST, None, UiRole::TabList, "Tabs".into());
            let mut rects = Vec::new();
            for (i, t) in self.ws.tabs.iter().enumerate() {
                let r = self.a11y_hit_rect(|h| *h == Hit::Tab(i));
                rects.push(r);
                out.push(UiNode {
                    selected: i == self.ws.active,
                    activatable: true,
                    rect: r,
                    description: format!("{} pane(s)", t.root.count()),
                    ..node(UI_TAB + i as u64, Some(UI_TAB_LIST), UiRole::Tab, self.tab_label(t))
                });
            }
            list.rect = union_rect(&rects);
            out.insert(0, list);
        }
        // Status bar: the text last drawn.
        if self.status_area.h > 0 {
            let a = self.status_area;
            let (l, r) = &self.status_shown;
            let text = [l.as_str(), r.as_str()].iter().filter(|t| !t.is_empty()).copied().collect::<Vec<_>>().join(" — ");
            out.push(UiNode { rect: (a.x, a.y, a.w, a.h), ..node(UI_STATUS_BAR, None, UiRole::StatusBar, text) });
            // Its clickable variables, as buttons named after their text.
            let ((lt, ls), (rt, rs)) = self.status_line();
            let mut seen = std::collections::HashSet::new();
            for (text, spans) in [(&lt, &ls), (&rt, &rs)] {
                for s in spans {
                    let Some(i) = termira_config::template::VARIABLES.iter().position(|(n, _)| *n == s.name) else { continue };
                    if !seen.insert(i) {
                        continue;
                    }
                    let r = self.a11y_hit_rect(|h| *h == Hit::StatusVar(i));
                    if r.2 == 0 {
                        continue; // not clickable, or not shown
                    }
                    let label: String = text.chars().skip(s.start).take(s.end - s.start).collect();
                    let action = self.cfg.window.status_bar.on_click.get(s.name).cloned().unwrap_or_default();
                    out.push(UiNode { activatable: true, rect: r, description: action, ..node(UI_STATUS_ZONE + i as u64, Some(UI_STATUS_BAR), UiRole::PushButton, label) });
                }
            }
        }
        // The open overlay.
        match &self.overlay {
            Overlay::Menu { items, sel, open, sub_sel, .. } => {
                let mut rects = Vec::new();
                let mut menu = node(UI_OVERLAY, None, UiRole::Menu, "Context menu".into());
                let mut entries = Vec::new();
                for (i, it) in items.iter().enumerate() {
                    let id = UI_ENTRY + i as u64;
                    if !it.selectable() {
                        entries.push(node(id, Some(UI_OVERLAY), UiRole::Separator, String::new()));
                        continue;
                    }
                    let r = self.a11y_hit_rect(|h| *h == Hit::MenuItem(i));
                    rects.push(r);
                    entries.push(UiNode {
                        selected: i == *sel,
                        checked: it.checked == Some(true),
                        expanded: (!it.sub.is_empty()).then_some(*open == Some(i)),
                        focused: i == *sel && open.is_none(),
                        activatable: true,
                        rect: r,
                        description: it.hint.clone(),
                        ..node(id, Some(UI_OVERLAY), if it.checked.is_some() { UiRole::CheckMenuItem } else { UiRole::MenuItem }, it.label.clone())
                    });
                    if *open == Some(i) {
                        for (j, sub) in it.sub.iter().enumerate() {
                            let sid = UI_SUB_ENTRY + j as u64;
                            if !sub.selectable() {
                                entries.push(node(sid, Some(id), UiRole::Separator, String::new()));
                                continue;
                            }
                            let r = self.a11y_hit_rect(|h| *h == Hit::SubItem(j));
                            rects.push(r);
                            entries.push(UiNode {
                                selected: j == *sub_sel,
                                checked: sub.checked == Some(true),
                                focused: j == *sub_sel,
                                activatable: true,
                                rect: r,
                                description: sub.hint.clone(),
                                ..node(sid, Some(id), if sub.checked.is_some() { UiRole::CheckMenuItem } else { UiRole::MenuItem }, sub.label.clone())
                            });
                        }
                    }
                }
                menu.rect = union_rect(&rects);
                out.push(menu);
                out.extend(entries);
            }
            Overlay::Palette { title, query, items, filtered, sel } => {
                let mut rects = Vec::new();
                let first = sel.saturating_sub(UI_MAX_ENTRIES / 2).min(filtered.len().saturating_sub(UI_MAX_ENTRIES));
                let mut entries = Vec::new();
                for (row, idx) in filtered.iter().enumerate().skip(first).take(UI_MAX_ENTRIES) {
                    let it = &items[*idx];
                    let r = self.a11y_hit_rect(|h| *h == Hit::PaletteItem(row));
                    rects.push(r);
                    entries.push(UiNode {
                        selected: row == *sel,
                        focused: row == *sel,
                        activatable: it.cmd.is_some(),
                        rect: r,
                        description: it.hint.clone(),
                        ..node(UI_ENTRY + row as u64, Some(UI_OVERLAY), UiRole::ListItem, it.label.clone())
                    });
                }
                out.push(UiNode { description: format!("search: {query}"), rect: union_rect(&rects), ..node(UI_OVERLAY, None, UiRole::List, title.clone()) });
                out.extend(entries);
            }
            Overlay::Prompt { label, text, .. } => {
                out.push(UiNode { description: text.clone(), focused: true, ..node(UI_OVERLAY, None, UiRole::Prompt, label.clone()) });
            }
            // A confirmation is read, never answered through accessibility: the host answers with the keyboard.
            Overlay::Confirm { message, .. } => {
                let mut lines = message.lines();
                let head = lines.next().unwrap_or_default().to_string();
                out.push(UiNode { description: lines.filter(|l| !l.is_empty()).collect::<Vec<_>>().join(" "), focused: true, ..node(UI_OVERLAY, None, UiRole::Alert, head) });
            }
            Overlay::Message { text, .. } => {
                out.push(node(UI_OVERLAY, None, UiRole::Alert, text.clone()));
            }
            _ => {}
        }
        out
    }

    /// `Action.DoAction` from a screen reader on a drawn element: what a click would do.
    fn a11y_activate(&mut self, id: u64) {
        if let Some((name, _)) = id.checked_sub(UI_STATUS_ZONE).and_then(|i| termira_config::template::VARIABLES.get(i as usize)) {
            self.status_click(name);
            return;
        }
        if (UI_TAB..UI_OVERLAY).contains(&id) {
            let i = (id - UI_TAB) as usize;
            if i < self.ws.tabs.len() {
                self.run_cmd(Cmd::GotoTab(i));
            }
            return;
        }
        match std::mem::replace(&mut self.overlay, Overlay::None) {
            Overlay::Menu { items, sel, x, y, open, sub_sel } => {
                let sub_row = id.checked_sub(UI_SUB_ENTRY).map(|j| j as usize);
                let row = id.checked_sub(UI_ENTRY).map(|i| i as usize).filter(|i| *i < items.len());
                if let (Some(o), Some(j)) = (open, sub_row) {
                    if let Some(c) = items.get(o).and_then(|it| it.sub.get(j)).and_then(|s| s.cmd.clone()) {
                        self.run_cmd(c);
                        return;
                    }
                } else if let Some(i) = row.filter(|i| items[*i].selectable()) {
                    if !items[i].sub.is_empty() {
                        let first = items[i].sub.iter().position(|s| s.selectable()).unwrap_or(0);
                        self.overlay = Overlay::Menu { items, sel: i, x, y, open: Some(i), sub_sel: first };
                        return;
                    }
                    if let Some(c) = items[i].cmd.clone() {
                        self.run_cmd(c);
                        return;
                    }
                }
                self.overlay = Overlay::Menu { items, sel, x, y, open, sub_sel };
            }
            Overlay::Palette { title, query, items, filtered, sel } => {
                let row = id.checked_sub(UI_ENTRY).map(|i| i as usize);
                match row.and_then(|r| filtered.get(r)).and_then(|k| items[*k].cmd.clone()) {
                    Some(c) => self.run_cmd(c),
                    None => self.overlay = Overlay::Palette { title, query, items, filtered, sel },
                }
            }
            other => self.overlay = other,
        }
    }

    /// Applies screen-reader requests: focus a pane, select text.
    fn a11y_apply_requests(&mut self) {
        use termira_a11y::atspi::Request;
        let reqs = self.a11y.as_ref().map(|h| h.take_requests()).unwrap_or_default();
        // Nothing asked: no redraw (an unconditional one looped redraw → about_to_wait → redraw at full CPU).
        if reqs.is_empty() {
            return;
        }
        for r in reqs {
            match r {
                Request::Focus(id) => self.focus_pane(id),
                Request::Activate(id) => self.a11y_activate(id),
                Request::ClearSelection(id) => {
                    if let Some(p) = self.panes.get(&id) {
                        p.session.term().selection = None;
                    }
                }
                Request::Select { pane, start, end } => {
                    let Some(p) = self.panes.get(&pane) else { continue };
                    let (rows, top) = a11y_rows(&p.session.term());
                    let at = |off: usize| -> (i32, usize) {
                        let mut left = off;
                        for (row, l) in rows.iter().enumerate() {
                            let n = l.chars().count();
                            if left <= n {
                                return (row as i32 - top as i32, left);
                            }
                            left -= n + 1;
                        }
                        (rows.len() as i32 - 1 - top as i32, 0)
                    };
                    if end <= start {
                        continue;
                    }
                    let ((r0, c0), (r1, c1)) = (at(start), at(end - 1));
                    use termira_term::index::{Column, Line, Point, Side};
                    use termira_term::selection::{Selection, SelectionType};
                    let mut sel = Selection::new(SelectionType::Simple, Point::new(Line(r0), Column(c0)), Side::Left);
                    sel.update(Point::new(Line(r1), Column(c1)), Side::Right);
                    p.session.term().selection = Some(sel);
                }
            }
        }
        self.request_redraw();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use termira_term::event::VoidListener;
    use termira_term::grid::Dimensions;
    use termira_term::term::{Config, Term};
    use termira_term::vte::ansi::{Processor, StdSyncHandler};

    struct Sz(usize, usize);
    impl Dimensions for Sz {
        fn total_lines(&self) -> usize {
            self.1
        }
        fn screen_lines(&self) -> usize {
            self.1
        }
        fn columns(&self) -> usize {
            self.0
        }
    }

    fn fed(rows: usize, n: usize) -> Term<VoidListener> {
        let mut t = Term::new(Config::default(), &Sz(20, rows), VoidListener);
        let mut pr: Processor<StdSyncHandler> = Processor::new();
        for i in 0..n {
            pr.advance(&mut t, format!("line {i}\r\n").as_bytes());
        }
        t
    }

    #[test]
    fn rows_cover_scrollback_then_screen() {
        let t = fed(4, 10);
        let (rows, top) = a11y_rows(&t);
        assert_eq!(top, t.history_size());
        assert_eq!(rows[0], "line 0");
        assert_eq!(rows[top - 1], format!("line {}", top - 1));
        assert!(rows.len() <= top + 4 && rows.len() > top, "trailing blank screen rows are dropped");
        assert!(rows.iter().take(10).all(|l| l.starts_with("line")));
    }

    #[test]
    fn scrollback_is_bounded() {
        let t = fed(4, SCROLLBACK_LINES + 500);
        assert!(t.history_size() > SCROLLBACK_LINES);
        let (rows, top) = a11y_rows(&t);
        assert_eq!(top, SCROLLBACK_LINES);
        assert!(rows.len() <= SCROLLBACK_LINES + 4);
        // The oldest exposed line is the one SCROLLBACK_LINES above the screen, not line 0.
        let first = t.history_size() - SCROLLBACK_LINES;
        assert_eq!(rows[0], format!("line {first}"));
    }

    #[test]
    fn the_union_of_rectangles_ignores_the_ones_not_drawn() {
        assert_eq!(union_rect(&[]), (0, 0, 0, 0));
        assert_eq!(union_rect(&[(0, 0, 0, 0)]), (0, 0, 0, 0));
        assert_eq!(union_rect(&[(10, 20, 30, 10), (0, 0, 0, 0), (50, 40, 10, 10)]), (10, 20, 50, 30));
    }
}
