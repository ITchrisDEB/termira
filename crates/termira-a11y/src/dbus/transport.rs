//! Transport: D-Bus addresses, Unix sockets, and SASL EXTERNAL authentication.
//!
//! Supports `unix:path=` and `unix:abstract=` addresses (several addresses separated by
//! `;`, values escaped as `%xx`). Other transports (tcp, launchd, systemd...) are not
//! supported.

use std::io::{Read, Write};
#[cfg(any(target_os = "linux", target_os = "android"))]
use std::os::linux::net::SocketAddrExt;
use std::os::unix::fs::MetadataExt;
#[cfg(any(target_os = "linux", target_os = "android"))]
use std::os::unix::net::SocketAddr;
use std::os::unix::net::UnixStream;

use super::types::{err, DbusError};

/// A Unix socket address.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Address {
    Path(String),
    Abstract(String),
}

fn unescape(v: &str) -> Result<String, DbusError> {
    let b = v.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' {
            let hex = v.get(i + 1..i + 3).ok_or_else(|| DbusError("truncated % escape".into()))?;
            out.push(u8::from_str_radix(hex, 16).or_else(|_| err("invalid % escape"))?);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8(out).or_else(|_| err("address is not UTF-8"))
}

/// Parses a list of D-Bus addresses; ignores those whose transport is not supported.
pub fn parse_addresses(s: &str) -> Vec<Address> {
    let mut out = Vec::new();
    for one in s.split(';') {
        let Some(rest) = one.strip_prefix("unix:") else { continue };
        for kv in rest.split(',') {
            let Some((k, v)) = kv.split_once('=') else { continue };
            let Ok(v) = unescape(v) else { continue };
            match k {
                "path" => out.push(Address::Path(v)),
                "abstract" => out.push(Address::Abstract(v)),
                _ => {}
            }
        }
    }
    out
}

fn connect_one(a: &Address) -> std::io::Result<UnixStream> {
    match a {
        Address::Path(p) => UnixStream::connect(p),
        #[cfg(any(target_os = "linux", target_os = "android"))]
        Address::Abstract(n) => {
            let sa = SocketAddr::from_abstract_name(n.as_bytes())?;
            UnixStream::connect_addr(&sa)
        }
        // Abstract sockets are a Linux feature: macOS has none.
        #[cfg(not(any(target_os = "linux", target_os = "android")))]
        Address::Abstract(_) => Err(std::io::Error::new(std::io::ErrorKind::Unsupported, "abstract sockets are Linux-only")),
    }
}

fn hex(s: &str) -> String {
    s.bytes().map(|b| format!("{b:02x}")).collect()
}

/// Reads a line ending in `\r\n`, one byte at a time (so as not to consume a message).
fn read_line(s: &mut UnixStream) -> Result<String, DbusError> {
    let mut line = Vec::new();
    let mut b = [0u8; 1];
    loop {
        s.read_exact(&mut b).or_else(|e| err(format!("authentication read: {e}")))?;
        line.push(b[0]);
        if line.ends_with(b"\r\n") {
            line.truncate(line.len() - 2);
            return String::from_utf8(line).or_else(|_| err("authentication reply is not ASCII"));
        }
        if line.len() > 4096 {
            return err("authentication line too long");
        }
    }
}

/// Connects to the first usable address and authenticates with EXTERNAL.
pub fn connect_and_auth(addresses: &str) -> Result<UnixStream, DbusError> {
    let list = parse_addresses(addresses);
    if list.is_empty() {
        return err(format!("no usable unix address in {addresses:?}"));
    }
    let mut last = String::new();
    for a in &list {
        match connect_one(a) {
            Ok(mut s) => {
                auth_external(&mut s)?;
                return Ok(s);
            }
            Err(e) => last = format!("{a:?}: {e}"),
        }
    }
    err(format!("connection failed ({last})"))
}

/// Uid of this process: owner of `/proc/self` (Linux), otherwise owner of a file it creates (FreeBSD has no
/// `/proc` by default; this crate stays free of `unsafe` and of libc).
pub fn own_uid() -> Result<u32, DbusError> {
    if let Ok(m) = std::fs::metadata("/proc/self") {
        return Ok(m.uid());
    }
    let path = std::env::temp_dir().join(format!(".termira-uid-{}", std::process::id()));
    let made = std::fs::File::create(&path).and_then(|f| f.metadata());
    let _ = std::fs::remove_file(&path);
    made.map(|m| m.uid()).or_else(|e| err(format!("unreadable uid: {e}")))
}

/// EXTERNAL authentication with the process uid.
pub fn auth_external(s: &mut UnixStream) -> Result<(), DbusError> {
    let uid = own_uid()?;
    let msg = format!("\0AUTH EXTERNAL {}\r\n", hex(&uid.to_string()));
    s.write_all(msg.as_bytes()).or_else(|e| err(format!("write: {e}")))?;
    let reply = read_line(s)?;
    if !reply.starts_with("OK ") && reply != "OK" {
        return err(format!("authentication refused: {reply}"));
    }
    s.write_all(b"BEGIN\r\n").or_else(|e| err(format!("write: {e}")))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adresses() {
        assert_eq!(parse_addresses("unix:path=/run/user/1000/bus"), vec![Address::Path("/run/user/1000/bus".into())]);
        assert_eq!(
            parse_addresses("tcp:host=x;unix:abstract=/tmp/dbus-a%20b,guid=ff"),
            vec![Address::Abstract("/tmp/dbus-a b".into())]
        );
        assert!(parse_addresses("unix:path=%zz").is_empty());
    }

    #[test]
    fn hex_de_uid() {
        assert_eq!(hex("1000"), "31303030"); // example from the specification
    }
}
