//! Pane and tab lifecycle: creation, split, close, relaunch, titles.

use std::path::PathBuf;
use std::sync::Arc;
#[cfg(unix)]
use std::time::Duration;

use termira_config::Profile;
use termira_layout::{Orientation, Tab};
use termira_term::session::{Session, SessionOptions};

use super::{App, PaneState, SpawnReq, UserEvent, expand_tilde};
use crate::ui::{Overlay, Pending};

impl App {
    pub(super) fn build_argv(&self, prof: &Profile, req: &SpawnReq) -> Vec<String> {
        if let Some(a) = &req.argv
            && !a.is_empty() {
                return a.clone();
            }
        let shell = prof.shell.clone().or_else(|| std::env::var("SHELL").ok()).unwrap_or_else(|| termira_shell::detect::fallback_shell().to_string_lossy().into_owned());
        let mut v = vec![shell];
        v.extend(prof.shell_args.iter().cloned());
        // A .app started from Finder inherits the bare launchd environment: only a login shell reads /etc/paths (path_helper) and the
        // profile files, as Terminal.app does. Written, not run on a Mac.
        if prof.login_shell || cfg!(target_os = "macos") {
            v.push("-l".into());
        }
        v
    }

    /// Where a pane of this profile starts when nothing else decides: the profile's `cwd`, or for `"inherit"` the
    /// `--working-directory` given on the command line, else the home directory. Used to restore a session without
    /// `session.restore_cwd`.
    pub(super) fn profile_start_dir(&self, profile: Option<&str>) -> Option<PathBuf> {
        let name = profile.filter(|p| self.cfg.profiles.contains_key(*p)).unwrap_or(&self.cfg.default_profile);
        let prof = self.cfg.profile(Some(name));
        start_dir(&prof.cwd, self.cli.working_directory.clone(), std::env::var_os("HOME").map(PathBuf::from))
    }

    pub(super) fn default_cwd(&self, prof: &Profile, req: &SpawnReq) -> Option<PathBuf> {
        if let Some(c) = &req.cwd {
            return Some(c.clone());
        }
        if prof.cwd == "inherit" {
            return self.focused_pane().and_then(|p| p.session.cwd()).or_else(|| self.cli.working_directory.clone());
        }
        Some(expand_tilde(&prof.cwd))
    }

