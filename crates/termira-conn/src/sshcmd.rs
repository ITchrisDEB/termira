//! Safe construction of the `ssh` / `sftp` command line.
//!
//! Never a shell: the result is an `argv` passed as-is to `exec`. Every field is validated
//! by a character allow-list, none may start with `-`, and the destination comes
//! after `--`. `-o` options are accepted only if their name is in [`SAFE_OPTIONS`]:
//! `ProxyCommand`, `LocalCommand`, `PermitLocalCommand`, `KnownHostsCommand`… are absent from it.

use std::fmt;

/// Validation error for an SSH connection field.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SshError(pub String);

impl fmt::Display for SshError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for SshError {}

fn bad<T>(m: String) -> Result<T, SshError> {
    Err(SshError(m))
}

/// Allowed `-o` options (case-insensitive comparison).
pub const SAFE_OPTIONS: &[&str] = &[
    "Compression",
    "ConnectTimeout",
    "ConnectionAttempts",
    "ForwardAgent",
    "ForwardX11",
    "IdentitiesOnly",
    "ServerAliveInterval",
    "ServerAliveCountMax",
    "StrictHostKeyChecking",
    "TCPKeepAlive",
    "RequestTTY",
    "LogLevel",
    "AddressFamily",
    "BatchMode",
];

/// Parameters of an SSH connection.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SshSpec {
    pub host: String,
    pub user: Option<String>,
    pub port: Option<u16>,
    pub identity_file: Option<String>,
    pub proxy_jump: Option<String>,
    /// Extra `-o` options `(name, value)`, limited to [`SAFE_OPTIONS`].
    pub options: Vec<(String, String)>,
}

/// Program and arguments, ready for `exec` (no shell).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandLine {
    pub program: String,
    pub args: Vec<String>,
}

impl CommandLine {
    /// Full `argv` (program first), in the `SessionOptions::argv` format.
    pub fn argv(&self) -> Vec<String> {
        std::iter::once(self.program.clone()).chain(self.args.iter().cloned()).collect()
    }

    /// Readable rendering for a log or a confirmation: do NOT pass it to a shell.
    pub fn display(&self) -> String {
        self.argv().iter().map(|a| display_quote(a)).collect::<Vec<_>>().join(" ")
    }
}

fn display_quote(a: &str) -> String {
    if !a.is_empty() && a.chars().all(|c| c.is_ascii_alphanumeric() || "-_./:=@%,+".contains(c)) {
        a.to_string()
    } else {
        format!("'{}'", a.replace('\'', "'\\''"))
    }
}

/// Host name, IPv4 or IPv6 address (with a `%if` zone): `[A-Za-z0-9._:%-]`, no leading `-`.
pub fn validate_host(h: &str) -> Result<(), SshError> {
    if h.is_empty() || h.len() > 253 {
        return bad(format!("host name empty or too long: {h:?}"));
    }
    if h.starts_with('-') {
        return bad(format!("host name starting with `-` rejected: {h:?}"));
    }
    if let Some(c) = h.chars().find(|c| !(c.is_ascii_alphanumeric() || "._:%-".contains(*c))) {
        return bad(format!("character {c:?} not allowed in host name {h:?}"));
    }
    Ok(())
}

/// User name: `[A-Za-z0-9._-]`, no leading `-`, at most 64 characters.
pub fn validate_user(u: &str) -> Result<(), SshError> {
    if u.is_empty() || u.len() > 64 || u.starts_with('-') {
        return bad(format!("invalid user name: {u:?}"));
    }
    if let Some(c) = u.chars().find(|c| !(c.is_ascii_alphanumeric() || "._-".contains(*c))) {
        return bad(format!("character {c:?} not allowed in user name {u:?}"));
    }
    Ok(())
}

/// Key path: non-empty, no control character, no leading `-`.
pub fn validate_path(p: &str) -> Result<(), SshError> {
    if p.is_empty() || p.starts_with('-') || p.chars().any(|c| c.is_control()) {
        return bad(format!("invalid path: {p:?}"));
    }
    Ok(())
}

