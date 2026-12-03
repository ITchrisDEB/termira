//! AT-SPI server: finds the accessibility bus, registers with the registry (`Socket.Embed`), answers calls on a
//! thread, and emits text/focus events when the application publishes a new snapshot. Code original to termira (MIT).

use std::sync::{Arc, Mutex};

use crate::atspi::{self, Snapshot};
use crate::dbus::conn::{Connection, Sender};
use crate::dbus::message::{Kind, Message};
use crate::dbus::types::{err, DbusError, Value};

/// Session bus address (`DBUS_SESSION_BUS_ADDRESS`, otherwise `/run/user/UID/bus`).
fn session_address() -> Result<String, DbusError> {
    match std::env::var("DBUS_SESSION_BUS_ADDRESS") {
        Ok(a) if !a.is_empty() => return Ok(a),
        _ => {}
    }
    use std::os::unix::fs::MetadataExt;
    let uid = std::fs::metadata("/proc/self").or_else(|e| err(format!("unreadable uid: {e}")))?.uid();
    Ok(format!("unix:path=/run/user/{uid}/bus"))
}

/// Reads a boolean from `org.a11y.Status` on the session bus.
fn status_flag(c: &mut Connection, name: &str) -> bool {
    let m = Message::method_call(
        Some("org.a11y.Bus"),
        "/org/a11y/bus",
        Some("org.freedesktop.DBus.Properties"),
        "Get",
        vec![Value::Str("org.a11y.Status".into()), Value::Str(name.into())],
    );
    match c.call(&m) {
        Ok(r) => matches!(r.body.first(), Some(Value::Variant(v)) if v.as_bool() == Some(true)),
        Err(_) => false,
    }
}

/// Does the desktop say a screen reader (or assistive technology in general) is active?
pub fn screen_reader_active() -> bool {
    let Ok(addr) = session_address() else { return false };
    let Ok(mut c) = Connection::open(&addr) else { return false };
    status_flag(&mut c, "ScreenReaderEnabled") || status_flag(&mut c, "IsEnabled")
}

/// At most [`ANNOUNCE_PER_SEC`] announcements per second and per pane (hostile output must not flood D-Bus).
pub const ANNOUNCE_PER_SEC: u32 = 5;

#[derive(Default)]
pub struct AnnounceLimiter {
    /// Per pane: start of the current one-second window and announcements let through in it.
    windows: std::collections::HashMap<u64, (std::time::Instant, u32)>,
}

impl AnnounceLimiter {
    pub fn allow(&mut self, pane: u64, now: std::time::Instant) -> bool {
        let w = self.windows.entry(pane).or_insert((now, 0));
        if now.saturating_duration_since(w.0) >= std::time::Duration::from_secs(1) {
            *w = (now, 0);
        }
        if w.1 >= ANNOUNCE_PER_SEC {
            return false;
        }
        w.1 += 1;
        true
    }
}

/// Application handle: publishes snapshots, which emits the events.
#[derive(Clone)]
pub struct Handle {
    shared: Arc<Mutex<Snapshot>>,
    sender: Sender,
    /// Screen-reader requests (focus, selection) that the application must apply.
    requests: Arc<Mutex<Vec<atspi::Request>>>,
    /// Our unique name on the accessibility bus.
    pub unique: String,
    limiter: Arc<Mutex<AnnounceLimiter>>,
}

impl Handle {
    /// Takes and returns the requests received since the last call.
    pub fn take_requests(&self) -> Vec<atspi::Request> {
        self.requests.lock().map(|mut g| std::mem::take(&mut *g)).unwrap_or_default()
    }

    /// Announces `text` immediately to the screen reader (`Object:Announcement` on pane `pane`).
    pub fn announce(&self, pane: u64, text: &str) {
        let ok = self.limiter.lock().map(|mut l| l.allow(pane, std::time::Instant::now())).unwrap_or(false);
        if !ok {
            return;
        }
        let (path, iface, member, body) = atspi::announcement_event(pane, text);
        let _ = self.sender.send(&Message::signal(&path, iface, member, body));
    }

    /// Replaces the snapshot and emits the corresponding events.
    pub fn update(&self, new: Snapshot) {
        let events = {
            let Ok(mut g) = self.shared.lock() else { return };
            if *g == new {
                return;
            }
            let ev = atspi::diff_events(&g, &new, &self.unique);
            *g = new;
            ev
        };
        for (path, iface, member, body) in events {
            let _ = self.sender.send(&Message::signal(&path, iface, member, body));
        }
    }
}

/// Starts the server. Fails cleanly when there is neither a session bus nor an accessibility bus.
pub fn start(initial: Snapshot) -> Result<Handle, DbusError> {
    let mut session = Connection::open(&session_address()?)?;
    let addr = session
        .call(&Message::method_call(Some("org.a11y.Bus"), "/org/a11y/bus", Some("org.a11y.Bus"), "GetAddress", vec![]))?
        .body
        .first()
        .and_then(Value::as_str)
        .map(str::to_string)
        .ok_or_else(|| DbusError("GetAddress returned no address".into()))?;
    drop(session);

    let mut conn = Connection::open(&addr)?;
    let unique = conn.unique.clone();
    // Registration: the registry replies with its own root, which becomes the parent of ours.
    let embed = Message::method_call(
        Some("org.a11y.atspi.Registry"),
        "/org/a11y/atspi/accessible/root",
        Some("org.a11y.atspi.Socket"),
        "Embed",
        vec![Value::obj_ref(&unique, atspi::ROOT_PATH)],
    );
    let registry = match conn.call(&embed)?.body.first() {
        Some(Value::Struct(v)) if v.len() == 2 => (v[0].as_str().unwrap_or("").to_string(), v[1].as_str().unwrap_or("").to_string()),
        _ => (String::new(), String::new()),
    };

    let shared = Arc::new(Mutex::new(initial));
    let requests = Arc::new(Mutex::new(Vec::new()));
    let handle = Handle { shared: shared.clone(), sender: conn.sender.clone(), requests: requests.clone(), unique: unique.clone(), limiter: Default::default() };
    let sender = conn.sender.clone();
    std::thread::Builder::new()
        .name("a11y".into())
        .spawn(move || {
            while let Ok(m) = conn.recv() {
                if m.kind != Kind::MethodCall {
                    continue;
                }
                let snap = match shared.lock() {
                    Ok(g) => g.clone(),
                    Err(_) => break,
                };
                if let Some(r) = atspi::request_of(&snap, &m) {
                    if let Ok(mut q) = requests.lock() {
                        if q.len() < 64 {
                            q.push(r);
                        }
                    }
                }
                let reply = atspi::dispatch(&snap, &unique, &registry, &m);
                if m.flags & crate::dbus::message::FLAG_NO_REPLY_EXPECTED == 0 && sender.send(&reply).is_err() {
                    break;
                }
            }
        })
        .or_else(|e| err(format!("a11y thread: {e}")))?;
    Ok(handle)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    #[test]
    fn limits_announcements_per_pane_and_per_second() {
        let mut l = AnnounceLimiter::default();
        let t = Instant::now();
        let ok = (0..20).filter(|_| l.allow(1, t)).count();
        assert_eq!(ok, ANNOUNCE_PER_SEC as usize);
        // Another pane has its own budget.
        assert!(l.allow(2, t));
        // The window reopens after one second.
        assert!(l.allow(1, t + Duration::from_millis(1001)));
    }
}
