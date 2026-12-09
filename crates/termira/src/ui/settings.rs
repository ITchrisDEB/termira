//! Settings window: pages on the left (sections of the configuration, each profile, themes, shortcuts), the settings of the
//! page on the right with a control per kind (check box, choice, number, text), a search field, and the help of the selected
//! setting at the bottom. Everything works with the mouse and the keyboard. The logic (rows, writing) is in `app/settings.rs`.

use std::cell::Cell;

use super::{Chrome, Cmd, Hit, WHITE, panel};
use crate::render::{Frame, Painter, Px};

/// How a setting is changed.
#[derive(Debug, Clone, PartialEq)]
pub enum RowKind {
    /// Check box.
    Bool(bool),
    /// One value from a list (‹ › step through it, a click on the value opens the list).
    Choice(Vec<String>),
    /// Number with its bounds and step (‹ › add or remove a step, Enter types a value).
    Num { int: bool, min: f64, max: f64, step: f64 },
    /// Free text, typed in a prompt.
    Text,
    /// Entry that runs a command (new profile, shortcuts, open the file…).
    Button(Cmd),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    /// Dotted key (empty for a button).
    pub key: String,
    pub label: String,
    /// Sub-heading drawn above the first row of a run that shares it.
    pub section: String,
    pub value: String,
    pub default: String,
    /// Set in the file (otherwise the default applies).
    pub modified: bool,
    pub help: String,
    pub kind: RowKind,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Page {
    pub title: String,
    pub rows: Vec<Row>,
}

#[derive(Debug, Clone)]
pub struct SettingsState {
    pub pages: Vec<Page>,
    pub page: usize,
    /// Selected row among the visible ones.
    pub sel: usize,
    /// First visible row.
    pub scroll: usize,
    /// Search text: when not empty, the rows of every page that contain it are shown instead of the page.
    pub query: String,
    /// Last result (saved, invalid value…).
    pub status: String,
    /// Lines (row or section heading) that fit in the list, measured at the last drawing.
    pub capacity: Cell<usize>,
    /// Slider being dragged: its track (the value follows the pointer, written once on release).
    pub slider: Option<Px>,
}

/// Bounds and step of a row drawn as a slider: decimals between 0 and 1 (opacities, weights, dimming).
pub fn slider_of(kind: &RowKind) -> Option<(f64, f64)> {
    match *kind {
        RowKind::Num { int: false, min, max, .. } if min >= 0.0 && max <= 1.0 && max > min => Some((min, max)),
        _ => None,
    }
}

/// Value under the pointer at `x` on a slider track, rounded to the hundredth.
pub fn slider_value(track: Px, x: f32, min: f64, max: f64) -> f64 {
    let t = ((x - track.x as f32) / track.w.max(1) as f32).clamp(0.0, 1.0) as f64;
    ((min + t * (max - min)) * 100.0).round() / 100.0
}

/// Text of a slider value: a percentage for 0..1.
pub fn slider_text(v: f64, min: f64, max: f64) -> String {
    if min == 0.0 && max == 1.0 { format!("{:.0} %", v * 100.0) } else { format!("{v:.2}") }
}

impl SettingsState {
    pub fn new(pages: Vec<Page>) -> SettingsState {
        SettingsState { pages, page: 0, sel: 0, scroll: 0, query: String::new(), status: String::new(), capacity: Cell::new(12), slider: None }
    }

    /// Visible rows as (page, row): the page, or the search results across every page.
    pub fn visible(&self) -> Vec<(usize, usize)> {
        let q = self.query.trim().to_lowercase();
        if q.is_empty() {
            return (0..self.pages.get(self.page).map_or(0, |p| p.rows.len())).map(|r| (self.page, r)).collect();
        }
        let mut out = Vec::new();
        for (pi, p) in self.pages.iter().enumerate() {
            for (ri, r) in p.rows.iter().enumerate() {
                let hay = format!("{} {} {} {}", r.label, r.key, r.help, p.title).to_lowercase();
                if q.split_whitespace().all(|w| hay.contains(w)) {
                    out.push((pi, ri));
                }
            }
        }
        out
    }

    pub fn row(&self, vis: usize) -> Option<&Row> {
        let (p, r) = *self.visible().get(vis)?;
        self.pages.get(p)?.rows.get(r)
    }

    pub fn selected(&self) -> Option<&Row> {
        self.row(self.sel)
    }

