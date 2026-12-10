//! Files and text dropped on a window under Wayland (`wl_data_device`). winit only reports drops on X11, Windows and macOS
//! (`WindowEvent::DroppedFile`); under Wayland it never registers as a drop target, so the desktop shows a "forbidden"
//! cursor over the window and nothing can be dropped.
//!
//! One data device per process, on the Wayland connection winit already has (same approach as `blur.rs`), with its own event
//! queue read by a dedicated thread: during a drag the compositor sends nothing to winit's own objects, so the main loop may
//! stay asleep, and the offer has to be answered while the pointer is over the window.
//!
//! * `enter`: the offer is accepted when it carries `text/uri-list` (file managers, browsers) or plain text; action: copy only
//!   (a "move" would let the file manager delete the file after the drop).
//! * `drop`: the data is read from a pipe by a short-lived thread (size and time limits), turned into text to paste (paths
//!   decoded from `file://` URIs and quoted for the shell, separated by spaces, with a trailing space), and handed to the main
//!   loop as [`UserEvent::FileDrop`] with the surface and the position, so it lands in the pane under the pointer.
//! * The thread stops (and is joined) before the event loop closes the connection: [`shutdown`].

use std::io::Read;
use std::os::fd::{AsFd, AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use wayland_client::backend::{Backend, ObjectId, WaylandError};
use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::wl_data_device_manager::{DndAction, WlDataDeviceManager};
use wayland_client::protocol::{wl_data_device, wl_data_device::WlDataDevice, wl_data_offer, wl_data_offer::WlDataOffer, wl_registry, wl_seat::WlSeat, wl_surface::WlSurface};
use wayland_client::{Connection, Dispatch, EventQueue, Proxy, QueueHandle, WEnum, event_created_child};
use winit::event_loop::EventLoopProxy;
use winit::raw_window_handle::{HasDisplayHandle, HasWindowHandle, RawDisplayHandle, RawWindowHandle};

use crate::app::UserEvent;

/// Types accepted, best first.
const MIME_PREFERENCE: [&str; 5] = ["text/uri-list", "text/plain;charset=utf-8", "UTF8_STRING", "text/plain", "TEXT"];
/// Largest drop read (a list of a few thousand paths).
const MAX_DATA: usize = 1 << 20;
/// Time the source gets to write its data.
const READ_TIMEOUT: Duration = Duration::from_secs(5);
/// Types remembered per offer (a source may announce many).
const MAX_MIMES: usize = 64;

struct Running {
    stop: Arc<AtomicBool>,
    wake: Arc<OwnedFd>,
    thread: JoinHandle<()>,
}

static RUNNING: Mutex<Option<Running>> = Mutex::new(None);
static STARTED: AtomicBool = AtomicBool::new(false);

/// Protocol identifier of the window's `wl_surface` (what the `enter` event names), `None` outside Wayland.
pub fn surface_id(window: &winit::window::Window) -> Option<u32> {
    let RawWindowHandle::Wayland(w) = window.window_handle().ok()?.as_raw() else { return None };
    // SAFETY: the surface pointer comes from winit's window handle, valid while the window exists; only its id is read.
    let id = unsafe { ObjectId::from_ptr(WlSurface::interface(), w.surface.as_ptr().cast()) }.ok()?;
    Some(id.protocol_id())
}

/// Starts the drop target once per process (on the first Wayland window); later calls do nothing.
pub fn start(window: &winit::window::Window, proxy: EventLoopProxy<UserEvent>) {
    if STARTED.swap(true, Ordering::SeqCst) {
        return;
    }
    let Ok(dh) = window.display_handle() else { return };
    let RawDisplayHandle::Wayland(d) = dh.as_raw() else { return };
    // SAFETY: the display pointer comes from winit and lives as long as the event loop; the thread is joined in `shutdown`,
    // called before the loop ends (`Multi::exiting` and when the last window closes).
    let backend = unsafe { Backend::from_foreign_display(d.display.as_ptr().cast()) };
    let conn = Connection::from_backend(backend);
    let Ok((globals, queue)) = registry_queue_init::<State>(&conn) else { return };
    let qh = queue.handle();
    let Ok(manager) = globals.bind::<WlDataDeviceManager, _, _>(&qh, 1..=3, ()) else { return };
    let Ok(seat) = globals.bind::<WlSeat, _, _>(&qh, 1..=1, ()) else { return };
    let device = manager.get_data_device(&seat, &qh, ());
    let Some((wake_r, wake_w)) = pipe(true) else { return };
    let wake_w = Arc::new(wake_w);
    let (done_tx, done_rx) = mpsc::channel();
    let stop = Arc::new(AtomicBool::new(false));
    let state = State {
        proxy,
        version: manager.version(),
        current: None,
        at: (0, 0.0, 0.0),
        done_tx,
        wake: wake_w.clone(),
        host: hostname(),
    };
    let st = stop.clone();
    let thread = std::thread::Builder::new()
        .name("termira-dnd".into())
        .spawn(move || {
            run(queue, state, conn, wake_r, done_rx, st);
            drop((device, seat, manager));
        });
    if let Ok(thread) = thread {
        *RUNNING.lock().unwrap() = Some(Running { stop, wake: wake_w, thread });
    }
}

/// Stops the drop thread and waits for it (before the Wayland connection goes away).
pub fn shutdown() {
    let Some(r) = RUNNING.lock().unwrap().take() else { return };
    r.stop.store(true, Ordering::SeqCst);
    poke(r.wake.as_raw_fd());
    let _ = r.thread.join();
}

/// Text to paste for what was dropped: the paths of a `text/uri-list` quoted for the shell, or the plain text as it is.
pub fn drop_text(mime: &str, data: &[u8], host: &str) -> String {
    let s = String::from_utf8_lossy(data);
    if mime != "text/uri-list" {
        return s.into_owned();
    }
    let mut out = String::new();
    for line in s.lines() {
        let line = line.trim_end_matches('\r').trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let item = uri_to_path(line, host).unwrap_or_else(|| line.to_string());
        out.push_str(&crate::clipboard::shell_quote(&item));
        out.push(' ');
    }
    out
}

/// Local path of a `file://` URI (no host, `localhost` or this machine), `None` otherwise (kept as the URI).
fn uri_to_path(uri: &str, host: &str) -> Option<String> {
    let rest = uri.strip_prefix("file://")?;
    let i = rest.find('/')?;
    let h = &rest[..i];
    if !(h.is_empty() || h.eq_ignore_ascii_case("localhost") || (!host.is_empty() && h.eq_ignore_ascii_case(host))) {
        return None;
    }
    Some(termira_term::pathdec::percent_decode(&rest[i..]))
}

/// Best type of an offer that we take, if any.
fn pick_mime(mimes: &[String]) -> Option<String> {
    MIME_PREFERENCE.iter().find(|m| mimes.iter().any(|x| x == *m)).map(|m| m.to_string())
}

#[derive(Default)]
struct OfferData {
    mimes: Mutex<Vec<String>>,
    /// Action chosen by the compositor (`finish` is only valid with one).
    action: Mutex<Option<DndAction>>,
}

struct State {
    proxy: EventLoopProxy<UserEvent>,
    version: u32,
    /// Offer under the pointer (between `enter` and `leave`/`drop`) and the type taken from it.
    current: Option<(WlDataOffer, Option<String>)>,
    /// Surface under the pointer and position (surface coordinates).
    at: (u32, f64, f64),
    done_tx: mpsc::Sender<WlDataOffer>,
    wake: Arc<OwnedFd>,
    host: String,
}

fn run(mut queue: EventQueue<State>, mut state: State, conn: Connection, wake: OwnedFd, done: mpsc::Receiver<WlDataOffer>, stop: Arc<AtomicBool>) {
    loop {
        if stop.load(Ordering::SeqCst) {
            break;
        }
        // Offers whose data was read: tell the source the drop is over.
        while let Ok(o) = done.try_recv() {
            let negotiated = o.data::<OfferData>().is_some_and(|d| d.action.lock().unwrap().is_some_and(|a| a.contains(DndAction::Copy)));
            if state.version >= 3 && negotiated {
                o.finish();
            }
            o.destroy();
        }
        if queue.dispatch_pending(&mut state).is_err() {
            break;
        }
        let _ = conn.flush();
        let Some(guard) = queue.prepare_read() else { continue };
        let mut fds = [
            libc::pollfd { fd: guard.connection_fd().as_raw_fd(), events: libc::POLLIN, revents: 0 },
            libc::pollfd { fd: wake.as_raw_fd(), events: libc::POLLIN, revents: 0 },
        ];
        // SAFETY: `fds` is a valid array of two `pollfd` for the duration of the call.
        let n = unsafe { libc::poll(fds.as_mut_ptr(), 2, -1) };
        if n < 0 {
            if std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted {
                continue;
            }
            break;
        }
        if fds[1].revents != 0 {
            drain(wake.as_raw_fd());
        }
        if fds[0].revents & (libc::POLLERR | libc::POLLHUP | libc::POLLNVAL) != 0 {
            break;
        }
        if fds[0].revents & libc::POLLIN != 0 {
            match guard.read() {
                Ok(_) => {}
                Err(WaylandError::Io(e)) if e.kind() == std::io::ErrorKind::WouldBlock => {}
                Err(_) => break,
            }
        }
        // Otherwise the guard is dropped: the read is cancelled.
    }
    if let Some((o, _)) = state.current.take() {
        o.destroy();
    }
    let _ = conn.flush();
}

impl State {
    fn on_drop(&mut self) {
        let Some((offer, mime)) = self.current.take() else { return };
        let Some(mime) = mime else {
            offer.destroy();
            return;
        };
        let Some((r, w)) = pipe(false) else {
            offer.destroy();
            return;
        };
        offer.receive(mime.clone(), w.as_fd());
        drop(w);
        let (surface, x, y) = self.at;
        let proxy = self.proxy.clone();
        let done = self.done_tx.clone();
        let wake = self.wake.clone();
        let host = self.host.clone();
        let spawned = std::thread::Builder::new().name("termira-dnd-read".into()).spawn(move || {
            if let Some(data) = read_all(r, MAX_DATA, READ_TIMEOUT) {
                let text = drop_text(&mime, &data, &host);
                if !text.is_empty() {
                    let _ = proxy.send_event(UserEvent::FileDrop { surface, x, y, text });
                }
            }
            let _ = done.send(offer);
            poke(wake.as_raw_fd());
        });
        // Without a thread the offer is simply forgotten (destroyed with the connection).
        drop(spawned);
    }
}

impl Dispatch<WlDataDevice, ()> for State {
    fn event(state: &mut Self, _: &WlDataDevice, event: wl_data_device::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        match event {
            wl_data_device::Event::Enter { serial, surface, x, y, id } => {
                if let Some((o, _)) = state.current.take() {
                    o.destroy();
                }
                state.at = (surface.id().protocol_id(), x, y);
                if let Some(offer) = id {
                    let mime = offer.data::<OfferData>().and_then(|d| pick_mime(&d.mimes.lock().unwrap()));
                    offer.accept(serial, mime.clone());
                    if state.version >= 3 {
                        let a = if mime.is_some() { DndAction::Copy } else { DndAction::empty() };
                        offer.set_actions(a, a);
                    }
                    state.current = Some((offer, mime));
                }
            }
            wl_data_device::Event::Motion { x, y, .. } => {
                state.at.1 = x;
                state.at.2 = y;
            }
            wl_data_device::Event::Leave => {
                if let Some((o, _)) = state.current.take() {
                    o.destroy();
                }
            }
            wl_data_device::Event::Drop => state.on_drop(),
            // The clipboard is handled elsewhere (arboard, data-control): selection offers are not kept.
            wl_data_device::Event::Selection { id: Some(o) } => o.destroy(),
            _ => {}
        }
    }

    event_created_child!(State, WlDataDevice, [wl_data_device::EVT_DATA_OFFER_OPCODE => (WlDataOffer, OfferData::default())]);
}

impl Dispatch<WlDataOffer, OfferData> for State {
    fn event(_: &mut Self, _: &WlDataOffer, event: wl_data_offer::Event, data: &OfferData, _: &Connection, _: &QueueHandle<Self>) {
        match event {
            wl_data_offer::Event::Offer { mime_type } => {
                let mut m = data.mimes.lock().unwrap();
                if m.len() < MAX_MIMES {
                    m.push(mime_type);
                }
            }
            wl_data_offer::Event::Action { dnd_action: WEnum::Value(a) } => *data.action.lock().unwrap() = Some(a),
            _ => {}
        }
    }
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for State {
    fn event(_: &mut Self, _: &wl_registry::WlRegistry, _: wl_registry::Event, _: &GlobalListContents, _: &Connection, _: &QueueHandle<Self>) {}
}

impl Dispatch<WlDataDeviceManager, ()> for State {
    fn event(_: &mut Self, _: &WlDataDeviceManager, _: <WlDataDeviceManager as Proxy>::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
}

impl Dispatch<WlSeat, ()> for State {
    fn event(_: &mut Self, _: &WlSeat, _: <WlSeat as Proxy>::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
}

/// Close-on-exec pipe: (read end, write end). The read end is non-blocking; the write end too when `nonblocking_write` (it
/// stays blocking when it is handed to the drag source, which may not expect `EAGAIN`).
fn pipe(nonblocking_write: bool) -> Option<(OwnedFd, OwnedFd)> {
    let mut fds = [0 as RawFd; 2];
    // SAFETY: `fds` has room for the two descriptors written by `pipe2`.
    if unsafe { libc::pipe2(fds.as_mut_ptr(), libc::O_CLOEXEC) } != 0 {
        return None;
    }
    // SAFETY: both descriptors were just created by `pipe2` and are owned by nobody else.
    let (r, w) = unsafe { (OwnedFd::from_raw_fd(fds[0]), OwnedFd::from_raw_fd(fds[1])) };
    set_nonblocking(r.as_raw_fd());
    if nonblocking_write {
        set_nonblocking(w.as_raw_fd());
    }
    Some((r, w))
}

fn set_nonblocking(fd: RawFd) {
    // SAFETY: `fcntl` on a descriptor owned by the caller, with integer arguments only.
    unsafe {
        let fl = libc::fcntl(fd, libc::F_GETFL);
        if fl >= 0 {
            libc::fcntl(fd, libc::F_SETFL, fl | libc::O_NONBLOCK);
        }
    }
}

/// Wakes the drop thread (one byte on its pipe; a full pipe already wakes it).
fn poke(fd: RawFd) {
    // SAFETY: writes one byte from a valid buffer to a descriptor kept alive by the caller.
    unsafe { libc::write(fd, [1u8].as_ptr().cast(), 1) };
}

fn drain(fd: RawFd) {
    let mut buf = [0u8; 64];
    // SAFETY: reads into a valid buffer of the given size; the descriptor is non-blocking.
    while unsafe { libc::read(fd, buf.as_mut_ptr().cast(), buf.len()) } > 0 {}
}

/// Everything the source writes until it closes the pipe, within `limit` bytes and `timeout`; `None` past either.
fn read_all(fd: OwnedFd, limit: usize, timeout: Duration) -> Option<Vec<u8>> {
    let end = Instant::now() + timeout;
    let mut file = std::fs::File::from(fd);
    let mut out = Vec::new();
    let mut buf = [0u8; 8192];
    loop {
        match file.read(&mut buf) {
            Ok(0) => return Some(out),
            Ok(n) => {
                if out.len() + n > limit {
                    return None;
                }
                out.extend_from_slice(&buf[..n]);
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                let left = end.checked_duration_since(Instant::now())?;
                let mut p = libc::pollfd { fd: file.as_raw_fd(), events: libc::POLLIN, revents: 0 };
                // SAFETY: one valid `pollfd` for the duration of the call.
                unsafe { libc::poll(&mut p, 1, left.as_millis().clamp(1, i32::MAX as u128) as i32) };
            }
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(_) => return None,
        }
    }
}

fn hostname() -> String {
    let mut buf = [0u8; 256];
    // SAFETY: `buf` is valid for `buf.len()` bytes; the name is NUL-terminated when it fits.
    if unsafe { libc::gethostname(buf.as_mut_ptr().cast(), buf.len()) } != 0 {
        return String::new();
    }
    let n = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
    String::from_utf8_lossy(&buf[..n]).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uri_list_becomes_quoted_paths() {
        let data = b"file:///home/me/Images/photo.png\r\nfile:///home/me/My%20Pictures/it's%20here.jpg\r\n";
        assert_eq!(drop_text("text/uri-list", data, "box"), "/home/me/Images/photo.png '/home/me/My Pictures/it'\\''s here.jpg' ");
    }

    #[test]
    fn uri_list_comments_hosts_and_other_schemes() {
        let data = b"# comment\nfile://localhost/tmp/a\nfile://box/tmp/b\nfile://other/tmp/c\nhttps://example.com/x?y=1\n\n";
        assert_eq!(drop_text("text/uri-list", data, "box"), "/tmp/a /tmp/b file://other/tmp/c 'https://example.com/x?y=1' ");
    }

    #[test]
    fn utf8_paths_are_decoded() {
        assert_eq!(drop_text("text/uri-list", b"file:///tmp/%C3%A9t%C3%A9.flac", ""), "'/tmp/été.flac' ");
    }

    #[test]
    fn plain_text_is_kept_as_is() {
        assert_eq!(drop_text("text/plain;charset=utf-8", b"echo hi", ""), "echo hi");
    }

    #[test]
    fn preferred_type() {
        let m = |v: &[&str]| pick_mime(&v.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        assert_eq!(m(&["text/plain", "text/uri-list", "application/x-kde-cutselection"]).as_deref(), Some("text/uri-list"));
        assert_eq!(m(&["UTF8_STRING", "text/plain"]).as_deref(), Some("UTF8_STRING"));
        assert_eq!(m(&["image/png"]), None);
    }

    #[test]
    fn read_all_limits() {
        let (r, w) = pipe(true).unwrap();
        let mut f = std::fs::File::from(w);
        std::io::Write::write_all(&mut f, b"abc").unwrap();
        drop(f);
        assert_eq!(read_all(r, 10, Duration::from_secs(1)).as_deref(), Some(&b"abc"[..]));
        let (r, w) = pipe(true).unwrap();
        let mut f = std::fs::File::from(w);
        std::io::Write::write_all(&mut f, b"abcdef").unwrap();
        drop(f);
        assert_eq!(read_all(r, 4, Duration::from_secs(1)), None);
        // A source that never closes its end: time limit.
        let (r, _w) = pipe(true).unwrap();
        assert_eq!(read_all(r, 4, Duration::from_millis(50)), None);
    }
}
