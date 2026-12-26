//! A running terminal: PTY + emulator + reader thread.

use std::ffi::OsString;
use std::io::{self, Read, Write};
#[cfg(unix)]
use std::os::fd::{AsRawFd, RawFd};
#[cfg(unix)]
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use crate::event::{Event, EventListener, WindowSize};
use crate::grid::Dimensions;
use crate::index::{Column, Line, Point};
/// Descriptor polled before each read.
#[cfg(unix)]
pub type PollFd = RawFd;
use crate::keeper::{self, InputWriter, KeeperConfig, OutputReader, Status};
use crate::pty::{self, Pty, SpawnConfig};
use crate::term::{ClipboardType, Config, Osc52, Term, TermMode};
use crate::vte::ansi::{Processor, Rgb, StdSyncHandler};

/// What the UI is told about. Delivered on the reader thread; keep the handler cheap
/// (typically: wake the event loop).
#[derive(Clone)]
pub enum PaneEvent {
    /// New content is available (coalesced: at most one pending).
    Wakeup,
    Title(Option<String>),
    Bell,
    Clipboard { selection: bool, text: String },
    /// A program asked to read the clipboard (OSC 52); answer with [`Session::write_str`] of `format(text)`.
    ClipboardLoad { selection: bool, format: Arc<dyn Fn(&str) -> String + Send + Sync> },
    Cwd(String),
    /// OSC 9, 99, or 777 notification: raw body (code included), for the caller to parse.
    Notify(Vec<u8>),
    /// Text to announce immediately to the screen reader (OSC 200/201/202).
    Announce(String),
    /// File-transfer command (OSC 5113): body after `5113;`, to pass to `termira_xfer`.
    FileTransfer(String),
    /// The child exited. `None` = unknown status.
    Exited(Option<i32>),
}

pub type Sink = Arc<dyn Fn(PaneEvent) + Send + Sync>;

/// Colours reported to programs that query them (OSC 4/10/11).
#[derive(Debug, Clone)]
pub struct ThemeColors {
    pub fg: [u8; 3],
    pub bg: [u8; 3],
    pub cursor: [u8; 3],
    pub palette: [[u8; 3]; 16],
}

impl Default for ThemeColors {
    fn default() -> Self {
        ThemeColors { fg: [0xd0; 3], bg: [0x1b, 0x1d, 0x23], cursor: [0xe0; 3], palette: [[0; 3]; 16] }
    }
}

impl ThemeColors {
    fn lookup(&self, i: usize) -> [u8; 3] {
        match i {
            0..=15 => self.palette[i],
            16..=231 => {
                let n = (i - 16) as u8;
                let lv = |v: u8| if v == 0 { 0 } else { 55 + v * 40 };
                [lv(n / 36), lv(n / 6 % 6), lv(n % 6)]
            }
            232..=255 => {
                let g = 8 + (i as u8 - 232) * 10;
                [g, g, g]
            }
            256 => self.fg,
            257 => self.bg,
            _ => self.cursor,
        }
    }
}

pub type SharedWriter = Arc<Mutex<Box<dyn Write + Send>>>;

#[derive(Clone)]
pub struct Listener {
    sink: Sink,
    writer: SharedWriter,
    size: Arc<Mutex<WindowSize>>,
    colors: Arc<Mutex<ThemeColors>>,
    dirty: Arc<AtomicBool>,
    /// True while a keeper replays its history after an attach: the output is drawn, but nothing in it acts (no answer to the
    /// terminal queries it contains, no clipboard, notification, bell or file transfer). Those happened when it was live.
    replaying: Arc<AtomicBool>,
}

impl EventListener for Listener {
    fn send_event(&self, event: Event) {
        if self.replaying.load(Ordering::Acquire) && !matches!(event, Event::Wakeup | Event::MouseCursorDirty | Event::CursorBlinkingChange | Event::Title(_) | Event::ResetTitle | Event::Cwd(_)) {
            return;
        }
        match event {
            Event::Wakeup | Event::MouseCursorDirty | Event::CursorBlinkingChange => self.wake(),
            Event::Title(t) => (self.sink)(PaneEvent::Title(Some(t))),
            Event::ResetTitle => (self.sink)(PaneEvent::Title(None)),
            Event::Bell => (self.sink)(PaneEvent::Bell),
            Event::Cwd(p) => (self.sink)(PaneEvent::Cwd(p)),
            Event::Announce(t) => (self.sink)(PaneEvent::Announce(t)),
            Event::Notify(b) => (self.sink)(PaneEvent::Notify(b)),
            Event::FileTransfer(b) => (self.sink)(PaneEvent::FileTransfer(b)),
            Event::ClipboardStore(ty, text) => {
                (self.sink)(PaneEvent::Clipboard { selection: matches!(ty, ClipboardType::Selection), text })
            }
            Event::ClipboardLoad(ty, format) => {
                (self.sink)(PaneEvent::ClipboardLoad { selection: matches!(ty, ClipboardType::Selection), format })
            }
            Event::PtyWrite(s) => {
                let _ = self.writer.lock().unwrap().write_all(s.as_bytes());
            }
            Event::ColorRequest(i, f) => {
                let c = self.colors.lock().unwrap().lookup(i);
                let reply = f(Rgb { r: c[0], g: c[1], b: c[2] });
                let _ = self.writer.lock().unwrap().write_all(reply.as_bytes());
            }
            Event::TextAreaSizeRequest(f) => {
                let ws = *self.size.lock().unwrap();
                let _ = self.writer.lock().unwrap().write_all(f(ws).as_bytes());
            }
            Event::Exit | Event::ChildExit(_) => {}
        }
    }
}

