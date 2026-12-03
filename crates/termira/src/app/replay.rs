//! Instant Replay: on each pane refresh (at most one per second), the visible screen is kept as text, up to
//! `[general] replay_snapshots` snapshots per pane (0 = nothing is kept). The `instant-replay` action scrolls through them.
//! Only the text is kept (not the colours); consecutive duplicates are ignored; nothing is written to disk.

use std::time::{Duration, Instant};

use super::App;
use crate::ui::{Overlay, ReplayState};

impl App {
    /// Called on every `Wakeup` of pane `id`.
    pub(crate) fn replay_capture(&mut self, id: u64) {
        let cap = self.cfg.general.replay_snapshots as usize;
        let Some(p) = self.panes.get_mut(&id) else { return };
        if cap == 0 {
            p.replay.clear();
            return;
        }
        if p.replay_last.is_some_and(|t| t.elapsed() < Duration::from_secs(1)) {
            return;
        }
        p.replay_last = Some(Instant::now());
        let text = p.session.screen_text();
        let lines: Vec<String> = text.lines().map(|l| l.trim_end().to_string()).collect();
        if p.replay.back().is_some_and(|(_, last)| *last == lines) || lines.iter().all(|l| l.is_empty()) {
            return;
        }
        let ms = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0);
        p.replay.push_back((ms, lines));
        while p.replay.len() > cap {
            p.replay.pop_front();
        }
    }

    /// Action `instant-replay`.
    pub(crate) fn replay_open(&mut self) {
        if !matches!(self.overlay, Overlay::None | Overlay::Message { .. }) {
            return;
        }
        let Some(id) = self.focused_id() else { return };
        // The latest snapshot reflects the current screen: refresh it first.
        if let Some(p) = self.panes.get_mut(&id) {
            p.replay_last = None;
        }
        self.replay_capture(id);
        let snaps: Vec<(String, Vec<String>)> = self
            .panes
            .get(&id)
            .map(|p| p.replay.iter().map(|(ms, l)| (termira_blocks::clock::local_hms(*ms), l.clone())).collect())
            .unwrap_or_default();
        let idx = snaps.len().saturating_sub(1);
        self.overlay = Overlay::Replay(Box::new(ReplayState { snaps, idx }));
        self.request_redraw();
    }

    /// Overlay keys; returns `true` if it stays open.
    pub(crate) fn replay_key(&mut self, st: &mut ReplayState, key: &str) -> bool {
        let last = st.snaps.len().saturating_sub(1);
        match key {
            "left" | "up" => st.idx = st.idx.saturating_sub(1),
            "right" | "down" => st.idx = (st.idx + 1).min(last),
            "pageup" => st.idx = st.idx.saturating_sub(10),
            "pagedown" => st.idx = (st.idx + 10).min(last),
            "home" => st.idx = 0,
            "end" => st.idx = last,
            "enter" => {
                if let Some((_, lines)) = st.snaps.get(st.idx) {
                    let text = lines.join("\n");
                    self.clip.set(&text, false);
                    self.toast("Snapshot copied");
                }
                return false;
            }
            "escape" => return false,
            _ => {}
        }
        true
    }
}

impl App {
    /// Smooth scrolling: a third of the remainder (at least one line) every 16 ms. Returns the time of the next step.
    pub(crate) fn smooth_tick(&mut self, now: Instant) -> Option<Instant> {
        let (id, rest) = self.smooth?;
        let step_at = self.smooth_last + Duration::from_millis(16);
        if now < step_at {
            return Some(step_at);
        }
        let step = smooth_step(rest);
        if let Some(p) = self.panes.get(&id) {
            p.session.term().scroll_display(termira_term::grid::Scroll::Delta(step));
        }
        self.smooth_last = now;
        self.request_redraw();
        let left = rest - step;
        self.smooth = (left != 0 && self.panes.contains_key(&id)).then_some((id, left));
        self.smooth.map(|_| now + Duration::from_millis(16))
    }
}

/// One step of smooth scrolling: a third of the remainder, at least one line, in the direction of the remainder.
pub(crate) fn smooth_step(rest: i32) -> i32 {
    (rest.abs() / 3).max(1) * rest.signum()
}

#[cfg(test)]
mod tests {
    use super::smooth_step;

    #[test]
    fn smooth_scrolling_converges_exactly_and_decelerates() {
        for start in [3, -3, 30, -45, 1, -1] {
            let (mut rest, mut steps, mut prev) = (start, 0, i32::MAX);
            while rest != 0 {
                let s = smooth_step(rest);
                assert_eq!(s.signum(), rest.signum());
                assert!(s.abs() <= prev, "the step does not grow: {s} after {prev}");
                prev = s.abs();
                rest -= s;
                steps += 1;
                assert!(steps < 100, "does not converge from {start}");
            }
        }
        assert_eq!(smooth_step(0), 0);
    }
}
