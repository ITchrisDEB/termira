//! Persistent terminals ("keepers"): a small daemon owns the PTY and the shell, so closing the
//! window (or losing an SSH connection) never kills what runs inside. Clients attach over a Unix
//! socket; on attach the last few MiB of output are replayed.
//!
//! This is termira's answer to WezTerm's multiplexing domains and to the session keeper of
//! the experimental `terminator-rust`: no tmux inside the terminal, and the same keeper works
//! over `ssh -t host termira keeper attach NAME`.
//!
//! Wire format: `[type: u8][length: u32 LE][payload]`, in both directions.

use std::collections::VecDeque;
use std::ffi::OsString;
use std::io::{self, Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::pty::{self, Pty, SpawnConfig};

// client -> keeper
pub const INPUT: u8 = 1;
pub const RESIZE: u8 = 2;
pub const KILL: u8 = 3;
pub const ATTACH: u8 = 4;
pub const INFO: u8 = 5;
// keeper -> client
pub const OUTPUT: u8 = 16;
pub const EXIT: u8 = 17;
pub const STATUS: u8 = 18;
/// Sent once during the replay that follows ATTACH, after the output some client already received live: until then the client
/// must not answer the terminal queries found in the stream (they were answered when they were live; answering them again
/// types the answers into the shell). What follows (output nobody has seen, then live output) is answered normally.
/// Keepers started by an earlier version do not send it: clients then end the replay after a short silence.
pub const REPLAY_DONE: u8 = 19;

pub const REPLAY_BYTES: usize = 4 << 20;
/// With a keeper that does not send [`REPLAY_DONE`]: no output for this long after attaching ends the replay.
pub const LEGACY_REPLAY_SILENCE: Duration = Duration::from_millis(300);
/// `keeper attach` in a terminal: input dropped for this long after the replay (the terminal's late answers).
const ANSWER_GRACE: Duration = Duration::from_millis(250);
const MAX_FRAME: usize = 8 << 20;

pub fn write_frame(w: &mut impl Write, ty: u8, payload: &[u8]) -> io::Result<()> {
    let mut buf = Vec::with_capacity(5 + payload.len());
    buf.push(ty);
    buf.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    buf.extend_from_slice(payload);
    w.write_all(&buf)
}

pub fn read_frame(r: &mut impl Read) -> io::Result<(u8, Vec<u8>)> {
    let mut h = [0u8; 5];
    r.read_exact(&mut h)?;
    let len = u32::from_le_bytes([h[1], h[2], h[3], h[4]]) as usize;
    if len > MAX_FRAME {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "frame too large"));
    }
    let mut p = vec![0u8; len];
    r.read_exact(&mut p)?;
    Ok((h[0], p))
}

pub fn size_payload(cols: u16, rows: u16, cw: u16, ch: u16) -> Vec<u8> {
    [cols, rows, cw, ch].iter().flat_map(|v| v.to_le_bytes()).collect()
}