impl Listener {
    fn wake(&self) {
        if !self.dirty.swap(true, Ordering::AcqRel) {
            (self.sink)(PaneEvent::Wakeup);
        }
    }
}

struct Size {
    cols: usize,
    lines: usize,
}

impl Dimensions for Size {
    fn total_lines(&self) -> usize {
        self.lines
    }
    fn screen_lines(&self) -> usize {
        self.lines
    }
    fn columns(&self) -> usize {
        self.cols
    }
}

#[derive(Debug, Clone)]
pub struct SessionOptions {
    pub id: u64,
    pub argv: Vec<OsString>,
    pub cwd: Option<PathBuf>,
    pub env: Vec<(OsString, OsString)>,
    pub cols: u16,
    pub rows: u16,
    pub cell_width: u16,
    pub cell_height: u16,
    pub scrollback: usize,
    pub osc52_write: bool,
    pub osc52_read: bool,
    pub colors: ThemeColors,
}

/// Resize callback for an external stream: `(columns, lines, cell_width, cell_height)`.
pub type ResizeFn = Box<dyn Fn(u16, u16, u16, u16) + Send + Sync>;
/// Close callback for an external stream (must unblock the read).
pub type CloseFn = Box<dyn Fn() + Send + Sync>;

/// External byte stream displayed like a shell (minimal addition: see [`Session::from_stream`]).
pub struct ExternalStream {
    /// Source of the displayed bytes.
    pub reader: Box<dyn Read + Send>,
    /// Descriptor polled (`poll`) before each read; it must match `reader`.
    pub poll_fd: PollFd,
    /// Destination of keystrokes and terminal replies.
    pub writer: Box<dyn Write + Send>,
    pub resize: ResizeFn,
    /// Called by `hangup` and when the session is dropped; must make the read finish.
    pub close: CloseFn,
    /// Persistent stream (multiplexer daemon): name under which to find it again, and a callback that ends the remote process. `close` then only detaches.
    pub persist: Option<(String, CloseFn)>,
}

/// Where the bytes come from: a PTY we own, or a persistent keeper daemon.
enum Transport {
    Pty(Arc<Mutex<Pty>>),
    Keeper { name: String, ctl: Mutex<UnixStream>, status: Arc<Mutex<Status>> },
    /// External stream (serial port, and so on): see [`Session::from_stream`].
    Custom { resize: ResizeFn, close: CloseFn, persist: Option<(String, CloseFn)> },
}

pub struct Session {
    pub id: u64,
    term: Arc<Mutex<Term<Listener>>>,
    transport: Transport,
    writer: SharedWriter,
    size: Arc<Mutex<WindowSize>>,
    colors: Arc<Mutex<ThemeColors>>,
    dirty: Arc<AtomicBool>,
    exited: Arc<AtomicBool>,
    exit_code: Arc<AtomicI64>,
    pid: u32,
}

const NO_CODE: i64 = i64::MIN;

impl Session {
    pub fn spawn(opts: SessionOptions, sink: Sink) -> io::Result<Session> {
        let cfg = SpawnConfig {
            argv: opts.argv.clone(),
            cwd: opts.cwd.clone(),
            env: opts.env.clone(),
            cols: opts.cols,
            rows: opts.rows,
            cell_width: opts.cell_width,
            cell_height: opts.cell_height,
        };
        let pty = Pty::spawn(&cfg)?;
        let pid = pty.pid();
        let reader = pty.try_clone_file()?;
        #[cfg(unix)]
        let fd = reader.as_raw_fd();
        let writer: SharedWriter = Arc::new(Mutex::new(Box::new(pty.try_clone_writer()?)));
        let pty = Arc::new(Mutex::new(pty));
        let exit_pty = pty.clone();
        let wait: Box<dyn FnOnce() -> Option<i32> + Send> = Box::new(move || {
            let status = exit_pty.lock().unwrap().take_child().and_then(|mut c| c.wait().ok());
            status.and_then(|s| {
                #[cfg(unix)]
                {
                    use std::os::unix::process::ExitStatusExt;
                    s.code().or_else(|| s.signal().map(|n| 128 + n))
                }
            })
        });
        Self::assemble(opts, sink, Transport::Pty(pty), pid, Box::new(reader), fd, writer, wait)
    }

