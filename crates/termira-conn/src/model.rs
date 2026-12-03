//! Model of saved connections: SSH, serial, or a local command, with a group, tags,
//! and a last-used date.

use crate::serial::SerialConfig;
use crate::sshcmd::{CommandLine, SshError, SshSpec};

/// Parameters of a serial connection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SerialSpec {
    /// Device node (`/dev/ttyUSB0`, `/dev/serial/by-id/...`).
    pub device: String,
    pub config: SerialConfig,
}

/// Connection kind and its parameters.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Kind {
    Ssh(SshSpec),
    Serial(SerialSpec),
    /// Local command: `argv` executed directly (never through a shell).
    Command(Vec<String>),
}

/// A saved connection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Connection {
    /// Stable identifier (`[A-Za-z0-9_-]`, at most 64 characters): key in the TOML file.
    pub id: String,
    /// Display name.
    pub name: String,
    pub kind: Kind,
    pub group: Option<String>,
    pub tags: Vec<String>,
    /// Last use, in Unix seconds.
    pub last_used: Option<i64>,
}

/// What to launch in order to open the connection in a pane.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Launch {
    /// Process to start in a PTY (`SessionOptions::argv`).
    Process(Vec<String>),
    /// Serial port to open, then to display via `transport::serial_session`.
    Serial(SerialSpec),
}

/// Valid identifier? (bare TOML key, with no dotted-path surprise.)
pub fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && id.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'-')
}

impl Connection {
    pub fn new(id: impl Into<String>, name: impl Into<String>, kind: Kind) -> Connection {
        Connection { id: id.into(), name: name.into(), kind, group: None, tags: Vec::new(), last_used: None }
    }

    /// Validates the identifier and the parameters specific to the kind.
    pub fn validate(&self) -> Result<(), SshError> {
        if !valid_id(&self.id) {
            return Err(SshError(format!("invalid identifier: {:?}", self.id)));
        }
        match &self.kind {
            Kind::Ssh(s) => s.validate(),
            Kind::Serial(s) => {
                if !s.device.starts_with("/dev/") || s.device.chars().any(|c| c.is_control()) {
                    return Err(SshError(format!("invalid serial device: {:?}", s.device)));
                }
                s.config.validate().map_err(|e| SshError(e.to_string()))
            }
            Kind::Command(a) => {
                if a.first().map_or(true, |p| p.is_empty() || p.contains('\0')) || a.iter().any(|x| x.contains('\0')) {
                    return Err(SshError("empty command or command containing a null byte".into()));
                }
                Ok(())
            }
        }
    }

    /// What to launch (after validation).
    pub fn launch(&self) -> Result<Launch, SshError> {
        self.validate()?;
        Ok(match &self.kind {
            Kind::Ssh(s) => Launch::Process(s.ssh_command()?.argv()),
            Kind::Serial(s) => Launch::Serial(s.clone()),
            Kind::Command(a) => Launch::Process(a.clone()),
        })
    }

    /// System `sftp` command (SSH connections only): no SFTP protocol is
    /// implemented here; the installed `sftp` client is started in a pane.
    pub fn sftp(&self) -> Result<CommandLine, SshError> {
        match &self.kind {
            Kind::Ssh(s) => s.sftp_command(),
            _ => Err(SshError("sftp exists only for an SSH connection".into())),
        }
    }
}

/// Connections in group `group` (`None`: no group), in the given order.
pub fn in_group<'a>(all: &'a [Connection], group: Option<&str>) -> Vec<&'a Connection> {
    all.iter().filter(|c| c.group.as_deref() == group).collect()
}

/// Connections carrying the tag `tag`.
pub fn with_tag<'a>(all: &'a [Connection], tag: &str) -> Vec<&'a Connection> {
    all.iter().filter(|c| c.tags.iter().any(|t| t == tag)).collect()
}

/// Most recently used first (never-used ones at the end).
pub fn recent_first(all: &[Connection]) -> Vec<&Connection> {
    let mut v: Vec<&Connection> = all.iter().collect();
    v.sort_by_key(|c| std::cmp::Reverse(c.last_used.unwrap_or(i64::MIN)));
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn launch_per_kind_and_filters() {
        let mut a = Connection::new("a", "A", Kind::Ssh(SshSpec { host: "h".into(), ..Default::default() }));
        a.group = Some("prod".into());
        a.tags = vec!["web".into()];
        a.last_used = Some(10);
        let mut b = Connection::new("b", "B", Kind::Command(vec!["htop".into()]));
        b.last_used = Some(20);
        let c = Connection::new("c", "C", Kind::Serial(SerialSpec { device: "/dev/ttyUSB0".into(), config: SerialConfig::default() }));
        let all = vec![a.clone(), b, c.clone()];
        assert_eq!(a.launch().unwrap(), Launch::Process(vec!["ssh".into(), "--".into(), "h".into()]));
        assert!(matches!(c.launch().unwrap(), Launch::Serial(_)));
        assert!(c.sftp().is_err());
        assert_eq!(a.sftp().unwrap().argv(), ["sftp", "--", "h"]);
        assert_eq!(in_group(&all, Some("prod")).len(), 1);
        assert_eq!(in_group(&all, None).len(), 2);
        assert_eq!(with_tag(&all, "web")[0].id, "a");
        assert_eq!(recent_first(&all).iter().map(|c| c.id.as_str()).collect::<Vec<_>>(), ["b", "a", "c"]);
        assert!(Connection::new("a b", "x", Kind::Command(vec!["x".into()])).validate().is_err());
        assert!(Connection::new("x", "x", Kind::Command(vec![])).validate().is_err());
        assert!(Connection::new("x", "x", Kind::Serial(SerialSpec { device: "ttyUSB0".into(), config: SerialConfig::default() })).validate().is_err());
    }
}
