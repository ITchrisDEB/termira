//! Instant Replay: review the past state of a pane's screen. Left / up: older; right / down: newer;
//! Home / End: first / last; Enter copies the snapshot; Escape closes. Text only (colours are not kept).

use super::{Chrome, panel};
use crate::render::{Frame, Painter, Px};

pub struct ReplayState {
    /// Snapshots, oldest to newest: (local time `HH:MM:SS`, lines).
    pub snaps: Vec<(String, Vec<String>)>,
    pub idx: usize,
}

pub fn draw(f: &mut Frame, p: &mut Painter, c: &Chrome, win: Px, st: &ReplayState) {
    let lh = p.ui_ch as i32 + 3;
    let w = (win.w - 60).clamp(300, p.ui_cw as i32 * 130);
    let rows = st.snaps.get(st.idx).map_or(1, |s| s.1.len().max(1)) as i32;
    let h = (lh * (rows + 3) + 16).min(win.h - 20).max(lh * 6);
    let r = Px::new((win.w - w) / 2, ((win.h - h) / 2).max(6), w, h);
    panel(f, c, r);
    let head = match st.snaps.get(st.idx) {
        Some((t, _)) => format!("Instant replay — {} / {} — {t}", st.idx + 1, st.snaps.len()),
        None => "Instant replay — nothing recorded yet (snapshots are taken while output arrives)".to_string(),
    };
    p.text(f, r.x + 10, r.y + 6, &head, c.fg, r);
    f.fill(Px::new(r.x + 6, r.y + lh + 6, r.w - 12, 1), c.border, 255);
    if let Some((_, lines)) = st.snaps.get(st.idx) {
        let max = ((r.h - lh * 3 - 12) / lh).max(1) as usize;
        for (i, l) in lines.iter().take(max).enumerate() {
            let shown = p.fit(l, r.w - 24);
            p.text(f, r.x + 12, r.y + lh + 10 + i as i32 * lh, &shown, c.fg, r);
        }
    }
    p.text(f, r.x + 10, r.y + r.h - lh - 2, "Left/Right: step  Home/End: first/last  Enter: copy  Esc: close", c.muted, r);
}