/// `[user@]host[:port]` separated by commas (the `-J` / `ProxyJump` form).
pub fn validate_proxy_jump(j: &str) -> Result<(), SshError> {
    if j.is_empty() || j.starts_with('-') {
        return bad(format!("invalid ProxyJump: {j:?}"));
    }
    for hop in j.split(',') {
        let (user, rest) = match hop.split_once('@') {
            Some((u, r)) => (Some(u), r),
            None => (None, hop),
        };
        if let Some(u) = user {
            validate_user(u)?;
        }
        // The port follows the last `:` only if the host is not a bare IPv6 address.
        let host = match rest.rsplit_once(':') {
            Some((h, p)) if !h.contains(':') && p.chars().all(|c| c.is_ascii_digit()) && !p.is_empty() => {
                parse_port(p)?;
                h
            }
            _ => rest,
        };
        validate_host(host)?;
    }
    Ok(())
}

fn parse_port(p: &str) -> Result<u16, SshError> {
    match p.parse::<u16>() {
        Ok(n) if n != 0 => Ok(n),
        _ => bad(format!("invalid port: {p:?}")),
    }
}

/// `-o` option: name in [`SAFE_OPTIONS`], value in `[A-Za-z0-9._,:-]` with no `=` and no space.
pub fn validate_option(name: &str, value: &str) -> Result<(), SshError> {
    if !SAFE_OPTIONS.iter().any(|o| o.eq_ignore_ascii_case(name)) {
        return bad(format!("ssh option not allowed: {name:?}"));
    }
    if value.is_empty() || value.len() > 64 || !value.chars().all(|c| c.is_ascii_alphanumeric() || "._,:-".contains(c)) {
        return bad(format!("invalid option value for {name}: {value:?}"));
    }
    Ok(())
}

impl SshSpec {
    /// Validates every field.
    pub fn validate(&self) -> Result<(), SshError> {
        validate_host(&self.host)?;
        if let Some(u) = &self.user {
            validate_user(u)?;
        }
        if self.port == Some(0) {
            return bad("invalid port 0".into());
        }
        if let Some(i) = &self.identity_file {
            validate_path(i)?;
        }
        if let Some(j) = &self.proxy_jump {
            validate_proxy_jump(j)?;
        }
        for (k, v) in &self.options {
            validate_option(k, v)?;
        }
        Ok(())
    }

    fn common_args(&self, port_flag: &str) -> Vec<String> {
        let mut a = Vec::new();
        if let Some(p) = self.port {
            a.extend([port_flag.to_string(), p.to_string()]);
        }
        if let Some(i) = &self.identity_file {
            a.extend(["-i".to_string(), i.clone()]);
        }
        if let Some(j) = &self.proxy_jump {
            a.extend(["-J".to_string(), j.clone()]);
        }
        for (k, v) in &self.options {
            a.extend(["-o".to_string(), format!("{k}={v}")]);
        }
        a
    }

    /// `ssh [-p port] [-i key] [-J jump] [-o K=V]… [-l user] -- host`.
    pub fn ssh_command(&self) -> Result<CommandLine, SshError> {
        self.validate()?;
        let mut args = self.common_args("-p");
        if let Some(u) = &self.user {
            args.extend(["-l".to_string(), u.clone()]);
        }
        args.extend(["--".to_string(), self.host.clone()]);
        Ok(CommandLine { program: "ssh".into(), args })
    }

