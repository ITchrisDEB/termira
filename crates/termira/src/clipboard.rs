//! Clipboard and primary selection. First choice: native access through the `arboard` crate (Wayland data-control, X11), run on a
//! worker thread so the UI never blocks; then the helper tools (`wl-copy`/`wl-paste`, `xclip`, `xsel`); last, an in-process copy that
//! keeps copy/paste working inside termira itself when the system cannot be reached.

use std::io::{Read, Write};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// A poisoned lock (a panic while holding it) must not take the whole terminal down: the data is plain text.
fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// How long the UI thread waits for the native connection before falling back to the tools or the in-process copy.
const NATIVE_TIMEOUT: Duration = Duration::from_millis(800);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Backend {
    Wayland,
    Xclip,
    Xsel,
    Internal,
}

fn in_path(bin: &str) -> bool {
    std::env::var_os("PATH").is_some_and(|p| std::env::split_paths(&p).any(|d| d.join(bin).is_file()))
}

fn detect() -> Backend {
    if std::env::var_os("WAYLAND_DISPLAY").is_some() && in_path("wl-copy") && in_path("wl-paste") {
        Backend::Wayland
    } else if std::env::var_os("DISPLAY").is_some() && in_path("xclip") {
        Backend::Xclip
    } else if std::env::var_os("DISPLAY").is_some() && in_path("xsel") {
        Backend::Xsel
    } else {
        Backend::Internal
    }
}

/// Outcome of a read from the system clipboard.
#[derive(Debug, Clone, PartialEq, Eq)]
enum SysRead {
    Text(String),
    /// The selection is owned but holds no text (or nobody owns it): paste nothing.
    Empty,
    /// The system could not be queried: try the next backend.
    Failed,
}

/// What `get` returns once the system has answered. The in-process copy is only a fallback when the
/// system cannot be queried, never a shadow over an empty or foreign clipboard.
fn resolve_read(sys: SysRead, internal: &str) -> String {
    match sys {
        SysRead::Text(t) => t,
        SysRead::Empty => String::new(),
        SysRead::Failed => internal.to_string(),
    }
}

/// Whether a native (library) connection can be attempted at all in this environment.
fn native_possible(wayland: bool, x11: bool) -> bool {
    // macOS has no display variable: the pasteboard is always reachable (written, not run on a Mac).
    cfg!(target_os = "macos") || wayland || x11
}

/// A request to the native worker thread, which owns the `arboard` connection (it must stay alive to keep serving what we copied).
enum NativeReq {
    Get { primary: bool, reply: mpsc::Sender<SysRead> },
    Set { text: String, primary: bool, reply: mpsc::Sender<bool> },
    /// Plain text and HTML offered together (the receiver picks the MIME type it understands).
    SetHtml { text: String, html: String, primary: bool, reply: mpsc::Sender<bool> },
}

pub struct Clipboard {
    backend: Backend,
    internal: Mutex<[String; 2]>,
    /// Channel to the native worker thread, created on first use. The UI thread never blocks on the
    /// compositor: it waits at most [`NATIVE_TIMEOUT`] for an answer.
    native: Mutex<Option<mpsc::Sender<NativeReq>>>,
    native_tried: AtomicBool,
    /// The worker has not answered the last request in time: skip native access until it does.
    native_stuck: std::sync::Arc<AtomicBool>,
}

impl Default for Clipboard {
    fn default() -> Self {
        Self::with_backend(detect())
    }
}

#[cfg(all(unix, not(target_os = "macos")))]
fn kind(primary: bool) -> arboard::LinuxClipboardKind {
    if primary { arboard::LinuxClipboardKind::Primary } else { arboard::LinuxClipboardKind::Clipboard }
}