    pub fn spawn_pane(&mut self, id: u64, req: SpawnReq) -> Result<(), String> {
        // A window opened to restore a saved one: its first pane is the whole saved tree.
        if self.pending_restore.is_some() && self.panes.is_empty() && self.mux_tree_restore_pending() {
            return Ok(());
        }
        let pname = req.profile.clone().filter(|p| self.cfg.profiles.contains_key(p)).unwrap_or_else(|| self.cfg.default_profile.clone());
        let prof = self.cfg.profile(Some(&pname)).clone();
        let theme = self.theme_for(&prof);
        let argv = self.build_argv(&prof, &req);
        let cwd = self.default_cwd(&prof, &req).filter(|d| d.is_dir());
        let (cw, ch) = self.painter.as_ref().map(|p| (p.cw as u16, p.ch as u16)).unwrap_or((8, 16));
        let (cols, rows) = self
            .pane_boxes
            .get(&id)
            .map(|(_, c)| ((c.w / cw as i32).max(2) as u16, (c.h / ch as i32).max(1) as u16))
            .unwrap_or((80, 24));
        let mut env: Vec<(std::ffi::OsString, std::ffi::OsString)> = vec![
            ("TERM".into(), "xterm-256color".into()),
            ("COLORTERM".into(), "truecolor".into()),
            ("TERM_PROGRAM".into(), "termira".into()),
            ("TERM_PROGRAM_VERSION".into(), env!("CARGO_PKG_VERSION").into()),
            ("TERMIRA_PANE".into(), id.to_string().into()),
            ("TERMIRA_SOCKET".into(), self.socket_path.clone().into_os_string()),
        ];
        for (k, v) in &prof.env {
            env.push((k.into(), v.into()));
        }
        // Shell integration (OSC 133 marks, OSC 7 directory) injected without touching the user's
        // files; only for an interactive shell, not for an explicit command.
        let mut argv = argv;
        let mut shell_plan = None;
        if req.argv.as_ref().is_none_or(|a| a.is_empty()) && !argv.is_empty() {
            let args: Vec<std::ffi::OsString> = argv[1..].iter().map(Into::into).collect();
            let plan = termira_shell::prepare(std::ffi::OsStr::new(&argv[0]), &args, &env);
            argv = plan.argv.iter().map(|a| a.to_string_lossy().into_owned()).collect();
            for (k, v) in &plan.env {
                env.retain(|(ek, _)| ek != k);
                env.push((k.clone(), v.clone()));
            }
            if let Some(n) = plan.notice() {
                self.toast(n.to_string());
            }
            shell_plan = Some(plan);
        }
        let proxy = self.proxy.clone();
        let sink: termira_term::session::Sink = Arc::new(move |e| {
            let _ = proxy.send_event(UserEvent::Pane(id, e));
        });
        let opts = SessionOptions {
            id,
            argv: argv.iter().map(Into::into).collect(),
            cwd,
            env,
            cols,
            rows,
            cell_width: cw,
            cell_height: ch,
            scrollback: prof.scrollback_lines,
            osc52_write: prof.osc52_write,
            osc52_read: prof.osc52_read,
            colors: Self::theme_colors(&theme),
        };
        let agent_cmd = self.cfg.agents.enabled
            && self.cfg.agents.persist
            && self.cfg.general.persistence == termira_config::PersistenceBackend::Mux
            && req.argv.as_ref().is_some_and(|a| termira_agent::AgentKind::detect(&a.join(" ")).is_some());
        let persistent = req.persistent.unwrap_or(prof.persistent || self.cli.persistent || agent_cmd) || req.keeper.is_some();
        let mut reattached = false;
        let mut remote_link = None;
        let session = if let Some(link) = &req.tmux {
            // tmux pane: the session reads the pipe fed by `%output`, its keystrokes leave as `send-keys`.
            let stream = link.take_stream().ok_or("tmux pane already taken")?;
            let opts = SessionOptions { cols: link.cols, rows: link.rows, ..opts };
            Session::from_stream(opts, sink, stream)
        } else if let Some(spec) = &req.serial {
            // Serial port: received bytes are shown like a shell's output, keystrokes go out on the port.
            termira_conn::port::SerialPort::open(&spec.device, &spec.config)
                .and_then(|port| termira_conn::transport::serial_session(port, opts, sink))
        } else if let Some(dname) = &req.domain {
            #[cfg(unix)]
            {
                // Remote mux domain: the system `ssh` runs `termira mux proxy` there; the shell and its directory are the remote ones.
                let spec = self.cfg.domains.iter().find(|d| &d.name == dname).ok_or_else(|| format!("unknown domain {dname:?} (see [[domains]])"))?;
                let domain = domain_of(spec, &termira_mux::Paths::default_for_user());
                let name = req.keeper.clone().unwrap_or_else(|| Self::new_keeper_name(id));
                if !self.mux_domains.contains_key(dname) {
                    let g = &self.cfg.general;
                    let roam = termira_mux::roam::RoamConfig {
                        heartbeat: Duration::from_secs(g.roam_heartbeat_secs as u64),
                        dead_after: Duration::from_secs(g.roam_timeout_secs.max(g.roam_heartbeat_secs + 1) as u64),
                        ..Default::default()
                    };
                    let hub = super::mux_pane::MuxHub::connect_domain(&domain, roam, predict_mode(g.predict)).map_err(|e| format!("domain {dname}: {e}"))?;
                    let hub = self.adopt_hub(hub);
                    self.mux_domains.insert(dname.clone(), hub);
                }
                let hub = self.mux_domains.get(dname).cloned().ok_or("domain not connected")?;
                let spec = super::mux_pane::SpawnSpec { argv: Vec::new(), cwd: None, env: Vec::new(), cols, rows };
                let (stream, existed) = hub.open(&name, spec, prof.scrollback_lines as u32).map_err(|e| format!("domain {dname}: {e}"))?;
                reattached = existed;
                remote_link = hub.pane_link(&name);
                Session::from_stream(opts, sink, stream)
            }
        } else if persistent && self.cfg.general.persistence == termira_config::PersistenceBackend::Mux {
            // Persistence through the multiplexer daemon: the shell lives in the daemon, this pane is only a view of it.
            let name = req.keeper.clone().unwrap_or_else(|| Self::new_keeper_name(id));
            let spec = super::mux_pane::SpawnSpec {
                argv: argv.clone(),
                cwd: opts.cwd.as_ref().map(|c| c.display().to_string()),
                env: opts.env.iter().map(|(k, v)| (k.to_string_lossy().into_owned(), v.to_string_lossy().into_owned())).collect(),
                cols,
                rows,
            };
            if self.mux.is_none() {
                let hub = super::mux_pane::MuxHub::connect().map_err(|e| format!("multiplexer daemon: {e}"))?;
                self.mux = Some(self.adopt_hub(hub));
            }
            let hub = self.mux.clone().ok_or("multiplexer daemon is not running")?;
            let (stream, existed) = if req.keeper.is_none() {
                self.mux_tree_stream(id, spec, prof.scrollback_lines as u32, req.mux_attach)?
            } else {
                hub.open(&name, spec, prof.scrollback_lines as u32).map_err(|e| format!("multiplexer daemon: {e}"))?
            };
            reattached = existed;
            Session::from_stream(opts, sink, stream)
        } else if persistent {
            let name = req.keeper.clone().unwrap_or_else(|| Self::new_keeper_name(id));
            reattached = termira_term::keeper::probe(&name).is_some();
            let exe = std::env::current_exe().map_err(|e| e.to_string())?;
            Session::spawn_persistent(opts, &name, &exe, sink)
        } else {
            Session::spawn(opts, sink)
        }
        .map_err(|e| match &req.serial {
            Some(s) => format!("cannot open {}: {e}", s.device),
            None => format!("cannot start `{}`: {e}", argv.first().cloned().unwrap_or_default()),
        })?;
        if !reattached
            && let Some(t) = &req.restore_text
                && !t.is_empty() {
                    session.inject_text(t);
                }
        if let Some(s) = &req.send {
            session.write_str(s);
        }
        let mut stored = req.clone();
        stored.restore_text = None;
        stored.send = None;
        stored.keeper = None;
        stored.mux_attach = None;
        let shell_plan_for_pane = if session.keeper_name().is_some() {
            // The shell outlives the window: leave its temporary files in place.
            if let Some(mut p) = shell_plan {
                p.cleanup.clear();
            }
            None
        } else {
            shell_plan
        };
        self.panes.insert(
            id,
            PaneState {
                session,
                shell_plan: shell_plan_for_pane,
                title: String::new(),
                custom_title: req.title.clone(),
                group: req.group.clone(),
                profile: pname,
                readonly: req.readonly,
                search: None,
                bell_until: None,
                exited: None,
                hints: vec![],
                hints_stale: true,
                cols,
                rows,
                noticed: false,
                plugin_badge: None,
                script_done: None,
                script: Default::default(),
                block_book: termira_blocks::BlockBook::new(),
                block_sel: None,
                replay: Default::default(),
                replay_last: None,
                done_notified: None,
                auto_profile: None,
                auto_matched: Vec::new(),
                auto_seen: None,
                auto_checked: None,
                auto_pending: false,
                hscroll: false,
                hoff: 0,
                hcur: 0,
                status_rows: 0,
                remote: remote_link,
                req: stored,
            },
        );
        Ok(())
    }

