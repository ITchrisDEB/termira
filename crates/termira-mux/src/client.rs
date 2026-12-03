//! Multiplexer client: handshake, synchronous calls, and event stream.

use std::collections::HashMap;
use std::io::{self, Write};
use std::path::Path;
use std::process::Child;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::codec::{read_frame, write_frame, MAX_FRAME};
use crate::domain::{BoxRead, BoxWrite, Connection, Domain};
use crate::paths::Paths;
use crate::proto::{InviteInfo, LayoutOp, Msg, PaneId, PeerInfo, Request, SessionInfo, SnapshotMsg, SpawnSpec, VERSION_MAX, VERSION_MIN};
use crate::state::SessionTree;

/// Longest wait for the reply to `Hello` on a transport that can be closed from here.
const HELLO_TIMEOUT: Duration = Duration::from_secs(90);

type Pending = Arc<Mutex<HashMap<u32, Sender<Msg>>>>;

pub struct Client {
    writer: Mutex<BoxWrite>,
    pending: Pending,
    next: AtomicU32,
    events: Mutex<Receiver<Msg>>,
    pub version: u16,
    pub server: String,
    timeout: Duration,
    _child: Option<Child>,
    closer: Option<Arc<dyn Fn() + Send + Sync>>,
}

fn proto_err(code: impl std::fmt::Debug, m: &str) -> io::Error {
    io::Error::other(format!("{code:?} : {m}"))
}

impl Client {
    pub fn connect(domain: &Domain) -> io::Result<Client> {
        Client::over(domain.connect()?)
    }

    /// Handshake on a transport that is already open.
    pub fn over(conn: Connection) -> io::Result<Client> {
        let Connection { mut reader, mut writer, child, token, closer } = conn;
        let (ty, body) = Request::Hello { min: VERSION_MIN, max: VERSION_MAX, token, client: format!("termira-mux {}", env!("CARGO_PKG_VERSION")) }.encode();
        let closer: Option<Arc<dyn Fn() + Send + Sync>> = closer.map(Arc::from);
        // The reply to Hello may wait for a host's consent, but never forever: a transport that stays silent is closed.
        let answered = Arc::new(std::sync::atomic::AtomicBool::new(false));
        if let Some(c) = closer.clone() {
            let answered = answered.clone();
            let _ = std::thread::Builder::new().name("mux-hello-guard".into()).spawn(move || {
                let end = std::time::Instant::now() + HELLO_TIMEOUT;
                while !answered.load(Ordering::Acquire) {
                    if std::time::Instant::now() >= end {
                        c();
                        return;
                    }
                    std::thread::sleep(Duration::from_millis(100));
                }
            });
        }
        write_frame(&mut writer, ty, 1, &body)?;
        writer.flush()?;
        let f = read_frame(&mut reader, MAX_FRAME);
        answered.store(true, Ordering::Release);
        let f = f?;
        let (version, server) = match Msg::decode(&f)? {
            Msg::HelloOk { version, server } => (version, server),
            Msg::Err { code, message } => return Err(proto_err(code, &message)),
            _ => return Err(io::Error::new(io::ErrorKind::InvalidData, "unexpected reply to Hello")),
        };
        let pending: Pending = Arc::new(Mutex::new(HashMap::new()));
        let (etx, erx) = channel();
        spawn_reader(reader, pending.clone(), etx);
        Ok(Client {
            writer: Mutex::new(writer),
            pending,
            next: AtomicU32::new(2),
            events: Mutex::new(erx),
            version,
            server,
            timeout: Duration::from_secs(30),
            _child: child,
            closer,
        })
    }

    fn send(&self, req: u32, r: &Request) -> io::Result<()> {
        let (ty, body) = r.encode();
        let mut w = self.writer.lock().unwrap();
        write_frame(&mut *w, ty, req, &body)?;
        w.flush()
    }

    /// Request with a reply.
    pub fn call(&self, r: Request) -> io::Result<Msg> {
        self.call_timeout(r, self.timeout)
    }

