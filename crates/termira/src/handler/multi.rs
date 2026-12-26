//! Main loop with several windows in one process: each window is an `App` (its panes, tabs, window and surface);
//! `Multi` routes winit events to the right one and creates the new windows that were requested (`new-window` action).
//!
//! * Window event: to the `App` that owns this `WindowId`.
//! * Pane event: the window that owns the pane (otherwise, the [`ID_SLICE`] identifier range of the identifier).
//! * Pane moved to the next/previous window (`move-pane-to-next-window`): same hand-over as a detached tab, into the target's active tab.
//! * Detached tab (`detach-tab`): it moves, with its live panes, to a new window.
//! * `msg` command (IPC): to the focused window, otherwise the first one.
//! * The process exits when the last window closes.

use std::time::Instant;

use winit::application::ApplicationHandler;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, ControlFlow};
use winit::window::WindowId;

use crate::app::{App, UserEvent, ID_SLICE};

pub struct Multi {
    pub apps: Vec<App>,
    /// Index of the next window to be created.
    next_index: u64,
}

/// Index of the window after (or before, wrapping around) window `i` among `n`.
fn neighbor_window(i: usize, n: usize, forward: bool) -> usize {
    if n == 0 {
        return 0;
    }
    if forward { (i + 1) % n } else { (i + n - 1) % n }
}

/// The window that shows the join prompts: the focused one, otherwise the first.
fn pick_host(focused: &[bool]) -> Option<usize> {
    focused.iter().position(|f| *f).or(if focused.is_empty() { None } else { Some(0) })
}

impl Multi {
    pub fn new(first: App) -> Multi {
        Multi { apps: vec![first], next_index: 1 }
    }

    /// Creates the requested windows and removes those that have closed; exits if none remain.
    fn settle(&mut self, el: &ActiveEventLoop) {
        loop {
            let n = self.apps.len();
            for a in &mut self.apps {
                a.open_windows = n;
            }
            // Panes to hand to the neighbouring window (their programs keep running: same mechanism as `detach-tab`).
            for i in 0..n {
                let Some((id, forward)) = self.apps[i].pane_window_request.take() else { continue };
                let j = neighbor_window(i, n, forward);
                if j == i {
                    continue;
                }
                if let Some(p) = self.apps[i].take_pane(id) {
                    self.apps[j].receive_pane(id, p);
                }
            }
            let mut wanted: Vec<Option<std::path::PathBuf>> = Vec::new();
            for a in &mut self.apps {
                if let Some(cwd) = a.new_window_request.take() {
                    wanted.push(cwd);
                }
            }
            // Tabs to detach: each one goes into a new window, with its live panes.
            let mut detached = Vec::new();
            // Panes and tabs dropped outside their window with the mouse: into the window under the pointer when the platform
            // tells where the windows are, otherwise into a new window.
            for i in 0..n {
                let Some(d) = self.apps[i].drop_out.take() else { continue };
                let target = d.screen.and_then(|(sx, sy)| (0..n).find(|&j| j != i && self.apps[j].contains_screen(sx, sy)));
                let Some((tab, panes)) = self.apps[i].take_dropped(d.what) else { continue };
                match target {
                    Some(j) => {
                        if matches!(d.what, crate::app::Dragged::Pane(_)) && panes.len() == 1 {
                            for (id, p) in panes {
                                self.apps[j].receive_pane_at(id, p, d.screen);
                            }
                        } else {
                            self.apps[j].receive_tab(tab, panes);
                        }
                        if let Some(w) = &self.apps[j].window {
                            w.focus_window();
                        }
                    }
                    None => detached.push((tab, panes)),
                }
            }
            for a in &mut self.apps {
                if std::mem::take(&mut a.detach_request)
                    && let Some(t) = a.take_active_tab()
                {
                    detached.push(t);
                }
            }
            for t in detached {
                let Some(base) = self.apps.first() else { break };
                let mut cli = base.cli.clone();
                cli.command = None;
                cli.layout = None;
                cli.select_layout = false;
                cli.restore = false;
                cli.no_restore = true;
                let mut app = App::new_indexed(cli, base.proxy.clone(), base.cfg.clone(), base.cfg_path.clone(), self.next_index);
                app.auto_rules = base.auto_rules.clone();
                app.adopt = Some(t);
                self.next_index += 1;
                app.on_resumed(el);
                self.apps.push(app);
            }
            if wanted.is_empty() {
                break;
            }
            for cwd in wanted {
                let Some(base) = self.apps.first() else { break };
                let mut cli = base.cli.clone();
                // An added window does not replay the original command line (program, layout, restore).
                cli.command = None;
                cli.layout = None;
                cli.select_layout = false;
                cli.restore = false;
                cli.no_restore = true;
                cli.working_directory = cwd.or(cli.working_directory);
                let mut app = App::new_indexed(cli, base.proxy.clone(), base.cfg.clone(), base.cfg_path.clone(), self.next_index);
                app.auto_rules = base.auto_rules.clone();
                self.next_index += 1;
                app.on_resumed(el);
                self.apps.push(app);
            }
        }
        self.apps.retain(|a| !a.quit);
        self.share_sync();
        if self.apps.is_empty() {
            // The drop thread reads winit's Wayland connection: stopped before the loop closes it.
            #[cfg(all(unix, not(target_os = "macos")))]
            crate::dnd::shutdown();
            el.exit();
        }
    }

