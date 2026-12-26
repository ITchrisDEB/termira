//! Pane events and the winit loop (`ApplicationHandler`).

use std::time::{Duration, Instant};

use termira_term::session::PaneEvent;
use termira_term::term::TermMode;
use winit::event::{Ime, WindowEvent};
use winit::event_loop::ActiveEventLoop;
use winit::window::WindowId;

use crate::app::{App, UserEvent};
use crate::ui::Overlay;

impl App {
    pub(super) fn on_pane_event(&mut self, id: u64, e: PaneEvent) {
        match e {
            PaneEvent::Wakeup => {
                if let Some(p) = self.panes.get_mut(&id) {
                    p.hints_stale = true;
                    if p.search.is_some() {
                        // keep highlights fresh while output streams
                    }
                }
                self.triggers_observe(id);
                self.command_done_check(id);
                self.script_command_end(id);
                self.script_output_lines(id);
                self.script_ssh_check(id);
                self.auto_profile_check(id);
                self.agents_observe(id);
                self.replay_capture(id);
                if self.ws.tabs.get(self.ws.active).is_some_and(|t| t.contains(id)) {
                    self.request_redraw();
                }
            }
            PaneEvent::Title(t) => {
                if let Some(p) = self.panes.get_mut(&id) {
                    p.title = t.unwrap_or_default();
                }
                if let Some(t) = self.panes.get(&id).map(|p| p.title.clone()) {
                    self.script_fire(id, termira_plugin::Event::Title(t));
                }
                if self.focused_id() == Some(id) {
                    self.after_structure_change();
                }
                self.request_redraw();
            }
            PaneEvent::Bell => {
                self.script_fire(id, termira_plugin::Event::Bell);
                let mode = self.profile_of(id).bell;
                let background = self.ws.tabs.get(self.ws.active).is_none_or(|t| !t.contains(id));
                if let Some(p) = self.panes.get_mut(&id) {
                    if background {
                        p.noticed = true;
                    }
                    if matches!(mode, termira_config::BellMode::Visual | termira_config::BellMode::Both) {
                        p.bell_until = Some(Instant::now() + Duration::from_millis(160));
                    }
                }
                if matches!(mode, termira_config::BellMode::Urgent | termira_config::BellMode::Both) && !self.focused
                    && let Some(w) = &self.window {
                        w.request_user_attention(Some(winit::window::UserAttentionType::Informational));
                    }
                self.request_redraw();
            }
            PaneEvent::Clipboard { selection, text } => self.clip.set(&text, selection),
            PaneEvent::ClipboardLoad { selection, format } => {
                if self.profile_of(id).osc52_read {
                    let t = self.clip.get(selection);
                    if let Some(p) = self.panes.get(&id) {
                        p.session.write_str(&format(&t));
                    }
                }
            }
            PaneEvent::Cwd(path) => {
                self.script_cwd(id, &path);
                self.auto_profile_check(id);
            }
            PaneEvent::Notify(body) => self.osc_notify(id, &body),
            PaneEvent::Announce(text) => {
                // Only the focused pane may speak (a background pane must not interrupt the reader); rate-limited in `Handle`.
                if self.focused_id() == Some(id)
                    && let Some(h) = &self.a11y
                {
                    h.announce(id, &text);
                }
            }
            PaneEvent::FileTransfer(body) => self.on_file_transfer(id, &body),
            PaneEvent::Exited(code) => {
                self.script_exit_code(id, code);
                let policy = self.profile_of(id).close_on_exit;
                let keep = match policy {
                    termira_config::CloseOnExit::Always => false,
                    termira_config::CloseOnExit::Clean => code != Some(0),
                    termira_config::CloseOnExit::Never => true,
                };
                if keep {
                    if let Some(p) = self.panes.get_mut(&id) {
                        p.exited = Some(code);
                    }
                    self.request_redraw();
                } else {
                    self.remove_pane(id);
                }
            }
        }
    }
}

impl App {
    /// Does the window already exist? Otherwise it is created (first wakeup of the loop, or a window added along the way).
    pub fn on_resumed(&mut self, el: &ActiveEventLoop) {
        if self.window.is_none() && !self.quit {
            self.start(el);
            if self.window_index == 0 {
                self.wizard_if_first_run();
            }
        }
    }