    pub(super) fn new_keeper_name(id: u64) -> String {
        let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
        format!("termira-{t:x}-{id}")
    }

    pub fn new_tab(&mut self, req: SpawnReq) -> Option<u64> {
        let id = self.ws.new_tab();
        self.layout();
        match self.spawn_pane(id, req) {
            Ok(()) => {
                self.layout();
                self.after_structure_change();
                Some(id)
            }
            Err(e) => {
                let idx = self.ws.active;
                self.ws.close_tab(idx);
                self.toast(e);
                None
            }
        }
    }

    /// Splits the focused pane and runs `command` (through `sh -c`, like `spawn:`) in the new pane, in the focused pane's directory:
    /// on the right (`split-right:`) or below (`split-down:`).
    pub fn split_run(&mut self, down: bool, command: String) {
        let o = if down { Orientation::Horizontal } else { Orientation::Vertical };
        self.split(o, SpawnReq { argv: Some(vec!["sh".into(), "-c".into(), command]), ..SpawnReq::default() }, None);
    }

    pub fn split(&mut self, o: Orientation, req: SpawnReq, target: Option<u64>) -> Option<u64> {
        let tab_idx = target.and_then(|t| self.ws.find(t)).unwrap_or(self.ws.active);
        let focus = target.unwrap_or_else(|| self.ws.tabs[tab_idx].focus);
        let id = self.ws.alloc();
        if !self.ws.tabs[tab_idx].split(focus, o, id, false) {
            return None;
        }
        self.ws.active = tab_idx;
        // Inherit the cwd of the pane being split.
        let mut req = req;
        if req.cwd.is_none() {
            req.cwd = self.panes.get(&focus).and_then(|p| p.session.cwd());
        }
        if req.profile.is_none() {
            req.profile = self.panes.get(&focus).map(|p| p.profile.clone());
        }
        self.layout();
        match self.spawn_pane(id, req) {
            Ok(()) => {
                self.layout();
                self.after_structure_change();
                Some(id)
            }
            Err(e) => {
                self.ws.tabs[tab_idx].close(id);
                self.layout();
                self.toast(e);
                None
            }
        }
    }

