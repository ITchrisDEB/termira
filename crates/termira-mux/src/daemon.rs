//! The daemon: shared state (sessions, panes, clients), accept loop, periodic
//! save, and restore on startup.

use std::collections::{BTreeMap, HashMap};
use std::io;
use std::net::{SocketAddr, TcpListener};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::paths::{self, Paths};
use crate::pane::{ClientHandle, ExitHook, Pane};
use crate::persist::{self, StoredLayout, StoredSession};
use crate::proto::{Msg, PaneId, SessionInfo};
use crate::share::{ShareConfig, Shares};
use crate::snapshot::render;
use crate::state::{PaneInfo, SessionNode, SessionTree};
use crate::tls::{self, TlsListen};

#[derive(Debug, Clone)]
pub struct DaemonConfig {
    pub paths: Paths,
    /// History lines kept per pane.
    pub scrollback: usize,
    /// Snapshot save interval (zero: only on shutdown).
    pub snapshot_interval: Duration,
    /// Keep (read-only) a pane whose shell has exited.
    pub remain_on_exit: bool,
    /// Reload the saved state on startup.
    pub restore: bool,
    /// Collaborative sharing (off by default).
    pub share: ShareConfig,
    /// TLS listener for remote clients (off by default).
    pub tls: Option<TlsListen>,
}

impl DaemonConfig {
    pub fn new(paths: Paths) -> DaemonConfig {
        DaemonConfig { paths, scrollback: 10_000, snapshot_interval: Duration::from_secs(30), remain_on_exit: false, restore: true, share: ShareConfig::default(), tls: None }
    }
}

#[derive(Default)]
pub(crate) struct State {
    pub sessions: BTreeMap<String, SessionNode>,
    pub panes: HashMap<PaneId, Arc<Pane>>,
    pub next_pane: PaneId,
}

pub(crate) struct Inner {
    pub cfg: DaemonConfig,
    pub token: String,
    pub state: Mutex<State>,
    pub clients: Mutex<HashMap<u64, ClientHandle>>,
    pub stop: AtomicBool,
    pub next_client: AtomicU64,
    pub share: Shares,
}

pub fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

impl Inner {
    /// Notifies every connected client that a session's tree has changed.
    pub fn notify_tree(&self, session: &str) {
        let f = Msg::TreeChanged { session: session.to_string() }.to_frame(0);
        // A guest only hears about its own session.
        self.clients.lock().unwrap().retain(|id, c| match self.share.session_of_client(*id) {
            Some(s) if s != session => true,
            _ => c.send(f.clone()),
        });
    }

    /// Sends the current invites and guests to the watchers (the host's indicator).
    pub fn notify_shares(&self) {
        let (invites, peers) = self.share.snapshot();
        let f = Msg::Shares { invites, peers }.to_frame(0);
        let w = self.share.watchers();
        self.clients.lock().unwrap().retain(|id, c| !w.contains(id) || c.send(f.clone()));
    }

    pub fn exit_hook(self: &Arc<Self>) -> ExitHook {
        let me = Arc::downgrade(self);
        Arc::new(move |id, _code| {
            let Some(me) = me.upgrade() else { return };
            if me.stop.load(Ordering::Acquire) || me.cfg.remain_on_exit {
                if let Some(s) = me.session_of(id) {
                    me.notify_tree(&s);
                }
                return;
            }
            if let Some(s) = me.remove_pane(id) {
                me.notify_tree(&s);
            }
        })
    }

    pub fn session_of(&self, pane: PaneId) -> Option<String> {
        self.state.lock().unwrap().sessions.values().find(|s| s.contains(pane)).map(|s| s.name.clone())
    }

    /// Removes a pane from the tree (and the session if it becomes empty). Returns the session.
    pub fn remove_pane(&self, id: PaneId) -> Option<String> {
        let mut st = self.state.lock().unwrap();
        let name = st.sessions.values().find(|s| s.contains(id)).map(|s| s.name.clone())?;
        st.panes.remove(&id);
        if st.sessions.get_mut(&name).is_some_and(|s| s.remove_pane(id)) {
            st.sessions.remove(&name);
        }
        Some(name)
    }