    pub fn on_window_event(&mut self, el: &ActiveEventLoop, _id: WindowId, ev: WindowEvent) {
        match ev {
            WindowEvent::CloseRequested => self.quit_request(false),
            WindowEvent::Resized(_) => {
                if let Some(w) = &self.window {
                    let s = w.inner_size();
                    self.frame.resize(s.width.max(1) as usize, s.height.max(1) as usize);
                }
                self.layout();
            }
            WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
                self.scale = scale_factor as f32;
                self.apply_font();
            }
            WindowEvent::RedrawRequested => self.draw(),
            WindowEvent::ModifiersChanged(m) => {
                self.mods = m.state();
                self.request_redraw();
            }
            WindowEvent::KeyboardInput { event, .. } => self.on_key(event),
            WindowEvent::Ime(Ime::Preedit(text, cursor)) => {
                // ibus sends the same empty preedit again and again: redraw only on a real change.
                let pre = crate::ime::Preedit::new(text, cursor);
                if pre != self.preedit {
                    self.preedit = pre;
                    self.request_redraw();
                }
            }
            WindowEvent::Ime(Ime::Enabled) => {
                self.ime_area = None;
                self.request_redraw();
            }
            WindowEvent::Ime(Ime::Disabled) => {
                self.preedit = None;
                self.request_redraw();
            }
            WindowEvent::Ime(Ime::Commit(text)) => {
                self.preedit = None;
                let dup = self.last_text_sent.as_ref().is_some_and(|(t, at)| *t == text && at.elapsed() < Duration::from_millis(60));
                if !dup && matches!(self.overlay, Overlay::None) {
                    self.send_input(text.as_bytes());
                }
            }
            WindowEvent::CursorMoved { position, .. } => self.on_cursor_moved(position.x as f32, position.y as f32),
            WindowEvent::MouseInput { state, button, .. } => self.on_mouse_button(button, state),
            WindowEvent::MouseWheel { delta, .. } => self.on_wheel(delta),
            WindowEvent::Focused(f) => {
                self.focused = f;
                self.ime_area = None;
                if let Some(id) = self.focused_id()
                    && let Some(p) = self.panes.get(&id) {
                        let mut t = p.session.term();
                        t.is_focused = f;
                        if t.mode().contains(TermMode::FOCUS_IN_OUT) {
                            drop(t);
                            p.session.write(if f { b"\x1b[I" } else { b"\x1b[O" });
                        }
                    }
                self.request_redraw();
            }
            WindowEvent::ThemeChanged(t) => {
                self.prefers_dark = t == winit::window::Theme::Dark;
                self.refresh_theme();
                self.request_redraw();
            }
            // X11, Windows, macOS (Wayland: `UserEvent::FileDrop`). Pasted, so programs with bracketed paste (Claude Code, editors)
            // see it as a paste and not as typed keys.
            WindowEvent::DroppedFile(path) => {
                let q = crate::clipboard::shell_quote(&path.to_string_lossy());
                self.paste_text(format!("{q} "), false);
                self.request_redraw();
            }
            _ => {}
        }
        if self.quit {
            self.finish(el);
        }
    }

    pub fn on_user_event(&mut self, el: &ActiveEventLoop, ev: UserEvent) {
        match ev {
            UserEvent::Pane(id, e) => self.on_pane_event(id, e),
            UserEvent::Tmux(e) => self.on_tmux_event(e),
            UserEvent::Assistant(_, r) => self.assistant_done(r),
            UserEvent::Mux => self.on_mux_event(),
            UserEvent::Git => {
                if self.git.borrow_mut().collect() {
                    self.request_redraw();
                }
            }
            UserEvent::FileDrop { x, y, text, .. } => self.on_file_drop(x, y, text),
            UserEvent::Ipc(req, tx) => {
                let r = self.handle_ipc(req);
                let _ = tx.send(r);
            }
            UserEvent::ConfigChanged => {
                if self.cfg.general.watch_config {
                    self.reload_config(true);
                }
            }
        }
        if self.quit {
            self.finish(el);
        }
    }

    /// Periodic tasks of this window; returns the deadline of the next useful wakeup (the main loop takes the minimum of every window).
    pub fn on_about_to_wait(&mut self, el: &ActiveEventLoop) -> Option<Instant> {
        let now = Instant::now();
        let mut next: Option<Instant> = None;
        let want = |t: Instant, next: &mut Option<Instant>| {
            *next = Some(next.map_or(t, |n| n.min(t)));
        };
        // Cursor blink
        let blink = self.focused_id().map(|i| self.profile_of(i).cursor_blink).unwrap_or(false) && self.focused;
        if blink {
            let due = self.last_blink + Duration::from_millis(530);
            if now >= due {
                self.blink_on = !self.blink_on;
                self.last_blink = now;
                self.request_redraw();
            }
            want(self.last_blink + Duration::from_millis(530), &mut next);
        }
        // Bell flash end
        let mut flash_pending = None;
        for p in self.panes.values_mut() {
            if let Some(t) = p.bell_until {
                if t <= now {
                    p.bell_until = None;
                    self.redraw = true;
                } else {
                    flash_pending = Some(t);
                }
            }
        }
        if let Some(t) = flash_pending {
            want(t, &mut next);
        }
        // Automatic profiles: evaluations skipped during output bursts
        if let Some(t) = self.auto_profile_tick(now) {
            want(t, &mut next);
        }
        if let Some(t) = self.expire_chain(now) {
            want(t, &mut next);
        }
        if let Some(t) = self.status_tick(now) {
            want(t, &mut next);
        }
        self.wizard_tick();
        if let Some(t) = self.script_tick() {
            want(t, &mut next);
        }
        if let Some(t) = self.a11y_tick(now) {
            want(t, &mut next);
        }
        if let Some(t) = self.file_transfer_tick(now) {
            want(t, &mut next);
        }
        if let Some(t) = self.gfx_tick(now) {
            want(t, &mut next);
        }
        if let Some(t) = self.smooth_tick(now) {
            want(t, &mut next);
        }
        // Agents: idle state and notifications
        if let Some(t) = self.agents_tick(now) {
            want(t, &mut next);
        }
        // Toast
        if let Overlay::Message { until, .. } = &self.overlay {
            if *until <= now {
                self.overlay = Overlay::None;
                self.redraw = true;
            } else {
                want(*until, &mut next);
            }
        }
        // Persistent layout in the daemon's tree
        self.mux_tree_sync();
        // Autosave
        let every = self.cfg.session.autosave_secs;
        if every > 0 && self.started {
            let due = self.last_autosave + Duration::from_secs(every as u64);
            if now >= due {
                self.last_autosave = now;
                self.save_session();
            }
            want(self.last_autosave + Duration::from_secs(every as u64), &mut next);
        }
        if self.redraw
            && let Some(w) = &self.window {
                w.request_redraw();
            }
        if self.quit {
            self.finish(el);
        }
        next
    }
}
