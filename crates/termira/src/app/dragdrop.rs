//! Drag and drop of panes and tabs with the mouse: inside a window (swap, split next to another pane, into another tab, into
//! a new tab) and out of it (into another window of the process, or into a new window, the program and its scrollback kept).

use std::collections::HashMap;

use termira_layout::{Orientation, Tab};

use super::{App, DropOut, DropTarget, Dragged, PaneState};

/// Distance in pixels the pointer must travel before a press on a title bar or tab becomes a drag.
const DRAG_THRESHOLD: f32 = 6.0;

/// Part of a pane the pointer is over: an edge (a quarter of the size, at most) or the centre.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Zone {
    Left,
    Right,
    Top,
    Bottom,
    Center,
}

/// Zone of rectangle `(x, y, w, h)` under the point `(px, py)`: the nearest edge when closer than a quarter of the size, else the centre.
pub fn drop_zone(x: f32, y: f32, w: f32, h: f32, px: f32, py: f32) -> Zone {
    let fx = ((px - x) / w.max(1.0)).clamp(0.0, 1.0);
    let fy = ((py - y) / h.max(1.0)).clamp(0.0, 1.0);
    let d = [(fx, Zone::Left), (1.0 - fx, Zone::Right), (fy, Zone::Top), (1.0 - fy, Zone::Bottom)];
    let (m, z) = d.iter().copied().fold((f32::MAX, Zone::Center), |a, b| if b.0 < a.0 { b } else { a });
    if m < 0.25 { z } else { Zone::Center }
}

impl App {
    /// Files or text dropped from another program (Wayland drop target, `dnd.rs`): pasted into the pane under the pointer
    /// (which takes the focus), otherwise into the focused pane. `x`, `y` in surface coordinates (logical pixels).
    pub(crate) fn on_file_drop(&mut self, x: f64, y: f64, text: String) {
        let s = f64::from(self.scale);
        if let Some((id, _)) = self.pane_at((x * s) as f32, (y * s) as f32)
            && self.focused_id() != Some(id)
        {
            self.focus_pane(id);
        }
        self.paste_text(text, false);
        self.request_redraw();
    }

    /// Has the pointer moved far enough from the press for a drag (not a plain click)?
    pub(crate) fn dragged_far(&self, x: f32, y: f32) -> bool {
        let (px, py) = self.mouse.press_pos;
        (x - px).hypot(y - py) > DRAG_THRESHOLD
    }

    /// Whole rectangle of a pane (title bar and content).
    pub(crate) fn pane_full_box(&self, id: u64) -> Option<crate::render::Px> {
        let (t, c) = self.pane_boxes.get(&id)?;
        if t.h <= 0 {
            return Some(*c);
        }
        let x1 = (c.x + c.w).max(t.x + t.w);
        Some(crate::render::Px::new(t.x, t.y, x1 - t.x, c.y + c.h - t.y))
    }

    /// Pointer position on the screen, when the platform gives the window position (not on Wayland).
    pub(crate) fn screen_pos(&self, x: f32, y: f32) -> Option<(f64, f64)> {
        let p = self.window.as_ref()?.inner_position().ok()?;
        Some((p.x as f64 + x as f64, p.y as f64 + y as f64))
    }

    /// Is the point outside the window?
    pub(crate) fn outside_window(&self, x: f32, y: f32) -> bool {
        let Some(w) = &self.window else { return false };
        let s = w.inner_size();
        x < 0.0 || y < 0.0 || x >= s.width as f32 || y >= s.height as f32
    }

    /// Does the window contain this point of the screen? (`false` when its position is unknown.)
    pub(crate) fn contains_screen(&self, sx: f64, sy: f64) -> bool {
        let Some(w) = &self.window else { return false };
        let (Ok(p), s) = (w.inner_position(), w.inner_size()) else { return false };
        sx >= p.x as f64 && sy >= p.y as f64 && sx < p.x as f64 + s.width as f64 && sy < p.y as f64 + s.height as f64
    }

    /// Where pane `src` would land if released at `(x, y)`.
    pub(crate) fn pane_drop_target(&self, src: u64, x: f32, y: f32) -> Option<DropTarget> {
        if self.outside_window(x, y) {
            return Some(DropTarget::Outside);
        }
        match self.hit_at(x, y) {
            Some(crate::ui::Hit::Tab(j) | crate::ui::Hit::TabClose(j)) => return Some(DropTarget::Tab(j)),
            Some(crate::ui::Hit::NewTab) => return Some(DropTarget::NewTab),
            _ => {}
        }
        let (dst, _) = self.pane_at(x, y)?;
        if dst == src {
            return None;
        }
        let b = self.pane_full_box(dst)?;
        Some(match drop_zone(b.x as f32, b.y as f32, b.w as f32, b.h as f32, x, y) {
            Zone::Center => DropTarget::Swap(dst),
            Zone::Left => DropTarget::Split(dst, Orientation::Vertical, true),
            Zone::Right => DropTarget::Split(dst, Orientation::Vertical, false),
            Zone::Top => DropTarget::Split(dst, Orientation::Horizontal, true),
            Zone::Bottom => DropTarget::Split(dst, Orientation::Horizontal, false),
        })
    }

