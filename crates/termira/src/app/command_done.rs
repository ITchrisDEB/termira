//! Command-finished notification (OSC 133 `D`): when a long command ends while the
//! window is not focused (or its pane is in a hidden tab), the pane is marked and,
//! if `notify-send` exists, a desktop notification is sent. Settings: `[agents] command_done_notify`,
//! `command_done_min_secs`, `desktop_notifications`; nothing is read from the program's output.

use std::process::{Command, Stdio};

use termira_blocks::{BlockStatus, Blocks};

use super::App;

impl App {
    /// Called on every `Wakeup` of pane `id`.
    pub(crate) fn command_done_check(&mut self, id: u64) {
        if !self.cfg.agents.command_done_notify {
            return;
        }
        let visible = self.focused && self.ws.tabs.get(self.ws.active).is_some_and(|t| t.root.contains(id));
        if visible {
            return;
        }
        let min_ms = u64::from(self.cfg.agents.command_done_min_secs) * 1000;
        let Some(p) = self.panes.get_mut(&id) else { return };
        // The Wakeup event is coalesced until the pane is redrawn: a hidden tab never is,
        // so it is rearmed here to receive the end of the command.
        p.session.take_dirty();
        let found = {
            let t = p.session.term();
            let blocks = Blocks::new(&*t);
            let Some(b) = blocks.last_command().filter(|b| !matches!(b.status, BlockStatus::Running | BlockStatus::Editing)) else { return };
            if p.done_notified == Some(b.id) {
                return;
            }
            // An end older than a few seconds is history (restored session): no noise.
            let recent = b.end.is_some_and(|e| blocks.now_ms().saturating_sub(e.time_ms) < 5000);
            let ms = match (b.output, b.end) {
                (Some(o), Some(e)) if recent => e.time_ms.saturating_sub(o.time_ms),
                _ => 0,
            };
            let cmd = blocks.command_text(b.id).unwrap_or_default();
            (b.id, b.status, ms, cmd)
        };
        let (bid, status, ms, cmd) = found;
        p.done_notified = Some(bid);
        if ms < min_ms {
            return;
        }
        p.noticed = true;
        let ok = matches!(status, BlockStatus::Succeeded | BlockStatus::Finished);
        let shown: String = cmd.lines().next().unwrap_or("").chars().take(80).collect();
        let title = if ok { "Command finished" } else { "Command failed" };
        let body = format!("{shown}\n{} s", ms / 1000);
        self.request_redraw();
        if self.cfg.agents.desktop_notifications {
            // No shell: arguments passed as-is, output ignored.
            let _ = Command::new("notify-send").args(["-a", "termira", title, &body]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn();
        }
    }
}
