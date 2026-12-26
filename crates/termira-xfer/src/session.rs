//! State machine of a transfer session (one per pane). It receives commands from the program in the terminal, produces replies, and asks
//! for the user's approval before any read or write (unless a valid pre-shared password is given). Nothing is written to its final place before
//! `finish`: the data goes into a neighboring temporary file, renamed at the end. Code written for termira (MIT).
//!
//! Supported: files and directories in both directions, `compression=zlib` (on send, by the program; on receive, a "stored" zlib stream),
//! `quiet`, `cancel`, pre-shared password (`bypass=sha256:…`). **Not supported**: links (`symlink`, `link`) on send,
//! `rsync` deltas (the terminal does not advertise them: the program falls back to a full send; a delta request on receive is refused).

use std::collections::{HashMap, VecDeque};
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, UNIX_EPOCH};

use crate::policy::Policy;
use crate::sha256::{hex, sha256};
use crate::wire::{Action, Class, Command, Compression, FileType, Reply, Transmission, CHUNK};
use crate::zlib::StoredZlib;

/// Security limits of a session.
const MAX_ENTRIES: usize = 100_000;
const MAX_DEPTH: usize = 64;
const MAX_COMPRESSED: usize = 1 << 30;
const MAX_OUTPUT: usize = 4 << 30;
const MAX_TOTAL: u64 = 64 << 30;

/// What the state machine returns after a command or a user reply.
#[derive(Debug, Default)]
pub struct Output {
    pub replies: Vec<Reply>,
    /// Text to show the user: the session is waiting for approval (`answer`).
    pub ask: Option<String>,
}

enum State {
    Idle,
    SendAsk,
    Sending,
    RecvCollect { expected: usize, paths: Vec<(String, String)> },
    RecvAsk { paths: Vec<(String, String)> },
    Receiving,
}

struct SendFile {
    fid: String,
    target: PathBuf,
    kind: FileType,
    staged: Option<PathBuf>,
    handle: Option<fs::File>,
    written: u64,
    compression: Compression,
    comp_buf: Vec<u8>,
    mtime: Option<i64>,
    perms: Option<u32>,
    done: bool,
    failed: bool,
}

struct ReadJob {
    fid: String,
    file: fs::File,
    enc: Option<StoredZlib>,
}

struct Advertised {
    kind: FileType,
}

pub struct Transfer {
    policy: Policy,
    password: Option<String>,
    id: String,
    quiet: u8,
    authorized: bool,
    state: State,
    send: Vec<SendFile>,
    total: u64,
    advertised: HashMap<String, Advertised>,
    queue: VecDeque<(String, PathBuf, Compression)>,
    reader: Option<ReadJob>,
    notice: Option<String>,
    counter: u32,
}

fn status_ok(id: &str, fid: Option<&str>) -> Reply {
    Reply::status(id, fid, "OK")
}

fn io_err(what: &str, e: &std::io::Error) -> String {
    let code = match e.kind() {
        std::io::ErrorKind::NotFound => "ENOENT",
        std::io::ErrorKind::PermissionDenied => "EPERM",
        _ => "EIO",
    };
    format!("{code}:{what}: {e}")
}

fn nanos(t: std::time::SystemTime) -> Option<i64> {
    t.duration_since(UNIX_EPOCH).ok().and_then(|d| i64::try_from(d.as_nanos()).ok())
}

impl Transfer {
    /// `password`: pre-shared password (empty or `None`: the user's approval is always requested).
    pub fn new(policy: Policy, password: Option<String>) -> Transfer {
        Transfer {
            policy,
            password: password.filter(|p| !p.is_empty()),
            id: String::new(),
            quiet: 0,
            authorized: false,
            state: State::Idle,
            send: Vec::new(),
            total: 0,
            advertised: HashMap::new(),
            queue: VecDeque::new(),
            reader: None,
            notice: None,
            counter: 0,
        }
    }

    pub fn busy(&self) -> bool {
        !matches!(self.state, State::Idle)
    }

    /// Data remains to send to the program: call `pump`.
    pub fn wants_pump(&self) -> bool {
        self.reader.is_some() || !self.queue.is_empty()
    }

