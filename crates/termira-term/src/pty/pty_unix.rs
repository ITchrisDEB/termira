// [termira] File taken from the portable-pty 0.9.0 project (https://github.com/wezterm/wezterm, pty directory) and alacritty_terminal::tty
// Upstream commit: f8921727a11b9f8b073e8c24821d72fd41283500 (portable-pty) / 94e7c88 (alacritty)
// Original license: MIT (portable-pty) / Apache-2.0 (alacritty_terminal) (see third_party/ and VENDORED.md)
// Copyright Wez Furlong ; Copyright The Alacritty Project Contributors
// Changes for termira: rewritten on libc and std alone; openpty open, TIOCSCTTY, IUTF8, group SIGHUP.
// This file keeps its original license; the rest of the project is under the MIT license.

//! Pseudo-terminal creation and child spawning (Unix).
//!
//! Adapted from `portable-pty` 0.9 (MIT, Copyright Wez Furlong) and `alacritty_terminal::tty`
//! (Apache-2.0); reduced to what termira needs and rewritten on top of `libc` + `std`.

use std::fs::File;
use std::io;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};

use super::SpawnConfig;

pub struct Pty {
    master: OwnedFd,
    child: Option<Child>,
    pid: u32,
}

fn winsize(cols: u16, rows: u16, cw: u16, ch: u16) -> libc::winsize {
    libc::winsize { ws_row: rows.max(1), ws_col: cols.max(1), ws_xpixel: cols.saturating_mul(cw), ws_ypixel: rows.saturating_mul(ch) }
}

fn cvt(r: libc::c_int) -> io::Result<libc::c_int> {
    if r == -1 { Err(io::Error::last_os_error()) } else { Ok(r) }
}

fn set_cloexec(fd: RawFd) -> io::Result<()> {
    // SAFETY: plain fcntl calls on a descriptor we own.
    unsafe {
        let flags = cvt(libc::fcntl(fd, libc::F_GETFD))?;
        cvt(libc::fcntl(fd, libc::F_SETFD, flags | libc::FD_CLOEXEC))?;
    }
    Ok(())
}

