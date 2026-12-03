//! tmux control mode (`tmux -C`) wired to the interface: each tmux window becomes a tab, each
//! tmux pane an application pane whose content comes from `%output` notifications, and whose keystrokes
//! go back through `send-keys -H`. The layout follows tmux `%layout-change`; the client size is sent
//! with `refresh-client -C`. tmux stays in charge: closing a pane sends `kill-pane` and the tab disappears when
//! tmux says so. Command targets are always numeric identifiers (see `termira_tmux::commands`).
//!
//! Limits: pane titles are not shown in the tmux frames, sizes are deduced from the available area
//! to within a few cells (the title bars take some), no `%pause`, no copy of the tmux clipboard.

use std::collections::{HashMap, VecDeque};
use std::fs::File;
use std::io::{Read, Write};
#[cfg(unix)]
use std::os::fd::{AsRawFd, FromRawFd};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::{Arc, Mutex};

use termira_layout::{Node, Orientation, Tab};
use termira_term::session::ExternalStream;
use termira_tmux::ids::{PaneId, WindowId};
use termira_tmux::layout::Layout;
use termira_tmux::limits::Limits;
use termira_tmux::notify::Notification;
use termira_tmux::parser::{ControlParser, Event, Reply};

use super::state::{SpawnReq, UserEvent};
use super::App;

/// What is expected as the reply to a command that was sent (tmux replies in order).
#[derive(Debug, Clone, Copy)]
enum Waiting {
    ListWindows,
    Capture(u32),
    Cursor(u32),
    Ignore,
}

struct TmuxPane {
    app_id: u64,
    window: u32,
    /// Write end of the pipe the session reads: `%output` bytes are written there.
    data_w: File,
}

/// Active tmux client.
pub struct TmuxClient {
    child: Child,
    stdin: Arc<Mutex<ChildStdin>>,
    panes: HashMap<u32, TmuxPane>,
    /// tmux window -> anchor pane of its tab.
    windows: HashMap<u32, u64>,
    waiting: VecDeque<Waiting>,
    size: (u32, u32),
}

impl Drop for TmuxClient {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Link from an application pane to a tmux pane (carried by `SpawnReq`).
#[derive(Clone)]
pub struct TmuxLink {
    pub pane: u32,
    pub cols: u16,
    pub rows: u16,
    stream: Arc<Mutex<Option<ExternalStream>>>,
}

impl std::fmt::Debug for TmuxLink {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "TmuxLink(%{} {}x{})", self.pane, self.cols, self.rows)
    }
}

impl TmuxLink {
    pub fn take_stream(&self) -> Option<ExternalStream> {
        self.stream.lock().ok()?.take()
    }
}

/// Keystrokes of a pane: each write becomes `send-keys -H` toward tmux.
struct Keys {
    pane: PaneId,
    stdin: Arc<Mutex<ChildStdin>>,
}

