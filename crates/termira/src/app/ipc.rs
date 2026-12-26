//! Handling of remote control requests (`termira msg`) received over IPC.


use termira_config::keys::Action;
use termira_ipc::{PaneInfo, Request, Response, Target};
use termira_layout::Direction;

use super::App;

impl App {
    pub(super) fn resolve(&self, t: &Target) -> Vec<u64> {
        match t {
            Target::Focused => self.focused_id().into_iter().collect(),
            Target::Id(i) => self.panes.contains_key(i).then_some(*i).into_iter().collect(),
            Target::Title(s) => self.panes.keys().copied().filter(|i| self.display_title(*i) == *s).collect(),
            Target::Group(g) => self.panes.iter().filter(|(_, p)| p.group.as_deref() == Some(g)).map(|(i, _)| *i).collect(),
            Target::All => self.ws.all_panes(),
        }
    }

    pub fn handle_ipc(&mut self, req: Request) -> Response {
        let need = |v: Vec<u64>| -> Result<Vec<u64>, Response> {
            if v.is_empty() { Err(Response::err("no matching pane")) } else { Ok(v) }
        };
        let r = match req {
            Request::Ping => Response::Pong { version: env!("CARGO_PKG_VERSION").into() },
            Request::List => {
                let focus = self.focused_id();
                let status = self.status_bar_visible().then(|| self.status_text());
                let mut out = vec![];
                for (ti, t) in self.ws.tabs.iter().enumerate() {
                    let tab_title = self.tab_label(t);
                    for id in t.panes() {
                        if let Some(p) = self.panes.get(&id) {
                            out.push(PaneInfo {
                                id,
                                tab: ti,
                                title: self.display_title(id),
                                cwd: p.session.cwd().map(|c| c.to_string_lossy().into_owned()),
                                group: p.group.clone(),
                                focused: focus == Some(id),
                                size: (p.cols, p.rows),
                                running: !p.session.is_exited(),
                                profile: p.profile.clone(),
                                rules: p.auto_matched.clone(),
                                agent: self.agent_label(id),
                                tab_title: tab_title.clone(),
                                status: status.clone().filter(|_| focus == Some(id)),
                            });
                        }
                    }
                }
                Response::Panes { panes: out }
            }
            Request::NewTab { opts } => match self.new_tab((&opts).into()) {
                Some(id) => Response::Created { id },
                None => Response::err("could not open the tab"),
            },
            Request::NewWindow { .. } => {
                self.spawn_window();
                Response::Ok
            }
            Request::Split { target, orientation, opts } => match need(self.resolve(&target)) {
                Ok(v) => match self.split(orientation, (&opts).into(), Some(v[0])) {
                    Some(id) => Response::Created { id },
                    None => Response::err("could not split"),
                },
                Err(e) => e,
            },
            Request::Focus { target } => match need(self.resolve(&target)) {
                Ok(v) => {
                    self.focus_pane(v[0]);
                    Response::Ok
                }
                Err(e) => e,
            },
            Request::FocusDirection { direction } => {
                let a = match direction {
                    Direction::Up => Action::FocusUp,
                    Direction::Down => Action::FocusDown,
                    Direction::Left => Action::FocusLeft,
                    Direction::Right => Action::FocusRight,
                };
                self.do_action(a);
                Response::Ok
            }
            Request::SendText { target, text } => match need(self.resolve(&target)) {
                Ok(v) => {
                    for id in v {
                        if let Some(p) = self.panes.get(&id) {
                            p.session.write_str(&text);
                        }
                    }
                    Response::Ok
                }
                Err(e) => e,
            },
            Request::GetText { target, scrollback, lines } => match need(self.resolve(&target)) {
                Ok(v) => {
                    let p = &self.panes[&v[0]];
                    let text = if scrollback || lines.is_some() { p.session.all_text(lines) } else { p.session.screen_text() };
                    Response::Text { text }
                }
                Err(e) => e,
            },
            Request::SetTitle { target, title } => match need(self.resolve(&target)) {
                Ok(v) => {
                    for id in v {
                        if let Some(p) = self.panes.get_mut(&id) {
                            p.custom_title = Some(title.clone()).filter(|t| !t.is_empty());
                        }
                    }
                    Response::Ok
                }
                Err(e) => e,
            },
            Request::SetGroup { target, group } => match need(self.resolve(&target)) {
                Ok(v) => {
                    for id in v {
                        if let Some(p) = self.panes.get_mut(&id) {
                            p.group = group.clone();
                        }
                    }
                    Response::Ok
                }
                Err(e) => e,
            },
            Request::Close { target } => match need(self.resolve(&target)) {
                Ok(v) => {
                    for id in v {
                        self.close_pane_request(id, true);
                    }
                    Response::Ok
                }
                Err(e) => e,
            },
            Request::CloseTab => {
                self.close_tab_request(self.ws.active, true);
                Response::Ok
            }
            Request::Zoom { target } => match need(self.resolve(&target)) {
                Ok(v) => {
                    self.focus_pane(v[0]);
                    self.ws.tab_mut().toggle_zoom();
                    Response::Ok
                }
                Err(e) => e,
            },
            Request::Plugin { name } => match self.cfg.plugins.iter().find(|p| p.name == name).map(|p| (p.command.clone(), p.terminal)) {
                Some((cmd, term)) => {
                    self.launch_plugin(&cmd, term);
                    Response::Ok
                }
                None => Response::err(format!("no plugin `{name}` in [[plugins]]")),
            },
            Request::TmuxAttach { session } => match self.tmux_attach(session.as_deref().unwrap_or("")) {
                Ok(()) => Response::Ok,
                Err(e) => Response::err(e),
            },
            Request::Connect { id, sftp } => match self.connect_by_id(&id, sftp) {
                Ok(()) => Response::Ok,
                Err(e) => Response::err(e),
            },
            Request::Layout { name } => match self.open_layout(&name) {
                Ok(()) => Response::Ok,
                Err(e) => Response::err(e),
            },
            Request::Broadcast { mode } => {
                self.broadcast = mode;
                Response::Ok
            }
            Request::ScriptAttach { target, name, detach } => match need(self.resolve(&target)) {
                Ok(v) => {
                    let mut err = None;
                    for id in v {
                        if let Err(e) = self.script_attach(id, &name, detach) {
                            err = Some(e);
                        }
                    }
                    err.map_or(Response::Ok, Response::err)
                }
                Err(e) => e,
            },
            Request::Readonly { target, on } => match need(self.resolve(&target)) {
                Ok(v) => {
                    for id in v {
                        if let Some(p) = self.panes.get_mut(&id) {
                            p.readonly = on;
                        }
                    }
                    Response::Ok
                }
                Err(e) => e,
            },
            Request::Action { name } => match Action::parse(&name) {
                Some(a) => {
                    self.do_action(a);
                    Response::Ok
                }
                None => Response::err(format!("unknown action `{name}` (see `termira config list-actions`)")),
            },
            Request::OverlayKey { key } => match self.overlay_key_ipc(&key) {
                Ok(text) => Response::Text { text },
                Err(e) => Response::err(e),
            },
            Request::SetTabTitle { title } => {
                self.ws.tab_mut().title = Some(title).filter(|t| !t.is_empty());
                Response::Ok
            }
            Request::SetStatus { left, right, clear } => {
                if clear {
                    self.clear_status();
                }
                if left.is_some() || right.is_some() {
                    self.set_status(left.as_deref(), right.as_deref());
                }
                Response::Ok
            }
            Request::SetWindowTitle { title } => {
                self.window_title = Some(title).filter(|t| !t.is_empty());
                if let Some(w) = &self.window {
                    let t = self.window_title.clone().unwrap_or_else(|| self.compose_title());
                    w.set_title(&t);
                }
                Response::Ok
            }
            Request::MovePaneToNewTab { target } => match need(self.resolve(&target)) {
                Ok(v) => {
                    self.move_pane_to_new_tab(v[0]);
                    Response::Ok
                }
                Err(e) => e,
            },
            Request::AdjustPaneSize { target, direction, cells } => match need(self.resolve(&target)) {
                Ok(v) => {
                    let (cw, ch) = self.painter.as_ref().map(|p| (p.cw as f32, p.ch as f32)).unwrap_or((8.0, 16.0));
                    let (area_w, area_h) = (self.body_area.w as f32, self.body_area.h as f32);
                    let frac = match direction {
                        Direction::Left | Direction::Right => cw * cells as f32 / area_w.max(1.0),
                        _ => ch * cells as f32 / area_h.max(1.0),
                    };
                    if let Some(t) = self.ws.find(v[0]) {
                        self.ws.tabs[t].resize(v[0], direction, frac);
                    }
                    Response::Ok
                }
                Err(e) => e,
            },
            Request::Notice { target, text, state, title } => match need(self.resolve(&target)) {
                Ok(v) => {
                    // With text, state or title: an agent declaration; otherwise, only the mark on the tab.
                    let declared = text.is_some() || state.is_some() || title.is_some();
                    let hint = match state.as_deref().map(termira_agent::AgentState::from_id) {
                        Some(None) => return Response::err(format!("unknown state `{}` (running, blocked, idle, done, error)", state.unwrap_or_default())),
                        Some(s) => s,
                        None => None,
                    };
                    for id in v {
                        if let Some(p) = self.panes.get_mut(&id) {
                            p.noticed = true;
                        }
                        if declared {
                            let mut n = termira_agent::osc::RawNotice::simple(termira_agent::osc::Protocol::Msg, text.as_deref().unwrap_or(""));
                            n.title = title.clone();
                            n.hint = hint;
                            self.agent_notice(id, n);
                        }
                    }
                    Response::Ok
                }
                Err(e) => e,
            },
            Request::ReloadConfig => {
                self.reload_config(true);
                Response::Ok
            }
            Request::SaveSession => {
                self.save_session();
                Response::Ok
            }
            Request::Quit => {
                self.quit_request(true);
                Response::Ok
            }
        };
        self.layout();
        self.request_redraw();
        r
    }
}