    /// Join-request prompts across windows (each window has its own copy of every request): one window (the focused one, else the first)
    /// shows them; a request answered anywhere is dropped from all the windows, and prompts already showing it are closed.
    fn share_sync(&mut self) {
        let mut done = Vec::new();
        for a in &mut self.apps {
            done.extend(a.share_take_answered());
        }
        let shown: Vec<_> = self.apps.iter().filter_map(|a| a.share_shown()).collect();
        let focus: Vec<bool> = self.apps.iter().map(|a| a.focused).collect();
        let host = pick_host(&focus);
        for (i, a) in self.apps.iter_mut().enumerate() {
            a.share_set_host(Some(i) == host);
            for (k, r) in &done {
                a.share_forget(k, *r, true);
            }
            for (k, r) in &shown {
                a.share_forget(k, *r, false);
            }
            a.share_show_ask();
        }
    }

    /// Window that owns this pane: the one that has it in its table (a detached tab keeps its original identifiers), otherwise the one of its range.
    fn owner_of_pane(&mut self, id: u64) -> Option<&mut App> {
        let index = id / ID_SLICE;
        let i = self.apps.iter().position(|a| a.panes.contains_key(&id)).or_else(|| self.apps.iter().position(|a| a.window_index == index))?;
        self.apps.get_mut(i)
    }
}

impl ApplicationHandler<UserEvent> for Multi {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        for a in &mut self.apps {
            a.on_resumed(el);
        }
        self.settle(el);
    }

    fn window_event(&mut self, el: &ActiveEventLoop, id: WindowId, ev: WindowEvent) {
        if let Some(a) = self.apps.iter_mut().find(|a| a.window.as_ref().is_some_and(|w| w.id() == id)) {
            a.on_window_event(el, id, ev);
        }
        self.settle(el);
    }

    fn user_event(&mut self, el: &ActiveEventLoop, ev: UserEvent) {
        match ev {
            UserEvent::Pane(id, e) => {
                if let Some(a) = self.owner_of_pane(id) {
                    a.on_user_event(el, UserEvent::Pane(id, e));
                }
            }
            UserEvent::Ipc(req, tx) => {
                let target = self.apps.iter().position(|a| a.focused).unwrap_or(0);
                if let Some(a) = self.apps.get_mut(target) {
                    a.on_user_event(el, UserEvent::Ipc(req, tx));
                }
            }
            UserEvent::ConfigChanged => {
                for a in &mut self.apps {
                    a.on_user_event(el, UserEvent::ConfigChanged);
                }
            }
            UserEvent::Assistant(id, r) => {
                if let Some(a) = self.owner_of_pane(id) {
                    a.on_user_event(el, UserEvent::Assistant(id, r));
                }
            }
            UserEvent::Mux => {
                for a in &mut self.apps {
                    a.on_user_event(el, UserEvent::Mux);
                }
            }
            UserEvent::Git => {
                for a in &mut self.apps {
                    a.on_user_event(el, UserEvent::Git);
                }
            }
            UserEvent::FileDrop { surface, x, y, text } => {
                // The window whose surface received the drop, otherwise the focused one.
                let target = self.apps.iter().position(|a| a.wl_surface == Some(surface)).or_else(|| self.apps.iter().position(|a| a.focused)).unwrap_or(0);
                if let Some(a) = self.apps.get_mut(target) {
                    a.on_user_event(el, UserEvent::FileDrop { surface, x, y, text });
                }
            }
            UserEvent::Tmux(e) => {
                // tmux control mode is attached to a single window: the one that opened it.
                let target = self.apps.iter().position(|a| a.tmux_attached()).unwrap_or(0);
                if let Some(a) = self.apps.get_mut(target) {
                    a.on_user_event(el, UserEvent::Tmux(e));
                }
            }
        }
        self.settle(el);
    }

    fn exiting(&mut self, _el: &ActiveEventLoop) {
        #[cfg(all(unix, not(target_os = "macos")))]
        crate::dnd::shutdown();
    }

    fn about_to_wait(&mut self, el: &ActiveEventLoop) {
        self.settle(el);
        let mut next: Option<Instant> = None;
        for a in &mut self.apps {
            if let Some(t) = a.on_about_to_wait(el) {
                next = Some(next.map_or(t, |n| n.min(t)));
            }
        }
        self.settle(el);
        match next {
            Some(t) => el.set_control_flow(ControlFlow::WaitUntil(t)),
            None => el.set_control_flow(ControlFlow::Wait),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::pick_host;

    #[test]
    fn neighbour_window_wraps_around() {
        assert_eq!(super::neighbor_window(0, 3, true), 1);
        assert_eq!(super::neighbor_window(2, 3, true), 0);
        assert_eq!(super::neighbor_window(0, 3, false), 2);
        assert_eq!(super::neighbor_window(1, 2, false), 0);
        assert_eq!(super::neighbor_window(0, 1, true), 0);
    }

    #[test]
    fn only_one_window_hosts_the_prompt() {
        assert_eq!(pick_host(&[]), None);
        assert_eq!(pick_host(&[false, false]), Some(0));
        assert_eq!(pick_host(&[false, true, false]), Some(1));
    }
}
