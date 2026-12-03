//! File transfer over the TTY (kitty protocol, `OSC 5113`): connects `termira_xfer` to the panes.
//! One session per pane. The user must accept each session (confirmation overlay), except with a pre-shared password
//! (`general.file_transfer_password`). Data to send to the program is pumped in small chunks so the interface does not freeze.

use std::time::{Duration, Instant};

use termira_xfer::wire::Action;
use termira_xfer::{Policy, Transfer};

use super::App;
use crate::ui::{Overlay, Pending};

const PUMP_CHUNKS: usize = 24;
const PUMP_EVERY: Duration = Duration::from_millis(4);

/// Splits `text` into lines of at most `width` characters (the confirmation overlay does not wrap on its own).
fn wrap(text: &str, width: usize) -> String {
    let mut out = String::new();
    let mut line = 0;
    for word in text.split_whitespace() {
        let w = word.chars().count();
        if line > 0 && line + 1 + w > width {
            out.push('\n');
            line = 0;
        } else if line > 0 {
            out.push(' ');
            line += 1;
        }
        out.push_str(word);
        line += w;
    }
    out
}

impl App {
    fn xfer_write(&self, id: u64, replies: &[termira_xfer::Reply]) {
        if let Some(p) = self.panes.get(&id) {
            for r in replies {
                p.session.write_str(&r.to_osc());
            }
        }
    }

    /// An `OSC 5113` command arrived from the program of pane `id`.
    pub(crate) fn on_file_transfer(&mut self, id: u64, body: &str) {
        let Some(cmd) = termira_xfer::parse(body) else { return };
        let starts = matches!(cmd.action, Action::Send | Action::Receive);
        let home = std::env::var_os("HOME").map(std::path::PathBuf::from);
        let Some(home) = home.filter(|_| self.cfg.general.file_transfer) else {
            if starts {
                let r = termira_xfer::wire::Reply::status(&cmd.id, None, "EPERM:File transfer is disabled");
                self.xfer_write(id, &[r]);
            }
            return;
        };
        let password = Some(self.cfg.general.file_transfer_password.clone());
        let t = self.xfers.entry(id).or_insert_with(|| Transfer::new(Policy::new(&home, &[]), password));
        let out = t.handle(cmd);
        let notice = t.take_notice();
        self.xfer_write(id, &out.replies);
        if let Some(text) = out.ask {
            let title = self.display_title(id);
            self.xfer_asks.push_back((id, format!("{title}\n\n{}", wrap(&text, 66))));
            self.xfer_show_ask();
        }
        if let Some(n) = notice {
            self.toast(n);
        }
        self.request_redraw();
    }

    /// Shows the next approval request if nothing else is displayed.
    pub(crate) fn xfer_show_ask(&mut self) {
        if !matches!(self.overlay, Overlay::None) {
            return;
        }
        while let Some((id, message)) = self.xfer_asks.pop_front() {
            if self.xfers.get(&id).is_some_and(Transfer::busy) && self.panes.contains_key(&id) {
                self.overlay = Overlay::Confirm { message, then: Pending::FileTransfer(id) };
                self.request_redraw();
                return;
            }
        }
    }

    /// The user's answer to the approval request of pane `id`.
    pub(crate) fn file_transfer_answer(&mut self, id: u64, allow: bool) {
        let Some(t) = self.xfers.get_mut(&id) else { return };
        let out = t.answer(allow);
        let notice = t.take_notice();
        self.xfer_write(id, &out.replies);
        if let Some(n) = notice {
            self.toast(n);
        }
        self.xfer_show_ask();
    }

    /// Call on every wakeup: cleans up sessions of closed panes, pumps data, shows pending requests.
    pub(crate) fn file_transfer_tick(&mut self, now: Instant) -> Option<Instant> {
        if self.xfers.is_empty() && self.xfer_asks.is_empty() {
            return None;
        }
        let gone: Vec<u64> = self.xfers.keys().copied().filter(|id| !self.panes.contains_key(id)).collect();
        for id in gone {
            self.xfers.remove(&id);
        }
        self.xfer_show_ask();
        let ids: Vec<u64> = self.xfers.iter().filter(|(_, t)| t.wants_pump()).map(|(id, _)| *id).collect();
        let mut more = false;
        for id in ids {
            let Some(t) = self.xfers.get_mut(&id) else { continue };
            let replies = t.pump(PUMP_CHUNKS);
            more |= t.wants_pump();
            self.xfer_write(id, &replies);
        }
        // A finished session frees its slot: remove it so the application is not woken for nothing.
        self.xfers.retain(|_, t| t.busy() || t.wants_pump());
        more.then_some(now + PUMP_EVERY)
    }
}

impl App {
    /// Image animations (Kitty `a=a`): advances the frames of each pane, redraws if one changed, and returns the next deadline.
    pub(crate) fn gfx_tick(&mut self, now: Instant) -> Option<Instant> {
        let ms = now.saturating_duration_since(self.gfx_epoch).as_millis() as u64;
        let mut changed = false;
        let mut next: Option<u64> = None;
        for p in self.panes.values() {
            let mut t = p.session.term();
            changed |= t.graphics_tick(ms);
            if let Some(d) = t.graphics_next_deadline() {
                next = Some(next.map_or(d, |n| n.min(d)));
            }
        }
        if changed {
            self.request_redraw();
        }
        next.map(|d| self.gfx_epoch + Duration::from_millis(d))
    }
}
