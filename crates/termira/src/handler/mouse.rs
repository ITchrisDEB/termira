//! Mouse: clicks, selection, drag and drop, scrollbars, wheel, reporting to the terminal.

use std::time::{Duration, Instant};

use termira_config::keys::Action;
use termira_layout::Orientation;
use termira_term::grid::Dimensions;
use termira_term::index::Side;
use termira_term::input::{self, Button, MouseEvent, Mods as TMods};
use termira_term::selection::{Selection, SelectionType};
use termira_term::term::TermMode;
use winit::event::{ElementState, MouseButton, MouseScrollDelta};
use winit::window::CursorIcon;

use crate::app::{App, DragKind, SpawnReq};
use crate::render::{self, Px};
use crate::ui::{Hit, Overlay, SearchBtn};

impl App {
    pub(crate) fn pane_at(&self, x: f32, y: f32) -> Option<(u64, bool)> {
        let tab = self.ws.tabs.get(self.ws.active)?;
        // Last first: the floating pane is over the others.
        for id in tab.panes().into_iter().rev() {
            if let Some((t, c)) = self.pane_boxes.get(&id) {
                if t.contains(x, y) && t.h > 0 {
                    return Some((id, true));
                }
                if c.contains(x, y) {
                    return Some((id, false));
                }
            }
        }
        None
    }

    pub(crate) fn hit_at(&self, x: f32, y: f32) -> Option<Hit> {
        let start = if matches!(self.overlay, Overlay::Menu { .. } | Overlay::Palette { .. } | Overlay::Settings(_)) { self.overlay_hits_from } else { 0 };
        self.hits[start.min(self.hits.len())..].iter().find(|(r, _)| r.contains(x, y)).map(|(_, h)| h.clone())
    }

    pub(super) fn cell_of(&self, id: u64, x: f32, y: f32) -> Option<(usize, usize, bool)> {
        let (_, content) = self.pane_boxes.get(&id)?;
        let p = self.painter.as_ref()?;
        let pane = self.panes.get(&id)?;
        let pad = self.pane_padding(id);
        // No-wrap view: the pixel column counts from the first visible column.
        let vis = ((content.w - pad * 2) / (p.cw as i32).max(1)).max(1) as usize;
        let (col, row, right) = render::cell_at(*content, pad, p.cw as i32, p.ch as i32, x, y, vis.min(pane.cols as usize), pane.rows as usize);
        let col = col + pane.hoff as usize;
        // With folded output, the displayed line is not the grid line.
        let row = match render::fold_rows(&*pane.session.term(), &pane.block_book) {
            Some(rows) => render::real_row(&rows, row),
            None => row,
        };
        Some((col, row, right))
    }

    pub(super) fn report_mouse(&mut self, id: u64, ev: MouseEvent, x: f32, y: f32) -> bool {
        let Some(pane) = self.panes.get(&id) else { return false };
        let mode = pane.session.mode();
        if !input::mouse_wanted(ev, mode) {
            return false;
        }
        let Some((col, row, _)) = self.cell_of(id, x, y) else { return false };
        if let Some(b) = input::encode_mouse(ev, col, row, TMods(self.cmods()), mode) {
            pane.session.write(&b);
            return true;
        }
        false
    }