fn parse_size(p: &[u8]) -> Option<(u16, u16, u16, u16)> {
    if p.len() < 8 {
        return None;
    }
    let g = |i: usize| u16::from_le_bytes([p[i], p[i + 1]]);
    Some((g(0), g(2), g(4), g(6)))
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Status {
    pub busy: bool,
    pub child_pid: u32,
    pub foreground: String,
}

impl Status {
    pub fn encode(&self) -> Vec<u8> {
        let mut v = vec![self.busy as u8];
        v.extend_from_slice(&self.child_pid.to_le_bytes());
        v.extend_from_slice(self.foreground.as_bytes());
        v
    }
    pub fn decode(p: &[u8]) -> Option<Status> {
        if p.len() < 5 {
            return None;
        }
        Some(Status { busy: p[0] != 0, child_pid: u32::from_le_bytes([p[1], p[2], p[3], p[4]]), foreground: String::from_utf8_lossy(&p[5..]).into_owned() })
    }
}

pub fn valid_name(n: &str) -> bool {
    !n.is_empty() && n.len() <= 64 && n.chars().all(|c| c.is_ascii_alphanumeric() || "._-".contains(c)) && !n.starts_with('.')
}

pub fn socket_dir() -> PathBuf {
    if let Some(d) = std::env::var_os("XDG_RUNTIME_DIR") {
        return Path::new(&d).join("termira").join("keepers");
    }
    // SAFETY: getuid has no preconditions.
    let uid = unsafe { libc::getuid() };
    std::env::temp_dir().join(format!("termira-{uid}")).join("keepers")
}

pub fn socket_path(name: &str) -> PathBuf {
    socket_dir().join(format!("{name}.sock"))
}

// ---------------------------------------------------------------------------------------------
// Server
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub struct KeeperConfig {
    pub name: String,
    pub argv: Vec<OsString>,
    pub cwd: Option<PathBuf>,
    pub env: Vec<(OsString, OsString)>,
    pub cols: u16,
    pub rows: u16,
    pub cell_width: u16,
    pub cell_height: u16,
}

struct Shared {
    ring: VecDeque<u8>,
    clients: Vec<UnixStream>,
    exit: Option<i32>,
    /// Bytes at the end of `ring` that no client received live (written while nobody was attached). On attach they come
    /// after REPLAY_DONE, so the queries among them (a shell starting before its first window) are answered.
    unseen: usize,
}

fn broadcast(sh: &mut Shared, ty: u8, payload: &[u8]) {
    sh.clients.retain_mut(|c| write_frame(c, ty, payload).is_ok());
}

/// Run a keeper until its child exits. Blocks the calling thread.
pub fn run(cfg: KeeperConfig) -> io::Result<Option<i32>> {
    if !valid_name(&cfg.name) {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "invalid session name"));
    }
    let dir = socket_dir();
    std::fs::create_dir_all(&dir)?;
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700));
    }
    let path = socket_path(&cfg.name);
    if path.exists() {
        if UnixStream::connect(&path).is_ok() {
            return Err(io::Error::new(io::ErrorKind::AddrInUse, format!("session `{}` already exists", cfg.name)));
        }
        let _ = std::fs::remove_file(&path);
    }
    let listener = UnixListener::bind(&path)?;
    let mut pty = Pty::spawn(&SpawnConfig {
        argv: cfg.argv.clone(),
        cwd: cfg.cwd.clone(),
        env: cfg.env.clone(),
        cols: cfg.cols,
        rows: cfg.rows,
        cell_width: cfg.cell_width,
        cell_height: cfg.cell_height,
    })?;
    let child_pid = pty.pid();
    let mut reader = pty.try_clone_file()?;
    let writer = Arc::new(Mutex::new(pty.try_clone_file()?));
    let child = pty.take_child();
    let pty = Arc::new(Mutex::new(pty));
    let shared = Arc::new(Mutex::new(Shared { ring: VecDeque::new(), clients: vec![], exit: None, unseen: 0 }));
    let done = Arc::new(AtomicBool::new(false));

    // PTY -> ring + clients
    {
        let shared = shared.clone();
        std::thread::spawn(move || {
            let mut buf = vec![0u8; 1 << 16];
            loop {
                match reader.read(&mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        let mut s = shared.lock().unwrap();
                        s.ring.extend(&buf[..n]);
                        let over = s.ring.len().saturating_sub(REPLAY_BYTES);
                        if over > 0 {
                            s.ring.drain(..over);
                        }
                        broadcast(&mut s, OUTPUT, &buf[..n]);
                        s.unseen = if s.clients.is_empty() { (s.unseen + n).min(s.ring.len()) } else { 0 };
                    }
                }
            }
        });
    }
    // Status ticker
    {
        let shared = shared.clone();
        let pty = pty.clone();
        let done = done.clone();
        std::thread::spawn(move || {
            while !done.load(Ordering::Acquire) {
                let st = {
                    let p = pty.lock().unwrap();
                    Status { busy: p.is_busy(), child_pid, foreground: p.foreground_pgid().and_then(pty::process_name).unwrap_or_default() }
                };
                broadcast(&mut shared.lock().unwrap(), STATUS, &st.encode());
                std::thread::sleep(Duration::from_millis(1000));
            }
        });
    }
    // Child waiter
    let exit_code = Arc::new(Mutex::new(None::<i32>));
    {
        let shared = shared.clone();
        let done = done.clone();
        let exit_code = exit_code.clone();
        let path = path.clone();
        std::thread::spawn(move || {
            let code = child.and_then(|mut c| c.wait().ok()).and_then(|s| {
                use std::os::unix::process::ExitStatusExt;
                s.code().or_else(|| s.signal().map(|n| 128 + n))
            });
            // Let the reader thread drain the last output first.
            std::thread::sleep(Duration::from_millis(150));
            {
                let mut s = shared.lock().unwrap();
                s.exit = Some(code.unwrap_or(-1));
                broadcast(&mut s, EXIT, &code.unwrap_or(-1).to_le_bytes());
                s.clients.clear();
            }
            *exit_code.lock().unwrap() = code;
            done.store(true, Ordering::Release);
            // Unblock accept() first (the socket must still exist), then remove it.
            let _ = UnixStream::connect(&path);
            let _ = std::fs::remove_file(&path);
        });
    }
    // Accept loop
    listener.set_nonblocking(false)?;
    for conn in listener.incoming() {
        if done.load(Ordering::Acquire) {
            break;
        }
        let Ok(conn) = conn else { continue };
        let (shared, pty, writer) = (shared.clone(), pty.clone(), writer.clone());
        std::thread::spawn(move || client(conn, shared, pty, writer, child_pid));
    }
    let _ = std::fs::remove_file(&path);
    let code = *exit_code.lock().unwrap();
    Ok(code)
}