    pub fn after_structure_change(&mut self) {
        if let Some(w) = &self.window {
            let t = self.window_title.clone().unwrap_or_else(|| self.compose_title());
            w.set_title(&t);
        }
        self.request_redraw();
    }

    pub fn compose_title(&self) -> String {
        match self.focused_pane() {
            Some(p) => {
                let t = self.display_title(self.focused_id().unwrap());
                let _ = p;
                format!("{t} — termira")
            }
            None => "termira".into(),
        }
    }

    /// Remove a pane (after its process ended or on request).
    pub fn remove_pane(&mut self, id: u64) {
        // tmux pane: ask tmux, which will send back the new layout.
        if self.tmux_kill(id) {
            return;
        }
        if let Some(p) = self.panes.remove(&id) {
            // Closing a persistent pane on purpose ends its shell; quitting only detaches.
            if p.session.keeper_name().is_some() && !p.session.is_exited() {
                p.session.hangup();
            }
        }
        self.mux_tree_release(id);
        // The floating pane of a tab whose last tile closes goes with the tab.
        let float = self.ws.find(id).and_then(|t| self.ws.tabs[t].floating).filter(|f| *f != id);
        let empty = self.ws.close_pane(id);
        if let Some(f) = float.filter(|f| self.ws.find(*f).is_none())
            && let Some(p) = self.panes.remove(&f)
            && p.session.keeper_name().is_some() && !p.session.is_exited()
        {
            p.session.hangup();
        }
        if empty {
            self.quit = true;
            return;
        }
        self.layout();
        self.after_structure_change();
    }