    pub(super) fn on_mouse_button(&mut self, button: MouseButton, state: ElementState) {
        let (x, y) = self.mouse.pos;
        let pressed = state == ElementState::Pressed;
        if pressed && button == MouseButton::Left {
            self.mouse.press_pos = (x, y);
        }
        // Overlay clicks.
        if pressed && matches!(self.overlay, Overlay::Settings(_)) {
            if button == MouseButton::Left
                && let Overlay::Settings(st) = std::mem::replace(&mut self.overlay, Overlay::None)
            {
                let h = self.hit_at(x, y);
                self.settings_click(st, h);
            }
            return;
        }
        if pressed && !matches!(self.overlay, Overlay::None | Overlay::Message { .. }) {
            if let Some(h) = self.hit_at(x, y) {
                match (&mut self.overlay, h) {
                    (Overlay::Menu { items, sel, open, sub_sel, .. }, Hit::MenuItem(i)) if !items[i].sub.is_empty() => {
                        *sel = i;
                        *open = Some(i);
                        *sub_sel = items[i].sub.iter().position(|s| s.selectable()).unwrap_or(0);
                    }
                    (Overlay::Menu { items, .. }, Hit::MenuItem(i)) => {
                        let c = items[i].cmd.clone();
                        self.overlay = Overlay::None;
                        if let Some(c) = c {
                            self.run_cmd(c);
                        }
                    }
                    (Overlay::Menu { items, open, .. }, Hit::SubItem(i)) => {
                        let c = open.and_then(|o| items.get(o)).and_then(|it| it.sub.get(i)).and_then(|s| s.cmd.clone());
                        self.overlay = Overlay::None;
                        if let Some(c) = c {
                            self.run_cmd(c);
                        }
                    }
                    (Overlay::Palette { items, filtered, .. }, Hit::PaletteItem(i)) => {
                        let c = filtered.get(i).and_then(|k| items[*k].cmd.clone());
                        self.overlay = Overlay::None;
                        if let Some(c) = c {
                            self.run_cmd(c);
                        }
                    }
                    _ => {}
                }
            } else {
                self.overlay = Overlay::None;
            }
            self.settings_return();
            self.request_redraw();
            return;
        }
        if !pressed {
            self.on_release(button);
            return;
        }
        // Chrome hits.
        if let Some(h) = self.hit_at(x, y)
            && (button == MouseButton::Left || button == MouseButton::Middle) {
                match h {
                    Hit::Tab(i) => {
                        if button == MouseButton::Middle {
                            self.close_tab_request(i, false);
                        } else {
                            self.ws.active = i;
                            self.mouse.drag = DragKind::TabMove(i);
                            self.mouse.left_down = true;
                            if self.double_click(Hit::Tab(i)) {
                                self.do_action(Action::RenameTab);
                            }
                            self.layout();
                            self.after_structure_change();
                        }
                        return;
                    }
                    Hit::TabClose(i) => {
                        self.close_tab_request(i, false);
                        return;
                    }
                    Hit::StatusVar(i) => {
                        if button == MouseButton::Left
                            && let Some((name, _)) = termira_config::template::VARIABLES.get(i)
                        {
                            self.status_click(name);
                        }
                        return;
                    }
                    Hit::NewTab => {
                        self.new_tab(SpawnReq::default());
                        return;
                    }
                    Hit::PaneClose(id) => {
                        self.close_pane_request(id, false);
                        return;
                    }
                    Hit::AgentRow(id) => {
                        self.focus_pane(id);
                        return;
                    }
                    Hit::PaneTitle(id) => {
                        self.focus_pane(id);
                        if button == MouseButton::Left && self.double_click(Hit::PaneTitle(id)) {
                            self.do_action(Action::RenamePane);
                            return;
                        }
                        if button == MouseButton::Left {
                            self.mouse.drag = DragKind::PaneMove(id);
                            self.mouse.left_down = true;
                        }
                        self.request_redraw();
                        return;
                    }
                    Hit::Search(id, b) => {
                        match b {
                            SearchBtn::Next => self.search_step(id, true),
                            SearchBtn::Prev => self.search_step(id, false),
                            SearchBtn::Case => {
                                if let Some(s) = self.panes.get_mut(&id).and_then(|p| p.search.as_mut()) {
                                    s.opts.case_sensitive = !s.opts.case_sensitive;
                                }
                                self.search_update(id);
                            }
                            SearchBtn::Regex => {
                                if let Some(s) = self.panes.get_mut(&id).and_then(|p| p.search.as_mut()) {
                                    s.opts.regex = !s.opts.regex;
                                }
                                self.search_update(id);
                            }
                            SearchBtn::Close => {
                                if let Some(p) = self.panes.get_mut(&id) {
                                    p.search = None;
                                }
                            }
                        }
                        self.request_redraw();
                        return;
                    }
                    _ => {}
                }
            }
        // Separators
        if button == MouseButton::Left {
            let hit = self.separators.iter().position(|(_, r)| Px::new(r.x - 3, r.y - 3, r.w + 6, r.h + 6).contains(x, y));
            if let Some(i) = hit {
                self.mouse.drag = DragKind::Separator(i);
                self.mouse.left_down = true;
                return;
            }
        }
        let Some((id, in_title)) = self.pane_at(x, y) else { return };
        if in_title {
            return;
        }
        if self.focused_id() != Some(id) {
            self.focus_pane(id);
        }
        let shift = self.mods.shift_key();
        let mev = |b: MouseButton| match b {
            MouseButton::Left => Some(Button::Left),
            MouseButton::Middle => Some(Button::Middle),
            MouseButton::Right => Some(Button::Right),
            _ => None,
        };
        if !shift
            && let Some(b) = mev(button)
                && self.report_mouse(id, MouseEvent::Press(b), x, y) {
                    self.mouse.left_down = button == MouseButton::Left;
                    return;
                }
        match button {
            MouseButton::Left => {
                // Scrollbar
                if let Some((_, c)) = self.pane_boxes.get(&id).copied() {
                    let hist = self.panes.get(&id).map_or(0, |p| p.session.term().history_size());
                    if hist > 0 && x >= (c.x + c.w - 10) as f32 {
                        self.mouse.drag = DragKind::Scrollbar(id);
                        self.mouse.left_down = true;
                        self.scrollbar_to(id, y);
                        return;
                    }
                }
                // Links
                if self.mods.control_key() && self.cfg.hints.enabled {
                    self.refresh_hints(id, false);
                    if let Some(h) = self.hint_under(id, x, y) {
                        self.activate_hint(&h, false);
                        return;
                    }
                }
                if self.mods.shift_key()
                    && let Some((col, row, right)) = self.cell_of(id, x, y)
                        && let Some(p) = self.panes.get(&id) {
                            let mut t = p.session.term();
                            let pt = render::point_of(t.grid().display_offset(), row, col);
                            if let Some(sel) = t.selection.as_mut() {
                                sel.update(pt, if right { Side::Right } else { Side::Left });
                                drop(t);
                                self.mouse.drag = DragKind::Select(id);
                                self.mouse.left_down = true;
                                self.request_redraw();
                                return;
                            }
                        }
                self.start_selection(id, x, y);
            }
            MouseButton::Middle => {
                let paste = self.profile_of(id).paste_on_middle_click;
                if paste {
                    let t = self.clip.get(true);
                    self.paste_text(t, false);
                }
            }
            MouseButton::Right => self.context_menu(x as i32, y as i32),
            _ => {}
        }
        self.request_redraw();
    }