    /// Message to show the user after a successful session.
    pub fn take_notice(&mut self) -> Option<String> {
        self.notice.take()
    }

    /// Abandons the current session (pane closed, cancellation) and removes the temporary files.
    pub fn reset(&mut self) {
        for f in self.send.drain(..) {
            drop(f.handle);
            if let Some(s) = f.staged {
                let _ = fs::remove_file(s);
            }
        }
        self.state = State::Idle;
        self.id.clear();
        self.quiet = 0;
        self.authorized = false;
        self.total = 0;
        self.advertised.clear();
        self.queue.clear();
        self.reader = None;
    }

    fn filter(&self, replies: Vec<Reply>) -> Vec<Reply> {
        match self.quiet {
            0 => replies,
            1 => replies.into_iter().filter(|r| r.class != Class::Ack).collect(),
            _ => replies.into_iter().filter(|r| r.class == Class::Data).collect(),
        }
    }

    fn reply(&self, replies: Vec<Reply>) -> Output {
        Output { replies: self.filter(replies), ask: None }
    }

    fn bypass_ok(&self, c: &Command) -> bool {
        match (&self.password, &c.bypass) {
            (Some(pw), Some(given)) => {
                let want = format!("sha256:{}", hex(&sha256(format!("{};{}", c.id, pw).as_bytes())));
                // Comparison with no early exit.
                want.len() == given.len() && want.bytes().zip(given.bytes()).fold(0u8, |a, (x, y)| a | (x ^ y)) == 0
            }
            _ => false,
        }
    }

    /// Handles a command from the program.
    pub fn handle(&mut self, c: Command) -> Output {
        match c.action {
            Action::Send => return self.start_send(&c),
            Action::Receive => return self.start_receive(&c),
            Action::Cancel => {
                if self.busy() && c.id == self.id {
                    let quiet = self.quiet;
                    let id = self.id.clone();
                    self.reset();
                    // The client expects this "CANCELED" reply: it is dropped only by quiet=2.
                    let r = Reply::status(&id, None, "CANCELED");
                    return Output { replies: if quiet >= 2 { vec![] } else { vec![r] }, ask: None };
                }
                return Output::default();
            }
            Action::Status => return Output::default(), // replies are for the program, not for us
            _ => {}
        }
        if !self.busy() || c.id != self.id {
            return Output::default();
        }
        match &mut self.state {
            // Any command before approval abandons the session (specification).
            State::SendAsk | State::RecvAsk { .. } => {
                self.reset();
                Output::default()
            }
            State::RecvCollect { .. } => self.collect_path(&c),
            State::Sending => match c.action {
                Action::File => {
                    let r = self.send_file(&c);
                    self.reply(r)
                }
                Action::Data | Action::EndData => {
                    let r = self.send_data(&c);
                    self.reply(r)
                }
                Action::Finish => {
                    let r = self.commit();
                    self.reply(r)
                }
                _ => Output::default(),
            },
            State::Receiving => match c.action {
                Action::File => {
                    let r = self.request_data(&c);
                    self.reply(r)
                }
                Action::Finish => {
                    self.notice = Some("Files sent to the program".into());
                    self.reset();
                    Output::default()
                }
                _ => Output::default(),
            },
            State::Idle => Output::default(),
        }
    }

    // ---------- startup ----------

    fn begin(&mut self, c: &Command) {
        self.reset();
        self.id = c.id.clone();
        self.quiet = c.quiet;
        self.authorized = self.bypass_ok(c);
    }

    fn start_send(&mut self, c: &Command) -> Output {
        self.begin(c);
        if self.authorized {
            self.state = State::Sending;
            return self.reply(vec![status_ok(&c.id, None)]);
        }
        self.state = State::SendAsk;
        Output {
            replies: vec![],
            ask: Some(format!(
                "A program in this terminal wants to send files to this computer. It will be able to create or replace files in {} and {}. Allow?",
                self.policy.home().display(),
                std::env::temp_dir().display()
            )),
        }
    }