    /// Moves the selection by `d` rows and keeps it on screen.
    pub fn move_sel(&mut self, d: i32) {
        let n = self.visible().len();
        if n == 0 {
            self.sel = 0;
            return;
        }
        self.sel = (self.sel as i64 + d as i64).clamp(0, n as i64 - 1) as usize;
        self.follow();
    }

    /// Section heading shared by a run of rows: the row's section on a page, the page title in the search results.
    fn section_of(&self, (pi, ri): (usize, usize)) -> (usize, &str) {
        if self.query.trim().is_empty() { (pi, self.pages[pi].rows[ri].section.as_str()) } else { (pi, self.pages[pi].title.as_str()) }
    }

    /// Does the visible row `vis[upto]` fit on screen when the list starts at `start`? Counts the section headings drawn
    /// above runs of rows, exactly as `draw` does (a heading is always drawn above the first row shown).
    fn fits(&self, vis: &[(usize, usize)], start: usize, upto: usize) -> bool {
        let cap = self.capacity.get().max(2);
        let mut used = 0;
        let mut last: Option<(usize, &str)> = None;
        for &v in &vis[start..=upto] {
            let s = self.section_of(v);
            used += if !s.1.is_empty() && last != Some(s) { 2 } else { 1 };
            last = Some(s);
        }
        used <= cap
    }

    /// Scroll so that the selection is visible, headings included.
    pub fn follow(&mut self) {
        let vis = self.visible();
        if vis.is_empty() {
            self.scroll = 0;
            return;
        }
        self.sel = self.sel.min(vis.len() - 1);
        if self.sel < self.scroll {
            self.scroll = self.sel;
        }
        while self.scroll < self.sel && !self.fits(&vis, self.scroll, self.sel) {
            self.scroll += 1;
        }
    }

    /// Selects the row of `key` if it is visible (after the pages were rebuilt), and keeps it on screen.
    pub fn select_key(&mut self, key: &str) -> bool {
        if key.is_empty() {
            return false;
        }
        let Some(i) = self.visible().iter().position(|&(p, r)| self.pages[p].rows[r].key == key) else { return false };
        self.sel = i;
        self.follow();
        true
    }

    /// Wheel: scrolls the list without moving the selection.
    pub fn scroll_by(&mut self, d: i32) {
        let n = self.visible().len();
        let cap = self.capacity.get().max(1);
        let max = n.saturating_sub(cap);
        self.scroll = (self.scroll as i64 + d as i64).clamp(0, max as i64) as usize;
    }