    /// True when `h` was also clicked less than 400 ms ago (double click on chrome).
    pub(super) fn double_click(&mut self, h: Hit) -> bool {
        let now = Instant::now();
        let dbl = self.last_ui_click.as_ref().is_some_and(|(t, p)| *p == h && now.duration_since(*t) < Duration::from_millis(400));
        self.last_ui_click = if dbl { None } else { Some((now, h)) };
        dbl
    }

    pub(super) fn hint_under(&self, id: u64, x: f32, y: f32) -> Option<termira_term::hints::Hint> {
        let (col, row, _) = self.cell_of(id, x, y)?;
        let p = self.panes.get(&id)?;
        let off = p.session.term().grid().display_offset();
        let pt = render::point_of(off, row, col);
        p.hints.iter().find(|h| h.contains(pt)).cloned()
    }

    pub(super) fn start_selection(&mut self, id: u64, x: f32, y: f32) {
        let Some((col, row, right)) = self.cell_of(id, x, y) else { return };
        let now = Instant::now();
        let count = match self.mouse.last_click {
            Some((t, pid, c, r, n)) if pid == id && c == col && r == row && now.duration_since(t) < Duration::from_millis(400) => (n % 3) + 1,
            _ => 1,
        };
        self.mouse.last_click = Some((now, id, col, row, count));
        let Some(p) = self.panes.get(&id) else { return };
        let word_chars = self.profile_of(id).word_chars.clone();
        let mut t = p.session.term();
        let pt = render::point_of(t.grid().display_offset(), row, col);
        let ty = match count {
            2 => SelectionType::Semantic,
            3 => SelectionType::Lines,
            _ if self.mods.alt_key() && self.mods.control_key() => SelectionType::Block,
            _ => SelectionType::Simple,
        };
        let _ = word_chars;
        t.selection = Some(Selection::new(ty, pt, if right { Side::Right } else { Side::Left }));
        drop(t);
        self.mouse.drag = DragKind::Select(id);
        self.mouse.left_down = true;
    }

    pub(super) fn scrollbar_to(&mut self, id: u64, y: f32) {
        let Some((_, c)) = self.pane_boxes.get(&id).copied() else { return };
        let Some(p) = self.panes.get(&id) else { return };
        let mut t = p.session.term();
        let hist = t.history_size() as f32;
        let frac = ((y - c.y as f32) / c.h as f32).clamp(0.0, 1.0);
        let want = ((1.0 - frac) * hist).round() as i32;
        let cur = t.grid().display_offset() as i32;
        t.scroll_display(termira_term::grid::Scroll::Delta(want - cur));
        drop(t);
        self.request_redraw();
    }