    /// Attach to the keeper `name`, starting it first when it does not exist yet (with the
    /// command and environment of `opts`). `exe` is the termira binary used to start it.
    pub fn spawn_persistent(opts: SessionOptions, name: &str, exe: &std::path::Path, sink: Sink) -> io::Result<Session> {
        if keeper::probe(name).is_none() {
            keeper::spawn_detached(
                exe,
                &KeeperConfig {
                    name: name.to_string(),
                    argv: opts.argv.clone(),
                    cwd: opts.cwd.clone(),
                    env: opts.env.clone(),
                    cols: opts.cols,
                    rows: opts.rows,
                    cell_width: opts.cell_width,
                    cell_height: opts.cell_height,
                },
            )?;
        }
        Self::attach(opts, name, sink)
    }

    /// Attach to an existing keeper.
    pub fn attach(opts: SessionOptions, name: &str, sink: Sink) -> io::Result<Session> {
        let stream = keeper::connect(name, opts.cols, opts.rows, opts.cell_width, opts.cell_height)?;
        let status = Arc::new(Mutex::new(Status::default()));
        let exit = Arc::new(Mutex::new(None::<i32>));
        #[cfg(unix)]
        let fd = stream.as_raw_fd();
        let replaying = Arc::new(AtomicBool::new(true));
        let reader = OutputReader::new(stream.try_clone()?, status.clone(), exit.clone(), replaying.clone());
        let writer: SharedWriter = Arc::new(Mutex::new(Box::new(InputWriter(stream.try_clone()?))));
        let transport = Transport::Keeper { name: name.to_string(), ctl: Mutex::new(stream), status };
        let wait: Box<dyn FnOnce() -> Option<i32> + Send> = Box::new(move || *exit.lock().unwrap());
        Self::assemble_with(opts, sink, transport, 0, Box::new(reader), fd, writer, wait, replaying)
    }

    /// Builds a session from an external stream (serial port, tunnel, and so on) instead of a PTY:
    /// the stream is displayed like a shell's output, and keystrokes are written to it. `pid` is 0;
    /// the end of the read (EOF or error) marks the session as finished (unknown code).
    pub fn from_stream(opts: SessionOptions, sink: Sink, io: ExternalStream) -> io::Result<Session> {
        let writer: SharedWriter = Arc::new(Mutex::new(io.writer));
        let transport = Transport::Custom { resize: io.resize, close: io.close, persist: io.persist };
        let wait: Box<dyn FnOnce() -> Option<i32> + Send> = Box::new(|| None);
        Self::assemble(opts, sink, transport, 0, io.reader, io.poll_fd, writer, wait)
    }

    #[allow(clippy::too_many_arguments)]
    fn assemble(
        opts: SessionOptions,
        sink: Sink,
        transport: Transport,
        pid: u32,
        reader: Box<dyn Read + Send>,
        fd: PollFd,
        writer: SharedWriter,
        wait: Box<dyn FnOnce() -> Option<i32> + Send>,
    ) -> io::Result<Session> {
        Self::assemble_with(opts, sink, transport, pid, reader, fd, writer, wait, Arc::new(AtomicBool::new(false)))
    }

    /// `assemble` with a replay flag (keeper attach): set while the history is being replayed.
    #[allow(clippy::too_many_arguments)]
    fn assemble_with(
        opts: SessionOptions,
        sink: Sink,
        transport: Transport,
        pid: u32,
        reader: Box<dyn Read + Send>,
        fd: PollFd,
        writer: SharedWriter,
        wait: Box<dyn FnOnce() -> Option<i32> + Send>,
        replaying: Arc<AtomicBool>,
    ) -> io::Result<Session> {
        let size = Arc::new(Mutex::new(WindowSize {
            num_lines: opts.rows,
            num_cols: opts.cols,
            cell_width: opts.cell_width,
            cell_height: opts.cell_height,
        }));
        let colors = Arc::new(Mutex::new(opts.colors.clone()));
        let dirty = Arc::new(AtomicBool::new(false));
        let listener = Listener { sink: sink.clone(), writer: writer.clone(), size: size.clone(), colors: colors.clone(), dirty: dirty.clone(), replaying: replaying.clone() };
        let config = Config {
            scrolling_history: opts.scrollback,
            osc52: match (opts.osc52_write, opts.osc52_read) {
                (true, true) => Osc52::CopyPaste,
                (true, false) => Osc52::OnlyCopy,
                (false, true) => Osc52::OnlyPaste,
                _ => Osc52::Disabled,
            },
            kitty_keyboard: true,
            ..Config::default()
        };
        let term = Arc::new(Mutex::new(Term::new(config, &Size { cols: opts.cols as usize, lines: opts.rows as usize }, listener)));
        let exited = Arc::new(AtomicBool::new(false));
        let exit_code = Arc::new(AtomicI64::new(NO_CODE));
        {
            let (term, exited, exit_code, dirty) = (term.clone(), exited.clone(), exit_code.clone(), dirty.clone());
            std::thread::Builder::new().name(format!("pty-reader-{}", opts.id)).spawn(move || {
                read_loop(reader, fd, &term, &dirty, &sink, &replaying);
                let code = wait();
                if let Some(c) = code {
                    exit_code.store(c as i64, Ordering::Release);
                }
                exited.store(true, Ordering::Release);
                sink(PaneEvent::Exited(code));
            })?;
        }
        Ok(Session { id: opts.id, term, transport, writer, size, colors, dirty, exited, exit_code, pid })
    }

