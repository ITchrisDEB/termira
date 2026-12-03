//! Search in a pane's scrollback (open, update, navigate).


use termira_term::search::{self, SearchOptions};

use super::{App, SearchState};

impl App {
    pub fn search_open(&mut self) {
        let Some(id) = self.focused_id() else { return };
        if let Some(p) = self.panes.get_mut(&id)
            && p.search.is_none() {
                p.search = Some(SearchState { query: String::new(), opts: SearchOptions::default(), matches: vec![], current: 0, error: None });
            }
        self.request_redraw();
    }

    pub fn search_update(&mut self, id: u64) {
        let Some(p) = self.panes.get_mut(&id) else { return };
        let Some(s) = &mut p.search else { return };
        match search::find_all(&*p.session.term(), &s.query, s.opts) {
            Ok(m) => {
                s.error = None;
                // Start from the match nearest to the bottom of the view (most recent output).
                s.current = m.len().saturating_sub(1);
                s.matches = m;
            }
            Err(e) => {
                s.error = Some(e.to_string());
                s.matches.clear();
            }
        }
        self.search_reveal(id);
    }

    pub fn search_step(&mut self, id: u64, forward: bool) {
        if let Some(s) = self.panes.get_mut(&id).and_then(|p| p.search.as_mut()) {
            let n = s.matches.len();
            if n > 0 {
                s.current = if forward { (s.current + 1) % n } else { (s.current + n - 1) % n };
            }
        }
        self.search_reveal(id);
    }

    pub(super) fn search_reveal(&mut self, id: u64) {
        let Some(p) = self.panes.get(&id) else { return };
        let Some(s) = &p.search else { return };
        if let Some(m) = s.matches.get(s.current) {
            let rows = p.rows as i32;
            let off = p.session.term().grid().display_offset() as i32;
            let line = m.start.line.0;
            if line < -off || line >= -off + rows {
                p.session.scroll_to_line(termira_term::index::Line(line - rows / 2));
            }
        }
        self.request_redraw();
    }

    // ---- actions -----------------------------------------------------------------------
}
