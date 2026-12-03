//! Connection roaming: a client that survives the loss of its transport (IP change, laptop
//! sleep, Wi-Fi drop, SSH process killed) and resumes the same session.
//!
//! The panes live in the daemon, so resuming is: detect the loss (heartbeat), reconnect with
//! backoff over the same kind of transport, re-attach the panes (a fresh snapshot replaces the
//! screen, which is the state-synchronisation idea of Mosh's SSP applied to the mux protocol)
//! and tell the application. A guest resumes with the `resume:` secret it was given, so the
//! host is not asked again. Input typed while disconnected is kept for a short time only; see
//! `docs/SHARING.md` ("Roaming") for the delivery guarantees.

use std::collections::VecDeque;
use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::client::Client;
use crate::domain::Connection;
use crate::proto::{Msg, PaneId, Request, SnapshotMsg};
use crate::share::RESUME_PREFIX;

#[derive(Debug, Clone)]
pub struct RoamConfig {
    /// Idle time after which a ping is sent.
    pub heartbeat: Duration,
    /// Silence after which the link is declared lost (also the ping deadline).
    pub dead_after: Duration,
    pub backoff_min: Duration,
    pub backoff_max: Duration,
    /// Input typed while disconnected is dropped after this age (stale keystrokes are dangerous).
    pub input_max_age: Duration,
    /// Bytes of input kept while disconnected.
    pub input_max_bytes: usize,
}