    /// A single click on the shell's input line (OSC 133) moves the shell cursor with arrow keys.
    /// Only when: no modifier, not on the alternate screen, on the cursor's own line, and the shell is editing its line.
    fn click_move_cursor(&mut self, id: u64, x: f32, y: f32) {
        if !self.cfg.agents.click_move_cursor || self.mods.shift_key() || self.mods.control_key() || self.mods.alt_key() || self.mods.super_key() {
            return;
        }
        let Some((col, row, _)) = self.cell_of(id, x, y) else { return };
        let Some(p) = self.panes.get(&id) else { return };
        let (delta, app) = {
            let t = p.session.term();
            if t.mode().contains(termira_term::term::TermMode::ALT_SCREEN) {
                return;
            }
            let blocks = termira_blocks::Blocks::new(&*t);
            let Some(last) = blocks.all().last() else { return };
            let editing = matches!(last.status, termira_blocks::BlockStatus::Editing) && last.input.is_some();
            let base = t.grid().scrolled_total as i64;
            let cur = t.grid().cursor.point;
            let click_abs = base + row as i64 - t.grid().display_offset() as i64;
            let cursor_abs = base + cur.line.0 as i64;
            if !editing || click_abs != cursor_abs || t.grid().display_offset() != 0 {
                return;
            }
            // Not before the start of the input (the B mark) when it is on the same line.
            let start = last.input.map(|a| a.pt).filter(|pt| pt.row == cursor_abs).map_or(0, |pt| pt.col as i64);
            let target = (col as i64).max(start);
            (target - cur.column.0 as i64, t.mode().contains(termira_term::term::TermMode::APP_CURSOR))
        };
        let Some(bytes) = cursor_move_bytes(delta, app) else { return };
        if let Some(p) = self.panes.get(&id).filter(|p| !p.readonly && p.exited.is_none()) {
            p.session.write(&bytes);
        }
    }

    pub(super) fn on_release(&mut self, button: MouseButton) {
        if button == MouseButton::Left && self.mouse.drag == DragKind::Slider {
            self.mouse.drag = DragKind::None;
            self.mouse.left_down = false;
            self.slider_end();
            return;
        }
        let (x, y) = self.mouse.pos;
        let drag = std::mem::replace(&mut self.mouse.drag, DragKind::None);
        if button == MouseButton::Left {
            self.mouse.left_down = false;
        }
        if let Some((id, _)) = self.pane_at(x, y).or_else(|| self.focused_id().map(|i| (i, false))) {
            let b = match button {
                MouseButton::Left => Some(Button::Left),
                MouseButton::Middle => Some(Button::Middle),
                MouseButton::Right => Some(Button::Right),
                _ => None,
            };
            if let Some(b) = b
                && !self.mods.shift_key() && matches!(drag, DragKind::None) && self.report_mouse(id, MouseEvent::Release(b), x, y) {
                    return;
                }
        }
        match drag {
            DragKind::Select(id) => {
                let text = self.panes.get(&id).and_then(|p| p.session.term().selection_to_string()).filter(|t| !t.is_empty());
                if let Some(t) = text {
                    self.clip.set(&t, true);
                    if self.profile_of(id).copy_on_select {
                        self.clip.set(&t, false);
                    }
                } else if let Some(p) = self.panes.get(&id) {
                    p.session.term().selection = None;
                    if button == MouseButton::Left {
                        self.click_move_cursor(id, x, y);
                    }
                }
            }
            DragKind::PaneMove(_) | DragKind::TabMove(_) if !self.dragged_far(x, y) => self.drop_target = None,
            DragKind::PaneMove(src) => {
                self.drop_target = None;
                let t = self.pane_drop_target(src, x, y);
                self.drop_pane(src, t);
            }
            DragKind::TabMove(i) => {
                self.drop_target = None;
                if self.outside_window(x, y) {
                    self.drop_outside(crate::app::Dragged::Tab(i));
                }
            }
            _ => {}
        }
        self.request_redraw();
    }

