//! Domains: where the daemon we connect to lives.
//!
//! * `Unix`: local socket of the user's daemon;
//! * `Ssh`: `ssh host termira mux proxy`, the protocol runs over stdin/stdout;
//! * `Tls`: `rustls` (TLS 1.3) to a daemon started with `--listen-tls`; the server is pinned by fingerprint
//!   (see [`crate::tls`]).

use std::io::{self, Read, Write};
use std::os::unix::net::UnixStream;
use std::process::{Child, Command, Stdio};

use crate::paths::{self, Paths};
use crate::tls::TlsDomain;

pub type BoxRead = Box<dyn Read + Send>;
pub type BoxWrite = Box<dyn Write + Send>;

#[derive(Clone)]
pub struct SshDomain {
    pub host: String,
    pub user: Option<String>,
    pub port: Option<u16>,
    pub identity: Option<String>,
    /// Command run on the remote side (argv, never a shell string).
    pub remote_cmd: Vec<String>,
    /// Local program (defaults to `ssh`).
    pub ssh_program: String,
}

impl SshDomain {
    pub fn new(host: &str) -> SshDomain {
        SshDomain {
            host: host.to_string(),
            user: None,
            port: None,
            identity: None,
            remote_cmd: vec!["termira".into(), "mux".into(), "proxy".into()],
            ssh_program: "ssh".into(),
        }
    }

    /// `ssh` arguments (without the program).
    pub fn args(&self) -> io::Result<Vec<String>> {
        let bad = |s: &str| s.is_empty() || s.starts_with('-') || s.chars().any(|c| c.is_whitespace() || c.is_control());
        if bad(&self.host) || self.user.as_deref().is_some_and(bad) {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "invalid SSH host or user"));
        }
        let mut a: Vec<String> = vec!["-T".into(), "-o".into(), "BatchMode=yes".into(), "-o".into(), "ServerAliveInterval=15".into()];
        if let Some(p) = self.port {
            a.push("-p".into());
            a.push(p.to_string());
        }
        if let Some(i) = &self.identity {
            a.push("-i".into());
            a.push(i.clone());
        }
        a.push("--".into());
        a.push(match &self.user {
            Some(u) => format!("{u}@{}", self.host),
            None => self.host.clone(),
        });
        a.extend(self.remote_cmd.iter().cloned());
        Ok(a)
    }
}

#[derive(Clone)]
pub enum Domain {
    /// Local daemon; the user's default paths unless specified.
    Unix(Paths),
    Ssh(SshDomain),
    Tls(TlsDomain),
}

impl Domain {
    pub fn local() -> Domain {
        Domain::Unix(Paths::default_for_user())
    }
}

/// Read and write streams to the daemon, plus the `ssh` process when there is one.
pub struct Connection {
    pub reader: BoxRead,
    pub writer: BoxWrite,
    pub child: Option<Child>,
    /// Token to present: read locally, or empty so the remote proxy supplies it.
    pub token: String,
    /// Closes the transport (wakes the reader); absent if the transport closes some other way.
    pub closer: Option<Box<dyn Fn() + Send + Sync>>,
}

impl Domain {
    /// Connection that presents `token` (an invite or `resume:…` secret) instead of the owner's.
    /// Nothing is read from the token file: a guest needs no access to it.
    pub fn connect_as_guest(&self, token: &str) -> io::Result<Connection> {
        if token.is_empty() {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "empty guest token"));
        }
        let mut c = self.connect_inner(false)?;
        c.token = token.to_string();
        Ok(c)
    }

    pub fn connect(&self) -> io::Result<Connection> {
        self.connect_inner(true)
    }

    fn connect_inner(&self, owner: bool) -> io::Result<Connection> {
        match self {
            Domain::Unix(paths) => {
                let s = UnixStream::connect(paths.socket())?;
                let token = if owner { paths::read_token(paths)? } else { String::new() };
                let c = s.try_clone()?;
                let closer: Box<dyn Fn() + Send + Sync> = Box::new(move || {
                    let _ = c.shutdown(std::net::Shutdown::Both);
                });
                Ok(Connection { reader: Box::new(s.try_clone()?), writer: Box::new(s), child: None, token, closer: Some(closer) })
            }
            Domain::Ssh(d) => {
                let mut child = Command::new(&d.ssh_program)
                    .args(d.args()?)
                    .stdin(Stdio::piped())
                    .stdout(Stdio::piped())
                    .stderr(Stdio::inherit())
                    .spawn()?;
                let writer = child.stdin.take().ok_or_else(|| io::Error::other("ssh stdin unavailable"))?;
                let reader = child.stdout.take().ok_or_else(|| io::Error::other("ssh stdout unavailable"))?;
                Ok(Connection { reader: Box::new(reader), writer: Box::new(writer), child: Some(child), token: String::new(), closer: None })
            }
            Domain::Tls(d) => d.connect(owner),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arguments_ssh() {
        let mut d = SshDomain::new("hote");
        d.user = Some("user".into());
        d.port = Some(2222);
        let a = d.args().unwrap();
        assert_eq!(&a[a.len() - 4..], ["user@hote", "termira", "mux", "proxy"]);
        assert!(a.contains(&"--".to_string()));
        assert!(SshDomain::new("-oProxyCommand=x").args().is_err());
        assert!(SshDomain::new("a b").args().is_err());
    }
}