impl Pty {
    pub fn spawn(cfg: &SpawnConfig) -> io::Result<Pty> {
        let (prog, args) = cfg.argv.split_first().ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "empty command"))?;
        let mut master: RawFd = -1;
        let mut slave: RawFd = -1;
        let mut ws = winsize(cfg.cols, cfg.rows, cfg.cell_width, cfg.cell_height);
        // SAFETY: openpty fills the two descriptors; the pointers are valid for the call.
        #[cfg(not(any(target_os = "macos", target_os = "freebsd")))]
        cvt(unsafe { libc::openpty(&mut master, &mut slave, std::ptr::null_mut(), std::ptr::null(), &ws) })?;
        // The BSD prototype takes mutable pointers for the termios and winsize arguments.
        #[cfg(any(target_os = "macos", target_os = "freebsd"))]
        cvt(unsafe { libc::openpty(&mut master, &mut slave, std::ptr::null_mut(), std::ptr::null_mut(), &mut ws) })?;
        let _ = &mut ws;
        // SAFETY: the descriptors were just created by openpty and are owned by nobody else.
        let (master, slave) = unsafe { (OwnedFd::from_raw_fd(master), OwnedFd::from_raw_fd(slave)) };
        set_cloexec(master.as_raw_fd())?;
        set_cloexec(slave.as_raw_fd())?;

        // UTF-8 line discipline (so that backspace erases whole characters). FreeBSD has no IUTF8 flag.
        #[cfg(not(target_os = "freebsd"))]
        // SAFETY: termios is plain data; tcgetattr/tcsetattr get valid pointers.
        unsafe {
            let mut t: libc::termios = std::mem::zeroed();
            if libc::tcgetattr(slave.as_raw_fd(), &mut t) == 0 {
                t.c_iflag |= libc::IUTF8;
                libc::tcsetattr(slave.as_raw_fd(), libc::TCSANOW, &t);
            }
        }

        let mut cmd = Command::new(prog);
        cmd.args(args);
        if let Some(d) = &cfg.cwd {
            cmd.current_dir(d);
        }
        for (k, v) in &cfg.env {
            cmd.env(k, v);
        }
        cmd.stdin(Stdio::from(slave.try_clone()?));
        cmd.stdout(Stdio::from(slave.try_clone()?));
        cmd.stderr(Stdio::from(slave));
        // SAFETY: only async-signal-safe calls (setsid, ioctl, sigprocmask) run between fork and exec.
        unsafe {
            cmd.pre_exec(|| {
                if libc::setsid() == -1 {
                    return Err(io::Error::last_os_error());
                }
                // Make the slave (already duplicated on fd 0) the controlling terminal.
                if libc::ioctl(0, libc::TIOCSCTTY as _, 0) == -1 {
                    return Err(io::Error::last_os_error());
                }
                let mut set: libc::sigset_t = std::mem::zeroed();
                libc::sigemptyset(&mut set);
                libc::sigprocmask(libc::SIG_SETMASK, &set, std::ptr::null_mut());
                Ok(())
            });
        }
        let child = cmd.spawn()?;
        let pid = child.id();
        Ok(Pty { master, child: Some(child), pid })
    }

    pub fn pid(&self) -> u32 {
        self.pid
    }

    /// Independent handle to the master side (for the reader thread / writer).
    pub fn try_clone_file(&self) -> io::Result<File> {
        Ok(File::from(self.master.try_clone()?))
    }

    pub fn raw_fd(&self) -> RawFd {
        self.master.as_raw_fd()
    }

    pub fn resize(&self, cols: u16, rows: u16, cell_width: u16, cell_height: u16) -> io::Result<()> {
        let ws = winsize(cols, rows, cell_width, cell_height);
        // SAFETY: TIOCSWINSZ reads a winsize through a valid pointer.
        cvt(unsafe { libc::ioctl(self.master.as_raw_fd(), libc::TIOCSWINSZ as _, &ws) }).map(|_| ())
    }

    /// Process group currently in the foreground of the terminal.
    pub fn foreground_pgid(&self) -> Option<i32> {
        // SAFETY: tcgetpgrp only reads from the descriptor.
        let g = unsafe { libc::tcgetpgrp(self.master.as_raw_fd()) };
        (g > 0).then_some(g)
    }

    /// True when something other than the shell runs in the foreground.
    pub fn is_busy(&self) -> bool {
        self.foreground_pgid().is_some_and(|g| g as u32 != self.pid)
    }

    /// Writer side of the terminal (the same descriptor as the reader on Unix).
    pub fn try_clone_writer(&self) -> io::Result<File> {
        self.try_clone_file()
    }

    pub fn take_child(&mut self) -> Option<Child> {
        self.child.take()
    }

    /// Send SIGHUP to the whole session, like a closing terminal does.
    pub fn hangup(&self) {
        // SAFETY: kill with a pid we spawned.
        unsafe {
            libc::kill(-(self.pid as i32), libc::SIGHUP);
            libc::kill(self.pid as i32, libc::SIGHUP);
        }
    }
}

impl Drop for Pty {
    fn drop(&mut self) {
        if let Some(mut c) = self.child.take() {
            self.hangup_inner();
            // Reap in the background so a stuck child cannot block the UI thread.
            std::thread::spawn(move || {
                let _ = c.wait();
            });
        }
    }
}

impl Pty {
    fn hangup_inner(&self) {
        self.hangup();
    }
}

/// Name of a process (from /proc), if readable.
#[cfg(not(any(target_os = "macos", target_os = "freebsd")))]
pub fn process_name(pid: i32) -> Option<String> {
    std::fs::read_to_string(format!("/proc/{pid}/comm")).ok().map(|s| s.trim().to_string())
}

/// Command line of a process (from /proc, arguments separated by a space), if readable.
#[cfg(not(any(target_os = "macos", target_os = "freebsd")))]
pub fn process_cmdline(pid: i32) -> Option<String> {
    let raw = std::fs::read(format!("/proc/{pid}/cmdline")).ok()?;
    let words: Vec<String> = raw.split(|b| *b == 0).filter(|w| !w.is_empty()).map(|w| String::from_utf8_lossy(w).into_owned()).collect();
    (!words.is_empty()).then(|| words.join(" "))
}

