//! Where a transfer is allowed to read and write: the home directory and the temporary directory, nothing else. Paths follow the
//! specification (UTF-8, `/` or `~/`, 255 bytes per component, 4096 in total); `..` is refused, and a symbolic link cannot escape
//! the allowed directories. Code written for termira (MIT).

use std::path::{Component, Path, PathBuf};

#[derive(Debug, Clone)]
pub struct Policy {
    home: PathBuf,
    roots: Vec<PathBuf>,
}

fn canonical_or_self(p: &Path) -> PathBuf {
    std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf())
}

impl Policy {
    /// `home`: home directory; `extra`: additional allowed directories (the temporary directory is always added).
    pub fn new(home: &Path, extra: &[PathBuf]) -> Policy {
        // Each root is kept as given and canonical: on macOS `$TMPDIR` (`/var/folders/…`) and `/tmp` are links into `/private`,
        // and a client names them by their usual path. The real parent is still checked against the canonical forms.
        let temp = std::env::temp_dir();
        let mut roots = Vec::new();
        for p in std::iter::once(home).chain(std::iter::once(temp.as_path())).chain(extra.iter().map(PathBuf::as_path)) {
            if p.is_absolute() {
                roots.push(p.to_path_buf());
            }
            roots.push(canonical_or_self(p));
        }
        roots.sort();
        roots.dedup();
        Policy { home: canonical_or_self(home), roots }
    }

    pub fn home(&self) -> &Path {
        &self.home
    }

    /// Specification path to a normalized absolute path (no disk access). `Err`: status text (`EINVAL:…`, `EPERM:…`).
    pub fn lexical(&self, name: &str) -> Result<PathBuf, String> {
        if name.len() > 4096 {
            return Err("EINVAL:path too long".into());
        }
        if name.contains('\0') {
            return Err("EINVAL:null character in the path".into());
        }
        let base = if name == "~" {
            return Ok(self.home.clone());
        } else if let Some(rest) = name.strip_prefix("~/") {
            (self.home.clone(), rest)
        } else if name.starts_with('/') {
            (PathBuf::from("/"), name)
        } else {
            return Err("EINVAL:the path must be absolute or start with ~/".into());
        };
        let mut out = base.0;
        for comp in base.1.split('/') {
            match comp {
                "" | "." => {}
                ".." => return Err("EPERM:`..` is not allowed in a path".into()),
                c if c.len() > 255 => return Err("EINVAL:path component too long".into()),
                c => out.push(c),
            }
        }
        if !out.components().all(|c| matches!(c, Component::RootDir | Component::Normal(_))) {
            return Err("EINVAL:invalid path".into());
        }
        Ok(out)
    }

    fn inside(&self, p: &Path) -> bool {
        self.roots.iter().any(|r| p.starts_with(r))
    }

    /// The deepest existing ancestor of `p`, canonical (links resolved).
    fn real_ancestor(p: &Path) -> Option<PathBuf> {
        let mut cur = Some(p);
        while let Some(c) = cur {
            if c.symlink_metadata().is_ok() {
                return std::fs::canonicalize(c).ok();
            }
            cur = c.parent();
        }
        None
    }

    /// Path to use for writing (the file itself may already exist, even as a link: it will be replaced, not followed).
    pub fn for_write(&self, name: &str) -> Result<PathBuf, String> {
        let p = self.lexical(name)?;
        if !self.inside(&p) {
            return Err(format!("EPERM:write outside the home directory and the temporary directory: {}", p.display()));
        }
        let parent = p.parent().ok_or("EINVAL:no parent directory")?;
        match Self::real_ancestor(parent) {
            Some(real) if self.inside(&real) => Ok(p),
            _ => Err("EPERM:the parent directory leaves the allowed directories (symbolic link)".into()),
        }
    }

    /// Path to use for reading (links are not followed: only the parent directory is resolved).
    pub fn for_read(&self, name: &str) -> Result<PathBuf, String> {
        let p = self.lexical(name)?;
        if !self.inside(&p) {
            return Err(format!("EPERM:read outside the home directory and the temporary directory: {}", p.display()));
        }
        let parent = p.parent().ok_or("EINVAL:no parent directory")?;
        match Self::real_ancestor(parent) {
            Some(real) if self.inside(&real) => Ok(p),
            _ => Err("EPERM:the parent directory leaves the allowed directories (symbolic link)".into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("trxfer-policy-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        std::fs::canonicalize(&d).unwrap()
    }

    #[test]
    fn chemins_de_la_specification() {
        let home = tmp("a");
        let p = Policy::new(&home, &[]);
        assert_eq!(p.lexical("~").unwrap(), home);
        assert_eq!(p.lexical("~/a/./b").unwrap(), home.join("a/b"));
        assert_eq!(p.lexical("/tmp//x").unwrap(), PathBuf::from("/tmp/x"));
        assert!(p.lexical("relatif/x").unwrap_err().starts_with("EINVAL"));
        assert!(p.lexical("~/../etc").unwrap_err().starts_with("EPERM"));
        assert!(p.lexical("/a/../b").unwrap_err().starts_with("EPERM"));
        assert!(p.lexical(&format!("~/{}", "x".repeat(256))).unwrap_err().starts_with("EINVAL"));
        assert!(p.lexical(&format!("/{}", "a/".repeat(2100))).unwrap_err().starts_with("EINVAL"));
        assert!(p.lexical("~/a\0b").unwrap_err().starts_with("EINVAL"));
        let _ = std::fs::remove_dir_all(home);
    }

    #[test]
    fn seuls_le_dossier_personnel_et_le_temporaire_sont_permis() {
        let home = tmp("b");
        let p = Policy::new(&home, &[]);
        assert!(p.for_write("~/ok/f.txt").is_ok());
        assert!(p.for_write("/etc/passwd").unwrap_err().starts_with("EPERM"));
        assert!(p.for_write("/usr/local/bin/x").unwrap_err().starts_with("EPERM"));
        assert!(p.for_read("/etc/passwd").unwrap_err().starts_with("EPERM"));
        assert!(p.for_write(&format!("{}/x", std::env::temp_dir().display())).is_ok());
        let _ = std::fs::remove_dir_all(home);
    }

    #[test]
    fn un_lien_symbolique_ne_fait_pas_sortir() {
        let home = tmp("c");
        let outside = tmp("c-out");
        // The "outside" directory is in /tmp: allowed. /usr is therefore used as a target outside the allowed directories.
        std::os::unix::fs::symlink("/usr", home.join("lien")).unwrap();
        let p = Policy::new(&home, &[]);
        assert!(p.for_write("~/lien/x").unwrap_err().starts_with("EPERM"), "write through a link to /usr");
        assert!(p.for_read("~/lien/x").unwrap_err().starts_with("EPERM"));
        // The link itself may be replaced (it is not opened).
        assert!(p.for_write("~/lien").is_ok());
        let _ = std::fs::remove_dir_all(home);
        let _ = std::fs::remove_dir_all(outside);
    }
}