    pub fn alloc_pane(&self) -> PaneId {
        let mut st = self.state.lock().unwrap();
        st.next_pane += 1;
        st.next_pane
    }

    pub fn tree(&self, name: &str) -> Option<SessionTree> {
        let (node, panes) = {
            let st = self.state.lock().unwrap();
            let n = st.sessions.get(name)?.clone();
            let p: Vec<Arc<Pane>> = n.panes().iter().filter_map(|id| st.panes.get(id).cloned()).collect();
            (n, p)
        };
        Some(SessionTree { name: node.name, created: node.created, windows: node.windows, panes: panes.iter().map(|p| p.info()).collect() })
    }

    pub fn list(&self) -> Vec<SessionInfo> {
        let st = self.state.lock().unwrap();
        st.sessions
            .values()
            .map(|s| {
                let mut ids: Vec<u64> = s.panes().iter().filter_map(|p| st.panes.get(p)).flat_map(|p| p.subscribers()).collect();
                ids.sort_unstable();
                ids.dedup();
                SessionInfo { name: s.name.clone(), windows: s.windows.len() as u32, panes: s.panes().len() as u32, attached: ids.len() as u32, created: s.created }
            })
            .collect()
    }

    pub fn remove_client(&self, id: u64) {
        self.clients.lock().unwrap().remove(&id);
        if self.share.on_disconnect(id) {
            self.notify_shares();
        }
        let panes: Vec<Arc<Pane>> = self.state.lock().unwrap().panes.values().cloned().collect();
        for p in panes {
            p.detach(id);
        }
    }

    /// Writes the layout and snapshots to disk.
    pub fn save(&self) -> io::Result<()> {
        let (sessions, panes, next) = {
            let st = self.state.lock().unwrap();
            let s: Vec<StoredSession> = st.sessions.values().map(|s| StoredSession { name: s.name.clone(), created: s.created, windows: s.windows.clone() }).collect();
            (s, st.panes.values().cloned().collect::<Vec<_>>(), st.next_pane)
        };
        let mut infos: Vec<PaneInfo> = vec![];
        let mut snaps = vec![];
        for p in &panes {
            let info = p.info();
            let c = p.core.lock().unwrap();
            let title = info.title.clone();
            snaps.push((p.id, c.cols, c.rows, render(&c.term, usize::MAX, title.as_deref())));
            drop(c);
            infos.push(info);
        }
        persist::save(&self.cfg.paths, &StoredLayout::new(next, sessions, infos), &snaps)
    }

    fn restore(&self) -> io::Result<()> {
        let Some(layout) = persist::load_layout(&self.cfg.paths)? else { return Ok(()) };
        let mut st = self.state.lock().unwrap();
        st.next_pane = layout.next_pane;
        for s in layout.sessions {
            let mut node = SessionNode { name: s.name.clone(), created: s.created, windows: s.windows };
            node.windows.retain(|w| !w.tabs.is_empty());
            for id in node.panes() {
                st.next_pane = st.next_pane.max(id);
                let info = layout.panes.iter().find(|p| p.id == id).cloned().unwrap_or(PaneInfo {
                    id,
                    title: None,
                    dead: true,
                    exit: None,
                    cols: 80,
                    rows: 24,
                    pid: 0,
                    argv: vec![],
                    cwd: None,
                });
                let (cols, rows, data) = persist::load_snapshot(&self.cfg.paths, id).unwrap_or((info.cols, info.rows, vec![]));
                let info = PaneInfo { cols, rows, dead: true, pid: 0, ..info };
                st.panes.insert(id, Pane::restored(&info, &data, self.cfg.scrollback));
            }
            if !node.windows.is_empty() {
                st.sessions.insert(node.name.clone(), node);
            }
        }
        Ok(())
    }
}

/// Handle on a daemon running in this process.
pub struct Daemon {
    inner: Arc<Inner>,
    threads: Mutex<Vec<std::thread::JoinHandle<()>>>,
    tls: Option<(SocketAddr, String)>,
}