impl Write for Keys {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        let mut w = self.stdin.lock().map_err(|_| std::io::Error::other("tmux"))?;
        for cmd in termira_tmux::commands::send_keys(self.pane, buf) {
            w.write_all(cmd.as_bytes())?;
        }
        w.flush()?;
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[cfg(unix)]
fn pipe() -> std::io::Result<(File, File)> {
    let mut fds = [0 as libc::c_int; 2];
    // SAFETY: fds is an array of two integers that pipe2 fills.
    #[cfg(not(target_os = "macos"))]
    let r = unsafe { libc::pipe2(fds.as_mut_ptr(), libc::O_CLOEXEC) };
    // macOS has no pipe2: pipe, then close-on-exec on both ends.
    #[cfg(target_os = "macos")]
    let r = unsafe {
        let r = libc::pipe(fds.as_mut_ptr());
        if r == 0 {
            libc::fcntl(fds[0], libc::F_SETFD, libc::FD_CLOEXEC);
            libc::fcntl(fds[1], libc::F_SETFD, libc::FD_CLOEXEC);
        }
        r
    };
    if r != 0 {
        return Err(std::io::Error::last_os_error());
    }
    // SAFETY: fresh descriptors, with no other owner.
    Ok(unsafe { (File::from_raw_fd(fds[0]), File::from_raw_fd(fds[1])) })
}

/// Accepted session name: letters, digits, `_` and `-` (never passed to a shell).
fn valid_session(s: &str) -> bool {
    !s.is_empty() && s.len() <= 64 && !s.starts_with('-') && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// Application binary tree from a tmux layout: the first child against the rest, in proportion to the sizes.
fn to_node(l: &Layout, map: &HashMap<u32, u64>) -> Node {
    match l {
        Layout::Pane { id, .. } => Node::pane(map[&id.0]),
        Layout::Split { side_by_side, children, .. } => {
            let size = |c: &Layout| if *side_by_side { c.size().0 } else { c.size().1 } as f32;
            fn build(cs: &[&Layout], side: bool, map: &HashMap<u32, u64>) -> Node {
                let size = |c: &Layout| if side { c.size().0 } else { c.size().1 } as f32;
                if cs.len() == 1 {
                    return to_node(cs[0], map);
                }
                let first = size(cs[0]);
                let rest: f32 = cs[1..].iter().map(|c| size(c) + 1.0).sum();
                let ratio = (first / (first + rest)).clamp(termira_layout::MIN_RATIO, 1.0 - termira_layout::MIN_RATIO);
                Node::Split {
                    orientation: if side { Orientation::Vertical } else { Orientation::Horizontal },
                    ratio,
                    a: Box::new(to_node(cs[0], map)),
                    b: Box::new(build(&cs[1..], side, map)),
                }
            }
            let _ = size;
            let refs: Vec<&Layout> = children.iter().collect();
            build(&refs, *side_by_side, map)
        }
    }
}

impl App {
    /// `tmux-attach` action / `msg tmux-attach`: attaches to (or creates) the session `name`.
    pub(crate) fn tmux_attach(&mut self, name: &str) -> Result<(), String> {
        if self.tmux.is_some() {
            return Err("a tmux session is already attached".into());
        }
        let name = if name.is_empty() { "termira" } else { name };
        if !valid_session(name) {
            return Err("tmux session name: letters, digits, `_` and `-` only".into());
        }
        let mut child = Command::new("tmux")
            .args(["-C", "new-session", "-A", "-s", name])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("cannot run tmux: {e}"))?;
        let stdin = child.stdin.take().ok_or("tmux: no stdin")?;
        let mut stdout = child.stdout.take().ok_or("tmux: no stdout")?;
        let proxy = self.proxy.clone();
        std::thread::Builder::new()
            .name("tmux-reader".into())
            .spawn(move || {
                let mut parser = ControlParser::new(Limits::default());
                let mut buf = vec![0u8; 16 * 1024];
                loop {
                    match stdout.read(&mut buf) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => {
                            let mut events: Vec<Event> = Vec::new();
                            parser.feed(&buf[..n], &mut |e| events.push(e));
                            for e in events {
                                if proxy.send_event(UserEvent::Tmux(e)).is_err() {
                                    return;
                                }
                            }
                        }
                    }
                }
                let _ = proxy.send_event(UserEvent::Tmux(Event::Notification(Notification::Exit(None))));
            })
            .map_err(|e| e.to_string())?;
        let stdin = Arc::new(Mutex::new(stdin));
        // tmux first replies to the `new-session` command itself: a reply we do not expect anywhere else.
        let waiting = VecDeque::from([Waiting::Ignore]);
        self.tmux = Some(TmuxClient { child, stdin, panes: HashMap::new(), windows: HashMap::new(), waiting, size: (0, 0) });
        self.tmux_send(&termira_tmux::commands::list_windows(), Waiting::ListWindows);
        self.tmux_client_size();
        self.toast(format!("tmux: attaching to {name}"));
        Ok(())
    }

    fn tmux_send(&mut self, cmd: &str, wait: Waiting) {
        let Some(t) = &mut self.tmux else { return };
        t.waiting.push_back(wait);
        if let Ok(mut w) = t.stdin.lock() {
            let _ = w.write_all(cmd.as_bytes());
            let _ = w.flush();
        }
    }

