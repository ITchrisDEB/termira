//! List of tracked agents (`toggle-agent-sidebar` action): one agent per line, coloured state,
//! time in that state and command. Up/down to choose, Enter to go to the pane, Escape to close.

use termira_agent::AgentState;
use termira_config::theme::Rgb;

use super::Chrome;
use crate::render::{Frame, Painter, Px};

/// One row of the list (snapshot taken when it opens).
#[derive(Debug, Clone)]
pub struct AgentRow {
    pub pane: u64,
    pub tab: usize,
    pub agent: String,
    pub state: AgentState,
    pub since: String,
}

/// Colour and word of the state.
pub fn state_look(s: AgentState) -> (Rgb, &'static str) {
    match s {
        AgentState::Running => (Rgb(0x4a, 0x90, 0xe2), "running"),
        AgentState::Blocked => (Rgb(0xe6, 0xa2, 0x3c), "waiting"),
        AgentState::Idle => (Rgb(0x90, 0x90, 0x90), "idle"),
        AgentState::Done => (Rgb(0x4c, 0xaf, 0x50), "done"),
        AgentState::Error => (Rgb(0xe5, 0x39, 0x35), "error"),
    }
}

/// Fixed sidebar: one agent per line (state badge, type, state word, duration, pane). A click goes to the pane.
pub fn draw_sidebar(f: &mut Frame, p: &mut Painter, c: &Chrome, area: Px, rows: &[AgentRow], focus: Option<u64>, hits: &mut Vec<(Px, super::Hit)>) {
    f.fill(area, c.bar, 255);
    f.fill(Px::new(area.x, area.y, 1, area.h), c.border, 255);
    let lh = p.ui_ch as i32 + 4;
    p.text(f, area.x + 10, area.y + 6, "Agents", c.fg, area);
    f.fill(Px::new(area.x + 6, area.y + lh + 6, area.w - 12, 1), c.border, 255);
    let mut y = area.y + lh + 12;
    if rows.is_empty() {
        let t = p.fit("no agent running", area.w - 20);
        p.text(f, area.x + 10, y, &t, c.muted, area);
        return;
    }
    for row in rows {
        if y + lh * 2 > area.y + area.h {
            break;
        }
        let r = Px::new(area.x + 2, y, area.w - 3, lh * 2);
        if focus == Some(row.pane) {
            f.fill(r, c.bar_active, 255);
        }
        let (col, word) = state_look(row.state);
        f.fill(Px::new(r.x + 8, y + lh / 2 - 4, 8, 8), col, 255);
        let head = p.fit(&format!("{}  {word}  {}", row.agent, row.since), r.w - 30);
        p.text(f, r.x + 24, y + 2, &head, c.fg, r);
        let sub = p.fit(&format!("pane {} · tab {}", row.pane, row.tab + 1), r.w - 30);
        p.text(f, r.x + 24, y + lh + 1, &sub, c.muted, r);
        hits.push((r, super::Hit::AgentRow(row.pane)));
        y += lh * 2 + 2;
    }
}