    /// Name of the keeper this session is attached to, if it is persistent.
    pub fn keeper_name(&self) -> Option<&str> {
        match &self.transport {
            Transport::Keeper { name, .. } => Some(name),
            Transport::Pty(_) => None,
            Transport::Custom { persist, .. } => persist.as_ref().map(|(n, _)| n.as_str()),
        }
    }

    pub fn pid(&self) -> u32 {
        match &self.transport {
            Transport::Pty(_) => self.pid,
            Transport::Custom { .. } => 0,
            Transport::Keeper { status, .. } => status.lock().unwrap().child_pid,
        }
    }

    /// Lock the emulator for reading or rendering.
    pub fn term(&self) -> MutexGuard<'_, Term<Listener>> {
        self.term.lock().unwrap()
    }

    /// Returns true (once) if new output arrived since the last call. Call before rendering.
    pub fn take_dirty(&self) -> bool {
        self.dirty.swap(false, Ordering::AcqRel)
    }

    pub fn mode(&self) -> TermMode {
        *self.term().mode()
    }

    pub fn write(&self, bytes: &[u8]) {
        let _ = self.writer.lock().unwrap().write_all(bytes);
    }

    pub fn write_str(&self, s: &str) {
        self.write(s.as_bytes());
    }

    pub fn resize(&self, cols: u16, rows: u16, cell_width: u16, cell_height: u16) {
        let (cols, rows) = (cols.max(2), rows.max(1));
        {
            let mut s = self.size.lock().unwrap();
            *s = WindowSize { num_lines: rows, num_cols: cols, cell_width, cell_height };
        }
        // Grid first, kernel winsize (hence SIGWINCH) second: the shell redraws its prompt as soon as it is
        // signalled, and that redraw must land on a grid that already has the new size.
        self.term().resize(Size { cols: cols as usize, lines: rows as usize });
        match &self.transport {
            Transport::Pty(p) => {
                let _ = p.lock().unwrap().resize(cols, rows, cell_width, cell_height);
            }
            Transport::Custom { resize, .. } => resize(cols, rows, cell_width, cell_height),
            Transport::Keeper { ctl, .. } => {
                let _ = keeper::write_frame(&mut *ctl.lock().unwrap(), keeper::RESIZE, &keeper::size_payload(cols, rows, cell_width, cell_height));
            }
        }
        self.dirty.store(true, Ordering::Release);
    }

    /// Feed plain text into the emulator as if a program had printed it (used to show the
    /// saved scrollback when a session is restored).
    pub fn inject_text(&self, text: &str) {
        let mut proc: Processor<StdSyncHandler> = Processor::new();
        let mut t = self.term();
        let body = text.replace("\r\n", "\n").replace('\n', "\r\n");
        proc.advance(&mut *t, b"\x1b[2m");
        proc.advance(&mut *t, body.as_bytes());
        proc.advance(&mut *t, b"\x1b[0m");
        drop(t);
        self.dirty.store(true, Ordering::Release);
    }

    pub fn set_colors(&self, c: ThemeColors) {
        *self.colors.lock().unwrap() = c;
    }

    pub fn is_exited(&self) -> bool {
        self.exited.load(Ordering::Acquire)
    }

    pub fn exit_code(&self) -> Option<i32> {
        match self.exit_code.load(Ordering::Acquire) {
            NO_CODE => None,
            c => Some(c as i32),
        }
    }

    /// Working directory: the shell-reported one (OSC 7) or the one of the shell process.
    pub fn cwd(&self) -> Option<PathBuf> {
        if let Some(c) = self.term().cwd.clone() {
            return Some(PathBuf::from(c));
        }
        pty::process_cwd(self.pid())
    }

    /// Name of the foreground program (the shell when idle).
    pub fn foreground(&self) -> Option<String> {
        match &self.transport {
            Transport::Pty(p) => {
                let g = p.lock().unwrap().foreground_pgid()?;
                pty::process_name(g)
            }
            Transport::Custom { .. } => None,
            Transport::Keeper { status, .. } => Some(status.lock().unwrap().foreground.clone()).filter(|f| !f.is_empty()),
        }
    }

    /// Full command line of the foreground program (local terminals only; a keeper does not report it).
    pub fn foreground_cmdline(&self) -> Option<String> {
        match &self.transport {
            Transport::Pty(p) => {
                let g = p.lock().unwrap().foreground_pgid()?;
                pty::process_cmdline(g)
            }
            _ => None,
        }
    }

    /// True when a program other than the shell runs in the foreground.
    pub fn is_busy(&self) -> bool {
        if self.is_exited() {
            return false;
        }
        match &self.transport {
            Transport::Pty(p) => p.lock().unwrap().is_busy(),
            Transport::Custom { .. } => false,
            Transport::Keeper { status, .. } => status.lock().unwrap().busy,
        }
    }

    /// Terminate what runs inside (SIGHUP, or KILL for a keeper). Dropping a persistent session
    /// only detaches.
    pub fn hangup(&self) {
        match &self.transport {
            Transport::Pty(p) => p.lock().unwrap().hangup(),
            Transport::Custom { close, persist, .. } => {
                // Intentional close of a persistent stream: end the remote process before detaching.
                if let Some((_, kill)) = persist {
                    kill();
                }
                close()
            }
            Transport::Keeper { ctl, .. } => {
                let _ = keeper::write_frame(&mut *ctl.lock().unwrap(), keeper::KILL, &[]);
            }
        }
    }

    // ---- text access ------------------------------------------------------------------

    /// Text of the visible screen.
    pub fn screen_text(&self) -> String {
        let t = self.term();
        let top = Line(-(t.grid().display_offset() as i32));
        let bottom = Line(top.0 + t.screen_lines() as i32 - 1);
        trim_lines(&t.bounds_to_string(Point::new(top, Column(0)), Point::new(bottom, t.last_column())))
    }

    /// Whole scrollback plus screen, optionally only the last `lines` lines.
    pub fn all_text(&self, lines: Option<usize>) -> String {
        let t = self.term();
        let s = trim_lines(&t.bounds_to_string(Point::new(t.topmost_line(), Column(0)), Point::new(t.bottommost_line(), t.last_column())));
        match lines {
            Some(n) => {
                let all: Vec<&str> = s.lines().collect();
                all[all.len().saturating_sub(n)..].join("\n")
            }
            None => s,
        }
    }

    /// Text to keep when the session is saved: the shell's history, read on its primary screen (never the alternate
    /// screen of a full-screen program), up to the prompt of the last command (OSC 133 marks):
    /// - shell waiting (last mark `A`/`B`): without that waiting prompt, so the new shell's prompt is the only one shown
    ///   below the restored history (otherwise one more prompt at every reopening);
    /// - program still running (last mark `C`: claude, vim, a player…): without its command line and its output, which
    ///   would come back as a frozen copy of its screen above the new prompt.
    ///
    /// - program that drew over the screen above its prompt (top, watch): cut where it started drawing, so only the
    ///   history it could not reach (scrolled out of the screen) is kept.
    ///
    /// Without shell integration marks the whole primary screen is kept.
    pub fn text_for_save(&self, lines: Option<usize>) -> String {
        let t = self.term();
        let g = t.primary_grid();
        let base = g.scrolled_total as i64;
        let top = Line(-(g.history_size() as i32));
        let bottom = Line(g.screen_lines() as i32 - 1);
        let marks = &t.marks;
        let cut = match marks.last().map(|m| m.kind) {
            Some(b'A' | b'B') => marks.iter().rposition(|m| m.kind == b'A').map(|i| marks[i].row),
            Some(b'C') => {
                let c = marks.len() - 1;
                let prompt = marks[marks[..c].iter().rposition(|m| m.kind == b'A').unwrap_or(c)].row;
                // A program that drew over the screen (top, watch) overwrote the history shown above its prompt.
                Some(t.running_output_top().map_or(prompt, |d| d.min(prompt)))
            },
            _ => None,
        }
        .map(|row| Line((row - base) as i32));
        let end = cut.map_or(bottom, |l| l - 1);
        let s = if end < top {
            String::new()
        } else {
            trim_lines(&t.primary_bounds_to_string(Point::new(top, Column(0)), Point::new(end.min(bottom), t.last_column())))
        };
        match lines {
            Some(n) => {
                let all: Vec<&str> = s.lines().collect();
                all[all.len().saturating_sub(n)..].join("\n")
            }
            None => s,
        }
    }

    /// Grid lines of the shell prompts (OSC 133 `A`), oldest first.
    pub fn prompt_lines(&self) -> Vec<Line> {
        let t = self.term();
        let base = t.grid().scrolled_total as i64;
        t.marks.iter().filter(|m| m.kind == b'A').map(|m| Line((m.row - base) as i32)).collect()
    }

    /// Output of the last finished command (OSC 133 `C` .. `D`).
    pub fn last_output(&self) -> Option<String> {
        let t = self.term();
        let base = t.grid().scrolled_total as i64;
        let d = t.marks.iter().rposition(|m| m.kind == b'D')?;
        let c = t.marks[..d].iter().rposition(|m| m.kind == b'C')?;
        let start = (t.marks[c].row - base) as i32;
        let end = (t.marks[d].row - base) as i32 - 1;
        if end < start {
            return Some(String::new());
        }
        Some(trim_lines(&t.bounds_to_string(Point::new(Line(start), Column(0)), Point::new(Line(end), t.last_column()))))
    }

    /// Exit status of the last finished command, if the shell reports it.
    pub fn last_exit_status(&self) -> Option<i32> {
        self.term().marks.iter().rev().find(|m| m.kind == b'D').and_then(|m| m.exit)
    }

    /// Scroll so that grid line `line` is at the top of the view.
    pub fn scroll_to_line(&self, line: Line) {
        use crate::grid::Scroll;
        let mut t = self.term();
        let want = (-line.0).max(0);
        let cur = t.grid().display_offset() as i32;
        t.scroll_display(Scroll::Delta(want - cur));
        self.dirty.store(true, Ordering::Release);
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        match &self.transport {
            Transport::Pty(_) => {
                if !self.is_exited() {
                    self.hangup();
                }
            }
            Transport::Custom { close, .. } => close(),
            // Detach: closing the socket ends the reader thread; the keeper keeps the shell.
            Transport::Keeper { ctl, .. } => {
                let _ = ctl.lock().unwrap().shutdown(std::net::Shutdown::Both);
            }
        }
    }
}