    pub(super) fn on_cursor_moved(&mut self, x: f32, y: f32) {
        let moved = self.mouse.pos != (x, y);
        self.mouse.pos = (x, y);
        if self.mouse.drag == DragKind::Slider {
            self.slider_move(x);
            return;
        }
        // Context menu and palette: the line under the mouse takes the selection.
        if moved && matches!(self.overlay, Overlay::Menu { .. } | Overlay::Palette { .. }) {
            let hover = self.hit_at(x, y);
            match (&mut self.overlay, hover) {
                (Overlay::Menu { sel, items, open, sub_sel, .. }, Some(Hit::MenuItem(i))) if items.get(i).is_some_and(|it| it.selectable()) => {
                    let want = if items[i].sub.is_empty() { None } else { Some(i) };
                    if *sel != i || *open != want {
                        *sel = i;
                        if *open != want {
                            *sub_sel = items[i].sub.iter().position(|s| s.selectable()).unwrap_or(0);
                        }
                        *open = want;
                        self.redraw = true;
                    }
                }
                (Overlay::Menu { sub_sel, items, open, .. }, Some(Hit::SubItem(i))) if open.and_then(|o| items.get(o)).and_then(|it| it.sub.get(i)).is_some_and(|s| s.cmd.is_some()) && *sub_sel != i => {
                    *sub_sel = i;
                    self.redraw = true;
                }
                (Overlay::Palette { sel, .. }, Some(Hit::PaletteItem(i))) if *sel != i => {
                    *sel = i;
                    self.redraw = true;
                }
                _ => {}
            }
        }
        let mut icon = CursorIcon::Default;
        match self.mouse.drag {
            DragKind::Separator(i) => {
                if let Some((sep, _)) = self.separators.get(i).cloned() {
                    let w = self.cfg.window.separator_width.max(1.0);
                    let ratio = match sep.orientation {
                        Orientation::Vertical => (x - sep.parent.x - w / 2.0) / (sep.parent.w - w).max(1.0),
                        Orientation::Horizontal => (y - sep.parent.y - w / 2.0) / (sep.parent.h - w).max(1.0),
                    };
                    self.ws.tab_mut().set_ratio(&sep.path, ratio);
                    self.layout();
                }
                icon = CursorIcon::ColResize;
            }
            DragKind::Select(id) => {
                if let (Some((col, row, right)), Some((_, c))) = (self.cell_of(id, x, y), self.pane_boxes.get(&id).copied())
                    && let Some(p) = self.panes.get(&id) {
                        let mut t = p.session.term();
                        // Autoscroll while dragging past the edges.
                        if y < c.y as f32 {
                            t.scroll_display(termira_term::grid::Scroll::Delta(1));
                        } else if y > (c.y + c.h) as f32 {
                            t.scroll_display(termira_term::grid::Scroll::Delta(-1));
                        }
                        let pt = render::point_of(t.grid().display_offset(), row, col);
                        if let Some(s) = t.selection.as_mut() {
                            s.update(pt, if right { Side::Right } else { Side::Left });
                        }
                    }
                icon = CursorIcon::Text;
                self.request_redraw();
            }
            DragKind::Scrollbar(id) => self.scrollbar_to(id, y),
            DragKind::PaneMove(_) if !self.dragged_far(x, y) => icon = CursorIcon::Grab,
            DragKind::PaneMove(src) => {
                let t = self.pane_drop_target(src, x, y);
                // Over a tab: it opens, so the pane can be dropped next to one of its panes.
                if let Some(crate::app::DropTarget::Tab(j)) = t
                    && j != self.ws.active
                    && j < self.ws.tabs.len()
                {
                    self.ws.active = j;
                    self.layout();
                }
                if t != self.drop_target {
                    self.drop_target = t;
                    self.request_redraw();
                }
                icon = CursorIcon::Grabbing;
            }
            DragKind::TabMove(i) => {
                let out = self.outside_window(x, y).then_some(crate::app::DropTarget::Outside);
                if out != self.drop_target {
                    self.drop_target = out;
                    self.request_redraw();
                }
                if let Some(Hit::Tab(j)) = self.hit_at(x, y)
                    && j != i && j < self.ws.tabs.len() {
                        let t = self.ws.tabs.remove(i);
                        self.ws.tabs.insert(j, t);
                        self.ws.active = j;
                        self.mouse.drag = DragKind::TabMove(j);
                        self.layout();
                    }
                icon = CursorIcon::Grabbing;
            }
            DragKind::Slider => {}
            DragKind::None => {
                if self.separators.iter().any(|(_, r)| Px::new(r.x - 3, r.y - 3, r.w + 6, r.h + 6).contains(x, y)) {
                    let vertical = self.separators.iter().find(|(_, r)| Px::new(r.x - 3, r.y - 3, r.w + 6, r.h + 6).contains(x, y)).map(|(s, _)| s.orientation == Orientation::Vertical).unwrap_or(true);
                    icon = if vertical { CursorIcon::ColResize } else { CursorIcon::RowResize };
                } else if let Some(h) = self.hit_at(x, y) {
                    icon = match h {
                        Hit::PaneTitle(_) => CursorIcon::Grab,
                        _ => CursorIcon::Pointer,
                    };
                } else if let Some((id, false)) = self.pane_at(x, y) {
                    icon = CursorIcon::Text;
                    // Shape requested by the program (OSC 22).
                    if let Some(shape) = self.panes.get(&id).and_then(|p| p.session.term().mouse_icon) {
                        icon = winit_icon(shape);
                    }
                    // Mouse motion reports
                    if self.mouse.left_down {
                        self.report_mouse(id, MouseEvent::Motion(Some(Button::Left)), x, y);
                    } else {
                        self.report_mouse(id, MouseEvent::Motion(None), x, y);
                    }
                    // Hover on links while Ctrl is held.
                    let old = self.mouse.hover_hint;
                    self.mouse.hover_hint = None;
                    if self.mods.control_key() && self.cfg.hints.enabled {
                        self.refresh_hints(id, false);
                        if let Some(h) = self.hint_under(id, x, y)
                            && let Some(i) = self.panes.get(&id).and_then(|p| p.hints.iter().position(|k| *k == h)) {
                                self.mouse.hover_hint = Some((id, i));
                                icon = CursorIcon::Pointer;
                            }
                    }
                    if old != self.mouse.hover_hint || self.mods.control_key() {
                        self.request_redraw();
                    }
                }
            }
        }
        if let Some(w) = &self.window {
            w.set_cursor(icon);
        }
    }

