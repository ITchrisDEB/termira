//! Reading of `~/.ssh/config` (ssh_config(5)): `Host`, `HostName`, `User`, `Port`,
//! `IdentityFile`, `ProxyJump`, `Include` with wildcards.
//!
//! Rules applied (from the installed manual page): keywords are case-insensitive,
//! values are case-sensitive, the separator is a space or a single `=`, `#` comments are outside
//! quotes, the first value obtained wins (except `IdentityFile`, which accumulates), patterns `*` `?`
//! and negation `!`, `Include` relative to `~/.ssh`, `~` expanded, files sorted lexically.
//!
//! Not supported: `Match` blocks (ignored: their directives are never applied),
//! `%…` tokens other than `%h`/`%%` in `HostName`, environment variables `${VAR}`
//! in `Include`.

use std::path::{Path, PathBuf};

use crate::glob::{glob_match, glob_paths};

/// Maximum depth of nested `Include` (this crate's choice, against loops).
const MAX_DEPTH: usize = 16;

#[derive(Debug, Default, Clone)]
struct Block {
    patterns: Vec<String>,
    /// `true` for a `Match` block (never applied).
    skip: bool,
    entries: Vec<(String, String)>,
}

/// SSH configuration as read (blocks in file order, `Include` already flattened).
#[derive(Debug, Default, Clone)]
pub struct SshConfig {
    blocks: Vec<Block>,
}

/// Effective settings of an alias after the precedence rules are applied.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ResolvedHost {
    pub alias: String,
    pub hostname: Option<String>,
    pub user: Option<String>,
    pub port: Option<u16>,
    pub identity_files: Vec<String>,
    pub proxy_jump: Option<String>,
}

/// Splits `texte` into words (double quotes, `#` comments outside quotes).
fn words(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let (mut quoted, mut any) = (false, false);
    for c in s.chars() {
        match c {
            '"' => {
                quoted = !quoted;
                any = true;
            }
            '#' if !quoted => break,
            c if c.is_whitespace() && !quoted => {
                if any {
                    out.push(std::mem::take(&mut cur));
                    any = false;
                }
            }
            c => {
                cur.push(c);
                any = true;
            }
        }
    }
    if any {
        out.push(cur);
    }
    out
}

/// Separates keyword and value (space or a single `=`).
fn split_keyword(line: &str) -> Option<(String, String)> {
    let line = line.trim();
    if line.is_empty() || line.starts_with('#') {
        return None;
    }
    let end = line.find(|c: char| c.is_whitespace() || c == '=').unwrap_or(line.len());
    let key = line[..end].to_ascii_lowercase();
    let mut rest = line[end..].trim_start();
    if let Some(r) = rest.strip_prefix('=') {
        rest = r.trim_start();
    }
    Some((key, rest.to_string()))
}

fn expand_tilde(p: &str, home: &Path) -> PathBuf {
    match p.strip_prefix("~/") {
        Some(r) => home.join(r),
        None if p == "~" => home.to_path_buf(),
        None => PathBuf::from(p),
    }
}

impl SshConfig {
    /// Reads `~/.ssh/config` from `home` (missing file: empty configuration).
    pub fn load_user(home: &Path) -> SshConfig {
        let path = home.join(".ssh/config");
        match std::fs::read_to_string(&path) {
            Ok(t) => SshConfig::parse(&t, &home.join(".ssh"), home),
            Err(_) => SshConfig::default(),
        }
    }

    /// Parses `text`; `base` is used for relative `Include`, `home` for expanding `~`.
    pub fn parse(text: &str, base: &Path, home: &Path) -> SshConfig {
        let mut cfg = SshConfig { blocks: vec![Block { patterns: vec!["*".into()], ..Default::default() }] };
        let mut cur = 0usize;
        cfg.feed(text, base, home, 0, &mut cur);
        cfg
    }

    fn feed(&mut self, text: &str, base: &Path, home: &Path, depth: usize, cur: &mut usize) {
        for line in text.lines() {
            let Some((key, value)) = split_keyword(line) else { continue };
            match key.as_str() {
                "host" => {
                    self.blocks.push(Block { patterns: words(&value), ..Default::default() });
                    *cur = self.blocks.len() - 1;
                }
                "match" => {
                    self.blocks.push(Block { skip: true, ..Default::default() });
                    *cur = self.blocks.len() - 1;
                }
                "include" => {
                    if depth >= MAX_DEPTH {
                        continue;
                    }
                    // The current block is restored after the included file.
                    let saved = *cur;
                    for pat in words(&value) {
                        let p = expand_tilde(&pat, home);
                        let p = if p.is_absolute() { p } else { base.join(p) };
                        for file in glob_paths(&p) {
                            if let Ok(t) = std::fs::read_to_string(&file) {
                                self.feed(&t, base, home, depth + 1, cur);
                            }
                        }
                    }
                    *cur = saved;
                }
                _ => {
                    let v = words(&value);
                    if let Some(first) = v.first() {
                        self.blocks[*cur].entries.push((key, first.clone()));
                    }
                }
            }
        }
    }

    /// Concrete aliases declared by `Host` (without `* ? !`), in file order, without duplicates.
    pub fn aliases(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for b in self.blocks.iter().filter(|b| !b.skip) {
            for p in &b.patterns {
                if !p.contains(['*', '?', '!']) && !out.contains(p) {
                    out.push(p.clone());
                }
            }
        }
        out
    }