impl Default for RoamConfig {
    fn default() -> Self {
        RoamConfig {
            heartbeat: Duration::from_secs(3),
            dead_after: Duration::from_secs(9),
            backoff_min: Duration::from_millis(200),
            backoff_max: Duration::from_secs(5),
            input_max_age: Duration::from_secs(5),
            input_max_bytes: 4096,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RoamEvent {
    /// Event of the daemon (output, tree change, ...).
    Msg(Msg),
    /// The transport is gone; the client is reconnecting.
    Lost,
    /// Reconnected: one fresh snapshot per attached pane replaces what was displayed.
    Resumed { snapshots: Vec<SnapshotMsg> },
    /// The daemon refused the resumption (guest revoked or expired, token changed): final.
    Refused(String),
}

/// Opens a transport. The argument is the secret to present instead of the default one
/// (`resume:…` for a guest), or empty.
pub type Connector = Box<dyn Fn(&str) -> io::Result<Connection> + Send + Sync>;

struct Shared {
    client: Mutex<Option<Arc<Client>>>,
    attached: Mutex<Vec<(PaneId, u16, u16, u32)>>,
    queue: Mutex<VecDeque<(Instant, PaneId, Vec<u8>)>>,
    resume: Mutex<String>,
    stop: AtomicBool,
    cfg: RoamConfig,
}

pub struct RoamClient {
    shared: Arc<Shared>,
    rx: Mutex<Receiver<RoamEvent>>,
}

impl RoamClient {
    /// Connects (the first connection must succeed) and starts the supervisor thread.
    pub fn start(connect: Connector, token: &str, cfg: RoamConfig) -> io::Result<RoamClient> {
        let first = Arc::new(Client::over(connect(token)?)?);
        let shared = Arc::new(Shared {
            client: Mutex::new(Some(first.clone())),
            attached: Mutex::new(vec![]),
            queue: Mutex::new(VecDeque::new()),
            resume: Mutex::new(String::new()),
            stop: AtomicBool::new(false),
            cfg,
        });
        let (tx, rx) = channel();
        let sh = shared.clone();
        std::thread::Builder::new().name("mux-roam".into()).spawn(move || supervise(sh, connect, first, tx))?;
        Ok(RoamClient { shared, rx: Mutex::new(rx) })
    }

    pub fn next_event(&self, timeout: Duration) -> Result<RoamEvent, RecvTimeoutError> {
        self.rx.lock().unwrap().recv_timeout(timeout)
    }

    /// Current connection, if any (for calls such as `create_session`).
    pub fn client(&self) -> Option<Arc<Client>> {
        self.shared.client.lock().unwrap().clone()
    }

    pub fn is_connected(&self) -> bool {
        self.client().is_some()
    }

    /// Attaches a pane now and after every reconnection.
    pub fn attach(&self, pane: PaneId, cols: u16, rows: u16, max_lines: u32) -> io::Result<SnapshotMsg> {
        let c = self.client().ok_or_else(|| io::Error::new(io::ErrorKind::NotConnected, "disconnected"))?;
        let s = c.attach(pane, cols, rows, max_lines)?;
        let mut a = self.shared.attached.lock().unwrap();
        a.retain(|x| x.0 != pane);
        a.push((pane, cols, rows, max_lines));
        Ok(s)
    }

    pub fn detach(&self, pane: PaneId) {
        self.shared.attached.lock().unwrap().retain(|x| x.0 != pane);
        if let Some(c) = self.client() {
            let _ = c.detach(pane);
        }
    }

    /// Sends input; while disconnected (or if the write fails) it is queued, within the limits of
    /// the configuration. Delivery is at most once for what was written to a transport that
    /// then turned out to be dead.
    pub fn input(&self, pane: PaneId, data: &[u8]) {
        if let Some(c) = self.client() {
            if c.input(pane, data).is_ok() {
                return;
            }
        }
        let mut q = self.shared.queue.lock().unwrap();
        let used: usize = q.iter().map(|x| x.2.len()).sum();
        if used + data.len() <= self.shared.cfg.input_max_bytes {
            q.push_back((Instant::now(), pane, data.to_vec()));
        }
    }

    pub fn stop(&self) {
        self.shared.stop.store(true, Ordering::Release);
    }
}

impl Drop for RoamClient {
    fn drop(&mut self) {
        self.stop();
    }
}

fn supervise(sh: Arc<Shared>, connect: Connector, mut client: Arc<Client>, tx: Sender<RoamEvent>) {
    let cfg = sh.cfg.clone();
    'outer: loop {
        // Connected phase.
        let mut last_heard = Instant::now();
        loop {
            if sh.stop.load(Ordering::Acquire) {
                break 'outer;
            }
            match client.next_event(Duration::from_millis(50)) {
                Ok(m) => {
                    last_heard = Instant::now();
                    if let Msg::Granted { resume, .. } = &m {
                        *sh.resume.lock().unwrap() = format!("{RESUME_PREFIX}{resume}");
                    }
                    if tx.send(RoamEvent::Msg(m)).is_err() {
                        break 'outer;
                    }
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => break,
            }
            if last_heard.elapsed() >= cfg.heartbeat {
                match client.call_timeout(Request::Ping, cfg.dead_after) {
                    Ok(_) => last_heard = Instant::now(),
                    Err(_) => break,
                }
            }
            if last_heard.elapsed() >= cfg.dead_after {
                break;
            }
        }
        // Lost: drop the connection (this also kills a stuck `ssh` child) and reconnect.
        *sh.client.lock().unwrap() = None;
        drop(client);
        if tx.send(RoamEvent::Lost).is_err() {
            break;
        }
        let mut delay = cfg.backoff_min;
        loop {
            if sh.stop.load(Ordering::Acquire) {
                break 'outer;
            }
            let token = sh.resume.lock().unwrap().clone();
            match connect(&token).and_then(Client::over) {
                Ok(c) => {
                    let c = Arc::new(c);
                    let attached = sh.attached.lock().unwrap().clone();
                    let mut snaps = vec![];
                    let mut failed = false;
                    for (pane, cols, rows, max) in attached {
                        match c.attach(pane, cols, rows, max) {
                            Ok(s) => snaps.push(s),
                            Err(e) if e.to_string().contains("Forbidden") || e.to_string().contains("NotFound") => {}
                            Err(_) => failed = true,
                        }
                    }
                    if failed {
                        std::thread::sleep(delay);
                        continue;
                    }
                    // Fresh input only: stale keystrokes are discarded.
                    let pending: Vec<_> = sh.queue.lock().unwrap().drain(..).collect();
                    for (at, pane, data) in pending {
                        if at.elapsed() <= cfg.input_max_age {
                            let _ = c.input(pane, &data);
                        }
                    }
                    *sh.client.lock().unwrap() = Some(c.clone());
                    client = c;
                    if tx.send(RoamEvent::Resumed { snapshots: snaps }).is_err() {
                        break 'outer;
                    }
                    continue 'outer;
                }
                Err(e) => {
                    let m = e.to_string();
                    // Refusals are final; network errors are retried.
                    if m.contains("Auth") || m.contains("Forbidden") {
                        let _ = tx.send(RoamEvent::Refused(m));
                        break 'outer;
                    }
                    std::thread::sleep(delay);
                    delay = (delay * 2).min(cfg.backoff_max);
                }
            }
        }
    }
    *sh.client.lock().unwrap() = None;
}
