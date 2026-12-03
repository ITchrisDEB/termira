//! "Serial" transport for `termira_term::session::Session`: the port is displayed in a pane
//! like a shell.
//!
//! A pump thread reads the port with `poll` on two descriptors (port + wake pipe) and
//! copies the bytes into a pipe whose read end is the session's. Closing
//! the session closes the wake pipe, which stops the pump cleanly (EOF on the session side).

use std::fs::File;
use std::io::{self, Read, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::sync::{Arc, Mutex};

use termira_term::session::{ExternalStream, Session, SessionOptions, Sink};

use crate::port::SerialPort;

fn pipe() -> io::Result<(OwnedFd, OwnedFd)> {
    let mut fds = [0 as libc::c_int; 2];
    // SAFETY: fds is an array of two integers.
    #[cfg(not(target_os = "macos"))]
    let r = unsafe { libc::pipe2(fds.as_mut_ptr(), libc::O_CLOEXEC) };
    // macOS has no pipe2: pipe, then close-on-exec on both ends.
    #[cfg(target_os = "macos")]
    let r = unsafe {
        let r = libc::pipe(fds.as_mut_ptr());
        if r == 0 {
            libc::fcntl(fds[0], libc::F_SETFD, libc::FD_CLOEXEC);
            libc::fcntl(fds[1], libc::F_SETFD, libc::FD_CLOEXEC);
        }
        r
    };
    if r != 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: fresh descriptors, with no other owner.
    Ok(unsafe { (OwnedFd::from_raw_fd(fds[0]), OwnedFd::from_raw_fd(fds[1])) })
}

/// Pump: port -> pipe. Ends on EOF/error from the port or when the wake pipe is closed.
fn pump(port: SerialPort, out: OwnedFd, wake: OwnedFd) {
    let mut out = File::from(out);
    let mut buf = vec![0u8; 8192];
    loop {
        let mut p = [
            libc::pollfd { fd: port.as_raw_fd(), events: libc::POLLIN, revents: 0 },
            libc::pollfd { fd: wake.as_raw_fd(), events: libc::POLLIN, revents: 0 },
        ];
        // SAFETY: p is an array of two valid pollfd.
        let r = unsafe { libc::poll(p.as_mut_ptr(), 2, -1) };
        if r < 0 {
            if io::Error::last_os_error().kind() == io::ErrorKind::Interrupted {
                continue;
            }
            break;
        }
        if p[1].revents != 0 {
            break;
        }
        if p[0].revents & libc::POLLIN != 0 {
            match port.read_timeout(&mut buf, Some(std::time::Duration::from_millis(50))) {
                Ok(0) => break,
                Ok(n) => {
                    if out.write_all(&buf[..n]).is_err() {
                        break;
                    }
                }
                Err(e) if e.kind() == io::ErrorKind::TimedOut => {}
                Err(_) => break,
            }
        } else if p[0].revents & (libc::POLLERR | libc::POLLHUP | libc::POLLNVAL) != 0 {
            break;
        }
    }
}

/// Displays `port` in a [`Session`] (reading = terminal output, keystrokes = writing to the
/// port). Resizing has no effect (a serial port has no window size);
/// `hangup`/destruction stops the pump. The end of the port marks the session as finished.
pub fn serial_session(port: SerialPort, opts: SessionOptions, sink: Sink) -> io::Result<Session> {
    let (data_r, data_w) = pipe()?;
    let (wake_r, wake_w) = pipe()?;
    let pump_port = port.try_clone();
    let id = opts.id;
    std::thread::Builder::new().name(format!("serial-pump-{id}")).spawn(move || pump(pump_port, data_w, wake_r))?;
    let poll_fd = data_r.as_raw_fd();
    let wake_w = Arc::new(Mutex::new(Some(wake_w)));
    let close: termira_term::session::CloseFn = Box::new(move || {
        wake_w.lock().unwrap().take();
    });
    let io = ExternalStream {
        persist: None,
        reader: Box::new(File::from(data_r)) as Box<dyn Read + Send>,
        poll_fd,
        writer: Box::new(port),
        resize: Box::new(|_, _, _, _| {}),
        close,
    };
    Session::from_stream(opts, sink, io)
}