    pub fn set_page(&mut self, p: usize) {
        if p < self.pages.len() {
            self.page = p;
            self.query.clear();
            // A message about another page's setting would read as if it were about this one.
            self.status.clear();
            self.sel = 0;
            self.scroll = 0;
        }
    }
}

/// Text shown for the control of a row.
fn control_text(r: &Row) -> String {
    match &r.kind {
        RowKind::Bool(on) => if *on { "[✓]".into() } else { "[ ]".into() },
        RowKind::Choice(_) | RowKind::Num { .. } => r.value.clone(),
        RowKind::Text => if r.value.is_empty() { "(empty) ✎".into() } else { format!("{} ✎", r.value) },
        RowKind::Button(_) if r.value.is_empty() => "›".into(),
        RowKind::Button(_) => format!("{} ›", r.value),
    }
}

pub fn draw(f: &mut Frame, p: &mut Painter, c: &Chrome, win: Px, st: &SettingsState, hits: &mut Vec<(Px, Hit)>) {
    let lh = p.ui_ch as i32 + 8;
    let cw = p.ui_cw as i32;
    let w = (win.w - 40).clamp(320, cw * 120);
    let h = (win.h - 40).clamp(lh * 8, lh * 40);
    let r = Px::new((win.w - w) / 2, ((win.h - h) / 2).max(0), w, h);
    panel(f, c, r);
    // Header: title, search field, close button.
    let title = "Settings";
    p.text(f, r.x + 12, r.y + 6, title, c.accent, r);
    let close = Px::new(r.x + r.w - lh - 4, r.y + 2, lh, lh);
    p.text(f, close.x + (lh - cw) / 2, close.y + 4, "✕", c.fg, close);
    hits.push((close, Hit::SettingsClose));
    let sx = r.x + 24 + p.text_width(title);
    let search = Px::new(sx, r.y + 4, (close.x - sx - 12).max(cw * 10), lh - 4);
    f.fill(search, c.bg, 255);
    f.outline(search, c.border, 255);
    hits.push((search, Hit::SettingsSearch));
    let shown = if st.query.is_empty() { "Type to search every setting…".to_string() } else { format!("{}▏", st.query) };
    p.text(f, search.x + 8, search.y + 2, &p.fit(&shown, search.w - 16), if st.query.is_empty() { c.muted } else { c.fg }, search);
    let top = r.y + lh + 6;
    f.fill(Px::new(r.x + 6, top - 2, r.w - 12, 1), c.border, 255);
    // Footer: help of the selected setting, status, keys.
    let foot_h = lh * 3;
    let foot = Px::new(r.x + 6, r.y + r.h - foot_h - 4, r.w - 12, foot_h);
    f.fill(Px::new(foot.x, foot.y - 2, foot.w, 1), c.border, 255);
    // Pages.
    let side_w = (cw * 24).min(r.w / 3);
    let side = Px::new(r.x + 4, top, side_w, foot.y - top - 4);
    for (i, pg) in st.pages.iter().enumerate() {
        let row = Px::new(side.x, side.y + i as i32 * lh, side.w, lh);
        if row.y + row.h > side.y + side.h {
            break;
        }
        let on = i == st.page && st.query.is_empty();
        if on {
            f.fill(row, c.accent, 255);
        }
        p.text(f, row.x + 8, row.y + 4, &p.fit(&pg.title, row.w - 12), if on { WHITE } else { c.fg }, row);
        hits.push((row, Hit::SettingsPage(i)));
    }
    f.fill(Px::new(side.x + side.w + 2, top, 1, side.h), c.border, 255);
    // Rows.
    // The last line stays free for the « 1–18 of 27 » counter, so it never covers a row.
    let list = Px::new(side.x + side.w + 8, top, r.x + r.w - (side.x + side.w + 8) - 8, side.h - lh);
    let vis = st.visible();
    let ctrl_w = (list.w * 2 / 5).clamp(cw * 12, cw * 40);
    let mut y = list.y;
    let mut last_section: Option<(usize, &str)> = None;
    let mut fitted = 0;
    let start = st.scroll.min(vis.len().saturating_sub(1));
    st.capacity.set(((list.h / lh).max(2)) as usize);
    for (vi, (pi, ri)) in vis.iter().enumerate().skip(start) {
        let row = &st.pages[*pi].rows[*ri];
        let section = st.section_of((*pi, *ri));
        let heading = !section.1.is_empty() && last_section != Some(section);
        let need = if heading { lh * 2 } else { lh };
        if y + need > list.y + list.h {
            break;
        }
        if heading {
            p.text(f, list.x + 4, y + 6, section.1, c.accent, list);
            y += lh;
        }
        last_section = Some(section);
        let line = Px::new(list.x, y, list.w, lh);
        let on = vi == st.sel;
        if on {
            f.fill(line, c.bar, 255);
            f.fill(Px::new(line.x, line.y, 3, line.h), c.accent, 255);
        }
        let mark = if row.modified { "●" } else { " " };
        let reset_w = cw * 3;
        let label_w = list.w - ctrl_w - reset_w - 16;
        p.text(f, line.x + 8, line.y + 4, mark, c.accent, line);
        p.text(f, line.x + 8 + cw * 2, line.y + 4, &p.fit(&row.label, label_w - cw * 2), c.fg, line);
        // Control.
        let ctrl = Px::new(line.x + list.w - ctrl_w - reset_w - 8, line.y + 2, ctrl_w, lh - 4);
        let txt = p.fit(&control_text(row), ctrl.w - 8);
        match &row.kind {
            k if slider_of(k).is_some() => {
                let (min, max) = slider_of(k).unwrap_or((0.0, 1.0));
                let v = row.value.parse::<f64>().or_else(|_| row.default.parse::<f64>()).unwrap_or(max).clamp(min, max);
                let label = slider_text(v, min, max);
                let val_w = cw * 6;
                let track = Px::new(ctrl.x + cw, ctrl.y, (ctrl.w - val_w - cw * 2).max(cw * 4), ctrl.h);
                let mid = track.y + track.h / 2;
                let fill = ((v - min) / (max - min) * track.w as f64).round() as i32;
                f.fill(Px::new(track.x, mid - 2, track.w, 4), c.border, 255);
                f.fill(Px::new(track.x, mid - 2, fill, 4), c.accent, 255);
                let knob = Px::new(track.x + fill - 4, track.y + 2, 8, track.h - 4);
                f.fill(knob, c.accent, 255);
                f.outline(knob, c.fg, 255);
                let tw = p.text_width(&label);
                p.text(f, ctrl.x + ctrl.w - tw - 4, ctrl.y + 2, &label, c.fg, ctrl);
                // A little wider than the track so the ends are easy to reach.
                hits.push((Px::new(track.x - cw, ctrl.y, track.w + cw * 2, ctrl.h), Hit::SettingsSlider(vi, track)));
            }
            RowKind::Choice(_) | RowKind::Num { .. } => {
                f.fill(ctrl, c.bg, 255);
                f.outline(ctrl, c.border, 255);
                let arrow = cw * 3;
                hits.push((Px::new(ctrl.x, ctrl.y, arrow, ctrl.h), Hit::SettingsPrev(vi)));
                hits.push((Px::new(ctrl.x + ctrl.w - arrow, ctrl.y, arrow, ctrl.h), Hit::SettingsNext(vi)));
                hits.push((Px::new(ctrl.x + arrow, ctrl.y, ctrl.w - arrow * 2, ctrl.h), Hit::SettingsValue(vi)));
                // The arrows sit at the edges, on their click areas; the value is in the middle.
                p.text(f, ctrl.x + cw, ctrl.y + 2, "‹", c.accent, ctrl);
                p.text(f, ctrl.x + ctrl.w - cw * 2, ctrl.y + 2, "›", c.accent, ctrl);
                let v = p.fit(&row.value, ctrl.w - arrow * 2 - 4);
                let tw = p.text_width(&v);
                p.text(f, ctrl.x + (ctrl.w - tw) / 2, ctrl.y + 2, &v, c.fg, ctrl);
            }
            RowKind::Bool(_) => {
                hits.push((ctrl, Hit::SettingsValue(vi)));
                p.text(f, ctrl.x + 4, ctrl.y + 2, &txt, c.fg, ctrl);
            }
            RowKind::Text => {
                f.fill(ctrl, c.bg, 255);
                f.outline(ctrl, c.border, 255);
                hits.push((ctrl, Hit::SettingsValue(vi)));
                p.text(f, ctrl.x + 6, ctrl.y + 2, &txt, c.fg, ctrl);
            }
            RowKind::Button(_) => {
                hits.push((ctrl, Hit::SettingsValue(vi)));
                let tw = p.text_width(&txt);
                p.text(f, ctrl.x + ctrl.w - tw - 4, ctrl.y + 2, &txt, c.muted, ctrl);
            }
        }
        if row.modified && !row.key.is_empty() {
            let reset = Px::new(line.x + list.w - reset_w - 4, line.y, reset_w, lh);
            p.text(f, reset.x + cw / 2, reset.y + 4, "↺", c.muted, reset);
            hits.push((reset, Hit::SettingsReset(vi)));
        }
        // Last: the controls above win over the whole line (the first rectangle found is the one clicked).
        hits.push((line, Hit::SettingsRow(vi)));
        y += lh;
        fitted += 1;
    }
    if vis.is_empty() {
        p.text(f, list.x + 8, list.y + 6, "No setting matches", c.muted, list);
    } else if vis.len() > fitted {
        let info = format!("{}–{} of {}", start + 1, start + fitted, vis.len());
        let iw = p.text_width(&info);
        let below = Px::new(list.x, list.y + list.h, list.w, lh);
        p.text(f, below.x + below.w - iw - 6, below.y + 4, &info, c.muted, below);
    }
    // Footer content.
    if let Some(row) = st.selected() {
        let mut line1 = row.help.clone();
        if !row.key.is_empty() {
            line1 = format!("{} — {}", row.key, line1);
        }
        p.text(f, foot.x + 6, foot.y + 4, &p.fit(&line1, foot.w - 12), c.fg, foot);
        let mut line2 = String::new();
        if !row.key.is_empty() {
            line2 = format!("default: {}", if row.default.is_empty() { "(none)" } else { &row.default });
            if slider_of(&row.kind).is_some() {
                line2.push_str("   drag the slider, or ←→");
            } else if let RowKind::Num { min, max, .. } = row.kind {
                line2.push_str(&format!("   range: {min} … {max}"));
            }
        }
        if !st.status.is_empty() {
            let joined = if line2.is_empty() { st.status.clone() } else { format!("{line2}   ·   {}", st.status) };
            if p.text_width(&joined) <= foot.w - 12 {
                line2 = joined;
            } else {
                // Too long for the line: the status takes the two lines (the key reminder comes back with the next action).
                let lines = super::wrap_text(p, &st.status, foot.w - 12);
                let (a, b) = if line2.is_empty() || lines.len() > 1 {
                    (lines.first().cloned().unwrap_or_default(), lines.get(1).cloned().unwrap_or_default())
                } else {
                    (line2.clone(), lines[0].clone())
                };
                p.text(f, foot.x + 6, foot.y + 4 + lh - 4, &a, c.muted, foot);
                p.text(f, foot.x + 6, foot.y + 4 + (lh - 4) * 2, &b, c.accent, foot);
                hits.push((r, Hit::SettingsPanel));
                return;
            }
        }
        p.text(f, foot.x + 6, foot.y + 4 + lh - 4, &p.fit(&line2, foot.w - 12), c.muted, foot);
    }
    let keys = "↑↓ select · ←→ change · Enter edit/toggle · Del reset · Tab/PgUp/PgDn page · type to search · Esc close";
    p.text(f, foot.x + 6, foot.y + 4 + (lh - 4) * 2, &p.fit(keys, foot.w - 12), c.muted, foot);
    // Last: a click inside the window but on no control keeps it open (only a click outside closes it).
    hits.push((r, Hit::SettingsPanel));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(key: &str, section: &str) -> Row {
        Row { key: key.into(), label: key.into(), section: section.into(), value: String::new(), default: String::new(), modified: false, help: format!("help of {key}"), kind: RowKind::Text }
    }

    fn state() -> SettingsState {
        SettingsState::new(vec![
            Page { title: "General".into(), rows: vec![row("general.socket", "general"), row("agents.enabled", "agents")] },
            Page { title: "Profile default".into(), rows: vec![row("profiles.default.font_size", ""), row("profiles.default.scrollback_lines", "")] },
        ])
    }

    #[test]
    fn a_page_shows_its_rows_and_the_search_every_page() {
        let mut s = state();
        assert_eq!(s.visible(), vec![(0, 0), (0, 1)]);
        s.query = "scrollback".into();
        assert_eq!(s.visible(), vec![(1, 1)]);
        s.query = "font size".into();
        assert_eq!(s.visible(), vec![(1, 0)], "every word must be found");
        s.query = "Profile".into();
        assert_eq!(s.visible().len(), 2, "the page title is searched too");
    }

    /// Section headings take a line each: the selected row is never pushed below the list (it was, entering a section).
    #[test]
    fn the_selection_stays_visible_with_section_headings() {
        let rows: Vec<Row> = (0..12).map(|i| row(&format!("k{i}"), &format!("s{}", i / 2))).collect();
        let mut s = SettingsState::new(vec![Page { title: "P".into(), rows }]);
        s.capacity.set(6);
        for _ in 0..11 {
            s.move_sel(1);
            assert!(s.fits(&s.visible(), s.scroll, s.sel), "row {} hidden (scroll {})", s.sel, s.scroll);
        }
        s.move_sel(-(i32::MAX / 2));
        assert_eq!((s.sel, s.scroll), (0, 0));
        s.move_sel(i32::MAX / 2);
        assert!(s.fits(&s.visible(), s.scroll, 11), "End shows the last row");
    }

    #[test]
    fn rebuilt_pages_keep_the_selected_setting() {
        let mut s = state();
        s.page = 1;
        assert!(s.select_key("profiles.default.scrollback_lines"));
        assert_eq!(s.sel, 1);
        assert!(!s.select_key("nope") && !s.select_key(""));
    }

    #[test]
    fn selection_and_scrolling_stay_in_bounds() {
        let mut s = state();
        s.capacity.set(1);
        s.move_sel(5);
        assert_eq!((s.sel, s.scroll), (1, 1));
        s.move_sel(-9);
        assert_eq!((s.sel, s.scroll), (0, 0));
        s.capacity.set(1);
        s.scroll_by(10);
        assert_eq!(s.scroll, 1);
        s.status = "x: bad".into();
        s.set_page(1);
        assert!(s.status.is_empty());
        assert_eq!((s.page, s.sel, s.scroll), (1, 0, 0));
        s.set_page(7);
        assert_eq!(s.page, 1, "an unknown page is ignored");
    }
}