    fn start_receive(&mut self, c: &Command) -> Output {
        self.begin(c);
        let expected = match c.size {
            Some(n) if (1..=10_000).contains(&n) => n as usize,
            _ => {
                self.reset();
                return Output { replies: vec![Reply::status(&c.id, None, "EINVAL:invalid path count")], ask: None };
            }
        };
        self.state = State::RecvCollect { expected, paths: Vec::new() };
        Output::default()
    }

    fn collect_path(&mut self, c: &Command) -> Output {
        if c.action != Action::File || c.file_id.is_empty() {
            return Output::default();
        }
        let Some(name) = c.name.clone() else { return Output::default() };
        let done = if let State::RecvCollect { expected, paths } = &mut self.state {
            paths.push((c.file_id.clone(), name));
            paths.len() >= *expected
        } else {
            false
        };
        if !done {
            return Output::default();
        }
        let State::RecvCollect { paths, .. } = std::mem::replace(&mut self.state, State::Idle) else { return Output::default() };
        if self.authorized {
            self.state = State::RecvAsk { paths };
            return self.answer(true);
        }
        let shown: Vec<&str> = paths.iter().take(5).map(|(_, n)| n.as_str()).collect();
        let more = paths.len().saturating_sub(shown.len());
        let text = format!(
            "A program in this terminal wants to read these paths from this computer: {}{}. Allow?",
            shown.join(", "),
            if more > 0 { format!(" (and {more} more)") } else { String::new() }
        );
        self.state = State::RecvAsk { paths };
        Output { replies: vec![], ask: Some(text) }
    }

    /// The user's reply to the approval request.
    pub fn answer(&mut self, allow: bool) -> Output {
        let id = self.id.clone();
        match std::mem::replace(&mut self.state, State::Idle) {
            State::SendAsk => {
                if allow {
                    self.state = State::Sending;
                    self.reply(vec![status_ok(&id, None)])
                } else {
                    let out = self.reply(vec![Reply::status(&id, None, "EPERM:User refused the transfer")]);
                    self.reset();
                    out
                }
            }
            State::RecvAsk { paths } => {
                if !allow {
                    let out = self.reply(vec![Reply::status(&id, None, "EPERM:User refused the transfer")]);
                    self.reset();
                    return out;
                }
                let mut replies = Vec::new();
                for (fid, name) in &paths {
                    match self.policy.for_read(name) {
                        Err(e) => replies.push(Reply::status(&id, Some(fid), &e)),
                        Ok(p) => {
                            let mut budget = MAX_ENTRIES;
                            self.list(&id, &p, fid, None, 0, &mut budget, &mut replies);
                        }
                    }
                }
                let mut ok = status_ok(&id, None);
                ok.name = Some(self.policy.home().display().to_string());
                replies.push(ok);
                self.state = State::Receiving;
                self.reply(replies)
            }
            other => {
                self.state = other;
                Output::default()
            }
        }
    }

    // ---------- receive: the program reads from us ----------

    #[allow(clippy::too_many_arguments)]
    fn list(&mut self, id: &str, path: &Path, fid: &str, parent: Option<&str>, depth: usize, budget: &mut usize, out: &mut Vec<Reply>) {
        let meta = match fs::symlink_metadata(path) {
            Ok(m) => m,
            Err(e) => {
                if parent.is_none() {
                    out.push(Reply::status(id, Some(fid), &io_err("unable to read", &e)));
                }
                return;
            }
        };
        let kind = if meta.is_dir() {
            FileType::Directory
        } else if meta.file_type().is_symlink() {
            FileType::Symlink
        } else if meta.is_file() {
            FileType::Regular
        } else {
            if parent.is_none() {
                out.push(Reply::status(id, Some(fid), "EINVAL:unsupported file type"));
            }
            return;
        };
        if *budget == 0 {
            return;
        }
        *budget -= 1;
        self.counter += 1;
        let actual = format!("e{}", self.counter);
        let mut r = Reply::new(Class::Data, Action::File, id);
        r.file_id = Some(fid.to_string());
        r.status = Some(actual.clone());
        r.name = Some(path.display().to_string());
        r.file_type = Some(kind);
        r.size = Some(if kind == FileType::Regular { meta.len() as i64 } else { 0 });
        r.mtime = meta.modified().ok().and_then(nanos);
        #[cfg(unix)]
        {
            r.perms = Some(std::os::unix::fs::PermissionsExt::mode(&meta.permissions()) & 0o7777);
        }
        r.parent = parent.map(str::to_string);
        if kind == FileType::Symlink {
            r.data = fs::read_link(path).ok().map(|t| t.display().to_string().into_bytes());
        }
        out.push(r);
        self.advertised.insert(path.display().to_string(), Advertised { kind });
        if kind == FileType::Directory && depth < MAX_DEPTH {
            let mut names: Vec<_> = fs::read_dir(path).map(|rd| rd.flatten().map(|e| e.path()).collect()).unwrap_or_default();
            names.sort();
            for child in names {
                self.list(id, &child, fid, Some(&actual), depth + 1, budget, out);
            }
        }
    }