    /// Takes pane `id` out of its tab (the tab goes away if it was its only pane). The program keeps running.
    fn detach_from_tab(&mut self, id: u64) -> bool {
        let Some(ti) = self.ws.find(id) else { return false };
        if self.ws.tabs[ti].root.count() > 1 {
            return self.ws.tabs[ti].close(id);
        }
        if self.ws.tabs.len() < 2 {
            return false;
        }
        self.ws.tabs.remove(ti);
        if self.ws.active > ti || self.ws.active >= self.ws.tabs.len() {
            self.ws.active = self.ws.active.saturating_sub(1);
        }
        true
    }

    /// Moves pane `src` next to pane `dst` (any tab of the window): `dst` is split with orientation `o`, `src` before or after it.
    pub(crate) fn move_pane_next_to(&mut self, src: u64, dst: u64, o: Orientation, before: bool) {
        if src == dst || self.ws.find(dst).is_none() || !self.detach_from_tab(src) {
            return;
        }
        let Some(td) = self.ws.find(dst) else { return };
        if !self.ws.tabs[td].split(dst, o, src, before) {
            self.ws.tabs.push(Tab::new(src));
        }
        if let Some(t) = self.ws.find(src) {
            self.ws.active = t;
            self.ws.tabs[t].focus = src;
        }
        self.layout();
        self.after_structure_change();
    }

    /// End of a pane drag inside or outside the window.
    pub(crate) fn drop_pane(&mut self, src: u64, target: Option<DropTarget>) {
        let Some(target) = target else { return };
        match target {
            DropTarget::Swap(dst) => {
                match (self.ws.find(src), self.ws.find(dst)) {
                    (Some(a), Some(b)) if a == b => {
                        self.ws.tabs[a].swap(src, dst);
                        self.layout();
                        self.after_structure_change();
                    }
                    // In another tab, the pane goes to the right of the target.
                    (Some(_), Some(_)) => self.move_pane_next_to(src, dst, Orientation::Vertical, false),
                    _ => {}
                }
            }
            DropTarget::Split(dst, o, before) => self.move_pane_next_to(src, dst, o, before),
            DropTarget::Tab(j) => {
                if self.ws.find(src) == Some(j) {
                    return;
                }
                if let Some(dst) = self.ws.tabs.get(j).map(|t| t.focus) {
                    self.move_pane_next_to(src, dst, Orientation::Vertical, false);
                }
            }
            DropTarget::NewTab => {
                if self.ws.find(src).is_some_and(|t| self.ws.tabs[t].root.count() > 1) {
                    self.move_pane_to_new_tab(src);
                }
            }
            DropTarget::Outside => self.drop_outside(Dragged::Pane(src)),
        }
    }

    /// A pane or tab released outside the window: the main loop chooses its new window.
    pub(crate) fn drop_outside(&mut self, what: Dragged) {
        let (x, y) = self.mouse.pos;
        let screen = self.screen_pos(x, y);
        self.drop_outside_at(what, screen);
    }

    /// Same, at a given screen position (`None`: always a new window).
    pub(crate) fn drop_outside_at(&mut self, what: Dragged, screen: Option<(f64, f64)>) {
        let ok = match what {
            Dragged::Pane(id) => self.ws.all_panes().len() > 1 && self.panes.contains_key(&id),
            Dragged::Tab(i) => self.ws.tabs.len() > 1 && i < self.ws.tabs.len(),
        };
        if !ok {
            self.toast("This is the only pane of the window: nothing to detach");
            return;
        }
        if self.tmux_attached() {
            self.toast("A tmux pane cannot move to another window");
            return;
        }
        self.drop_out = Some(DropOut { what, screen });
    }

    /// Takes the dragged pane (with its own tab) or tab out of this window, its programs running, for another window.
    pub(crate) fn take_dropped(&mut self, what: Dragged) -> Option<(Tab, HashMap<u64, PaneState>)> {
        match what {
            Dragged::Tab(i) => {
                if i >= self.ws.tabs.len() {
                    return None;
                }
                self.ws.active = i;
                self.take_active_tab()
            }
            Dragged::Pane(id) => {
                let ti = self.ws.find(id)?;
                if self.ws.tabs[ti].root.count() == 1 {
                    self.ws.active = ti;
                    return self.take_active_tab();
                }
                let p = self.take_pane(id)?;
                Some((Tab::new(id), HashMap::from([(id, p)])))
            }
        }
    }