    pub(super) fn on_wheel(&mut self, delta: MouseScrollDelta) {
        let (x, y) = self.mouse.pos;
        let ch = self.painter.as_ref().map_or(16.0, |p| p.ch as f32);
        let lines = match delta {
            MouseScrollDelta::LineDelta(_, dy) => dy,
            MouseScrollDelta::PixelDelta(p) => p.y as f32 / ch,
        };
        if let Overlay::Settings(st) = &mut self.overlay {
            self.mouse.wheel_accum += lines;
            let whole = self.mouse.wheel_accum.trunc() as i32;
            self.mouse.wheel_accum -= whole as f32;
            if whole != 0 {
                st.scroll_by(-whole * 3);
                self.request_redraw();
            }
            return;
        }
        // Sideways scrolling of a no-wrap view: horizontal wheel, or Shift + wheel.
        if let Some((id, _)) = self.pane_at(x, y)
            && self.panes.get(&id).is_some_and(|p| p.hscroll)
        {
            let dx = match delta {
                MouseScrollDelta::LineDelta(dx, _) => dx,
                MouseScrollDelta::PixelDelta(p) => p.x as f32 / ch,
            };
            let side = if dx != 0.0 { -dx } else if self.mods.shift_key() { -lines } else { 0.0 };
            if side != 0.0 {
                self.mouse.hwheel_accum += side * 3.0;
                let whole = self.mouse.hwheel_accum.trunc() as i32;
                self.mouse.hwheel_accum -= whole as f32;
                if whole != 0 {
                    self.hscroll_by(id, whole);
                }
                return;
            }
        }
        if self.mods.control_key() {
            self.font_delta += lines.signum();
            self.apply_font();
            return;
        }
        self.mouse.wheel_accum += lines;
        let whole = self.mouse.wheel_accum.trunc() as i32;
        if whole == 0 {
            return;
        }
        self.mouse.wheel_accum -= whole as f32;
        let Some((id, _)) = self.pane_at(x, y) else { return };
        let smooth = self.profile_ref(id).smooth_scroll;
        let Some(p) = self.panes.get(&id) else { return };
        let mode = p.session.mode();
        let up = whole > 0;
        let n = whole.unsigned_abs() as usize;
        if mode.intersects(TermMode::MOUSE_MODE) && !self.mods.shift_key() {
            for _ in 0..n {
                self.report_mouse(id, if up { MouseEvent::WheelUp } else { MouseEvent::WheelDown }, x, y);
            }
        } else if mode.contains(TermMode::ALT_SCREEN) && mode.contains(TermMode::ALTERNATE_SCROLL) && !self.mods.shift_key() {
            p.session.write(&input::alternate_scroll(up, n, mode));
        } else {
            if smooth {
                // Spread over several frames (see `smooth_tick`).
                let rest = match self.smooth {
                    Some((pid, r)) if pid == id => r,
                    _ => 0,
                };
                self.smooth = Some((id, rest + whole * 3));
                self.request_redraw();
            } else {
                p.session.term().scroll_display(termira_term::grid::Scroll::Delta(whole * 3));
            }
        }
        self.request_redraw();
    }