    /// Sends the client size (tab area, in cells) when it changes.
    pub(crate) fn tmux_client_size(&mut self) {
        let Some(p) = &self.painter else { return };
        let (cw, ch) = (p.cw.max(1), p.ch.max(1));
        let cols = (self.body_area.w.max(0) as u32 / cw).max(2);
        let rows = (self.body_area.h.max(0) as u32 / ch).max(1);
        if self.tmux.as_ref().is_some_and(|t| t.size != (cols, rows)) {
            if let Some(t) = &mut self.tmux {
                t.size = (cols, rows);
            }
            self.tmux_send(&termira_tmux::commands::refresh_client(cols, rows), Waiting::Ignore);
        }
    }

    /// Is application pane `id` a tmux pane? Returns its tmux identifier.
    pub(crate) fn tmux_pane_of(&self, id: u64) -> Option<u32> {
        self.tmux.as_ref()?.panes.iter().find(|(_, p)| p.app_id == id).map(|(k, _)| *k)
    }

    /// Close a tmux pane: ask tmux, which will reply with a new layout.
    pub(crate) fn tmux_kill(&mut self, id: u64) -> bool {
        let Some(n) = self.tmux_pane_of(id) else { return false };
        self.tmux_send(&termira_tmux::commands::kill_pane(PaneId(n)), Waiting::Ignore);
        true
    }

    pub(crate) fn on_tmux_event(&mut self, e: Event) {
        match e {
            Event::Notification(n) => self.on_tmux_notification(n),
            Event::Reply(r) => self.on_tmux_reply(r),
            Event::Malformed { prefix } => eprintln!("termira: tmux: malformed line: {prefix}"),
            Event::Overflow | Event::Aborted | Event::Stray { .. } => {}
        }
    }

    /// Did this window open tmux control mode?
    pub fn tmux_attached(&self) -> bool {
        self.tmux.is_some()
    }

    fn on_tmux_notification(&mut self, n: Notification) {
        match n {
            Notification::Output { pane, data } | Notification::ExtendedOutput { pane, data, .. } => {
                if let Some(p) = self.tmux.as_mut().and_then(|t| t.panes.get_mut(&pane.0)) {
                    let _ = p.data_w.write_all(&data);
                }
            }
            Notification::LayoutChange { window, layout, .. } => self.tmux_apply_layout(window.0, &layout, None),
            Notification::WindowAdd(_) => self.tmux_send(&termira_tmux::commands::list_windows(), Waiting::ListWindows),
            Notification::WindowClose(w) => self.tmux_window_closed(w),
            Notification::WindowRenamed { window, name } => {
                if let Some(anchor) = self.tmux.as_ref().and_then(|t| t.windows.get(&window.0).copied())
                    && let Some(i) = self.ws.find(anchor)
                {
                    self.ws.tabs[i].title = Some(tmux_text(&name));
                    self.request_redraw();
                }
            }
            Notification::Exit(_) => {
                self.tmux_detach();
                self.toast("tmux session ended");
            }
            Notification::Message(m) => self.toast(format!("tmux: {}", tmux_text(&m))),
            _ => {}
        }
    }

    fn on_tmux_reply(&mut self, r: Reply) {
        let Some(w) = self.tmux.as_mut().and_then(|t| t.waiting.pop_front()) else { return };
        match w {
            Waiting::Ignore => {}
            Waiting::ListWindows if r.ok => {
                for line in String::from_utf8_lossy(&r.body).lines() {
                    // `@id active layout name…`
                    let mut it = line.splitn(4, ' ');
                    let (Some(id), Some(_active), Some(layout)) = (it.next(), it.next(), it.next()) else { continue };
                    if let Some(w) = WindowId::parse(id) {
                        self.tmux_apply_layout(w.0, layout, it.next().map(str::to_string));
                    }
                }
            }
            Waiting::Capture(pane) if r.ok => {
                let mut text = String::from_utf8_lossy(&r.body).trim_end_matches('\n').replace('\n', "\r\n");
                text.push_str("\x1b[0m");
                if let Some(p) = self.tmux.as_mut().and_then(|t| t.panes.get_mut(&pane)) {
                    let _ = p.data_w.write_all(text.as_bytes());
                }
            }
            Waiting::Cursor(pane) if r.ok => {
                // "x y" from 0: the terminal cursor is put back there after the screen is copied.
                let body = String::from_utf8_lossy(&r.body);
                let mut it = body.split_whitespace().filter_map(|t| t.parse::<u32>().ok());
                if let (Some(x), Some(y)) = (it.next(), it.next())
                    && let Some(p) = self.tmux.as_mut().and_then(|t| t.panes.get_mut(&pane))
                {
                    let _ = p.data_w.write_all(format!("\x1b[{};{}H", y + 1, x + 1).as_bytes());
                }
            }
            _ => {}
        }
    }