impl Daemon {
    pub fn start(cfg: DaemonConfig) -> io::Result<Daemon> {
        paths::ensure_private_dir(&cfg.paths.runtime)?;
        paths::ensure_private_dir(&cfg.paths.state)?;
        let sock = cfg.paths.socket();
        if sock.exists() {
            if UnixStream::connect(&sock).is_ok() {
                return Err(io::Error::new(io::ErrorKind::AddrInUse, "a daemon is already running"));
            }
            let _ = std::fs::remove_file(&sock);
        }
        let listener = UnixListener::bind(&sock)?;
        std::fs::set_permissions(&sock, std::fs::Permissions::from_mode(0o600))?;
        listener.set_nonblocking(true)?;
        let token = paths::generate_token()?;
        paths::write_token(&cfg.paths, &token)?;
        let restore = cfg.restore;
        let interval = cfg.snapshot_interval;
        let inner = Arc::new(Inner {
            cfg,
            token,
            state: Mutex::new(State::default()),
            clients: Mutex::new(HashMap::new()),
            stop: AtomicBool::new(false),
            next_client: AtomicU64::new(1),
            share: Shares::default(),
        });
        if restore {
            inner.restore()?;
        }
        let mut threads = vec![];
        let mut tls_info = None;
        if let Some(t) = inner.cfg.tls.clone() {
            let (addr, fp, handle) = start_tls(&inner, &t)?;
            tls_info = Some((addr, fp));
            threads.push(handle);
        }
        {
            let inner = inner.clone();
            threads.push(std::thread::Builder::new().name("mux-accept".into()).spawn(move || accept_loop(inner, listener))?);
        }
        {
            let inner = inner.clone();
            threads.push(std::thread::Builder::new().name("mux-share".into()).spawn(move || {
                while !inner.stop.load(Ordering::Acquire) {
                    std::thread::sleep(Duration::from_millis(100));
                    let (close, changed) = inner.share.sweep();
                    for id in close {
                        if let Some(c) = inner.clients.lock().unwrap().get(&id) {
                            c.close();
                        }
                    }
                    if changed {
                        inner.notify_shares();
                    }
                }
            })?);
        }
        if !interval.is_zero() {
            let inner = inner.clone();
            threads.push(std::thread::Builder::new().name("mux-save".into()).spawn(move || {
                let mut last = std::time::Instant::now();
                while !inner.stop.load(Ordering::Acquire) {
                    std::thread::sleep(Duration::from_millis(50));
                    if last.elapsed() >= interval {
                        let _ = inner.save();
                        last = std::time::Instant::now();
                    }
                }
            })?);
        }
        Ok(Daemon { inner, threads: Mutex::new(threads), tls: tls_info })
    }

    /// Starts and blocks until shutdown (command `termira mux daemon`).
    pub fn run_foreground(cfg: DaemonConfig) -> io::Result<()> {
        let d = Daemon::start(cfg)?;
        d.wait();
        Ok(())
    }

    /// Address and fingerprint (`SHA256:...`) of the TLS listener, when enabled.
    pub fn tls_info(&self) -> Option<(SocketAddr, String)> {
        self.tls.clone()
    }
    pub fn token(&self) -> &str {
        &self.inner.token
    }
    pub fn socket_path(&self) -> PathBuf {
        self.inner.cfg.paths.socket()
    }
    pub fn paths(&self) -> &Paths {
        &self.inner.cfg.paths
    }
    pub fn is_running(&self) -> bool {
        !self.inner.stop.load(Ordering::Acquire)
    }
    pub fn save_now(&self) -> io::Result<()> {
        self.inner.save()
    }

    /// Blocks until the daemon threads finish.
    pub fn wait(&self) {
        let ts: Vec<_> = self.threads.lock().unwrap().drain(..).collect();
        for t in ts {
            let _ = t.join();
        }
    }

    /// Saves, disconnects clients, terminates the shells, and removes the socket.
    pub fn shutdown(&self) {
        shutdown(&self.inner);
        self.wait();
    }
}