    fn request_data(&mut self, c: &Command) -> Vec<Reply> {
        let fid = c.file_id.as_str();
        let Some(name) = c.name.as_deref() else { return vec![] };
        let err = |t: &str| vec![Reply::status(&self.id, Some(fid), t)];
        let Some(adv) = self.advertised.get(name) else { return err("EPERM:path not announced in the list") };
        if adv.kind != FileType::Regular {
            return err("EINVAL:only regular files have data");
        }
        if c.transmission == Transmission::Rsync {
            return err("EINVAL:rsync deltas are not supported");
        }
        // The path was announced by us: it is read back as-is, without following a final link.
        if let Err(e) = self.policy.for_read(name) {
            return err(&e);
        }
        self.queue.push_back((fid.to_string(), PathBuf::from(name), c.compression));
        vec![]
    }

    /// Produces up to `max_chunks` chunks of file data for the program (one file at a time).
    pub fn pump(&mut self, max_chunks: usize) -> Vec<Reply> {
        let mut out = Vec::new();
        for _ in 0..max_chunks {
            if self.reader.is_none() {
                let Some((fid, path, comp)) = self.queue.pop_front() else { break };
                match open_nofollow(&path) {
                    Ok(file) => self.reader = Some(ReadJob { fid, file, enc: (comp == Compression::Zlib).then(StoredZlib::default) }),
                    Err(e) => {
                        out.push(Reply::status(&self.id, Some(&fid), &io_err("open", &e)));
                        continue;
                    }
                }
            }
            let Some(job) = self.reader.as_mut() else { break };
            let raw_max = if job.enc.is_some() { CHUNK - 100 } else { CHUNK };
            let mut buf = vec![0u8; raw_max];
            let mut filled = 0;
            let mut failed = None;
            while filled < raw_max {
                match job.file.read(&mut buf[filled..]) {
                    Ok(0) => break,
                    Ok(n) => filled += n,
                    Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                    Err(e) => {
                        failed = Some(e);
                        break;
                    }
                }
            }
            if let Some(e) = failed {
                out.push(Reply::status(&self.id, Some(&job.fid), &io_err("read", &e)));
                self.reader = None;
                continue;
            }
            buf.truncate(filled);
            let eof = filled < raw_max;
            let mut payload = match &mut job.enc {
                Some(z) if !buf.is_empty() => z.push(&buf),
                Some(_) => Vec::new(),
                None => buf,
            };
            let mut r = Reply::new(Class::Data, if eof { Action::EndData } else { Action::Data }, &self.id);
            r.file_id = Some(job.fid.clone());
            if eof {
                if let Some(z) = &mut job.enc {
                    payload.extend(z.finish());
                }
            }
            r.data = Some(payload);
            out.push(r);
            if eof {
                self.reader = None;
            }
        }
        self.filter(out)
    }

    // ---------- send: the program writes to us ----------