    /// Creates the application pane that mirrors tmux pane `n` (size `cols`×`rows`).
    fn tmux_new_pane(&mut self, n: u32, window: u32, cols: u32, rows: u32) -> Result<u64, String> {
        let t = self.tmux.as_mut().ok_or("no tmux client")?;
        let (data_r, data_w) = pipe().map_err(|e| e.to_string())?;
        let id = self.ws.alloc();
        let stdin = t.stdin.clone();
        #[cfg(unix)]
        let poll_fd = data_r.as_raw_fd();
        let stream = ExternalStream {
            persist: None,
            reader: Box::new(data_r),
            poll_fd,
            writer: Box::new(Keys { pane: PaneId(n), stdin }),
            resize: Box::new(|_, _, _, _| {}),
            close: Box::new(|| {}),
        };
        let link = TmuxLink { pane: n, cols: cols.clamp(2, 1000) as u16, rows: rows.clamp(1, 1000) as u16, stream: Arc::new(Mutex::new(Some(stream))) };
        self.spawn_pane(id, SpawnReq { tmux: Some(link), persistent: Some(false), ..Default::default() })?;
        if let Some(t) = &mut self.tmux {
            t.panes.insert(n, TmuxPane { app_id: id, window, data_w });
        }
        // The pane's current screen (tmux sends `%output` only for what changes afterwards).
        self.tmux_send(&termira_tmux::commands::capture_pane(PaneId(n)), Waiting::Capture(n));
        self.tmux_send(&termira_tmux::commands::cursor_position(PaneId(n)), Waiting::Cursor(n));
        Ok(id)
    }

    fn tmux_apply_layout(&mut self, window: u32, layout: &str, name: Option<String>) {
        let name = name.map(|n| tmux_text(&n));
        let limits = termira_tmux::limits::Limits::default();
        if layout.len() > limits.max_layout_len {
            return self.toast("tmux: layout too long, ignored");
        }
        let new_window = self.tmux.as_ref().is_some_and(|t| !t.windows.contains_key(&window));
        if new_window && self.tmux.as_ref().is_some_and(|t| t.windows.len() >= limits.max_windows) {
            return self.toast("tmux: too many windows, ignored");
        }
        let parsed = match termira_tmux::layout::parse(layout) {
            Ok(l) => l,
            Err(e) => return self.toast(format!("tmux layout: {e}")),
        };
        let leaves = parsed.panes();
        let fresh = leaves.iter().filter(|(pid, _, _)| !self.tmux.as_ref().is_some_and(|t| t.panes.contains_key(&pid.0))).count();
        if self.tmux.as_ref().is_some_and(|t| t.panes.len() + fresh > limits.max_panes) {
            return self.toast("tmux: too many panes, layout ignored");
        }
        // Application panes, created as needed.
        let mut map: HashMap<u32, u64> = HashMap::new();
        for (pid, cols, rows) in &leaves {
            let known = self.tmux.as_ref().and_then(|t| t.panes.get(&pid.0)).map(|p| p.app_id);
            let id = match known {
                Some(id) => id,
                None => match self.tmux_new_pane(pid.0, window, *cols, *rows) {
                    Ok(id) => id,
                    Err(e) => return self.toast(format!("tmux: {e}")),
                },
            };
            map.insert(pid.0, id);
        }
        let node = to_node(&parsed, &map);
        let anchor = self.tmux.as_ref().and_then(|t| t.windows.get(&window).copied());
        let tab_idx = anchor.and_then(|a| self.ws.find(a));
        match tab_idx {
            Some(i) => {
                let old: Vec<u64> = self.ws.tabs[i].root.panes();
                self.ws.tabs[i].root = node;
                if !self.ws.tabs[i].root.contains(self.ws.tabs[i].focus) {
                    self.ws.tabs[i].focus = self.ws.tabs[i].root.panes()[0];
                }
                for gone in old.into_iter().filter(|p| !map.values().any(|m| m == p)) {
                    self.panes.remove(&gone);
                    if let Some(t) = &mut self.tmux {
                        t.panes.retain(|_, p| p.app_id != gone);
                    }
                }
                if let Some(n) = name {
                    self.ws.tabs[i].title = Some(n);
                }
            }
            None => {
                let mut tab = Tab::from_node(node);
                tab.title = name;
                let first = tab.root.panes()[0];
                self.ws.push_tab(tab);
                if let Some(t) = &mut self.tmux {
                    t.windows.insert(window, first);
                }
            }
        }
        // The grids take the size tmux decided.
        let (cw, ch) = self.painter.as_ref().map(|p| (p.cw as u16, p.ch as u16)).unwrap_or((8, 16));
        for (pid, cols, rows) in &leaves {
            if let Some(app) = map.get(&pid.0)
                && let Some(p) = self.panes.get_mut(app)
                && (u32::from(p.cols), u32::from(p.rows)) != (*cols, *rows)
            {
                p.cols = *cols as u16;
                p.rows = *rows as u16;
                p.session.resize(*cols as u16, *rows as u16, cw, ch);
            }
        }
        self.layout();
        self.after_structure_change();
        self.request_redraw();
    }