    /// `sftp [-P port] [-i key] [-J jump] [-o K=V]… -- [user@]host`: starts the system
    /// `sftp` client (this crate does not implement the SFTP protocol).
    pub fn sftp_command(&self) -> Result<CommandLine, SshError> {
        self.validate()?;
        let mut args = self.common_args("-P");
        let dest = match &self.user {
            Some(u) => format!("{u}@{}", self.host),
            None => self.host.clone(),
        };
        args.extend(["--".to_string(), dest]);
        Ok(CommandLine { program: "sftp".into(), args })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec(host: &str) -> SshSpec {
        SshSpec { host: host.into(), ..Default::default() }
    }

    #[test]
    fn builds_plain_and_full_commands() {
        let c = spec("example.org").ssh_command().unwrap();
        assert_eq!(c.argv(), ["ssh", "--", "example.org"]);
        let s = SshSpec {
            host: "10.0.0.5".into(),
            user: Some("bob".into()),
            port: Some(2222),
            identity_file: Some("/home/bob/my key".into()),
            proxy_jump: Some("jump@bastion:2200,other".into()),
            options: vec![("ServerAliveInterval".into(), "30".into())],
        };
        assert_eq!(
            s.ssh_command().unwrap().argv(),
            ["ssh", "-p", "2222", "-i", "/home/bob/my key", "-J", "jump@bastion:2200,other", "-o", "ServerAliveInterval=30", "-l", "bob", "--", "10.0.0.5"]
        );
        assert_eq!(
            s.sftp_command().unwrap().argv(),
            ["sftp", "-P", "2222", "-i", "/home/bob/my key", "-J", "jump@bastion:2200,other", "-o", "ServerAliveInterval=30", "--", "bob@10.0.0.5"]
        );
        assert!(s.ssh_command().unwrap().display().contains("'/home/bob/my key'"));
    }

    #[test]
    fn rejects_injection_attempts() {
        for h in ["-oProxyCommand=touch /tmp/x", "-oProxyCommand=x", "host;rm -rf /", "a b", "$(id)", "`id`", "h\nost", "a|b", "-p", "ssh://x@y", "a/b", ""] {
            assert!(spec(h).ssh_command().is_err(), "host accepted: {h:?}");
            assert!(spec(h).sftp_command().is_err());
        }
        for u in ["-oProxyCommand=x", "a@b", "x y", "u;id", ""] {
            let s = SshSpec { host: "h".into(), user: Some(u.into()), ..Default::default() };
            assert!(s.ssh_command().is_err(), "user accepted: {u:?}");
        }
        for j in ["-oProxyCommand=x", "a,-oProxyCommand=x", "h:0", "h;id", "u@-x", ""] {
            let s = SshSpec { host: "h".into(), proxy_jump: Some(j.into()), ..Default::default() };
            assert!(s.ssh_command().is_err(), "jump accepted: {j:?}");
        }
        for i in ["-oProxyCommand=x", "a\nb", ""] {
            let s = SshSpec { host: "h".into(), identity_file: Some(i.into()), ..Default::default() };
            assert!(s.ssh_command().is_err(), "key accepted: {i:?}");
        }
        for (k, v) in [("ProxyCommand", "x"), ("LocalCommand", "id"), ("PermitLocalCommand", "yes"), ("KnownHostsCommand", "x"), ("ServerAliveInterval", "30 -oProxyCommand=x"), ("ServerAliveInterval", "30=x"), ("Compression", "")] {
            let s = SshSpec { host: "h".into(), options: vec![(k.into(), v.into())], ..Default::default() };
            assert!(s.ssh_command().is_err(), "option accepted: {k}={v}");
        }
        assert!(SshSpec { host: "h".into(), port: Some(0), ..Default::default() }.ssh_command().is_err());
    }

    #[test]
    fn accepts_ipv6_and_zone() {
        assert!(spec("fe80::1%eth0").ssh_command().is_ok());
        assert!(validate_proxy_jump("fe80::1").is_ok());
        assert!(validate_proxy_jump("u@host:22").is_ok());
    }

    /// Re-reads the effective configuration with `ssh -G` (opens no connection) if ssh exists.
    #[test]
    fn ssh_g_agrees_with_built_command() {
        let Ok(out) = std::process::Command::new("ssh").arg("-V").output() else { return };
        let _ = out;
        let s = SshSpec { host: "example.invalid".into(), user: Some("bob".into()), port: Some(2201), ..Default::default() };
        let mut args = s.ssh_command().unwrap().args;
        args.insert(0, "-G".into());
        let o = std::process::Command::new("ssh").args(&args).output().unwrap();
        let t = String::from_utf8_lossy(&o.stdout);
        assert!(t.contains("\nport 2201\n") && t.contains("\nuser bob\n") && t.contains("hostname example.invalid\n"), "{t}");
        // A host "-oProxyCommand" never reaches ssh: rejected upstream.
        assert!(spec("-oProxyCommand=touch x").ssh_command().is_err());
    }
}