    /// Receives a pane dropped from another window: next to the pane under the pointer (`screen`, on the screen), on the side
    /// it was dropped on; without a position, next to the focused pane.
    pub(crate) fn receive_pane_at(&mut self, id: u64, pane: PaneState, screen: Option<(f64, f64)>) {
        let local = screen.zip(self.window.as_ref().and_then(|w| w.inner_position().ok())).map(|((sx, sy), p)| ((sx - p.x as f64) as f32, (sy - p.y as f64) as f32));
        let spot = local.and_then(|(x, y)| match self.pane_drop_target(id, x, y) {
            Some(DropTarget::Split(dst, o, before)) => Some((dst, o, before)),
            Some(DropTarget::Swap(dst)) => Some((dst, Orientation::Vertical, false)),
            _ => None,
        });
        let Some((dst, o, before)) = spot else { return self.receive_pane(id, pane) };
        self.panes.insert(id, pane);
        let Some(t) = self.ws.find(dst) else { return };
        if !self.ws.tabs[t].split(dst, o, id, before) {
            self.ws.tabs.push(Tab::new(id));
        }
        if let Some(t) = self.ws.find(id) {
            self.ws.active = t;
            self.ws.tabs[t].focus = id;
        }
        self.layout();
        self.after_structure_change();
    }

    /// Preview of the drop: the part of the target pane the dragged pane will take, or a banner for the other cases.
    pub(crate) fn draw_drop_target(&self, f: &mut crate::render::Frame, p: &mut crate::render::Painter, c: &crate::ui::Chrome, t: DropTarget, win_w: i32) {
        use crate::render::Px;
        let area = |dst: u64| self.pane_full_box(dst);
        let (rect, text) = match t {
            DropTarget::Swap(dst) => (area(dst), "Swap the two panes"),
            DropTarget::Split(dst, o, before) => {
                let r = area(dst).map(|b| match (o, before) {
                    (Orientation::Vertical, true) => Px::new(b.x, b.y, b.w / 2, b.h),
                    (Orientation::Vertical, false) => Px::new(b.x + b.w / 2, b.y, b.w - b.w / 2, b.h),
                    (Orientation::Horizontal, true) => Px::new(b.x, b.y, b.w, b.h / 2),
                    (Orientation::Horizontal, false) => Px::new(b.x, b.y + b.h / 2, b.w, b.h - b.h / 2),
                });
                (r, "Split here")
            }
            DropTarget::Tab(_) => (None, "Drop on the tab, or on one of its panes"),
            DropTarget::NewTab => (None, "Move to a new tab"),
            DropTarget::Outside => (None, "Release: into the window under the pointer, or a new window"),
        };
        if let Some(r) = rect {
            f.fill(r, c.accent, 70);
            for e in [Px::new(r.x, r.y, r.w, 2), Px::new(r.x, r.y + r.h - 2, r.w, 2), Px::new(r.x, r.y, 2, r.h), Px::new(r.x + r.w - 2, r.y, 2, r.h)] {
                f.fill(e, c.accent, 255);
            }
        }
        let tw = p.text_width(text) + 24;
        let lh = p.ui_ch as i32 + 8;
        let (bx, by) = match rect {
            Some(r) => (r.x + (r.w - tw) / 2, r.y + (r.h - lh) / 2),
            None => ((win_w - tw) / 2, lh * 2),
        };
        let b = Px::new(bx.max(0), by.max(0), tw, lh);
        f.fill(b, c.accent, 255);
        p.text(f, b.x + 12, b.y + 4, text, crate::ui::WHITE, b);
    }

    /// Receives a tab from another window: it becomes the active tab.
    pub(crate) fn receive_tab(&mut self, tab: Tab, panes: HashMap<u64, PaneState>) {
        self.panes.extend(panes);
        self.ws.tabs.push(tab);
        self.ws.active = self.ws.tabs.len() - 1;
        self.layout();
        self.after_structure_change();
        self.request_redraw();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zones_of_a_pane() {
        let z = |px, py| drop_zone(0.0, 0.0, 400.0, 200.0, px, py);
        assert_eq!(z(200.0, 100.0), Zone::Center);
        assert_eq!(z(10.0, 100.0), Zone::Left);
        assert_eq!(z(390.0, 100.0), Zone::Right);
        assert_eq!(z(200.0, 5.0), Zone::Top);
        assert_eq!(z(200.0, 195.0), Zone::Bottom);
        // Corner: the nearest edge wins.
        assert_eq!(z(20.0, 2.0), Zone::Top);
        // Outside the rectangle: clamped to the edge.
        assert_eq!(z(-50.0, 100.0), Zone::Left);
    }
}