    fn tmux_window_closed(&mut self, w: WindowId) {
        let Some(t) = &mut self.tmux else { return };
        let Some(anchor) = t.windows.remove(&w.0) else { return };
        t.panes.retain(|_, p| p.window != w.0);
        if let Some(i) = self.ws.find(anchor) {
            for id in self.ws.tabs[i].panes() {
                self.panes.remove(&id);
            }
            self.ws.close_tab(i);
            if self.ws.tabs.is_empty() {
                self.quit = true;
            } else {
                self.layout();
                self.after_structure_change();
            }
        }
    }

    /// Detaches: the tmux panes stay on screen but receive nothing more.
    fn tmux_detach(&mut self) {
        self.tmux = None;
    }
}

/// Text from tmux (window name, message): controls removed, spaces trimmed, bounded like OSC titles (`Limits::max_name`).
fn tmux_text(s: &str) -> String {
    let max = termira_tmux::limits::Limits::default().max_name;
    s.chars().filter(|c| !c.is_control()).collect::<String>().trim().chars().take(max).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tmux_layout_becomes_a_binary_split_tree_with_proportional_ratios() {
        let l = termira_tmux::layout::parse("bb62,159x48,0,0{79x48,0,0,79,79x48,80,0[79x24,80,0,80,79x23,80,25,81]}").unwrap();
        let map: HashMap<u32, u64> = [(79, 1), (80, 2), (81, 3)].into();
        let n = to_node(&l, &map);
        assert_eq!(n.panes(), [1, 2, 3]);
        let Node::Split { orientation, ratio, b, .. } = &n else { panic!("expected a split") };
        assert_eq!(*orientation, Orientation::Vertical);
        assert!((ratio - 79.0 / 159.0).abs() < 0.01, "{ratio}");
        let Node::Split { orientation, ratio, .. } = &**b else { panic!("expected a nested split") };
        assert_eq!(*orientation, Orientation::Horizontal);
        assert!((ratio - 24.0 / 48.0).abs() < 0.02, "{ratio}");
    }

    #[test]
    fn three_side_by_side_children_nest_to_the_right() {
        let l = termira_tmux::layout::parse("0000,90x10,0,0{30x10,0,0,1,29x10,31,0,2,30x10,61,0,3}").unwrap();
        let map: HashMap<u32, u64> = [(1, 10), (2, 20), (3, 30)].into();
        let n = to_node(&l, &map);
        assert_eq!(n.panes(), [10, 20, 30]);
        assert_eq!(n.count(), 3);
    }

    #[test]
    fn session_names_are_restricted() {
        assert!(valid_session("work-1_a"));
        for bad in ["", "a b", "a;b", "$(x)", "-s", "é", &"x".repeat(65)] {
            assert!(!valid_session(bad), "{bad:?}");
        }
    }

    #[test]
    fn tmux_text_strips_controls_and_caps() {
        assert_eq!(super::tmux_text("  ab\x1b[31m\ncd\u{7} "), "ab[31mcd");
        assert_eq!(super::tmux_text(&"é".repeat(1000)).chars().count(), 256);
    }
}
