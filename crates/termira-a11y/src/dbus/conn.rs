//! D-Bus connection usable from several threads: one reader (owner of the stream) and cloneable senders
//! (lock on writes, atomic serial number). Code original to termira (MIT).

use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use super::message::{Kind, Message};
use super::transport::connect_and_auth;
use super::types::{err, DbusError, Value};

/// Send side: cloneable, safe across threads.
#[derive(Clone)]
pub struct Sender {
    out: Arc<Mutex<UnixStream>>,
    serial: Arc<AtomicU32>,
}

impl Sender {
    /// Sends a message (the serial number is assigned here); returns that number.
    pub fn send(&self, m: &Message) -> Result<u32, DbusError> {
        let mut m = m.clone();
        m.serial = self.serial.fetch_add(1, Ordering::Relaxed).max(1);
        let bytes = m.encode()?;
        let mut s = self.out.lock().map_err(|_| DbusError("poisoned write lock".into()))?;
        s.write_all(&bytes).or_else(|e| err(format!("write: {e}")))?;
        Ok(m.serial)
    }
}

/// Read side, plus the unique name obtained from `Hello`.
pub struct Connection {
    input: UnixStream,
    pub sender: Sender,
    /// Unique name on this bus (`:1.42`).
    pub unique: String,
}

impl Connection {
    /// Connects, authenticates (EXTERNAL), and calls `Hello`.
    pub fn open(address: &str) -> Result<Connection, DbusError> {
        let stream = connect_and_auth(address)?;
        let out = stream.try_clone().or_else(|e| err(format!("stream duplication: {e}")))?;
        let sender = Sender { out: Arc::new(Mutex::new(out)), serial: Arc::new(AtomicU32::new(1)) };
        let mut c = Connection { input: stream, sender, unique: String::new() };
        let hello = Message::method_call(Some("org.freedesktop.DBus"), "/org/freedesktop/DBus", Some("org.freedesktop.DBus"), "Hello", vec![]);
        let r = c.call(&hello)?;
        c.unique = r.body.first().and_then(Value::as_str).map(str::to_string).ok_or_else(|| DbusError("Hello returned no name".into()))?;
        Ok(c)
    }

    /// Reads one complete message (blocking).
    pub fn recv(&mut self) -> Result<Message, DbusError> {
        let mut head = [0u8; 16];
        self.input.read_exact(&mut head).or_else(|e| err(format!("read: {e}")))?;
        let total = Message::total_len(&head)?;
        let mut buf = vec![0u8; total];
        buf[..16].copy_from_slice(&head);
        self.input.read_exact(&mut buf[16..]).or_else(|e| err(format!("read: {e}")))?;
        Message::decode(&buf)
    }

    /// Synchronous call: returns the reply (or a D-Bus error). Other messages received in the meantime are ignored;
    /// use only during initialization, before the service loop.
    pub fn call(&mut self, m: &Message) -> Result<Message, DbusError> {
        let serial = self.sender.send(m)?;
        for _ in 0..1000 {
            let r = self.recv()?;
            if r.reply_serial == Some(serial) {
                return match r.kind {
                    Kind::Error => err(format!("{}: {}", r.error_name.unwrap_or_default(), r.body.first().and_then(Value::as_str).unwrap_or(""))),
                    _ => Ok(r),
                };
            }
        }
        err("no reply")
    }

    /// Read timeout (None = blocking).
    pub fn set_read_timeout(&self, d: Option<std::time::Duration>) {
        let _ = self.input.set_read_timeout(d);
    }
}
