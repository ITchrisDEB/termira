//! Serial port tested on a pair of pseudo-terminals (the master plays the device).

use std::ffi::CStr;
use std::io::{Read, Write};
use std::os::fd::{FromRawFd, OwnedFd};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use termira_conn::port::SerialPort;
use termira_conn::serial::{DataBits, FlowControl, Parity, SerialConfig, StopBits};
use termira_term::session::{PaneEvent, SessionOptions, Sink, ThemeColors};

/// Master (file) and path of the slave side.
fn pty_pair() -> (std::fs::File, String, OwnedFd) {
    let (mut m, mut s) = (-1, -1);
    // SAFETY: openpty fills two descriptors; the pointers are valid for the call.
    #[cfg(not(any(target_os = "macos", target_os = "freebsd")))]
    let r = unsafe { libc::openpty(&mut m, &mut s, std::ptr::null_mut(), std::ptr::null(), std::ptr::null()) };
    #[cfg(any(target_os = "macos", target_os = "freebsd"))]
    let r = unsafe { libc::openpty(&mut m, &mut s, std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut()) };
    assert_eq!(r, 0, "openpty");
    // ttyname_r (rather than ttyname: shared static buffer, race between parallel tests).
    let mut buf = [0 as libc::c_char; 128];
    // SAFETY: buf is a valid buffer of 128 characters; s is open.
    assert_eq!(unsafe { libc::ttyname_r(s, buf.as_mut_ptr(), buf.len()) }, 0, "ttyname_r");
    // SAFETY: ttyname_r wrote a C string terminated by a null byte into buf.
    let name = unsafe { CStr::from_ptr(buf.as_ptr()) }.to_string_lossy().into_owned();
    // SAFETY: m and s were just created and have no other owner.
    unsafe { (std::fs::File::from(OwnedFd::from_raw_fd(m)), name, OwnedFd::from_raw_fd(s)) }
}

#[test]
fn settings_roundtrip() {
    let (_m, path, _keep) = pty_pair();
    // The Linux pseudo-terminal driver forces 8 bits with no parity: on a pty pair one can
    // therefore read back only the baud rate and the stop bits; data/parity need a real port.
    let cfg = SerialConfig {
        baud: 9600,
        data_bits: DataBits::Eight,
        parity: Parity::None,
        stop_bits: StopBits::Two,
        flow: FlowControl::None,
        ..Default::default()
    };
    let port = SerialPort::open(&path, &cfg).expect("open");
    let back = port.settings().expect("termios read-back");
    assert_eq!(back.baud, 9600);
    assert_eq!(back.stop_bits, StopBits::Two);
    // reconfigure on the fly
    let cfg2 = SerialConfig { baud: 115_200, data_bits: DataBits::Eight, parity: Parity::None, stop_bits: StopBits::One, ..Default::default() };
    port.configure(&cfg2).unwrap();
    assert_eq!(port.settings().unwrap().baud, 115_200);
}

#[test]
fn invalid_settings_are_refused() {
    let (_m, path, _keep) = pty_pair();
    let bad = SerialConfig { baud: 7, ..Default::default() };
    assert!(SerialPort::open(&path, &bad).is_err());
    assert!(SerialPort::open("/nonexistent/ttyX", &SerialConfig::default()).is_err());
}

#[test]
fn data_flows_both_ways() {
    let (mut m, path, _keep) = pty_pair();
    let port = SerialPort::open(&path, &SerialConfig::default()).unwrap();
    m.write_all(b"ping").unwrap();
    let mut buf = [0u8; 16];
    let n = port.read_timeout(&mut buf, Some(Duration::from_secs(3))).unwrap();
    assert_eq!(&buf[..n], b"ping");
    let mut w = port.try_clone();
    w.write_all(b"pong").unwrap();
    let mut got = [0u8; 4];
    m.read_exact(&mut got).unwrap();
    assert_eq!(&got, b"pong");
}

#[test]
fn serial_port_shows_up_in_a_terminal_session() {
    let (mut m, path, _keep) = pty_pair();
    let port = SerialPort::open(&path, &SerialConfig::default()).unwrap();
    let events = Arc::new(Mutex::new(Vec::<String>::new()));
    let ev = events.clone();
    let sink: Sink = Arc::new(move |e| {
        if matches!(e, PaneEvent::Exited(_)) {
            ev.lock().unwrap().push("exited".into());
        }
    });
    let opts = SessionOptions {
        id: 1,
        argv: vec![],
        cwd: None,
        env: vec![],
        cols: 40,
        rows: 6,
        cell_width: 8,
        cell_height: 16,
        scrollback: 100,
        osc52_write: false,
        osc52_read: false,
        colors: ThemeColors::default(),
    };
    let s = termira_conn::transport::serial_session(port, opts, sink).expect("serial session");
    m.write_all(b"boot ok\r\nUART ready\r\n").unwrap();
    let t = Instant::now();
    while !s.all_text(None).contains("UART ready") && t.elapsed() < Duration::from_secs(5) {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(s.all_text(None).contains("boot ok"), "{:?}", s.all_text(None));
    assert!(s.all_text(None).contains("UART ready"));
    // keystrokes go to the device
    s.write_str("AT\r");
    let mut got = [0u8; 3];
    m.read_exact(&mut got).unwrap();
    assert_eq!(&got, b"AT\r");
}