#[cfg(all(unix, not(target_os = "macos")))]
fn native_worker(rx: mpsc::Receiver<NativeReq>, stuck: std::sync::Arc<AtomicBool>) {
    use arboard::{GetExtLinux, SetExtLinux};
    let mut conn = arboard::Clipboard::new().ok();
    while let Ok(req) = rx.recv() {
        match req {
            NativeReq::Get { primary, reply } => {
                let out = match conn.as_mut().map(|c| c.get().clipboard(kind(primary)).text()) {
                    Some(Ok(t)) => SysRead::Text(t),
                    Some(Err(arboard::Error::ContentNotAvailable)) => SysRead::Empty,
                    _ => SysRead::Failed,
                };
                let _ = reply.send(out);
            }
            NativeReq::Set { text, primary, reply } => {
                let ok = matches!(conn.as_mut().map(|c| c.set().clipboard(kind(primary)).text(text)), Some(Ok(())));
                let _ = reply.send(ok);
            }
            NativeReq::SetHtml { text, html, primary, reply } => {
                let ok = matches!(conn.as_mut().map(|c| c.set().clipboard(kind(primary)).html(html, Some(text))), Some(Ok(())));
                let _ = reply.send(ok);
            }
        }
        stuck.store(false, Ordering::Relaxed);
    }
}

/// macOS worker: one general pasteboard, no primary selection (primary requests are left to the in-process copy so that selecting
/// text never overwrites the pasteboard). Written, not run on a Mac.
#[cfg(target_os = "macos")]
fn native_worker(rx: mpsc::Receiver<NativeReq>, stuck: std::sync::Arc<AtomicBool>) {
    let mut conn = arboard::Clipboard::new().ok();
    while let Ok(req) = rx.recv() {
        match req {
            NativeReq::Get { primary, reply } => {
                let out = match conn.as_mut().filter(|_| !primary).map(|c| c.get_text()) {
                    Some(Ok(t)) => SysRead::Text(t),
                    Some(Err(arboard::Error::ContentNotAvailable)) => SysRead::Empty,
                    _ => SysRead::Failed,
                };
                let _ = reply.send(out);
            }
            NativeReq::Set { text, primary, reply } => {
                let ok = !primary && matches!(conn.as_mut().map(|c| c.set_text(text)), Some(Ok(())));
                let _ = reply.send(ok);
            }
            NativeReq::SetHtml { text, html, primary, reply } => {
                let ok = !primary && matches!(conn.as_mut().map(|c| c.set_html(html, Some(text))), Some(Ok(())));
                let _ = reply.send(ok);
            }
        }
        stuck.store(false, Ordering::Relaxed);
    }
}

impl Clipboard {
    fn with_backend(backend: Backend) -> Self {
        Clipboard {
            backend,
            internal: Mutex::new([String::new(), String::new()]),
            native: Mutex::new(None),
            native_tried: AtomicBool::new(false),
            native_stuck: std::sync::Arc::new(AtomicBool::new(false)),
        }
    }

    /// Sender to the native worker, starting it on first use. `None` when no graphical session or the thread cannot start.
    fn native_sender(&self) -> Option<mpsc::Sender<NativeReq>> {
        let mut guard = lock(&self.native);
        if guard.is_none()
            && !self.native_tried.swap(true, Ordering::Relaxed)
            && native_possible(std::env::var_os("WAYLAND_DISPLAY").is_some(), std::env::var_os("DISPLAY").is_some())
        {
            let (tx, rx) = mpsc::channel();
            let stuck = self.native_stuck.clone();
            if std::thread::Builder::new().name("clipboard".into()).spawn(move || native_worker(rx, stuck)).is_ok() {
                *guard = Some(tx);
            }
        }
        guard.clone()
    }

    fn native_get(&self, primary: bool) -> SysRead {
        if self.native_stuck.load(Ordering::Relaxed) {
            return SysRead::Failed;
        }
        let Some(tx) = self.native_sender() else { return SysRead::Failed };
        let (reply, answer) = mpsc::channel();
        self.native_stuck.store(true, Ordering::Relaxed);
        if tx.send(NativeReq::Get { primary, reply }).is_err() {
            self.native_stuck.store(false, Ordering::Relaxed);
            return SysRead::Failed;
        }
        answer.recv_timeout(NATIVE_TIMEOUT).unwrap_or(SysRead::Failed)
    }

    fn native_set(&self, text: &str, primary: bool) -> bool {
        if self.native_stuck.load(Ordering::Relaxed) {
            return false;
        }
        let Some(tx) = self.native_sender() else { return false };
        let (reply, answer) = mpsc::channel();
        self.native_stuck.store(true, Ordering::Relaxed);
        if tx.send(NativeReq::Set { text: text.to_string(), primary, reply }).is_err() {
            self.native_stuck.store(false, Ordering::Relaxed);
            return false;
        }
        answer.recv_timeout(NATIVE_TIMEOUT).unwrap_or(false)
    }

