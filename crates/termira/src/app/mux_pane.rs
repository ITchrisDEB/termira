//! Persistence through the multiplexer daemon (`termira-mux`): a persistent pane becomes a daemon session, which the application attaches.
//! If the application closes or crashes, the shell continues in the daemon; on the next launch the pane reattaches with its screen and its
//! history (daemon snapshot). Engine choice: `general.persistence` (`keeper` by default, or `mux`).

use std::collections::{HashMap, VecDeque};
use std::io::{self, Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::net::UnixStream;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use termira_mux::predict::{PredictMode, Predictor};
use termira_mux::proto::{PeerInfo, SnapshotMsg};
use termira_mux::roam::{RoamClient, RoamConfig, RoamEvent};
pub(crate) use termira_mux::SpawnSpec;
use termira_mux::{ensure_daemon, Client, Domain, Msg, PaneId, Paths};
use termira_term::session::ExternalStream;

/// A guest asking to join a shared session, waiting for the host's decision.
#[derive(Debug, Clone)]
pub struct ShareReq {
    pub request: u64,
    pub who: String,
    pub session: String,
    pub writable: bool,
    pub label: String,
    /// Certificate fingerprint of the guest (empty: none) and what the host should know about it.
    pub fingerprint: String,
    pub note: String,
}

/// What the daemon told the watcher about sharing.
#[derive(Default)]
pub struct ShareView {
    pub requests: VecDeque<ShareReq>,
    pub peers: Vec<PeerInfo>,
}

/// State of one connection to a daemon, shared with the application.
pub struct HubState {
    /// False while a remote link is being re-established.
    connected: AtomicBool,
    refused: Mutex<Option<String>>,
    pub share: Mutex<ShareView>,
    wake: Mutex<Option<Arc<dyn Fn() + Send + Sync>>>,
    watching: AtomicBool,
}

impl HubState {
    fn new() -> HubState {
        HubState { connected: AtomicBool::new(true), refused: Mutex::new(None), share: Mutex::new(ShareView::default()), wake: Mutex::new(None), watching: AtomicBool::new(false) }
    }

    fn wake(&self) {
        let w = self.wake.lock().unwrap().clone();
        if let Some(w) = w {
            w();
        }
    }

    pub fn connected(&self) -> bool {
        self.connected.load(Ordering::Acquire)
    }

    /// Final refusal of the daemon (guest revoked, token changed), shown instead of `reconnecting`.
    pub fn refused(&self) -> Option<String> {
        self.refused.lock().unwrap().clone()
    }
}

/// Per pane: the speculative-echo predictor and the state of the link it lives on.
pub struct PaneLink {
    pub predictor: Mutex<Predictor>,
    pub state: Arc<HubState>,
}

/// Either one fixed connection (local daemon) or a supervised one that reconnects (remote domains).
enum Link {
    Plain(Arc<Client>),
    Roam(Arc<RoamClient>),
}

impl Link {
    fn client(&self) -> io::Result<Arc<Client>> {
        match self {
            Link::Plain(c) => Ok(c.clone()),
            Link::Roam(r) => r.client().ok_or_else(|| io::Error::new(io::ErrorKind::NotConnected, "reconnecting")),
        }
    }

    fn input(&self, pane: PaneId, data: &[u8]) -> io::Result<()> {
        match self {
            Link::Plain(c) => c.input(pane, data),
            Link::Roam(r) => {
                r.input(pane, data);
                Ok(())
            }
        }
    }

    fn attach(&self, pane: PaneId, cols: u16, rows: u16, max: u32) -> io::Result<SnapshotMsg> {
        match self {
            Link::Plain(c) => c.attach(pane, cols, rows, max),
            Link::Roam(r) => r.attach(pane, cols, rows, max),
        }
    }

    fn detach(&self, pane: PaneId) {
        match self {
            Link::Plain(c) => {
                let _ = c.detach(pane);
            }
            Link::Roam(r) => r.detach(pane),
        }
    }
}

/// What closing a pane on purpose ends in the daemon: the whole one-pane session, or just this pane of a tree session.
#[derive(Clone, Copy)]
enum Kill {
    Session,
    Pane,
}

type Links = Arc<Mutex<HashMap<String, (PaneId, Arc<PaneLink>)>>>;
type Sizes = Arc<Mutex<HashMap<PaneId, (u16, u16, u16, u16)>>>;

/// Where a pane's output goes: until the snapshot is written, the daemon's bytes wait in `backlog`.
struct Route {
    out: UnixStream,
    ready: bool,
    backlog: Vec<u8>,
}

type Routes = Arc<Mutex<HashMap<PaneId, Route>>>;

/// Shared connection to the daemon and dispatch of events to the panes.
pub struct MuxHub {
    link: Arc<Link>,
    routes: Routes,
    pub state: Arc<HubState>,
    links: Links,
    sizes: Sizes,
    predict: PredictMode,
}

struct MuxWriter {
    link: Arc<Link>,
    pane: PaneId,
}

impl Write for MuxWriter {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.link.input(self.pane, buf)?;
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl MuxHub {
    fn build(link: Link, predict: PredictMode) -> io::Result<MuxHub> {
        let link = Arc::new(link);
        let routes: Routes = Arc::new(Mutex::new(HashMap::new()));
        let state = Arc::new(HubState::new());
        let links: Links = Arc::new(Mutex::new(HashMap::new()));
        let sizes: Sizes = Arc::new(Mutex::new(HashMap::new()));
        let (l, r, s2, k, z) = (link.clone(), routes.clone(), state.clone(), links.clone(), sizes.clone());
        std::thread::Builder::new().name("mux-events".into()).spawn(move || pump(&l, &r, &s2, &k, &z))?;
        Ok(MuxHub { link, routes, state, links, sizes, predict })
    }

    /// Starts the daemon if it is not running, connects to it and starts dispatching events.
    pub fn connect() -> io::Result<MuxHub> {
        let exe = std::env::current_exe()?;
        ensure_daemon(&exe, &Paths::default_for_user())?;
        MuxHub::build(Link::Plain(Arc::new(Client::connect(&Domain::local())?)), PredictMode::Never)
    }

    /// Connects to a remote daemon through `domain` (ssh or TLS); never starts anything locally. The link is supervised: a heartbeat
    /// detects a dead transport, which is re-established with the same session (`termira_mux::roam`).
    pub fn connect_domain(domain: &Domain, roam: RoamConfig, predict: PredictMode) -> io::Result<MuxHub> {
        let d = domain.clone();
        let connect: termira_mux::roam::Connector = Box::new(move |tok| if tok.is_empty() { d.connect() } else { d.connect_as_guest(tok) });
        let rc = RoamClient::start(connect, "", roam)?;
        MuxHub::build(Link::Roam(Arc::new(rc)), predict)
    }

    /// Connects only if the daemon already runs (never starts one): used to list detached sessions.
    pub fn connect_existing() -> io::Result<MuxHub> {
        MuxHub::build(Link::Plain(Arc::new(Client::connect(&Domain::local())?)), PredictMode::Never)
    }

    /// Called (from a background thread) whenever the connection state or the sharing state changes.
    pub fn set_wake(&self, f: Arc<dyn Fn() + Send + Sync>) {
        *self.state.wake.lock().unwrap() = Some(f);
    }

    /// Becomes a watcher of the daemon's sharing events (join requests, guests): the host's consent prompt.
    pub fn watch_share(&self) -> io::Result<()> {
        if self.state.watching.swap(true, Ordering::AcqRel) {
            return Ok(());
        }
        let c = self.link.client()?;
        let r = c.share_watch().and_then(|()| c.share_list());
        match r {
            Ok((_, peers)) => {
                self.state.share.lock().unwrap().peers = peers;
                Ok(())
            }
            Err(e) => {
                self.state.watching.store(false, Ordering::Release);
                Err(e)
            }
        }
    }

    pub fn share_answer(&self, request: u64, allow: bool) -> io::Result<()> {
        self.link.client()?.share_answer(request, allow)
    }

    pub fn share_revoke(&self, id: u64) -> io::Result<()> {
        self.link.client()?.share_revoke(id)
    }

    /// The predictor and link state of the pane of session `name`, once opened.
    pub fn pane_link(&self, name: &str) -> Option<Arc<PaneLink>> {
        self.links.lock().unwrap().get(name).map(|(_, l)| l.clone())
    }

    /// Daemon sessions with their pane count and the number of attached connections.
    pub fn session_infos(&self) -> Vec<termira_mux::proto::SessionInfo> {
        self.link.client().and_then(|c| c.list_sessions()).unwrap_or_default()
    }

    /// Names of the daemon's sessions.
    pub fn sessions(&self) -> Vec<String> {
        self.link.client().and_then(|c| c.list_sessions()).map(|v| v.into_iter().map(|s| s.name).collect()).unwrap_or_default()
    }

    /// Command lines of the programs running under the shell of session `name` (to recognize an agent
    /// after a reattach: the pane has no local PTY to ask).
    pub fn descendant_cmdlines(&self, name: &str) -> Vec<String> {
        let pid = self.link.client().and_then(|c| c.tree(name)).ok().and_then(|t| t.panes.first().map(|p| p.pid)).unwrap_or(0);
        if pid == 0 { Vec::new() } else { termira_mux::procs::descendant_cmdlines(pid) }
    }

    /// Opens (or creates) the session `name` and returns the stream to give to `Session::from_stream`, and whether it already existed.
    pub fn open(&self, name: &str, spec: SpawnSpec, scrollback: u32) -> io::Result<(ExternalStream, bool)> {
        let (cols, rows) = (spec.cols, spec.rows);
        let existed = self.sessions().iter().any(|s| s == name);
        let pane = if existed {
            self.link.client()?.tree(name)?.panes.first().map(|p| p.id).ok_or_else(|| io::Error::other("session with no pane"))?
        } else {
            self.link.client()?.create_session(name, spec)?
        };
        let stream = self.attach_pane(name, pane, cols, rows, scrollback, Kill::Session)?;
        Ok((stream, existed))
    }

    /// Attaches a pane that already exists in the daemon's tree (`name` identifies it on this side: `session#pane`).
    pub fn open_pane(&self, name: &str, pane: PaneId, cols: u16, rows: u16, scrollback: u32) -> io::Result<ExternalStream> {
        self.attach_pane(name, pane, cols, rows, scrollback, Kill::Pane)
    }

    /// The daemon connection, for the tree operations of `app/mux_tree.rs`.
    pub fn client(&self) -> io::Result<Arc<Client>> {
        self.link.client()
    }

    fn attach_pane(&self, name: &str, pane: PaneId, cols: u16, rows: u16, scrollback: u32, kill: Kill) -> io::Result<ExternalStream> {
        let (rd, wr) = UnixStream::pair()?;
        let poll_fd = rd.as_raw_fd();
        // The route exists before the attach: the bytes that follow the snapshot are set aside, in order.
        self.routes.lock().unwrap().insert(pane, Route { out: wr.try_clone()?, ready: false, backlog: Vec::new() });
        let snap = match self.link.attach(pane, cols, rows, scrollback) {
            Ok(s) => s,
            Err(e) => {
                self.routes.lock().unwrap().remove(&pane);
                return Err(e);
            }
        };
        let routes = self.routes.clone();
        let mut wr = wr;
        // The snapshot can exceed the pipe size: it is written by a separate thread, while the session reads.
        std::thread::Builder::new().name("mux-snapshot".into()).spawn(move || {
            let _ = wr.write_all(&snap.data);
            let mut g = routes.lock().unwrap();
            if let Some(r) = g.get_mut(&pane) {
                let back = std::mem::take(&mut r.backlog);
                r.ready = true;
                let _ = r.out.write_all(&back);
            }
        })?;
        let (l1, l2, l3, r2) = (self.link.clone(), self.link.clone(), self.link.clone(), self.routes.clone());
        let r3 = self.routes.clone();
        self.sizes.lock().unwrap().insert(pane, (cols, rows, 0, 0));
        let sizes = self.sizes.clone();
        let pl = Arc::new(PaneLink { predictor: Mutex::new(Predictor::new(self.predict)), state: self.state.clone() });
        self.links.lock().unwrap().insert(name.to_string(), (pane, pl));
        let links = self.links.clone();
        Ok(
            ExternalStream {
                reader: Box::new(rd.try_clone()?) as Box<dyn Read + Send>,
                poll_fd,
                writer: Box::new(MuxWriter { link: l1, pane }),
                resize: Box::new(move |cols, rows, cw, ch| {
                    sizes.lock().unwrap().insert(pane, (cols, rows, cw, ch));
                    if let Ok(c) = l2.client() {
                        let _ = c.resize(pane, cols, rows, cw, ch);
                    }
                }),
                // Detach: the session continues in the daemon.
                close: Box::new(move || {
                    l3.detach(pane);
                    r2.lock().unwrap().remove(&pane);
                    let _ = rd.shutdown(std::net::Shutdown::Both);
                }),
                persist: Some((name.to_string(), {
                    let (l, n) = (self.link.clone(), name.to_string());
                    Box::new(move || {
                        if let Ok(c) = l.client() {
                            let _ = match kill {
                                Kill::Session => c.kill_session(&n),
                                Kill::Pane => c.kill_pane(pane),
                            };
                        }
                        r3.lock().unwrap().remove(&pane);
                        links.lock().unwrap().remove(&n);
                    })
                })),
            },
        )
    }
}

enum Ev {
    Msg(Msg),
    Lost,
    Resumed(Vec<SnapshotMsg>),
    Refused(String),
    Idle,
    End,
}

fn next_ev(link: &Link) -> Ev {
    match link {
        Link::Plain(c) => match c.next_event(Duration::from_secs(1)) {
            Ok(m) => Ev::Msg(m),
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => Ev::Idle,
            Err(_) => Ev::End,
        },
        Link::Roam(r) => match r.next_event(Duration::from_secs(1)) {
            Ok(RoamEvent::Msg(m)) => Ev::Msg(m),
            Ok(RoamEvent::Lost) => Ev::Lost,
            Ok(RoamEvent::Resumed { snapshots }) => Ev::Resumed(snapshots),
            Ok(RoamEvent::Refused(m)) => Ev::Refused(m),
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => Ev::Idle,
            Err(_) => Ev::End,
        },
    }
}

fn pump(link: &Link, routes: &Routes, state: &HubState, links: &Links, sizes: &Sizes) {
    loop {
        match next_ev(link) {
            Ev::Msg(Msg::Output { pane, data }) => {
                let mut g = routes.lock().unwrap();
                if let Some(r) = g.get_mut(&pane) {
                    if r.ready {
                        let _ = r.out.write_all(&data);
                    } else {
                        r.backlog.extend_from_slice(&data);
                    }
                }
            }
            // End of the process: the end of the stream ends the session on the application side.
            Ev::Msg(Msg::PaneExit { pane, .. }) => {
                routes.lock().unwrap().remove(&pane);
            }
            Ev::Msg(Msg::Shares { peers, .. }) => {
                state.share.lock().unwrap().peers = peers;
                state.wake();
            }
            Ev::Msg(Msg::ShareRequest { request, who, session, writable, label, fingerprint, note }) => {
                state.share.lock().unwrap().requests.push_back(ShareReq { request, who, session, writable, label, fingerprint, note });
                state.wake();
            }
            Ev::Msg(_) | Ev::Idle => {}
            Ev::Lost => {
                // Requests queued on the dead link can no longer be answered (the daemon timed them out).
                state.share.lock().unwrap().requests.clear();
                state.connected.store(false, Ordering::Release);
                state.wake();
            }
            Ev::Resumed(snaps) => {
                // The fresh snapshot replaces the screen (the state-synchronisation idea of Mosh's SSP): full reset, then the snapshot.
                for s in snaps {
                    let mut g = routes.lock().unwrap();
                    if let Some(r) = g.get_mut(&s.pane) {
                        let _ = r.out.write_all(b"\x1bc");
                        let _ = r.out.write_all(&s.data);
                    }
                }
                // The size may have changed while disconnected.
                if let Ok(c) = link.client() {
                    let all: Vec<_> = sizes.lock().unwrap().iter().map(|(p, s)| (*p, *s)).collect();
                    for (pane, (cols, rows, cw, ch)) in all {
                        let _ = c.resize(pane, cols, rows, cw, ch);
                    }
                    // The new connection is not a watcher yet.
                    if state.watching.load(Ordering::Acquire)
                        && let Ok((_, peers)) = c.share_watch().and_then(|()| c.share_list())
                    {
                        state.share.lock().unwrap().peers = peers;
                    }
                }
                for (_, l) in links.lock().unwrap().values() {
                    l.predictor.lock().unwrap().reset();
                }
                state.connected.store(true, Ordering::Release);
                state.wake();
            }
            Ev::Refused(m) => {
                *state.refused.lock().unwrap() = Some(m);
                state.wake();
                break;
            }
            Ev::End => {
                routes.lock().unwrap().clear();
                break;
            }
        }
    }
}