    // ---- pane events -------------------------------------------------------------------
}

/// Forme OSC 22 -> pointeur de winit.
fn winit_icon(s: termira_term::vte::ansi::cursor_icon::CursorIcon) -> CursorIcon {
    use termira_term::vte::ansi::cursor_icon::CursorIcon as C;
    match s {
        C::Default => CursorIcon::Default,
        C::ContextMenu => CursorIcon::ContextMenu,
        C::Help => CursorIcon::Help,
        C::Pointer => CursorIcon::Pointer,
        C::Progress => CursorIcon::Progress,
        C::Wait => CursorIcon::Wait,
        C::Cell => CursorIcon::Cell,
        C::Crosshair => CursorIcon::Crosshair,
        C::Text => CursorIcon::Text,
        C::VerticalText => CursorIcon::VerticalText,
        C::Alias => CursorIcon::Alias,
        C::Copy => CursorIcon::Copy,
        C::Move => CursorIcon::Move,
        C::NoDrop => CursorIcon::NoDrop,
        C::NotAllowed => CursorIcon::NotAllowed,
        C::Grab => CursorIcon::Grab,
        C::Grabbing => CursorIcon::Grabbing,
        C::EResize => CursorIcon::EResize,
        C::NResize => CursorIcon::NResize,
        C::NeResize => CursorIcon::NeResize,
        C::NwResize => CursorIcon::NwResize,
        C::SResize => CursorIcon::SResize,
        C::SeResize => CursorIcon::SeResize,
        C::SwResize => CursorIcon::SwResize,
        C::WResize => CursorIcon::WResize,
        C::EwResize => CursorIcon::EwResize,
        C::NsResize => CursorIcon::NsResize,
        C::NeswResize => CursorIcon::NeswResize,
        C::NwseResize => CursorIcon::NwseResize,
        C::ColResize => CursorIcon::ColResize,
        C::RowResize => CursorIcon::RowResize,
        C::AllScroll => CursorIcon::AllScroll,
        C::ZoomIn => CursorIcon::ZoomIn,
        C::ZoomOut => CursorIcon::ZoomOut,
    }
}

/// Arrow keys to send to the shell to move its cursor by `delta` columns (positive = to the right); `None` if there is nothing to do
/// or if the move is unreasonable (more than 500 columns). `app`: application cursor mode (DECCKM).
pub(crate) fn cursor_move_bytes(delta: i64, app: bool) -> Option<Vec<u8>> {
    if delta == 0 || delta.abs() > 500 {
        return None;
    }
    let key: &[u8] = match (delta > 0, app) {
        (true, false) => b"\x1b[C",
        (false, false) => b"\x1b[D",
        (true, true) => b"\x1bOC",
        (false, true) => b"\x1bOD",
    };
    Some(key.repeat(delta.unsigned_abs() as usize))
}

#[cfg(test)]
mod tests {
    use super::cursor_move_bytes;

    #[test]
    fn arrows_follow_the_direction_and_the_cursor_mode() {
        assert_eq!(cursor_move_bytes(2, false).unwrap(), b"\x1b[C\x1b[C");
        assert_eq!(cursor_move_bytes(-1, false).unwrap(), b"\x1b[D");
        assert_eq!(cursor_move_bytes(-1, true).unwrap(), b"\x1bOD");
        assert_eq!(cursor_move_bytes(1, true).unwrap(), b"\x1bOC");
        assert_eq!(cursor_move_bytes(0, false), None);
        assert_eq!(cursor_move_bytes(501, false), None);
    }
}