    fn send_file(&mut self, c: &Command) -> Vec<Reply> {
        let id = self.id.clone();
        let fid = c.file_id.clone();
        if fid.is_empty() {
            return vec![];
        }
        let err = |t: &str| vec![Reply::status(&id, Some(&fid), t)];
        if self.send.iter().any(|f| f.fid == fid) {
            return err("EINVAL:file identifier already used");
        }
        if self.send.len() >= MAX_ENTRIES {
            return err("EFBIG:too many files in the session");
        }
        let Some(name) = c.name.as_deref() else { return err("EINVAL:missing name") };
        let target = match self.policy.for_write(name) {
            Ok(t) => t,
            Err(e) => return err(&e),
        };
        match c.file_type {
            FileType::Directory => {
                if let Err(e) = fs::create_dir_all(&target) {
                    return err(&io_err("directory creation", &e));
                }
                self.send.push(SendFile { fid: fid.clone(), target, kind: FileType::Directory, staged: None, handle: None, written: 0, compression: Compression::None, comp_buf: Vec::new(), mtime: c.mtime, perms: c.perms, done: true, failed: false });
                vec![status_ok(&id, Some(&fid))]
            }
            FileType::Regular => {
                if fs::symlink_metadata(&target).map(|m| m.is_dir()).unwrap_or(false) {
                    return err("EISDIR:the destination is a directory");
                }
                let Some(parent) = target.parent() else { return err("EINVAL:no parent directory") };
                if let Err(e) = fs::create_dir_all(parent) {
                    return err(&io_err("parent directory creation", &e));
                }
                self.counter += 1;
                let base = target.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                let staged = parent.join(format!(".{base}.termira-xfer-{}-{}", std::process::id(), self.counter));
                let file = match fs::OpenOptions::new().write(true).create_new(true).open(&staged) {
                    Ok(f) => f,
                    Err(e) => return err(&io_err("temporary file creation", &e)),
                };
                self.send.push(SendFile { fid: fid.clone(), target, kind: FileType::Regular, staged: Some(staged), handle: Some(file), written: 0, compression: c.compression, comp_buf: Vec::new(), mtime: c.mtime, perms: c.perms, done: false, failed: false });
                vec![Reply::status(&id, Some(&fid), "STARTED")]
            }
            FileType::Symlink | FileType::Link => err("EINVAL:links are not supported"),
        }
    }

    fn send_data(&mut self, c: &Command) -> Vec<Reply> {
        let id = self.id.clone();
        let Some(idx) = self.send.iter().position(|f| f.fid == c.file_id) else { return vec![] };
        let end = c.action == Action::EndData;
        let (total, quiet_total) = (self.total, c.data.len() as u64);
        let f = &mut self.send[idx];
        // "The terminal must ignore data for files that are not STARTED."
        if f.done || f.failed || f.handle.is_none() {
            return vec![];
        }
        let fail = |f: &mut SendFile, text: String, id: &str| {
            f.failed = true;
            f.handle = None;
            if let Some(s) = &f.staged {
                let _ = fs::remove_file(s);
            }
            vec![Reply::status(id, Some(&f.fid), &text)]
        };
        if total + quiet_total > MAX_TOTAL {
            return fail(f, "EFBIG:session too large".into(), &id);
        }
        self.total += quiet_total;
        let f = &mut self.send[idx];
        if f.compression == Compression::Zlib {
            if f.comp_buf.len() + c.data.len() > MAX_COMPRESSED {
                return fail(f, "EFBIG:compressed data too large".into(), &id);
            }
            f.comp_buf.extend_from_slice(&c.data);
            f.written += c.data.len() as u64;
        } else if !c.data.is_empty() {
            if let Err(e) = f.handle.as_mut().map(|h| h.write_all(&c.data)).unwrap_or(Ok(())) {
                return fail(f, io_err("write", &e), &id);
            }
            f.written += c.data.len() as u64;
        }
        if !end {
            let mut r = Reply::status(&id, Some(&f.fid), "PROGRESS");
            r.size = Some(f.written as i64);
            return vec![r];
        }
        if f.compression == Compression::Zlib {
            match termira_gfx::inflate::zlib_decompress(&f.comp_buf, MAX_OUTPUT) {
                Ok(bytes) => {
                    f.comp_buf = Vec::new();
                    if let Err(e) = f.handle.as_mut().map(|h| h.write_all(&bytes)).unwrap_or(Ok(())) {
                        return fail(f, io_err("write", &e), &id);
                    }
                    f.written = bytes.len() as u64;
                }
                Err(_) => return fail(f, "EINVAL:invalid zlib stream".into(), &id),
            }
        }
        if let Some(h) = f.handle.as_mut() {
            if let Err(e) = h.flush() {
                return fail(f, io_err("write", &e), &id);
            }
        }
        f.handle = None;
        f.done = true;
        let mut r = status_ok(&id, Some(&f.fid));
        r.size = Some(f.written as i64);
        vec![r]
    }

