//! Global-search overlay: state (prompt, options, results) and drawing of the list.
//! The logic (search in every pane, validation) is in `app/global_search.rs`.

use termira_term::search::SearchOptions;

use super::{Chrome, panel};
use crate::render::{Frame, Painter, Px};
use termira_config::theme::Rgb;

/// One result: where it is and what it looks like.
#[derive(Debug, Clone, PartialEq)]
pub struct GlobalHit {
    /// Tab position at the time of the search.
    pub tab: usize,
    pub pane: u64,
    /// Absolute line number (`scrolled_total` + grid line): stable if the content scrolls.
    pub abs_row: i64,
    pub col: usize,
    /// Line number from the start of the scrollback (starting at 1), for display.
    pub line_no: i64,
    pub tab_title: String,
    pub pane_title: String,
    /// Excerpt: text before, found text, text after.
    pub before: String,
    pub found: String,
    pub after: String,
}

pub struct GlobalSearchState {
    pub query: String,
    pub opts: SearchOptions,
    pub hits: Vec<GlobalHit>,
    pub sel: usize,
    pub error: Option<String>,
    /// There were more results than the display limit.
    pub truncated: bool,
    pub panes_with_hits: usize,
}

impl GlobalSearchState {
    pub fn new() -> GlobalSearchState {
        GlobalSearchState { query: String::new(), opts: SearchOptions::default(), hits: vec![], sel: 0, error: None, truncated: false, panes_with_hits: 0 }
    }
}

/// Number of results visible at once.
pub const VISIBLE: usize = 14;

pub fn draw(f: &mut Frame, p: &mut Painter, c: &Chrome, win: Px, st: &GlobalSearchState) {
    let lh = p.ui_ch as i32 + 4;
    let w = (win.w - 40).clamp(240, p.ui_cw as i32 * 110);
    let shown = st.hits.len().min(VISIBLE) as i32;
    let h = lh * (shown.max(1) + 3) + 14;
    let r = Px::new((win.w - w) / 2, (win.h / 8).min((win.h - h - 4).max(0)), w, h);
    panel(f, c, r);
    let on = |b: bool| if b { "on" } else { "off" };
    let head = format!("Global search: {}▏", st.query);
    p.text(f, r.x + 10, r.y + 6, &head, c.fg, r);
    let opts = format!("Alt+C case {}   Alt+R regex {}", on(st.opts.case_sensitive), on(st.opts.regex));
    let ow = p.text_width(&opts);
    p.text(f, r.x + r.w - ow - 10, r.y + 6, &opts, c.muted, r);
    f.fill(Px::new(r.x + 6, r.y + lh + 6, r.w - 12, 1), c.border, 255);
    let top = r.y + lh + 10;
    if let Some(e) = &st.error {
        p.text(f, r.x + 10, top + 2, e, c.warn, r);
    } else if st.hits.is_empty() {
        let t = if st.query.is_empty() { "type to search every pane of every tab" } else { "no match" };
        p.text(f, r.x + 10, top + 2, t, c.muted, r);
    }
    let start = st.sel.saturating_sub(VISIBLE - 1).min(st.hits.len().saturating_sub(VISIBLE));
    for (i, hit) in st.hits.iter().enumerate().skip(start).take(VISIBLE) {
        let row = Px::new(r.x + 2, top + (i - start) as i32 * lh, r.w - 4, lh);
        let selected = i == st.sel;
        if selected {
            f.fill(row, c.accent, 255);
        }
        let (fg, dim) = if selected { (Rgb(255, 255, 255), Rgb(225, 225, 225)) } else { (c.fg, c.muted) };
        let label = p.fit(&format!("{} › {} :{}", hit.tab_title, hit.pane_title, hit.line_no), (row.w / 3).max(80));
        let lw = p.text_width(&label);
        p.text(f, row.x + 8, row.y + 2, &label, dim, row);
        let mut x = row.x + 8 + (row.w / 3).max(lw + 12);
        for (part, colour, bg) in [(&hit.before, fg, None), (&hit.found, Rgb(0x10, 0x10, 0x10), Some(Rgb(0xe6, 0xc5, 0x47))), (&hit.after, fg, None)] {
            let room = row.x + row.w - 6 - x;
            if room <= 0 || part.is_empty() {
                continue;
            }
            let t = p.fit(part, room);
            let tw = p.text_width(&t);
            if let Some(b) = bg {
                f.fill(Px::new(x, row.y + 1, tw, lh - 2), b, 255);
            }
            p.text(f, x, row.y + 2, &t, colour, row);
            x += tw;
        }
    }
    let foot = format!(
        "{} result(s) in {} pane(s){}   Up/Down  Enter: go  Esc: close",
        st.hits.len(),
        st.panes_with_hits,
        if st.truncated { " (truncated)" } else { "" }
    );
    p.text(f, r.x + 10, r.y + r.h - lh - 2, &foot, c.muted, r);
}