impl Drop for Daemon {
    fn drop(&mut self) {
        shutdown(&self.inner);
    }
}

pub(crate) fn shutdown(inner: &Arc<Inner>) {
    if inner.stop.swap(true, Ordering::AcqRel) {
        return;
    }
    let _ = inner.save();
    let panes: Vec<Arc<Pane>> = inner.state.lock().unwrap().panes.values().cloned().collect();
    for p in panes {
        p.kill();
    }
    for c in inner.clients.lock().unwrap().values() {
        c.close();
    }
    let _ = std::fs::remove_file(inner.cfg.paths.socket());
}

fn accept_loop(inner: Arc<Inner>, listener: UnixListener) {
    while !inner.stop.load(Ordering::Acquire) {
        match listener.accept() {
            Ok((s, _)) => {
                let _ = s.set_nonblocking(false);
                let inner = inner.clone();
                let _ = std::thread::Builder::new().name("mux-conn".into()).spawn(move || crate::conn::serve(inner, s));
            }
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => std::thread::sleep(Duration::from_millis(20)),
            Err(_) => std::thread::sleep(Duration::from_millis(100)),
        }
    }
}

/// Binds the TLS listener (identity generated on first run) and starts its accept thread.
fn start_tls(inner: &Arc<Inner>, t: &TlsListen) -> io::Result<(SocketAddr, String, std::thread::JoinHandle<()>)> {
    let dir = t.dir.clone().unwrap_or_else(|| tls::tls_dir(&inner.cfg.paths));
    paths::ensure_private_dir(&dir)?;
    let (id, _) = tls::Identity::load_or_create(&dir, "server", "termira-mux")?;
    let allowed: Vec<String> = t
        .allowed_clients
        .iter()
        .map(|f| tls::parse_fingerprint(f).ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, format!("invalid client fingerprint: {f}"))))
        .collect::<io::Result<_>>()?;
    let revoked = tls::revoked_path(&dir);
    let mut cfg = tls::server_config(&id, &allowed, Some(revoked.clone()))?;
    let cert_file = dir.join("server.crt");
    let mut cert_stamp = std::fs::metadata(&cert_file).and_then(|m| m.modified()).ok();
    let listener = TcpListener::bind(&t.addr)?;
    listener.set_nonblocking(true)?;
    let addr = listener.local_addr()?;
    let owner_by_cert = !allowed.is_empty();
    let inner = inner.clone();
    let open = Arc::new(AtomicU64::new(0));
    let handle = std::thread::Builder::new().name("mux-tls-accept".into()).spawn(move || {
        while !inner.stop.load(Ordering::Acquire) {
            match listener.accept() {
                Ok((s, _)) => {
                    let _ = s.set_nonblocking(false);
                    // `termira mux tls-rotate` replaced the certificate: serve the new one from now on.
                    let stamp = std::fs::metadata(&cert_file).and_then(|m| m.modified()).ok();
                    if stamp != cert_stamp {
                        if let Ok(new) = tls::Identity::load(&dir, "server").and_then(|id| tls::server_config(&id, &allowed, Some(revoked.clone()))) {
                            cfg = new;
                            cert_stamp = stamp;
                        }
                    }
                    if open.load(Ordering::Acquire) >= tls::MAX_CONNECTIONS as u64 {
                        continue;
                    }
                    open.fetch_add(1, Ordering::AcqRel);
                    let (cfg, paths, open_c, revoked) = (cfg.clone(), inner.cfg.paths.clone(), open.clone(), revoked.clone());
                    let spawned = std::thread::Builder::new().name("mux-tls-conn".into()).spawn(move || {
                        tls::serve_tcp(cfg, s, paths, owner_by_cert, Some(revoked));
                        open_c.fetch_sub(1, Ordering::AcqRel);
                    });
                    if spawned.is_err() {
                        open.fetch_sub(1, Ordering::AcqRel);
                    }
                }
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => std::thread::sleep(Duration::from_millis(20)),
                Err(_) => std::thread::sleep(Duration::from_millis(100)),
            }
        }
    })?;
    Ok((addr, id.fingerprint(), handle))
}