    /// Request with a reply, with its own deadline (heartbeats).
    pub fn call_timeout(&self, r: Request, timeout: Duration) -> io::Result<Msg> {
        let id = self.next.fetch_add(1, Ordering::Relaxed).max(2);
        let (tx, rx) = channel();
        self.pending.lock().unwrap().insert(id, tx);
        if let Err(e) = self.send(id, &r) {
            self.pending.lock().unwrap().remove(&id);
            return Err(e);
        }
        match rx.recv_timeout(timeout) {
            Ok(Msg::Err { code, message }) => Err(proto_err(code, &message)),
            Ok(m) => Ok(m),
            Err(RecvTimeoutError::Timeout) => {
                self.pending.lock().unwrap().remove(&id);
                Err(io::Error::new(io::ErrorKind::TimedOut, "no reply from the daemon"))
            }
            Err(RecvTimeoutError::Disconnected) => Err(io::Error::new(io::ErrorKind::ConnectionAborted, "connection closed")),
        }
    }

    fn expect_ok(&self, r: Request) -> io::Result<()> {
        match self.call(r)? {
            Msg::Ok => Ok(()),
            _ => Err(io::Error::new(io::ErrorKind::InvalidData, "unexpected reply")),
        }
    }

    fn expect_pane(&self, r: Request) -> io::Result<PaneId> {
        match self.call(r)? {
            Msg::Created { pane } => Ok(pane),
            _ => Err(io::Error::new(io::ErrorKind::InvalidData, "unexpected reply")),
        }
    }

    /// Next event (output, tree change, pane end, …), with a timeout.
    pub fn next_event(&self, timeout: Duration) -> Result<Msg, RecvTimeoutError> {
        self.events.lock().unwrap().recv_timeout(timeout)
    }

    pub fn ping(&self) -> io::Result<()> {
        match self.call(Request::Ping)? {
            Msg::Pong => Ok(()),
            _ => Err(io::Error::new(io::ErrorKind::InvalidData, "unexpected reply")),
        }
    }

    pub fn list_sessions(&self) -> io::Result<Vec<SessionInfo>> {
        match self.call(Request::ListSessions)? {
            Msg::Sessions(v) => Ok(v),
            _ => Err(io::Error::new(io::ErrorKind::InvalidData, "unexpected reply")),
        }
    }

    pub fn tree(&self, session: &str) -> io::Result<SessionTree> {
        match self.call(Request::GetTree { session: session.into() })? {
            Msg::Tree(j) => serde_json::from_str(&j).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e)),
            _ => Err(io::Error::new(io::ErrorKind::InvalidData, "unexpected reply")),
        }
    }

    /// Creates a session (one window, one tab, one pane); returns the pane.
    pub fn create_session(&self, name: &str, spawn: SpawnSpec) -> io::Result<PaneId> {
        self.expect_pane(Request::CreateSession { name: name.into(), spawn })
    }
    pub fn new_window(&self, session: &str, spawn: SpawnSpec) -> io::Result<PaneId> {
        self.expect_pane(Request::NewWindow { session: session.into(), spawn })
    }
    pub fn new_tab(&self, session: &str, window: u32, spawn: SpawnSpec) -> io::Result<PaneId> {
        self.expect_pane(Request::NewTab { session: session.into(), window, spawn })
    }
    pub fn split(&self, pane: PaneId, vertical: bool, spawn: SpawnSpec) -> io::Result<PaneId> {
        self.expect_pane(Request::Split { pane, vertical, spawn })
    }
    pub fn kill_pane(&self, pane: PaneId) -> io::Result<()> {
        self.expect_ok(Request::KillPane { pane })
    }
    pub fn kill_session(&self, name: &str) -> io::Result<()> {
        self.expect_ok(Request::KillSession { name: name.into() })
    }
    pub fn focus_pane(&self, pane: PaneId) -> io::Result<()> {
        self.expect_ok(Request::FocusPane { pane })
    }
    /// Changes the layout of a window (split ratio, rotation, swap, zoom, tab order, tab closing).
    pub fn layout(&self, session: &str, window: u32, op: LayoutOp) -> io::Result<()> {
        self.expect_ok(Request::Layout { session: session.into(), window, op })
    }
    pub fn select_tab(&self, session: &str, window: u32, tab: u32) -> io::Result<()> {
        self.expect_ok(Request::SelectTab { session: session.into(), window, tab })
    }

    /// Subscribes the connection to the pane and returns the snapshot; `Output` events follow.
    pub fn attach(&self, pane: PaneId, cols: u16, rows: u16, max_lines: u32) -> io::Result<SnapshotMsg> {
        match self.call(Request::Attach { pane, cols, rows, max_lines })? {
            Msg::Snapshot(s) => Ok(s),
            _ => Err(io::Error::new(io::ErrorKind::InvalidData, "unexpected reply")),
        }
    }
    pub fn detach(&self, pane: PaneId) -> io::Result<()> {
        self.expect_ok(Request::Detach { pane })
    }
    /// Input with no acknowledgement.
    pub fn input(&self, pane: PaneId, data: &[u8]) -> io::Result<()> {
        self.send(0, &Request::Input { pane, data: data.to_vec() })
    }
    pub fn resize(&self, pane: PaneId, cols: u16, rows: u16, cell_w: u16, cell_h: u16) -> io::Result<()> {
        self.expect_ok(Request::Resize { pane, cols, rows, cell_w, cell_h })
    }
    pub fn respawn(&self, pane: PaneId, spawn: SpawnSpec) -> io::Result<()> {
        self.expect_ok(Request::Respawn { pane, spawn })
    }
    /// Owner: invite for a session. The secret is in the result and nowhere else.
    pub fn share_create(&self, session: &str, writable: bool, ttl_secs: u32, label: &str) -> io::Result<InviteInfo> {
        match self.call(Request::ShareCreate { session: session.into(), writable, ttl_secs, label: label.into() })? {
            Msg::ShareInvite(i) => Ok(i),
            _ => Err(io::Error::new(io::ErrorKind::InvalidData, "unexpected reply")),
        }
    }
    /// Owner: receive consent prompts (`Msg::ShareRequest`) and changes (`Msg::Shares`) as events.
    pub fn share_watch(&self) -> io::Result<()> {
        self.expect_ok(Request::ShareWatch)
    }
    pub fn share_list(&self) -> io::Result<(Vec<InviteInfo>, Vec<PeerInfo>)> {
        match self.call(Request::ShareList)? {
            Msg::Shares { invites, peers } => Ok((invites, peers)),
            _ => Err(io::Error::new(io::ErrorKind::InvalidData, "unexpected reply")),
        }
    }
    pub fn share_revoke(&self, id: u64) -> io::Result<()> {
        self.expect_ok(Request::ShareRevoke { id })
    }
    pub fn share_answer(&self, request: u64, allow: bool) -> io::Result<()> {
        self.expect_ok(Request::ShareAnswer { request, allow })
    }
    pub fn save_now(&self) -> io::Result<()> {
        self.expect_ok(Request::SaveNow)
    }
    pub fn shutdown_daemon(&self) -> io::Result<()> {
        self.expect_ok(Request::Shutdown)
    }
}