    fn native_set_html(&self, text: &str, html: &str, primary: bool) -> bool {
        if self.native_stuck.load(Ordering::Relaxed) {
            return false;
        }
        let Some(tx) = self.native_sender() else { return false };
        let (reply, answer) = mpsc::channel();
        self.native_stuck.store(true, Ordering::Relaxed);
        if tx.send(NativeReq::SetHtml { text: text.to_string(), html: html.to_string(), primary, reply }).is_err() {
            self.native_stuck.store(false, Ordering::Relaxed);
            return false;
        }
        answer.recv_timeout(NATIVE_TIMEOUT).unwrap_or(false)
    }

    /// Copy `text` together with an HTML version of it. Without native access the helper tools only carry
    /// one MIME type, so the plain text is copied alone (the HTML is dropped, never pasted as text).
    pub fn set_html(&self, text: &str, html: &str, primary: bool) {
        if self.native_set_html(text, html, primary) {
            lock(&self.internal)[primary as usize] = text.to_string();
            return;
        }
        self.set(text, primary);
    }

    #[allow(dead_code)]
    pub fn describe(&self) -> &'static str {
        match self.backend {
            Backend::Wayland => "wl-clipboard",
            Backend::Xclip => "xclip",
            Backend::Xsel => "xsel",
            Backend::Internal => "no external tool (native Wayland/X11 access is tried first; wl-clipboard or xclip are optional)",
        }
    }

    pub fn set(&self, text: &str, primary: bool) {
        lock(&self.internal)[primary as usize] = text.to_string();
        if self.native_set(text, primary) {
            return;
        }
        let mut cmd = match self.backend {
            Backend::Wayland => {
                let mut c = Command::new("wl-copy");
                if primary {
                    c.arg("--primary");
                }
                c
            }
            Backend::Xclip => {
                let mut c = Command::new("xclip");
                c.args(["-selection", if primary { "primary" } else { "clipboard" }, "-in"]);
                c
            }
            Backend::Xsel => {
                let mut c = Command::new("xsel");
                c.args([if primary { "--primary" } else { "--clipboard" }, "--input"]);
                c
            }
            Backend::Internal => return,
        };
        cmd.stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null());
        if let Ok(mut child) = cmd.spawn() {
            if let Some(mut stdin) = child.stdin.take() {
                let _ = stdin.write_all(text.as_bytes());
            }
            // wl-copy / xclip fork into the background to serve the selection; reap quietly.
            std::thread::spawn(move || {
                let _ = child.wait();
            });
        }
    }

    pub fn get(&self, primary: bool) -> String {
        let internal = lock(&self.internal)[primary as usize].clone();
        match self.native_get(primary) {
            SysRead::Failed => {}
            other => return resolve_read(other, &internal),
        }
        let cmd = match self.backend {
            Backend::Wayland => {
                let mut c = Command::new("wl-paste");
                c.arg("--no-newline");
                if primary {
                    c.arg("--primary");
                }
                c
            }
            Backend::Xclip => {
                let mut c = Command::new("xclip");
                c.args(["-selection", if primary { "primary" } else { "clipboard" }, "-out"]);
                c
            }
            Backend::Xsel => {
                let mut c = Command::new("xsel");
                c.args([if primary { "--primary" } else { "--clipboard" }, "--output"]);
                c
            }
            Backend::Internal => return internal,
        };
        // A failing tool means nothing pasteable is on the system clipboard: never resurrect stale text.
        run_with_timeout(cmd, Duration::from_millis(800)).unwrap_or_default()
    }
}

fn run_with_timeout(mut cmd: Command, timeout: Duration) -> Option<String> {
    let mut child = cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().ok()?;
    let mut out = child.stdout.take()?;
    let reader = std::thread::spawn(move || {
        let mut s = Vec::new();
        let _ = out.read_to_end(&mut s);
        s
    });
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(st)) => {
                let bytes = reader.join().ok()?;
                return st.success().then(|| String::from_utf8_lossy(&bytes).into_owned());
            }
            Ok(None) if start.elapsed() < timeout => std::thread::sleep(Duration::from_millis(5)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
}