    /// `finish`: places the files, applies permissions and dates.
    fn commit(&mut self) -> Vec<Reply> {
        let id = self.id.clone();
        let files = std::mem::take(&mut self.send);
        let mut errors = Vec::new();
        let (mut count, mut bytes) = (0usize, 0u64);
        for f in &files {
            if f.kind == FileType::Regular {
                {
                    let Some(staged) = &f.staged else { continue };
                    if !f.done || f.failed {
                        let _ = fs::remove_file(staged);
                        if !f.failed {
                            errors.push(format!("{}: incomplete transfer", f.target.display()));
                        }
                        continue;
                    }
                    if let Err(e) = fs::rename(staged, &f.target) {
                        let _ = fs::remove_file(staged);
                        errors.push(format!("{}: {e}", f.target.display()));
                        continue;
                    }
                    count += 1;
                    bytes += f.written;
                }
            }
            #[cfg(unix)]
            if let Some(p) = f.perms {
                let _ = fs::set_permissions(&f.target, std::os::unix::fs::PermissionsExt::from_mode(p & 0o7777));
            }
            if let Some(ns) = f.mtime {
                if let Ok(h) = fs::File::open(&f.target) {
                    let _ = h.set_modified(UNIX_EPOCH + Duration::from_nanos(ns as u64));
                }
            }
        }
        self.state = State::Idle;
        self.id.clear();
        self.total = 0;
        if errors.is_empty() {
            self.notice = Some(format!("Received {count} file{} ({} bytes)", if count == 1 { "" } else { "s" }, bytes));
            vec![]
        } else {
            vec![Reply::status(&id, None, &format!("EIO:{}", errors.join("; ")))]
        }
    }
}

/// `O_NOFOLLOW` differs between systems (this crate has no libc dependency). The Linux x86 value is `O_DIRECTORY` on
/// FreeBSD (every file failed to open) and means nothing useful on macOS (links were followed).
#[cfg(any(target_os = "macos", target_os = "ios", target_os = "freebsd", target_os = "openbsd", target_os = "netbsd", target_os = "dragonfly"))]
const O_NOFOLLOW: i32 = 0x100;
#[cfg(all(any(target_os = "linux", target_os = "android"), any(target_arch = "aarch64", target_arch = "arm", target_arch = "powerpc", target_arch = "powerpc64", target_arch = "m68k")))]
const O_NOFOLLOW: i32 = 0o100000;
#[cfg(all(any(target_os = "linux", target_os = "android"), not(any(target_arch = "aarch64", target_arch = "arm", target_arch = "powerpc", target_arch = "powerpc64", target_arch = "m68k"))))]
const O_NOFOLLOW: i32 = 0o400000;

#[cfg(unix)]
fn open_nofollow(p: &Path) -> std::io::Result<fs::File> {
    use std::os::unix::fs::OpenOptionsExt;
    fs::OpenOptions::new().read(true).custom_flags(O_NOFOLLOW).open(p)
}

#[cfg(all(test, unix))]
mod nofollow_tests {
    use super::*;

    #[test]
    fn opens_a_file_and_refuses_a_link() {
        let d = std::env::temp_dir().join(format!("termira-nofollow-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        fs::write(d.join("f"), b"x").unwrap();
        std::os::unix::fs::symlink(d.join("f"), d.join("l")).unwrap();
        assert!(open_nofollow(&d.join("f")).is_ok(), "a regular file opens");
        assert!(open_nofollow(&d.join("l")).is_err(), "a symbolic link is refused");
        let _ = fs::remove_dir_all(&d);
    }
}

impl Drop for Transfer {
    fn drop(&mut self) {
        self.reset();
    }
}