/// Working directory of a process (from /proc), if readable.
#[cfg(not(any(target_os = "macos", target_os = "freebsd")))]
pub fn process_cwd(pid: u32) -> Option<PathBuf> {
    std::fs::read_link(format!("/proc/{pid}/cwd")).ok()
}

// FreeBSD: no /proc by default. sysctl KERN_PROC_* instead.

/// Reads a `kern.proc.<what>.<pid>` sysctl into a buffer.
#[cfg(target_os = "freebsd")]
fn kern_proc(what: libc::c_int, pid: i32) -> Option<Vec<u8>> {
    let mib = [libc::CTL_KERN, libc::KERN_PROC, what, pid];
    let mut size: libc::size_t = 0;
    // SAFETY: first call only asks for the required size.
    if unsafe { libc::sysctl(mib.as_ptr(), 4, std::ptr::null_mut(), &mut size, std::ptr::null(), 0) } != 0 || size == 0 {
        return None;
    }
    let mut buf = vec![0u8; size];
    // SAFETY: the buffer is `size` bytes long.
    if unsafe { libc::sysctl(mib.as_ptr(), 4, buf.as_mut_ptr().cast(), &mut size, std::ptr::null(), 0) } != 0 {
        return None;
    }
    buf.truncate(size);
    Some(buf)
}

/// Name of a process (file name of its executable, `KERN_PROC_PATHNAME`), if readable.
#[cfg(target_os = "freebsd")]
pub fn process_name(pid: i32) -> Option<String> {
    let path = kern_proc(libc::KERN_PROC_PATHNAME, pid)?;
    let path = path.split(|b| *b == 0).next()?;
    let name = path.rsplit(|b| *b == b'/').next()?;
    (!name.is_empty()).then(|| String::from_utf8_lossy(name).into_owned())
}

/// Command line of a process (`KERN_PROC_ARGS`, NUL-separated), if readable.
#[cfg(target_os = "freebsd")]
pub fn process_cmdline(pid: i32) -> Option<String> {
    let raw = kern_proc(libc::KERN_PROC_ARGS, pid)?;
    let words: Vec<String> = raw.split(|b| *b == 0).filter(|w| !w.is_empty()).map(|w| String::from_utf8_lossy(w).into_owned()).collect();
    (!words.is_empty()).then(|| words.join(" "))
}

/// Working directory of a process (`KERN_PROC_CWD`, one `kinfo_file`), if readable.
#[cfg(target_os = "freebsd")]
pub fn process_cwd(pid: u32) -> Option<PathBuf> {
    use std::os::unix::ffi::OsStrExt;
    let raw = kern_proc(libc::KERN_PROC_CWD, pid as i32)?;
    if raw.len() < std::mem::size_of::<libc::kinfo_file>() {
        return None;
    }
    // SAFETY: the kernel filled at least one whole kinfo_file; read_unaligned copes with the Vec alignment.
    let kf: libc::kinfo_file = unsafe { std::ptr::read_unaligned(raw.as_ptr().cast()) };
    // SAFETY: kf_path is a fixed array of c_char.
    let bytes: &[u8] = unsafe { std::slice::from_raw_parts(kf.kf_path.as_ptr().cast::<u8>(), kf.kf_path.len()) };
    let end = bytes.iter().position(|b| *b == 0)?;
    (end > 0).then(|| PathBuf::from(std::ffi::OsStr::from_bytes(&bytes[..end])))
}

// macOS: no /proc. libproc and sysctl instead (run on macOS 27, see docs/MACOS.md).

/// Name of a process (libproc `proc_name`), if readable.
#[cfg(target_os = "macos")]
pub fn process_name(pid: i32) -> Option<String> {
    let mut buf = [0u8; 256];
    // SAFETY: proc_name writes at most `buf.len()` bytes into the buffer.
    let n = unsafe { libc::proc_name(pid, buf.as_mut_ptr().cast(), buf.len() as u32) };
    (n > 0).then(|| String::from_utf8_lossy(&buf[..n as usize]).into_owned())
}

