//! Open serial port: opening, termios settings, blocking reads/writes with `poll`,
//! control lines (DTR/RTS).
//!
//! The descriptor stays `O_NONBLOCK`; every wait goes through `poll`, which allows
//! explicit read timeouts and avoids blocking forever on `open` (DCD).

use std::fs::File;
use std::io::{self, Read, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use crate::serial::{baud_constant, set_custom_baud, SerialConfig};

/// Open serial port. Cloning (`try_clone`) shares the same descriptor.
#[derive(Debug, Clone)]
pub struct SerialPort {
    fd: Arc<OwnedFd>,
    path: PathBuf,
}

fn cvt(r: libc::c_int) -> io::Result<libc::c_int> {
    if r < 0 { Err(io::Error::last_os_error()) } else { Ok(r) }
}

/// Waits for `events` on `fd`; `None` = no limit. Returns `revents` (0 = timed out).
pub(crate) fn poll_one(fd: RawFd, events: i16, timeout: Option<Duration>) -> io::Result<i16> {
    let ms = timeout.map_or(-1, |d| d.as_millis().min(i32::MAX as u128) as libc::c_int);
    let mut p = libc::pollfd { fd, events, revents: 0 };
    loop {
        // SAFETY: p is a pollfd valid for the duration of the call.
        let r = unsafe { libc::poll(&mut p, 1, ms) };
        if r >= 0 {
            return Ok(if r == 0 { 0 } else { p.revents });
        }
        let e = io::Error::last_os_error();
        if e.kind() != io::ErrorKind::Interrupted {
            return Err(e);
        }
    }
}

impl SerialPort {
    /// Opens `path` (e.g. `/dev/ttyUSB0`) and applies `cfg`.
    pub fn open(path: impl AsRef<Path>, cfg: &SerialConfig) -> io::Result<SerialPort> {
        cfg.validate()?;
        let path = path.as_ref().to_path_buf();
        let c = std::ffi::CString::new(path.as_os_str().as_encoded_bytes())
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "path containing a null byte"))?;
        // SAFETY: c is a valid C string; the resulting descriptor is handed to OwnedFd.
        let raw = cvt(unsafe { libc::open(c.as_ptr(), libc::O_RDWR | libc::O_NOCTTY | libc::O_NONBLOCK | libc::O_CLOEXEC) })?;
        // SAFETY: raw was just opened and has no other owner.
        let fd = unsafe { OwnedFd::from_raw_fd(raw) };
        let port = SerialPort { fd: Arc::new(fd), path };
        port.configure(cfg)?;
        Ok(port)
    }

    /// Reapplies settings to the open port.
    pub fn configure(&self, cfg: &SerialConfig) -> io::Result<()> {
        cfg.validate()?;
        let fd = self.as_raw_fd();
        if unsafe { libc::isatty(fd) } != 1 {
            return Err(io::Error::other(format!("{} is not a terminal", self.path.display())));
        }
        // SAFETY: structure filled by tcgetattr before use.
        let mut t: libc::termios = unsafe { std::mem::zeroed() };
        cvt(unsafe { libc::tcgetattr(fd, &mut t) })?;
        cfg.apply_to(&mut t)?;
        cvt(unsafe { libc::tcsetattr(fd, libc::TCSANOW, &t) })?;
        if baud_constant(cfg.baud).is_none() {
            set_custom_baud(fd, cfg.baud)?;
        }
        if cfg.exclusive {
            cvt(unsafe { libc::ioctl(fd, libc::TIOCEXCL as _) })?;
        }
        if let Some(v) = cfg.dtr {
            self.set_dtr(v)?;
        }
        if let Some(v) = cfg.rts {
            self.set_rts(v)?;
        }
        Ok(())
    }

    /// Reads back the port's effective settings (via `tcgetattr`).
    pub fn settings(&self) -> io::Result<SerialConfig> {
        SerialConfig::from_fd(self.as_raw_fd())
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn try_clone(&self) -> SerialPort {
        self.clone()
    }

    fn set_line(&self, bit: libc::c_int, on: bool) -> io::Result<()> {
        let req = if on { libc::TIOCMBIS } else { libc::TIOCMBIC };
        // SAFETY: bit is a valid integer read by the kernel.
        cvt(unsafe { libc::ioctl(self.as_raw_fd(), req, &bit) }).map(|_| ())
    }

    pub fn set_dtr(&self, on: bool) -> io::Result<()> {
        self.set_line(libc::TIOCM_DTR, on)
    }

    pub fn set_rts(&self, on: bool) -> io::Result<()> {
        self.set_line(libc::TIOCM_RTS, on)
    }

    /// Current `TIOCM_*` bits (DTR, RTS, CTS, DSR, CD, RI).
    pub fn lines(&self) -> io::Result<i32> {
        let mut bits: libc::c_int = 0;
        // SAFETY: bits is an integer written by the kernel.
        cvt(unsafe { libc::ioctl(self.as_raw_fd(), libc::TIOCMGET, &mut bits) })?;
        Ok(bits)
    }

    /// Sends a break (BREAK signal) of about 250 ms.
    pub fn send_break(&self) -> io::Result<()> {
        cvt(unsafe { libc::tcsendbreak(self.as_raw_fd(), 0) }).map(|_| ())
    }

    /// Reads at most `buf.len()` bytes; `TimedOut` if nothing arrives before `timeout`.
    pub fn read_timeout(&self, buf: &mut [u8], timeout: Option<Duration>) -> io::Result<usize> {
        loop {
            let ev = poll_one(self.as_raw_fd(), libc::POLLIN, timeout)?;
            if ev == 0 {
                return Err(io::Error::new(io::ErrorKind::TimedOut, "read timed out"));
            }
            // SAFETY: buf is valid for writing buf.len() bytes.
            let n = unsafe { libc::read(self.as_raw_fd(), buf.as_mut_ptr().cast(), buf.len()) };
            if n >= 0 {
                return Ok(n as usize);
            }
            let e = io::Error::last_os_error();
            match e.kind() {
                io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted => continue,
                _ => return Err(e),
            }
        }
    }

    fn write_some(&self, buf: &[u8]) -> io::Result<usize> {
        loop {
            // SAFETY: buf is valid for reading buf.len() bytes.
            let n = unsafe { libc::write(self.as_raw_fd(), buf.as_ptr().cast(), buf.len()) };
            if n >= 0 {
                return Ok(n as usize);
            }
            let e = io::Error::last_os_error();
            match e.kind() {
                io::ErrorKind::Interrupted => continue,
                io::ErrorKind::WouldBlock => {
                    let ev = poll_one(self.as_raw_fd(), libc::POLLOUT, None)?;
                    if ev & (libc::POLLERR | libc::POLLHUP | libc::POLLNVAL) != 0 && ev & libc::POLLOUT == 0 {
                        return Err(io::Error::new(io::ErrorKind::BrokenPipe, "port closed"));
                    }
                }
                _ => return Err(e),
            }
        }
    }

    /// Waits until every written byte has been sent (`tcdrain`).
    pub fn drain(&self) -> io::Result<()> {
        cvt(unsafe { libc::tcdrain(self.as_raw_fd()) }).map(|_| ())
    }

    /// Descriptor as a shared file (for the tests).
    pub fn into_file(self) -> io::Result<File> {
        Ok(File::from(self.fd.try_clone()?))
    }
}

impl AsRawFd for SerialPort {
    fn as_raw_fd(&self) -> RawFd {
        self.fd.as_raw_fd()
    }
}

impl Read for SerialPort {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.read_timeout(buf, None)
    }
}

impl Write for SerialPort {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.write_some(buf)
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