    pub fn close_pane_request(&mut self, id: u64, force: bool) {
        let Some(p) = self.panes.get(&id) else { return };
        if p.exited.is_some() || p.session.is_exited() {
            self.remove_pane(id);
            return;
        }
        if !force && self.cfg.general.confirm_close && p.session.is_busy() {
            let name = p.session.foreground().unwrap_or_else(|| "a program".into());
            self.overlay = Overlay::Confirm { message: format!("`{name}` is still running.\nClose this pane anyway?"), then: Pending::ClosePane(id) };
            self.request_redraw();
            return;
        }
        self.remove_pane(id);
    }

    pub fn close_tab_request(&mut self, idx: usize, force: bool) {
        let Some(tab) = self.ws.tabs.get(idx) else { return };
        let ids = tab.panes();
        let busy = ids.iter().any(|i| self.panes.get(i).is_some_and(|p| p.session.is_busy()));
        if !force && busy && self.cfg.general.confirm_close {
            self.overlay = Overlay::Confirm { message: "Programs are still running in this tab.\nClose the tab anyway?".into(), then: Pending::CloseTab(idx) };
            self.request_redraw();
            return;
        }
        if ids.iter().any(|i| self.tmux_pane_of(*i).is_some()) {
            for i in &ids {
                self.tmux_kill(*i);
            }
            return;
        }
        for i in ids {
            if let Some(p) = self.panes.remove(&i)
                && p.session.keeper_name().is_some() && !p.session.is_exited() {
                    p.session.hangup();
                }
            self.mux_tree_release(i);
        }
        self.ws.close_tab(idx);
        if self.ws.tabs.is_empty() {
            self.quit = true;
            return;
        }
        self.layout();
        self.after_structure_change();
    }

    pub fn quit_request(&mut self, force: bool) {
        let busy: Vec<String> = self.panes.values().filter(|p| p.session.keeper_name().is_none() && p.session.is_busy()).filter_map(|p| p.session.foreground()).collect();
        if !force && self.cfg.general.confirm_close && !busy.is_empty() {
            self.overlay = Overlay::Confirm { message: format!("{} program(s) still running ({}).\nQuit anyway?", busy.len(), busy.join(", ")), then: Pending::Quit };
            self.request_redraw();
            return;
        }
        self.save_session();
        self.quit = true;
    }

    pub fn display_title(&self, id: u64) -> String {
        let Some(p) = self.panes.get(&id) else { return String::new() };
        if let Some(t) = &p.custom_title {
            return t.clone();
        }
        let prof = self.profile_of(id);
        self.expand_template(id, &prof.title_template, super::templates::CwdForm::Last)
    }

    // ---- broadcast / input -------------------------------------------------------------

    pub fn respawn_pane(&mut self, id: u64) {
        let Some(p) = self.panes.get(&id) else { return };
        if p.exited.is_none() && !p.session.is_exited() {
            self.toast("The program is still running");
            return;
        }
        let mut req = p.req.clone();
        req.cwd = p.session.cwd().or(req.cwd);
        req.title = p.custom_title.clone();
        req.group = p.group.clone();
        req.profile = Some(p.profile.clone());
        self.panes.remove(&id);
        if let Err(e) = self.spawn_pane(id, req) {
            self.toast(e);
            self.remove_pane(id);
        }
        self.layout();
    }

    pub fn move_pane_to_new_tab(&mut self, id: u64) {
        let Some(ti) = self.ws.find(id) else { return };
        if self.ws.tabs[ti].root.count() <= 1 {
            return;
        }
        if self.ws.tabs[ti].close(id) {
            let at = ti + 1;
            self.ws.tabs.insert(at, Tab::new(id));
            self.ws.active = at;
            self.layout();
            self.after_structure_change();
        }
    }

    pub fn focus_pane(&mut self, id: u64) {
        if let Some(t) = self.ws.find(id) {
            self.ws.active = t;
            self.ws.tabs[t].focus = id;
            if self.ws.tabs[t].zoomed.is_some() {
                self.ws.tabs[t].zoomed = Some(id);
            }
        }
        self.after_structure_change();
    }
}