fn trim_lines(s: &str) -> String {
    let mut v: Vec<&str> = s.split('\n').map(|l| l.trim_end()).collect();
    while v.last().is_some_and(|l| l.is_empty()) {
        v.pop();
    }
    v.join("\n")
}

#[cfg(unix)]
fn poll_readable(fd: i32, timeout_ms: i32) -> io::Result<bool> {
    let mut p = libc::pollfd { fd, events: libc::POLLIN, revents: 0 };
    // SAFETY: p is a valid pollfd for the duration of the call.
    let r = unsafe { libc::poll(&mut p, 1, timeout_ms) };
    if r < 0 {
        let e = io::Error::last_os_error();
        if e.kind() == io::ErrorKind::Interrupted {
            return Ok(false);
        }
        return Err(e);
    }
    Ok(r > 0)
}

fn read_loop(mut reader: Box<dyn Read + Send>, fd: PollFd, term: &Arc<Mutex<Term<Listener>>>, dirty: &AtomicBool, sink: &Sink, replaying: &AtomicBool) {
    let mut proc: Processor<StdSyncHandler> = Processor::new();
    let mut buf = vec![0u8; 1 << 16];
    let legacy = keeper::LEGACY_REPLAY_SILENCE.as_millis() as i32;
    loop {
        let mut timeout = match proc.sync_timeout().sync_timeout() {
            Some(t) => t.saturating_duration_since(Instant::now()).as_millis().min(i32::MAX as u128) as i32,
            None => -1,
        };
        let in_replay = replaying.load(Ordering::Acquire);
        if in_replay {
            timeout = if timeout < 0 { legacy } else { timeout.min(legacy) };
        }
        match poll_readable(fd, timeout) {
            Err(_) => break,
            Ok(false) => {
                // A keeper started by an earlier version does not mark the end of its replay: a silence does (it is written at once).
                if in_replay {
                    replaying.store(false, Ordering::Release);
                }
                // Synchronized update expired: flush what we have.
                if proc.sync_timeout().sync_timeout().is_some_and(|t| t <= Instant::now()) {
                    let mut t = term.lock().unwrap();
                    proc.stop_sync(&mut *t);
                    drop(t);
                    wake(dirty, sink);
                }
                continue;
            }
            Ok(true) => {}
        }
        match reader.read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                {
                    let mut t = term.lock().unwrap();
                    proc.advance(&mut *t, &buf[..n]);
                }
                wake(dirty, sink);
            }
        }
    }
    let _ = Duration::ZERO;
}