fn spawn_reader(mut reader: BoxRead, pending: Pending, events: Sender<Msg>) {
    std::thread::spawn(move || {
        while let Ok(f) = read_frame(&mut reader, MAX_FRAME) {
            let Ok(m) = Msg::decode(&f) else { break };
            if f.req != 0 {
                if let Some(tx) = pending.lock().unwrap().remove(&f.req) {
                    let _ = tx.send(m);
                    continue;
                }
            }
            if events.send(m).is_err() {
                break;
            }
        }
        // Releases pending calls: they will see "connection closed".
        pending.lock().unwrap().clear();
    });
}

/// Starts the daemon (`exe mux daemon`) detached if it does not answer, then waits for its socket.
pub fn ensure_daemon(exe: &Path, paths: &Paths) -> io::Result<()> {
    use std::os::unix::net::UnixStream;
    use std::os::unix::process::CommandExt;
    use std::process::{Command, Stdio};
    use std::time::Instant;
    if UnixStream::connect(paths.socket()).is_ok() {
        return Ok(());
    }
    let mut cmd = Command::new(exe);
    cmd.arg("mux").arg("daemon").stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    // SAFETY: setsid is async-signal-safe and allowed between fork and exec.
    unsafe {
        cmd.pre_exec(|| {
            libc::setsid();
            Ok(())
        });
    }
    let mut child = cmd.spawn()?;
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(5) {
        if UnixStream::connect(paths.socket()).is_ok() {
            std::thread::spawn(move || {
                let _ = child.wait();
            });
            return Ok(());
        }
        if let Ok(Some(st)) = child.try_wait() {
            return Err(io::Error::other(format!("the daemon exited immediately ({st})")));
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    Err(io::Error::new(io::ErrorKind::TimedOut, "the daemon does not start"))
}

impl Drop for Client {
    /// Closing the client simply detaches the connection: the daemon's shells keep running.
    fn drop(&mut self) {
        if let Some(c) = &self.closer {
            c();
        }
        if let Some(ch) = self._child.as_mut() {
            let _ = ch.kill();
            let _ = ch.wait();
        }
    }
}