    fn applies(b: &Block, alias: &str) -> bool {
        if b.skip {
            return false;
        }
        let mut positive = false;
        for p in &b.patterns {
            match p.strip_prefix('!') {
                Some(n) if glob_match(n, alias, false) => return false,
                Some(_) => {}
                None => positive |= glob_match(p, alias, false),
            }
        }
        positive
    }

    /// Effective settings of `alias`: first value wins, `IdentityFile` accumulates.
    pub fn resolve(&self, alias: &str) -> ResolvedHost {
        let mut r = ResolvedHost { alias: alias.to_string(), ..Default::default() };
        for b in self.blocks.iter().filter(|b| Self::applies(b, alias)) {
            for (k, v) in &b.entries {
                match k.as_str() {
                    "hostname" if r.hostname.is_none() => r.hostname = Some(subst_host(v, alias)),
                    "user" if r.user.is_none() => r.user = Some(v.clone()),
                    "port" if r.port.is_none() => r.port = v.parse().ok().filter(|&p| p != 0),
                    "proxyjump" if r.proxy_jump.is_none() => r.proxy_jump = Some(v.clone()),
                    "identityfile" if v != "none" && !r.identity_files.contains(v) => r.identity_files.push(v.clone()),
                    _ => {}
                }
            }
        }
        // `ProxyJump none` disables the option.
        if r.proxy_jump.as_deref() == Some("none") {
            r.proxy_jump = None;
        }
        r
    }

    /// Effective settings of every concrete alias.
    pub fn resolve_all(&self) -> Vec<ResolvedHost> {
        self.aliases().iter().map(|a| self.resolve(a)).collect()
    }
}

/// `%h` -> alias, `%%` -> `%` (the only tokens the manual page gives for `Hostname`).
fn subst_host(v: &str, alias: &str) -> String {
    v.replace("%%", "\u{0}").replace("%h", alias).replace('\u{0}', "%")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(t: &str) -> SshConfig {
        SshConfig::parse(t, Path::new("/nonexistent/.ssh"), Path::new("/nonexistent"))
    }

    #[test]
    fn precedence_first_value_wins_and_identity_accumulates() {
        let c = parse(
            "# comment\nHost web\n  HostName 10.0.0.1 # end of line\n  User alice\n  IdentityFile ~/.ssh/a\nHost web db\n  User zed\n  Port=2200\n  IdentityFile \"~/.ssh/b c\"\nHost *\n  User default\n  Port 22\n  ProxyJump none\n",
        );
        let w = c.resolve("web");
        assert_eq!(w.hostname.as_deref(), Some("10.0.0.1"));
        assert_eq!(w.user.as_deref(), Some("alice"));
        assert_eq!(w.port, Some(2200));
        assert_eq!(w.identity_files, ["~/.ssh/a", "~/.ssh/b c"]);
        assert_eq!(w.proxy_jump, None);
        let d = c.resolve("db");
        assert_eq!(d.user.as_deref(), Some("zed"));
        assert_eq!(c.aliases(), ["web", "db"]);
    }

    #[test]
    fn patterns_negation_and_match_blocks() {
        let c = parse("Host *.example.com !secret.example.com\n  User corp\nMatch host x\n  User never\nHost real.example.com secret.example.com\n  HostName %h.internal\n");
        assert_eq!(c.resolve("real.example.com").user.as_deref(), Some("corp"));
        assert_eq!(c.resolve("secret.example.com").user, None);
        assert_eq!(c.resolve("real.example.com").hostname.as_deref(), Some("real.example.com.internal"));
        assert_eq!(c.aliases(), ["real.example.com", "secret.example.com"]);
    }

    #[test]
    fn global_directives_before_any_host_apply_to_all() {
        let c = parse("User everyone\nHost a\n  HostName h\n");
        assert_eq!(c.resolve("a").user.as_deref(), Some("everyone"));
    }

    #[test]
    fn include_with_wildcards_relative_and_inside_host() {
        let root = std::env::temp_dir().join(format!("trconn-inc-{}", std::process::id()));
        let ssh = root.join(".ssh");
        std::fs::create_dir_all(ssh.join("conf.d")).unwrap();
        std::fs::write(ssh.join("conf.d/10-b.conf"), "Host b\n  HostName b.example\n").unwrap();
        std::fs::write(ssh.join("conf.d/05-a.conf"), "Host a\n  HostName a.example\n").unwrap();
        std::fs::write(ssh.join("conf.d/note.txt"), "Host ignored\n").unwrap();
        std::fs::write(ssh.join("inner"), "User viahost\nPort 2022\n").unwrap();
        std::fs::write(ssh.join("config"), "Include conf.d/*.conf\nHost c\n  Include inner\nHost d\n  HostName d.example\n").unwrap();
        let c = SshConfig::load_user(&root);
        assert_eq!(c.aliases(), ["a", "b", "c", "d"]);
        assert_eq!(c.resolve("c").user.as_deref(), Some("viahost"));
        assert_eq!(c.resolve("c").port, Some(2022));
        assert_eq!(c.resolve("d").user, None, "the include does not leak into the next block");
        // Include loop: stops at the maximum depth.
        std::fs::write(ssh.join("config"), "Include config\nHost loop\n").unwrap();
        assert_eq!(SshConfig::load_user(&root).aliases(), ["loop"]);
        let _ = std::fs::remove_dir_all(&root);
    }
}