/// Command line of a process (sysctl `KERN_PROCARGS2`: argc, executable path, padding, then argv), if readable.
#[cfg(target_os = "macos")]
pub fn process_cmdline(pid: i32) -> Option<String> {
    let mut mib = [libc::CTL_KERN, libc::KERN_PROCARGS2, pid];
    let mut size: libc::size_t = 0;
    // SAFETY: first call only asks for the required size.
    if unsafe { libc::sysctl(mib.as_mut_ptr(), 3, std::ptr::null_mut(), &mut size, std::ptr::null_mut(), 0) } != 0 || size < 4 {
        return None;
    }
    let mut buf = vec![0u8; size];
    // SAFETY: the buffer is `size` bytes long.
    if unsafe { libc::sysctl(mib.as_mut_ptr(), 3, buf.as_mut_ptr().cast(), &mut size, std::ptr::null_mut(), 0) } != 0 {
        return None;
    }
    buf.truncate(size);
    let argc = i32::from_ne_bytes(buf.get(..4)?.try_into().ok()?).max(0) as usize;
    let rest = &buf[4..];
    let mut parts = rest.split(|b| *b == 0);
    parts.next()?; // executable path
    let words: Vec<String> = parts.filter(|w| !w.is_empty()).take(argc).map(|w| String::from_utf8_lossy(w).into_owned()).collect();
    (!words.is_empty()).then(|| words.join(" "))
}

/// Working directory of a process (libproc `PROC_PIDVNODEPATHINFO`), if readable.
#[cfg(target_os = "macos")]
pub fn process_cwd(pid: u32) -> Option<PathBuf> {
    use std::os::unix::ffi::OsStrExt;
    // SAFETY: plain-data structure filled by proc_pidinfo, which is told its exact size.
    let mut info: libc::proc_vnodepathinfo = unsafe { std::mem::zeroed() };
    let size = std::mem::size_of::<libc::proc_vnodepathinfo>() as libc::c_int;
    let n = unsafe { libc::proc_pidinfo(pid as libc::c_int, libc::PROC_PIDVNODEPATHINFO, 0, (&mut info as *mut libc::proc_vnodepathinfo).cast(), size) };
    if n < size {
        return None;
    }
    // SAFETY: vip_path is a contiguous array of MAXPATHLEN c_char split in rows by the libc crate.
    let bytes: &[u8] = unsafe { std::slice::from_raw_parts(info.pvi_cdir.vip_path.as_ptr().cast::<u8>(), 1024) };
    let end = bytes.iter().position(|b| *b == 0)?;
    (end > 0).then(|| PathBuf::from(std::ffi::OsStr::from_bytes(&bytes[..end])))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;

    #[test]
    fn spawn_echo_and_exit_status() {
        let cfg = SpawnConfig {
            argv: vec!["sh".into(), "-c".into(), "printf hello; exit 3".into()],
            cwd: None,
            env: vec![("TERM".into(), "xterm-256color".into())],
            cols: 80,
            rows: 24,
            cell_width: 8,
            cell_height: 16,
        };
        let mut pty = Pty::spawn(&cfg).unwrap();
        let mut f = pty.try_clone_file().unwrap();
        let mut out = Vec::new();
        let mut buf = [0u8; 256];
        loop {
            match f.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => out.extend_from_slice(&buf[..n]),
            }
        }
        assert!(String::from_utf8_lossy(&out).contains("hello"));
        let st = pty.take_child().unwrap().wait().unwrap();
        assert_eq!(st.code(), Some(3));
    }

    #[test]
    fn resize_is_visible_to_child() {
        let cfg = SpawnConfig {
            argv: vec!["sh".into(), "-c".into(), "sleep 0.3; stty size".into()],
            cwd: None,
            env: vec![],
            cols: 80,
            rows: 24,
            cell_width: 0,
            cell_height: 0,
        };
        let mut pty = Pty::spawn(&cfg).unwrap();
        pty.resize(100, 30, 0, 0).unwrap();
        let mut f = pty.try_clone_file().unwrap();
        let mut out = String::new();
        let mut buf = [0u8; 256];
        loop {
            match f.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => out.push_str(&String::from_utf8_lossy(&buf[..n])),
            }
        }
        let _ = pty.take_child().unwrap().wait();
        assert!(out.contains("30 100"), "{out:?}");
    }
}