#[cfg(unix)]
/// `general.predict` as the predictor's mode.
pub(super) fn predict_mode(m: termira_config::PredictMode) -> termira_mux::predict::PredictMode {
    use termira_mux::predict::PredictMode as P;
    match m {
        termira_config::PredictMode::Never => P::Never,
        termira_config::PredictMode::Adaptive => P::Adaptive,
        termira_config::PredictMode::Always => P::Always,
    }
}

#[cfg(unix)]
/// The mux domain of a `[[domains]]` entry: SSH (system `ssh`) or direct TLS 1.3.
pub(super) fn domain_of(d: &termira_config::SshDomainSpec, paths: &termira_mux::Paths) -> termira_mux::Domain {
    use termira_mux::tls::{self, Identity, TlsDomain, Trust};
    if d.kind != termira_config::DomainKind::Tls {
        return termira_mux::Domain::Ssh(ssh_domain_of(d));
    }
    let dir = tls::tls_dir(paths);
    let trust = match &d.pin {
        Some(fp) => Trust::Pin(fp.clone()),
        None => Trust::KnownHosts { file: dir.join("known_hosts"), accept_new: d.accept_new },
    };
    let mut t = TlsDomain::new(d.address.as_deref().unwrap_or(""), trust);
    if d.client_cert {
        t.client_identity = Identity::load(&dir, "client").ok();
    }
    t.token = std::env::var("TERMIRA_MUX_TOKEN").unwrap_or_default();
    termira_mux::Domain::Tls(t)
}

#[cfg(unix)]
/// The `termira-mux` SSH domain of a `[[domains]]` entry (the fields were validated with the configuration).
pub(super) fn ssh_domain_of(d: &termira_config::SshDomainSpec) -> termira_mux::SshDomain {
    let mut s = termira_mux::SshDomain::new(&d.host);
    s.user = d.user.clone();
    s.port = d.port;
    s.identity = d.identity_file.clone();
    if !d.remote_command.is_empty() {
        s.remote_cmd = d.remote_command.clone();
    }
    s
}

#[cfg(all(test, unix))]
mod domain_tests {
    use super::ssh_domain_of;

    #[test]
    fn domain_spec_becomes_ssh_argv_without_shell() {
        let d = termira_config::SshDomainSpec { name: "w".into(), kind: Default::default(), address: None, pin: None, client_cert: false, accept_new: false, host: "h.example".into(), user: Some("me".into()), port: Some(2222), identity_file: Some("/k".into()), remote_command: vec![] };
        let a = ssh_domain_of(&d).args().unwrap();
        assert_eq!(a[..4], ["-T", "-o", "BatchMode=yes", "-o"]);
        assert!(a.windows(2).any(|w| w == ["-p", "2222"]) && a.windows(2).any(|w| w == ["-i", "/k"]));
        let tail: Vec<&str> = a.iter().rev().take(4).rev().map(String::as_str).collect();
        assert_eq!(tail, ["me@h.example", "termira", "mux", "proxy"]);
    }
}

/// The directory a profile starts in, without a focused pane to follow: its `cwd`, or for `"inherit"` the command line's
/// `--working-directory`, else the home directory.
fn start_dir(cwd: &str, cli: Option<PathBuf>, home: Option<PathBuf>) -> Option<PathBuf> {
    if cwd == "inherit" {
        return cli.or(home);
    }
    Some(expand_tilde(cwd))
}

#[cfg(test)]
mod start_dir_tests {
    use super::*;

    #[test]
    fn inherit_starts_at_home_unless_the_command_line_says_otherwise() {
        let home = Some(PathBuf::from("/home/u"));
        assert_eq!(start_dir("inherit", None, home.clone()), home);
        assert_eq!(start_dir("inherit", Some("/srv".into()), home.clone()), Some(PathBuf::from("/srv")));
        assert_eq!(start_dir("/opt/work", None, home), Some(PathBuf::from("/opt/work")));
    }
}