/// Quote a path for a POSIX shell.
pub fn shell_quote(s: &str) -> String {
    if !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || "/._-+=:,@%".contains(c)) {
        return s.to_string();
    }
    format!("'{}'", s.replace('\'', "'\\''"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quoting() {
        assert_eq!(shell_quote("/usr/bin/x"), "/usr/bin/x");
        assert_eq!(shell_quote("a b"), "'a b'");
        assert_eq!(shell_quote("it's"), "'it'\\''s'");
        assert_eq!(shell_quote(""), "''");
    }

    #[test]
    fn internal_roundtrip() {
        let c = Clipboard::with_backend(Backend::Internal);
        c.native_tried.store(true, std::sync::atomic::Ordering::Relaxed);
        c.set("hello", false);
        c.set("sel", true);
        assert_eq!(c.get(false), "hello");
        assert_eq!(c.get(true), "sel");
    }

    #[test]
    fn foreign_clipboard_wins_over_stale_internal_copy() {
        assert_eq!(resolve_read(SysRead::Text("from browser".into()), "old"), "from browser");
        assert_eq!(resolve_read(SysRead::Empty, "old"), "");
        assert_eq!(resolve_read(SysRead::Failed, "old"), "old");
    }

    #[test]
    fn html_copy_falls_back_to_plain_text() {
        let c = Clipboard::with_backend(Backend::Internal);
        c.native_tried.store(true, std::sync::atomic::Ordering::Relaxed);
        c.set_html("plain", "<pre>plain</pre>", false);
        assert_eq!(c.get(false), "plain");
    }

    #[test]
    fn native_needs_a_display() {
        assert!(native_possible(true, false));
        assert!(native_possible(false, true));
        #[cfg(not(target_os = "macos"))]
        assert!(!native_possible(false, false));
    }
}

#[cfg(test)]
mod real_clipboard {
    use super::*;

    /// Reads the REAL system clipboard (set by another program, e.g. Klipper) : needs a graphical session, hence ignored by default.
    /// `qdbus6 org.kde.klipper /klipper org.kde.klipper.klipper.setClipboardContents "text"` then
    /// `cargo test -p termira real_system_clipboard -- --ignored --nocapture`
    #[test]
    #[ignore = "needs a graphical session and a clipboard filled by another program"]
    fn real_system_clipboard_is_read() {
        let c = Clipboard::default();
        println!("backend: {}", c.describe());
        let got = c.get(false);
        println!("clipboard: {got:?}");
        assert!(!got.is_empty(), "the system clipboard written by another program was not read");
    }

    /// Puts text + HTML on the REAL clipboard, then checks both flavours with `wl-paste` (Wayland) or `xclip` (X11).
    /// `cargo test -p termira real_html_clipboard -- --ignored --nocapture`
    #[test]
    #[ignore = "needs a graphical session and wl-paste or xclip"]
    fn real_html_clipboard_offers_both_types() {
        let c = Clipboard::default();
        c.set_html("hi <b>", "<pre><span style=\"color:#ff0000;\">hi &lt;b&gt;</span></pre>", false);
        let tool = |args: &[&str]| {
            let (bin, rest) = args.split_first().unwrap();
            let o = Command::new(bin).args(rest).output().expect("tool");
            String::from_utf8_lossy(&o.stdout).into_owned()
        };
        let (types, html, plain) = if !in_path("wl-paste") && !in_path("xclip") {
            // No helper tool: read both flavours back through a second, independent arboard connection.
            let mut other = arboard::Clipboard::new().expect("second connection");
            ("text/html (via arboard)".to_string(), other.get().html().unwrap_or_default(), other.get_text().unwrap_or_default())
        } else if std::env::var_os("WAYLAND_DISPLAY").is_some() {
            (tool(&["wl-paste", "--list-types"]), tool(&["wl-paste", "--type", "text/html"]), tool(&["wl-paste", "--no-newline", "--type", "text/plain"]))
        } else {
            (
                tool(&["xclip", "-selection", "clipboard", "-o", "-t", "TARGETS"]),
                tool(&["xclip", "-selection", "clipboard", "-o", "-t", "text/html"]),
                tool(&["xclip", "-selection", "clipboard", "-o", "-t", "UTF8_STRING"]),
            )
        };
        println!("types: {types}\nhtml: {html}\nplain: {plain}");
        assert!(types.contains("text/html"));
        assert!(html.contains("color:#ff0000"));
        assert_eq!(plain, "hi <b>");
    }
}