fn client(mut conn: UnixStream, shared: Arc<Mutex<Shared>>, pty: Arc<Mutex<Pty>>, writer: Arc<Mutex<std::fs::File>>, child_pid: u32) {
    let _ = conn.set_write_timeout(Some(Duration::from_secs(3)));
    loop {
        let Ok((ty, p)) = read_frame(&mut conn) else { return };
        match ty {
            INFO => {
                let st = {
                    let g = pty.lock().unwrap();
                    Status { busy: g.is_busy(), child_pid, foreground: g.foreground_pgid().and_then(pty::process_name).unwrap_or_default() }
                };
                let _ = write_frame(&mut conn, STATUS, &st.encode());
                return;
            }
            ATTACH => {
                if let Some((c, r, w, h)) = parse_size(&p) {
                    let _ = pty.lock().unwrap().resize(c, r, w, h);
                }
                let Ok(mut out) = conn.try_clone() else { return };
                let mut s = shared.lock().unwrap();
                if let Some(code) = s.exit {
                    let _ = write_frame(&mut out, EXIT, &code.to_le_bytes());
                    return;
                }
                // Replay while holding the lock so no live output interleaves: first what some client already received (its
                // queries were answered then), REPLAY_DONE, then what nobody has seen yet (answered by this client).
                let unseen = s.unseen.min(s.ring.len());
                let split = s.ring.len() - unseen;
                let (seen, fresh) = s.ring.make_contiguous().split_at(split);
                let mut ok = true;
                for chunk in seen.chunks(1 << 16) {
                    ok &= write_frame(&mut out, OUTPUT, chunk).is_ok();
                }
                ok &= write_frame(&mut out, REPLAY_DONE, &[]).is_ok();
                for chunk in fresh.chunks(1 << 16) {
                    ok &= write_frame(&mut out, OUTPUT, chunk).is_ok();
                }
                if ok {
                    s.clients.push(out);
                    s.unseen = 0;
                }
            }
            INPUT => {
                let _ = writer.lock().unwrap().write_all(&p);
            }
            RESIZE => {
                if let Some((c, r, w, h)) = parse_size(&p) {
                    let _ = pty.lock().unwrap().resize(c, r, w, h);
                }
            }
            KILL => {
                pty.lock().unwrap().hangup();
            }
            _ => {}
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Client side
// ---------------------------------------------------------------------------------------------

/// Is a keeper answering under this name? Returns its status.
pub fn probe(name: &str) -> Option<Status> {
    let mut s = UnixStream::connect(socket_path(name)).ok()?;
    s.set_read_timeout(Some(Duration::from_millis(800))).ok()?;
    write_frame(&mut s, INFO, &[]).ok()?;
    let (ty, p) = read_frame(&mut s).ok()?;
    (ty == STATUS).then(|| Status::decode(&p)).flatten()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listed {
    pub name: String,
    pub status: Status,
}

/// All live keepers; stale sockets are removed.
pub fn list() -> Vec<Listed> {
    let mut out = Vec::new();
    let Ok(rd) = std::fs::read_dir(socket_dir()) else { return out };
    for e in rd.flatten() {
        let p = e.path();
        let Some(name) = p.file_name().and_then(|n| n.to_str()).and_then(|n| n.strip_suffix(".sock")) else { continue };
        if !valid_name(name) {
            continue;
        }
        match UnixStream::connect(&p) {
            Ok(_) => {
                if let Some(status) = probe(name) {
                    out.push(Listed { name: name.to_string(), status });
                }
            }
            Err(e) if e.kind() == io::ErrorKind::ConnectionRefused || e.kind() == io::ErrorKind::NotFound => {
                let _ = std::fs::remove_file(&p);
            }
            Err(_) => {}
        }
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

pub fn kill(name: &str) -> io::Result<()> {
    let mut s = UnixStream::connect(socket_path(name))?;
    write_frame(&mut s, KILL, &[])
}

/// Start `termira keeper run ...` detached from the caller (own session, no terminal) and
/// wait until its socket answers.
pub fn spawn_detached(exe: &Path, cfg: &KeeperConfig) -> io::Result<()> {
    use std::os::unix::process::CommandExt;
    use std::process::{Command, Stdio};
    let mut cmd = Command::new(exe);
    cmd.arg("keeper").arg("run").arg("--name").arg(&cfg.name);
    cmd.arg("--size").arg(format!("{}x{}x{}x{}", cfg.cols, cfg.rows, cfg.cell_width, cfg.cell_height));
    if let Some(c) = &cfg.cwd {
        cmd.arg("--cwd").arg(c);
    }
    cmd.arg("--");
    cmd.args(&cfg.argv);
    for (k, v) in &cfg.env {
        cmd.env(k, v);
    }
    cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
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
        if UnixStream::connect(socket_path(&cfg.name)).is_ok() {
            std::thread::spawn(move || {
                let _ = child.wait();
            });
            return Ok(());
        }
        if let Ok(Some(st)) = child.try_wait() {
            return Err(io::Error::other(format!("keeper exited immediately ({st})")));
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    Err(io::Error::new(io::ErrorKind::TimedOut, "keeper did not start"))
}

/// Connect and attach; returns the stream (already attached, replay follows).
pub fn connect(name: &str, cols: u16, rows: u16, cw: u16, ch: u16) -> io::Result<UnixStream> {
    let mut s = UnixStream::connect(socket_path(name))?;
    write_frame(&mut s, ATTACH, &size_payload(cols, rows, cw, ch))?;
    Ok(s)
}

/// A `Read` adaptor over a keeper connection: yields the payload of OUTPUT frames, records
/// STATUS, clears `replaying` on REPLAY_DONE, and reports EXIT as end of file (the exit code is stored).
pub struct OutputReader {
    stream: UnixStream,
    pending: Vec<u8>,
    pos: usize,
    pub status: Arc<Mutex<Status>>,
    pub exit: Arc<Mutex<Option<i32>>>,
    /// True while the attach replay is being read (see [`REPLAY_DONE`]).
    pub replaying: Arc<AtomicBool>,
}

impl OutputReader {
    pub fn new(stream: UnixStream, status: Arc<Mutex<Status>>, exit: Arc<Mutex<Option<i32>>>, replaying: Arc<AtomicBool>) -> Self {
        OutputReader { stream, pending: vec![], pos: 0, status, exit, replaying }
    }
}

impl Read for OutputReader {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        loop {
            if self.pos < self.pending.len() {
                let n = (self.pending.len() - self.pos).min(out.len());
                out[..n].copy_from_slice(&self.pending[self.pos..self.pos + n]);
                self.pos += n;
                return Ok(n);
            }
            let (ty, p) = read_frame(&mut self.stream)?;
            match ty {
                OUTPUT => {
                    self.pending = p;
                    self.pos = 0;
                }
                STATUS => {
                    if let Some(s) = Status::decode(&p) {
                        *self.status.lock().unwrap() = s;
                    }
                }
                // Every replayed byte was returned (and parsed by the caller) before this frame is read.
                REPLAY_DONE => self.replaying.store(false, Ordering::Release),
                EXIT => {
                    let code = (p.len() >= 4).then(|| i32::from_le_bytes([p[0], p[1], p[2], p[3]]));
                    *self.exit.lock().unwrap() = code.filter(|c| *c >= 0);
                    return Ok(0);
                }
                _ => {}
            }
        }
    }
}

/// A `Write` adaptor that sends everything as INPUT frames.
pub struct InputWriter(pub UnixStream);

impl Write for InputWriter {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        if b.is_empty() {
            return Ok(0);
        }
        write_frame(&mut self.0, INPUT, b)?;
        Ok(b.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        self.0.flush()
    }
}

// ---------------------------------------------------------------------------------------------
// Terminal attach (like `tmux attach`)
// ---------------------------------------------------------------------------------------------

static WINCH: AtomicBool = AtomicBool::new(false);

extern "C" fn on_winch(_: libc::c_int) {
    WINCH.store(true, Ordering::Release);
}

fn tty_size() -> (u16, u16) {
    // SAFETY: TIOCGWINSZ writes a winsize through a valid pointer.
    unsafe {
        let mut ws: libc::winsize = std::mem::zeroed();
        if libc::ioctl(1, libc::TIOCGWINSZ as _, &mut ws) == 0 && ws.ws_col > 0 {
            return (ws.ws_col, ws.ws_row);
        }
    }
    (80, 24)
}

struct RawMode(libc::termios);

impl RawMode {
    fn enable() -> Option<RawMode> {
        // SAFETY: termios is plain data; calls get valid pointers.
        unsafe {
            let mut t: libc::termios = std::mem::zeroed();
            if libc::tcgetattr(0, &mut t) != 0 {
                return None;
            }
            let orig = t;
            libc::cfmakeraw(&mut t);
            libc::tcsetattr(0, libc::TCSANOW, &t);
            Some(RawMode(orig))
        }
    }
}

impl Drop for RawMode {
    fn drop(&mut self) {
        // SAFETY: restoring the attributes we saved.
        unsafe {
            libc::tcsetattr(0, libc::TCSANOW, &self.0);
        }
    }
}

/// Attach the calling terminal to a keeper. Ctrl+] (0x1d) detaches. Returns the child's exit
/// code when it ended while attached.
pub fn attach_tty(name: &str) -> io::Result<Option<i32>> {
    let (c, r) = tty_size();
    let stream = connect(name, c, r, 0, 0)?;
    let mut writer = stream.try_clone()?;
    let mut reader = stream;
    let fd = reader.as_raw_fd();
    // SAFETY: installing a handler that only stores to an atomic.
    unsafe {
        libc::signal(libc::SIGWINCH, on_winch as *const () as usize);
    }
    let _raw = RawMode::enable();
    let mut stdout = io::stdout().lock();
    let stdin_fd = 0;
    let mut buf = [0u8; 4096];
    let mut exit = None;
    // The replay goes to the calling terminal, which answers the queries it contains: those answers come back on stdin and
    // must not reach the shell. Input is dropped (except Ctrl+]) during the replay and a short moment after it.
    let mut replaying = true;
    let mut last_frame = Instant::now();
    let mut quiet_until: Option<Instant> = None;
    loop {
        if WINCH.swap(false, Ordering::AcqRel) {
            let (c, r) = tty_size();
            let _ = write_frame(&mut writer, RESIZE, &size_payload(c, r, 0, 0));
        }
        let mut fds = [libc::pollfd { fd: stdin_fd, events: libc::POLLIN, revents: 0 }, libc::pollfd { fd, events: libc::POLLIN, revents: 0 }];
        // SAFETY: fds points at two valid pollfd structures.
        let n = unsafe { libc::poll(fds.as_mut_ptr(), 2, if replaying { 100 } else { 500 }) };
        if n < 0 {
            if io::Error::last_os_error().kind() == io::ErrorKind::Interrupted {
                continue;
            }
            break;
        }
        // A keeper without REPLAY_DONE: the replay is over after a silence.
        if replaying && fds[1].revents == 0 && last_frame.elapsed() >= LEGACY_REPLAY_SILENCE {
            replaying = false;
            quiet_until = Some(Instant::now() + ANSWER_GRACE);
        }
        let accept_input = !replaying && quiet_until.is_none_or(|t| Instant::now() >= t);
        if fds[0].revents & libc::POLLIN != 0 {
            let k = io::stdin().lock().read(&mut buf)?;
            if k == 0 {
                break;
            }
            if let Some(i) = buf[..k].iter().position(|b| *b == 0x1d) {
                if i > 0 && accept_input {
                    write_frame(&mut writer, INPUT, &buf[..i])?;
                }
                break; // detach
            }
            if accept_input {
                write_frame(&mut writer, INPUT, &buf[..k])?;
            }
        }
        if fds[1].revents & (libc::POLLIN | libc::POLLHUP) != 0 {
            match read_frame(&mut reader) {
                Ok((OUTPUT, p)) => {
                    last_frame = Instant::now();
                    stdout.write_all(&p)?;
                    stdout.flush()?;
                }
                Ok((REPLAY_DONE, _)) => {
                    replaying = false;
                    quiet_until = Some(Instant::now() + ANSWER_GRACE);
                }
                Ok((EXIT, p)) => {
                    exit = (p.len() >= 4).then(|| i32::from_le_bytes([p[0], p[1], p[2], p[3]])).filter(|c| *c >= 0);
                    break;
                }
                Ok(_) => {}
                Err(_) => break,
            }
        }
    }
    Ok(exit)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unique(n: &str) -> String {
        format!("t{}{n}", std::process::id())
    }

    #[test]
    fn frames_roundtrip() {
        let mut v = Vec::new();
        write_frame(&mut v, INPUT, b"abc").unwrap();
        write_frame(&mut v, KILL, b"").unwrap();
        let mut r = &v[..];
        assert_eq!(read_frame(&mut r).unwrap(), (INPUT, b"abc".to_vec()));
        assert_eq!(read_frame(&mut r).unwrap(), (KILL, vec![]));
        assert!(read_frame(&mut r).is_err());
        let mut huge = vec![INPUT];
        huge.extend_from_slice(&u32::MAX.to_le_bytes());
        assert!(read_frame(&mut &huge[..]).is_err());
    }

    #[test]
    fn status_and_names() {
        let s = Status { busy: true, child_pid: 42, foreground: "vim".into() };
        assert_eq!(Status::decode(&s.encode()), Some(s));
        assert!(valid_name("work-1.a"));
        assert!(!valid_name("../x"));
        assert!(!valid_name(""));
        assert!(!valid_name(".hidden"));
    }

    #[test]
    fn keeper_survives_detach_and_replays() {
        let dir = std::env::temp_dir().join(format!("termira-keeper-{}", std::process::id()));
        // SAFETY: tests in this module are the only users of this variable.
        unsafe { std::env::set_var("XDG_RUNTIME_DIR", &dir) };
        let name = unique("a");
        let cfg = KeeperConfig {
            name: name.clone(),
            argv: vec!["sh".into(), "-c".into(), "echo first-output; read line; echo got:$line; sleep 0.3".into()],
            cwd: None,
            env: vec![("TERM".into(), "xterm".into())],
            cols: 80,
            rows: 24,
            cell_width: 8,
            cell_height: 16,
        };
        let h = std::thread::spawn(move || run(cfg));
        let start = Instant::now();
        while probe(&name).is_none() && start.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(probe(&name).is_some());
        assert!(list().iter().any(|l| l.name == name));

        let read_until = |s: &mut UnixStream, needle: &str| -> String {
            s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
            let mut got = String::new();
            while !got.contains(needle) {
                match read_frame(s) {
                    Ok((OUTPUT, p)) => got.push_str(&String::from_utf8_lossy(&p)),
                    Ok(_) => {}
                    Err(_) => break,
                }
            }
            got
        };
        // first client sees the output, then goes away without killing anything
        let mut c1 = connect(&name, 80, 24, 8, 16).unwrap();
        assert!(read_until(&mut c1, "first-output").contains("first-output"));
        drop(c1);
        assert!(probe(&name).is_some(), "keeper must outlive its client");
        // a second client gets the history replayed, and can still talk to the shell
        let mut c2 = connect(&name, 100, 30, 8, 16).unwrap();
        assert!(read_until(&mut c2, "first-output").contains("first-output"));
        write_frame(&mut c2, INPUT, b"hello\n").unwrap();
        assert!(read_until(&mut c2, "got:hello").contains("got:hello"));
        let code = h.join().unwrap().unwrap();
        assert_eq!(code, Some(0));
        assert!(probe(&name).is_none());
    }

    #[test]
    fn output_reader_yields_payload_and_exit() {
        let (a, mut b) = UnixStream::pair().unwrap();
        write_frame(&mut b, STATUS, &Status { busy: true, child_pid: 7, foreground: "x".into() }.encode()).unwrap();
        write_frame(&mut b, OUTPUT, b"hello").unwrap();
        write_frame(&mut b, EXIT, &3i32.to_le_bytes()).unwrap();
        let st = Arc::new(Mutex::new(Status::default()));
        let ex = Arc::new(Mutex::new(None));
        let mut r = OutputReader::new(a, st.clone(), ex.clone(), Arc::new(AtomicBool::new(false)));
        let mut buf = [0u8; 16];
        let n = r.read(&mut buf).unwrap();
        assert_eq!(&buf[..n], b"hello");
        assert_eq!(r.read(&mut buf).unwrap(), 0);
        assert_eq!(*ex.lock().unwrap(), Some(3));
        assert_eq!(st.lock().unwrap().child_pid, 7);
    }

    /// Output nobody received live comes after REPLAY_DONE (it is answered); output a client already had comes before it.
    #[test]
    fn replay_done_separates_seen_from_unseen_output() {
        let dir = std::env::temp_dir().join(format!("termira-keeper-{}", std::process::id()));
        // SAFETY: tests in this module are the only users of this variable.
        unsafe { std::env::set_var("XDG_RUNTIME_DIR", &dir) };
        let name = unique("r");
        let cfg = KeeperConfig {
            name: name.clone(),
            argv: vec!["sh".into(), "-c".into(), "echo before-any-client; read line; echo got:$line; read line".into()],
            cwd: None,
            env: vec![("TERM".into(), "xterm".into())],
            cols: 80,
            rows: 24,
            cell_width: 8,
            cell_height: 16,
        };
        let h = std::thread::spawn(move || run(cfg));
        let start = Instant::now();
        while probe(&name).is_none() && start.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(20));
        }
        std::thread::sleep(Duration::from_millis(300));
        // Frames until `needle` shows up: the output read before and after REPLAY_DONE.
        let collect = |s: &mut UnixStream, needle: &str| -> (String, String, bool) {
            s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
            let (mut before, mut after, mut done) = (String::new(), String::new(), false);
            while !(before.contains(needle) || after.contains(needle)) {
                match read_frame(s) {
                    Ok((OUTPUT, p)) => if done { &mut after } else { &mut before }.push_str(&String::from_utf8_lossy(&p)),
                    Ok((REPLAY_DONE, _)) => done = true,
                    Ok(_) => {}
                    Err(_) => break,
                }
            }
            (before, after, done)
        };
        // First client: everything was written while nobody was attached, so it all follows REPLAY_DONE.
        let mut c1 = connect(&name, 80, 24, 8, 16).unwrap();
        let (before, after, done) = collect(&mut c1, "before-any-client");
        assert!(done && before.is_empty() && after.contains("before-any-client"), "{before:?} / {after:?}");
        write_frame(&mut c1, INPUT, b"one\n").unwrap();
        // Live output after the replay: no second REPLAY_DONE.
        let (live, _, again) = collect(&mut c1, "got:one");
        assert!(live.contains("got:one") && !again, "{live:?}");
        drop(c1);
        std::thread::sleep(Duration::from_millis(200));
        // Second client: all of it was seen live by the first one, so it is replayed before REPLAY_DONE.
        let mut c2 = connect(&name, 80, 24, 8, 16).unwrap();
        let (before, after, done) = collect(&mut c2, "got:one");
        assert!(!done || after.is_empty(), "{after:?}");
        assert!(before.contains("before-any-client") && before.contains("got:one"), "{before:?}");
        write_frame(&mut c2, INPUT, b"end\n").unwrap();
        let _ = h.join();
    }
}