fn wake(dirty: &AtomicBool, sink: &Sink) {
    if !dirty.swap(true, Ordering::AcqRel) {
        sink(PaneEvent::Wakeup);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    fn spawn(cmd: &str) -> (Session, mpsc::Receiver<PaneEvent>) {
        let (tx, rx) = mpsc::channel();
        let tx = Mutex::new(tx);
        let sink: Sink = Arc::new(move |e| {
            let _ = tx.lock().unwrap().send(e);
        });
        let s = Session::spawn(
            SessionOptions {
                id: 1,
                argv: vec!["sh".into(), "-c".into(), cmd.into()],
                cwd: None,
                env: vec![("TERM".into(), "xterm-256color".into())],
                cols: 60,
                rows: 10,
                cell_width: 8,
                cell_height: 16,
                scrollback: 1000,
                osc52_write: true,
                osc52_read: false,
                colors: ThemeColors::default(),
            },
            sink,
        )
        .unwrap();
        (s, rx)
    }

    fn wait_exit(rx: &mpsc::Receiver<PaneEvent>) -> Option<i32> {
        loop {
            if let PaneEvent::Exited(c) = rx.recv_timeout(Duration::from_secs(10)).expect("timeout") { return c }
        }
    }

    #[test]
    fn output_title_and_exit_code() {
        let (s, rx) = spawn("printf '\\033]0;mytitle\\007hello world\\n'; exit 7");
        assert_eq!(wait_exit(&rx), Some(7));
        assert!(s.screen_text().contains("hello world"), "{:?}", s.screen_text());
        assert_eq!(s.exit_code(), Some(7));
    }

    #[test]
    fn echoes_input_and_reports_device_attributes() {
        let (s, rx) = spawn("cat");
        s.write_str("typed text\r");
        let start = Instant::now();
        while !s.all_text(None).contains("typed text") && start.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(s.all_text(None).contains("typed text"));
        s.hangup();
        let _ = wait_exit(&rx);
    }

    #[test]
    fn shell_integration_marks_and_last_output() {
        let script = "printf '\\033]133;A\\007$ ls\\n\\033]133;C\\007out1\\nout2\\n\\033]133;D;0\\007\\033]133;A\\007$ '";
        let (s, rx) = spawn(script);
        wait_exit(&rx);
        assert_eq!(s.prompt_lines().len(), 2);
        assert_eq!(s.last_output().as_deref(), Some("out1\nout2"));
        assert_eq!(s.last_exit_status(), Some(0));
    }

    #[test]
    fn saved_text_stops_before_the_waiting_prompt() {
        // History, then the prompt the shell waits at: only the history is saved.
        let (s, rx) = spawn("printf 'before\\n\\033]133;A\\007$ ls\\n\\033]133;C\\007out1\\n\\033]133;D;0\\007\\033]133;A\\007$ \\033]133;B\\007'");
        wait_exit(&rx);
        assert_eq!(s.text_for_save(None), "before\n$ ls\nout1");
        assert_eq!(s.text_for_save(Some(1)), "out1");
        // Only a prompt: nothing to save, so the restored pane shows the new prompt alone.
        let (s, rx) = spawn("printf '\\033]133;A\\007$ '");
        wait_exit(&rx);
        assert_eq!(s.text_for_save(None), "");
        // A program still running (claude, a player…): neither its command line nor its screen is saved.
        let (s, rx) = spawn("printf 'before\\n\\033]133;A\\007$ top\\n\\033]133;C\\007running'");
        wait_exit(&rx);
        assert_eq!(s.text_for_save(None), "before");
        // A full-screen program on the alternate screen: the shell's primary screen is read, not the program's.
        let (s, rx) = spawn("printf 'before\\n\\033]133;A\\007$ vim\\n\\033]133;C\\007\\033[?1049hFULLSCREEN'");
        wait_exit(&rx);
        assert!(s.term().mode().contains(crate::term::TermMode::ALT_SCREEN));
        assert_eq!(s.text_for_save(None), "before");
        // A program that homes the cursor and draws over the screen (top): the history it overwrote on the screen is not
        // saved, nor its drawing; the history scrolled out of the 10-line screen before it ran is.
        let (s, rx) = spawn("for i in 0 1 2 3 4 5 6 7 8 9 10 11; do echo h$i; done; printf '\\033]133;A\\007$ top\\n\\033]133;C\\007\\033[HTOP1\\nTOP2'");
        wait_exit(&rx);
        assert_eq!(s.text_for_save(None), "h0\nh1\nh2\nh3");
        // Same, clearing the screen first (moved into the scrollback, so nothing above is lost).
        let (s, rx) = spawn("printf 'before\\n\\033]133;A\\007$ top\\n\\033]133;C\\007\\033[H\\033[2JTOP1'");
        wait_exit(&rx);
        assert_eq!(s.text_for_save(None), "before");
        // Running command without a prompt mark: cut where its output starts.
        let (s, rx) = spawn("printf 'plain\\n\\033]133;C\\007running'");
        wait_exit(&rx);
        assert_eq!(s.text_for_save(None), "plain");
        // No shell integration: unchanged.
        let (s, rx) = spawn("printf 'plain\\n$ '");
        wait_exit(&rx);
        assert_eq!(s.text_for_save(None), s.all_text(None));
    }

    #[test]
    fn cwd_from_osc7_and_resize() {
        let (s, rx) = spawn("printf '\\033]7;file://h/tmp/a%%20b\\007'; sleep 0.2");
        wait_exit(&rx);
        assert_eq!(s.cwd().unwrap().to_str().unwrap(), "/tmp/a b");
        s.resize(100, 30, 8, 16);
        assert_eq!(s.term().columns(), 100);
    }

    #[test]
    fn persistent_session_survives_drop_and_reattaches() {
        let dir = std::env::temp_dir().join(format!("termira-keeper-{}", std::process::id()));
        // SAFETY: the keeper tests use the same value; nothing else reads it concurrently.
        unsafe { std::env::set_var("XDG_RUNTIME_DIR", &dir) };
        let name = format!("s{}p", std::process::id());
        let cfg = KeeperConfig {
            name: name.clone(),
            argv: vec!["sh".into(), "-c".into(), "echo persisted-line; cat".into()],
            cwd: None,
            env: vec![("TERM".into(), "xterm".into())],
            cols: 60,
            rows: 10,
            cell_width: 8,
            cell_height: 16,
        };
        let h = std::thread::spawn(move || keeper::run(cfg));
        let start = Instant::now();
        while keeper::probe(&name).is_none() && start.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(20));
        }
        let opts = |id| SessionOptions {
            id,
            argv: vec![],
            cwd: None,
            env: vec![],
            cols: 60,
            rows: 10,
            cell_width: 8,
            cell_height: 16,
            scrollback: 1000,
            osc52_write: true,
            osc52_read: false,
            colors: ThemeColors::default(),
        };
        let (tx, rx) = mpsc::channel();
        let tx = Mutex::new(tx);
        let sink: Sink = Arc::new(move |e| {
            let _ = tx.lock().unwrap().send(e);
        });
        let s1 = Session::attach(opts(1), &name, sink.clone()).unwrap();
        assert_eq!(s1.keeper_name(), Some(name.as_str()));
        let t = Instant::now();
        while !s1.all_text(None).contains("persisted-line") && t.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(s1.all_text(None).contains("persisted-line"));
        drop(s1); // detach: the shell must keep running
        std::thread::sleep(Duration::from_millis(200));
        assert!(keeper::probe(&name).is_some());
        let s2 = Session::attach(opts(2), &name, sink).unwrap();
        let t = Instant::now();
        while !s2.all_text(None).contains("persisted-line") && t.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(s2.all_text(None).contains("persisted-line"), "history must be replayed");
        s2.write_str("typed-after-reattach\r");
        let t = Instant::now();
        while !s2.all_text(None).contains("typed-after-reattach") && t.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(s2.all_text(None).contains("typed-after-reattach"));
        s2.hangup();
        let _ = wait_exit(&rx);
        let _ = h.join();
    }

    /// Reattaching replays the history, queries included: they must not be answered again (the answers would be typed into
    /// the shell, which is what users saw at the prompt after reopening a window).
    #[test]
    fn replayed_queries_are_not_answered_again() {
        let dir = std::env::temp_dir().join(format!("termira-keeper-{}", std::process::id()));
        // SAFETY: the keeper tests use the same value; nothing else reads it concurrently.
        unsafe { std::env::set_var("XDG_RUNTIME_DIR", &dir) };
        let name = format!("s{}q", std::process::id());
        // DA1 (answered through PtyWrite) and the text area size in pixels (TextAreaSizeRequest); `cat -v` shows what it gets.
        let script = "stty -echo -icanon; printf 'query-sent\\033[c\\033[14t\\n'; exec cat -v";
        let cfg = KeeperConfig {
            name: name.clone(),
            argv: vec!["sh".into(), "-c".into(), script.into()],
            cwd: None,
            env: vec![("TERM".into(), "xterm".into())],
            cols: 60,
            rows: 10,
            cell_width: 8,
            cell_height: 16,
        };
        let h = std::thread::spawn(move || keeper::run(cfg));
        let start = Instant::now();
        while keeper::probe(&name).is_none() && start.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(20));
        }
        let opts = |id| SessionOptions {
            id,
            argv: vec![],
            cwd: None,
            env: vec![],
            cols: 60,
            rows: 10,
            cell_width: 8,
            cell_height: 16,
            scrollback: 1000,
            osc52_write: true,
            osc52_read: false,
            colors: ThemeColors::default(),
        };
        let (tx, rx) = mpsc::channel();
        let tx = Mutex::new(tx);
        let sink: Sink = Arc::new(move |e| {
            let _ = tx.lock().unwrap().send(e);
        });
        let answers = |s: &Session| s.all_text(None).matches("^[[?").count();
        let wait_for = |s: &Session, n: usize| {
            let t = Instant::now();
            while answers(s) < n && t.elapsed() < Duration::from_secs(5) {
                std::thread::sleep(Duration::from_millis(20));
            }
        };
        // Live: the queries are answered once, and `cat -v` prints the answer.
        let s1 = Session::attach(opts(1), &name, sink.clone()).unwrap();
        // A newline once the answers are in: busybox `cat -v` (Alpine) keeps its output until the end of a line.
        std::thread::sleep(Duration::from_millis(300));
        s1.write(b"\n");
        wait_for(&s1, 1);
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(answers(&s1), 1, "{}", s1.all_text(None));
        let live = s1.all_text(None);
        drop(s1);
        std::thread::sleep(Duration::from_millis(200));
        // Reattach twice: the history (queries and the printed answer) is replayed, nothing is answered again.
        for id in [2, 3] {
            let s = Session::attach(opts(id), &name, sink.clone()).unwrap();
            wait_for(&s, 1);
            std::thread::sleep(Duration::from_millis(800));
            assert_eq!(answers(&s), 1, "the replayed queries were answered again: {}", s.all_text(None));
            assert_eq!(s.all_text(None).trim_end(), live.trim_end());
            if id == 3 {
                s.hangup();
                let _ = wait_exit(&rx);
            }
        }
        let _ = h.join();
    }
}
