//! A pane on the daemon side: PTY + shell + `Term` kept up to date by a reader thread, and the
//! list of clients subscribed to its stream.

use std::fs::File;
use std::io::{self, Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::net::UnixStream;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{SyncSender, TrySendError};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use termira_term::event::{Event, EventListener, WindowSize};
use termira_term::pty::{Pty, SpawnConfig};
use termira_term::term::Term;
use termira_term::vte::ansi::{Processor, Rgb, StdSyncHandler};

use crate::proto::{Msg, PaneId, SnapshotMsg, SpawnSpec};
use crate::snapshot::{self, Size};
use crate::state::PaneInfo;

/// Server end of a client: a bounded send queue. A client that is too slow is disconnected
/// (it will reattach and receive a snapshot) rather than blocking the pane.
#[derive(Clone)]
pub struct ClientHandle {
    pub id: u64,
    tx: SyncSender<Vec<u8>>,
    closer: Arc<UnixStream>,
}

impl ClientHandle {
    pub fn new(id: u64, tx: SyncSender<Vec<u8>>, closer: Arc<UnixStream>) -> ClientHandle {
        ClientHandle { id, tx, closer }
    }

    /// Queues a frame; false (and the connection is dropped) if the client is dead or too slow.
    pub fn send(&self, frame: Vec<u8>) -> bool {
        match self.tx.try_send(frame) {
            Ok(()) => true,
            Err(TrySendError::Full(_)) => {
                let _ = self.closer.shutdown(std::net::Shutdown::Both);
                false
            }
            Err(TrySendError::Disconnected(_)) => false,
        }
    }

    pub fn close(&self) {
        let _ = self.closer.shutdown(std::net::Shutdown::Both);
    }
}

/// Listener for the daemon's `Term`: answers program queries (colors, size) and keeps
/// the title.
#[derive(Clone)]
pub struct MuxListener {
    writer: Arc<Mutex<Option<File>>>,
    title: Arc<Mutex<Option<String>>>,
    size: Arc<Mutex<WindowSize>>,
}

impl MuxListener {
    fn write(&self, s: &str) {
        if let Some(w) = self.writer.lock().unwrap().as_mut() {
            let _ = w.write_all(s.as_bytes());
        }
    }
}

impl EventListener for MuxListener {
    fn send_event(&self, event: Event) {
        match event {
            Event::Title(t) => *self.title.lock().unwrap() = Some(t),
            Event::ResetTitle => *self.title.lock().unwrap() = None,
            Event::PtyWrite(s) => self.write(&s),
            Event::ColorRequest(i, f) => {
                // The daemon does not know the UI theme: neutral values.
                let c = if i == 257 { Rgb { r: 0x1b, g: 0x1d, b: 0x23 } } else { Rgb { r: 0xd0, g: 0xd0, b: 0xd0 } };
                self.write(&f(c));
            }
            Event::TextAreaSizeRequest(f) => {
                let ws = *self.size.lock().unwrap();
                self.write(&f(ws));
            }
            _ => {}
        }
    }
}

pub struct Core {
    pub term: Term<MuxListener>,
    pub subs: Vec<ClientHandle>,
    pub dead: bool,
    pub exit: Option<i32>,
    pub cols: u16,
    pub rows: u16,
}

pub type ExitHook = Arc<dyn Fn(PaneId, Option<i32>) + Send + Sync>;

pub struct Pane {
    pub id: PaneId,
    pub core: Mutex<Core>,
    writer: Arc<Mutex<Option<File>>>,
    pty: Mutex<Option<Pty>>,
    title: Arc<Mutex<Option<String>>>,
    size: Arc<Mutex<WindowSize>>,
    pid: AtomicU32,
    spawn: Mutex<(Vec<String>, Option<String>)>,
    scrollback: usize,
}

type ListenerParts = (MuxListener, Arc<Mutex<Option<File>>>, Arc<Mutex<Option<String>>>, Arc<Mutex<WindowSize>>);

fn listener() -> ListenerParts {
    let writer = Arc::new(Mutex::new(None));
    let title = Arc::new(Mutex::new(None));
    let size = Arc::new(Mutex::new(WindowSize { num_lines: 24, num_cols: 80, cell_width: 8, cell_height: 16 }));
    (MuxListener { writer: writer.clone(), title: title.clone(), size: size.clone() }, writer, title, size)
}

fn poll_readable(fd: i32, timeout_ms: i32) -> io::Result<bool> {
    let mut p = libc::pollfd { fd, events: libc::POLLIN, revents: 0 };
    // SAFETY: a single pollfd, valid for the duration of the call.
    let r = unsafe { libc::poll(&mut p, 1, timeout_ms) };
    if r < 0 {
        let e = io::Error::last_os_error();
        return if e.kind() == io::ErrorKind::Interrupted { Ok(false) } else { Err(e) };
    }
    Ok(r > 0)
}

fn default_shell() -> String {
    std::env::var("SHELL").ok().filter(|s| !s.is_empty()).unwrap_or_else(|| "/bin/sh".into())
}

impl Pane {
    /// Starts the pane process. `history`: VT stream replayed first, to keep the previous
    /// contents of a restarted pane.
    pub fn spawn(id: PaneId, spec: &SpawnSpec, scrollback: usize, history: Option<&[u8]>, on_exit: ExitHook) -> io::Result<Arc<Pane>> {
        let (cols, rows) = (spec.cols.clamp(2, 1000), spec.rows.clamp(1, 1000));
        let argv: Vec<String> = if spec.argv.is_empty() { vec![default_shell()] } else { spec.argv.clone() };
        let mut env: Vec<(std::ffi::OsString, std::ffi::OsString)> = spec.env.iter().map(|(k, v)| (k.into(), v.into())).collect();
        for (k, v) in [("TERM", "xterm-256color"), ("COLORTERM", "truecolor")] {
            if !spec.env.iter().any(|(e, _)| e == k) {
                env.push((k.into(), v.into()));
            }
        }
        let pty = Pty::spawn(&SpawnConfig {
            argv: argv.iter().map(Into::into).collect(),
            cwd: spec.cwd.as_ref().map(Into::into),
            env,
            cols,
            rows,
            cell_width: 8,
            cell_height: 16,
        })?;
        let mut reader = pty.try_clone_file()?;
        let (l, writer, title, size) = listener();
        *size.lock().unwrap() = WindowSize { num_lines: rows, num_cols: cols, cell_width: 8, cell_height: 16 };
        let mut term = snapshot::new_term(cols, rows, scrollback, l);
        if let Some(h) = history {
            snapshot::feed(&mut term, h);
            snapshot::feed(&mut term, b"\x1b[0m\r\n");
        }
        // Connected only now: the terminal queries in the old history must not be answered into the new shell.
        *writer.lock().unwrap() = Some(pty.try_clone_file()?);
        let pid = pty.pid();
        let pane = Arc::new(Pane {
            id,
            core: Mutex::new(Core { term, subs: vec![], dead: false, exit: None, cols, rows }),
            writer,
            pty: Mutex::new(Some(pty)),
            title,
            size,
            pid: AtomicU32::new(pid),
            spawn: Mutex::new((argv, spec.cwd.clone())),
            scrollback,
        });
        let p = pane.clone();
        std::thread::Builder::new().name(format!("mux-pane-{id}")).spawn(move || {
            p.read_loop(&mut reader);
            let code = p.pty.lock().unwrap().as_mut().and_then(|pt| pt.take_child()).and_then(|mut c| c.wait().ok()).and_then(|s| {
                use std::os::unix::process::ExitStatusExt;
                s.code().or_else(|| s.signal().map(|n| 128 + n))
            });
            *p.writer.lock().unwrap() = None;
            p.pid.store(0, Ordering::Release);
            {
                let mut c = p.core.lock().unwrap();
                c.dead = true;
                c.exit = code;
                let f = Msg::PaneExit { pane: id, code }.to_frame(0);
                c.subs.retain(|s| s.send(f.clone()));
            }
            on_exit(id, code);
        })?;
        Ok(pane)
    }

    /// Pane with no process, rebuilt from a disk snapshot (read-only).
    pub fn restored(info: &PaneInfo, data: &[u8], scrollback: usize) -> Arc<Pane> {
        let (l, writer, title, size) = listener();
        let (cols, rows) = (info.cols.clamp(2, 1000), info.rows.clamp(1, 1000));
        let mut term = snapshot::new_term(cols, rows, scrollback, l);
        snapshot::feed(&mut term, data);
        *title.lock().unwrap() = info.title.clone();
        Arc::new(Pane {
            id: info.id,
            core: Mutex::new(Core { term, subs: vec![], dead: true, exit: info.exit, cols, rows }),
            writer,
            pty: Mutex::new(None),
            title,
            size,
            pid: AtomicU32::new(0),
            spawn: Mutex::new((info.argv.clone(), info.cwd.clone())),
            scrollback,
        })
    }

    fn read_loop(&self, reader: &mut File) {
        let fd = reader.as_raw_fd();
        let mut proc: Processor<StdSyncHandler> = Processor::new();
        let mut buf = vec![0u8; 1 << 16];
        let mut last_title: Option<String> = None;
        loop {
            let timeout = match proc.sync_timeout().sync_timeout() {
                Some(t) => t.saturating_duration_since(Instant::now()).as_millis().min(i32::MAX as u128) as i32,
                None => -1,
            };
            match poll_readable(fd, timeout) {
                Err(_) => break,
                Ok(false) => {
                    if proc.sync_timeout().sync_timeout().is_some_and(|t| t <= Instant::now()) {
                        let mut c = self.core.lock().unwrap();
                        proc.stop_sync(&mut c.term);
                    }
                    continue;
                }
                Ok(true) => {}
            }
            let n = match reader.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => n,
            };
            let mut c = self.core.lock().unwrap();
            proc.advance(&mut c.term, &buf[..n]);
            let f = Msg::Output { pane: self.id, data: buf[..n].to_vec() }.to_frame(0);
            c.subs.retain(|s| s.send(f.clone()));
            let t = self.title.lock().unwrap().clone();
            if t != last_title {
                if let Some(t) = &t {
                    let f = Msg::Title { pane: self.id, title: t.clone() }.to_frame(0);
                    c.subs.retain(|s| s.send(f.clone()));
                }
                last_title = t;
            }
        }
    }

    pub fn is_dead(&self) -> bool {
        self.core.lock().unwrap().dead
    }

    pub fn input(&self, data: &[u8]) -> io::Result<()> {
        match self.writer.lock().unwrap().as_mut() {
            Some(w) => w.write_all(data),
            None => Err(io::Error::new(io::ErrorKind::BrokenPipe, "pane exited")),
        }
    }

    /// Resizes the PTY and the emulation (the last client to ask wins).
    pub fn resize(&self, cols: u16, rows: u16, cw: u16, ch: u16) {
        let (cols, rows) = (cols.clamp(2, 1000), rows.clamp(1, 1000));
        *self.size.lock().unwrap() = WindowSize { num_lines: rows, num_cols: cols, cell_width: cw, cell_height: ch };
        // Grid first, then the PTY: the shell's SIGWINCH redraw must land on a grid that already has the new width.
        {
            let mut c = self.core.lock().unwrap();
            if (c.cols, c.rows) != (cols, rows) {
                c.term.resize(Size(cols as usize, rows as usize));
                c.cols = cols;
                c.rows = rows;
            }
        }
        if let Some(p) = self.pty.lock().unwrap().as_ref() {
            let _ = p.resize(cols, rows, cw, ch);
        }
    }

    fn snapshot_locked(&self, c: &Core, max_lines: usize) -> SnapshotMsg {
        let title = self.title.lock().unwrap().clone();
        SnapshotMsg {
            pane: self.id,
            cols: c.cols,
            rows: c.rows,
            readonly: c.dead,
            exit: c.exit,
            data: snapshot::render(&c.term, max_lines, title.as_deref()),
        }
    }

    pub fn snapshot(&self, max_lines: usize) -> SnapshotMsg {
        let c = self.core.lock().unwrap();
        self.snapshot_locked(&c, max_lines)
    }

    /// Sends the snapshot then subscribes the client, atomically with respect to the stream.
    pub fn attach(&self, client: &ClientHandle, req: u32, max_lines: usize) -> bool {
        let mut c = self.core.lock().unwrap();
        let snap = self.snapshot_locked(&c, max_lines);
        if !client.send(Msg::Snapshot(snap).to_frame(req)) {
            return false;
        }
        c.subs.retain(|s| s.id != client.id);
        c.subs.push(client.clone());
        true
    }

    pub fn detach(&self, client_id: u64) {
        self.core.lock().unwrap().subs.retain(|s| s.id != client_id);
    }

    pub fn subscribers(&self) -> Vec<u64> {
        self.core.lock().unwrap().subs.iter().map(|s| s.id).collect()
    }

    /// Asks the process to stop (SIGHUP, then SIGKILL after a delay).
    pub fn kill(&self) {
        let pid = self.pid.load(Ordering::Acquire);
        if let Some(p) = self.pty.lock().unwrap().as_ref() {
            p.hangup();
        }
        if pid != 0 {
            std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_secs(2));
                // SAFETY: kill on a pid we started; ESRCH if it is already gone.
                unsafe {
                    libc::kill(-(pid as i32), libc::SIGKILL);
                    libc::kill(pid as i32, libc::SIGKILL);
                }
            });
        }
    }

    pub fn scrollback(&self) -> usize {
        self.scrollback
    }

    pub fn info(&self) -> PaneInfo {
        let c = self.core.lock().unwrap();
        let sp = self.spawn.lock().unwrap();
        PaneInfo {
            id: self.id,
            title: self.title.lock().unwrap().clone(),
            dead: c.dead,
            exit: c.exit,
            cols: c.cols,
            rows: c.rows,
            pid: self.pid.load(Ordering::Acquire),
            argv: sp.0.clone(),
            cwd: sp.1.clone(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    /// A pane respawned with its old history must not answer the terminal queries in that history into the new shell.
    #[test]
    fn history_queries_are_not_answered_into_the_new_process() {
        let out = std::env::temp_dir().join(format!("termira-mux-hist-{}", std::process::id()));
        let _ = std::fs::remove_file(&out);
        let script = format!("stty -echo -icanon; cat -v > '{}' & sleep 0.8; kill $!", out.display());
        let spec = SpawnSpec { argv: vec!["sh".into(), "-c".into(), script], cwd: None, env: vec![], cols: 40, rows: 10 };
        let hook: ExitHook = Arc::new(|_, _| {});
        let pane = Pane::spawn(1, &spec, 100, Some(b"old output\x1b[c\x1b[14t\x1b[>q\r\n"), hook).unwrap();
        let t = Instant::now();
        while !pane.is_dead() && t.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(20));
        }
        let got = std::fs::read_to_string(&out).unwrap_or_default();
        let _ = std::fs::remove_file(&out);
        assert!(got.is_empty(), "the new process received answers to old queries: {got:?}");
    }
}
