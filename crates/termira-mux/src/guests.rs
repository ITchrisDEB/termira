//! Guests the host already approved: which certificate fingerprint went with which name.
//!
//! One line per approved guest in `tls/guests`: `SHA256:aa:bb:... <TAB> name <TAB> first seen (unix time)`. It only
//! feeds the consent prompt (the host sees "known guest", "new key" or a warning when a known name shows up with another
//! key): it never approves anything by itself, the host still answers every prompt.

use std::io::{self, Write};
use std::path::{Path, PathBuf};

/// The guest list of a TLS directory.
pub fn guests_path(dir: &Path) -> PathBuf {
    dir.join("guests")
}

fn clean(s: &str) -> String {
    s.chars().filter(|c| !c.is_control()).collect()
}

/// `(fingerprint, name)` pairs; a missing file is an empty list.
pub fn load(file: &Path) -> io::Result<Vec<(String, String)>> {
    let text = match std::fs::read_to_string(file) {
        Ok(t) => t,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(vec![]),
        Err(e) => return Err(e),
    };
    Ok(text
        .lines()
        .filter_map(|l| {
            let mut f = l.split('\t');
            let fp = f.next()?.trim();
            let name = f.next().unwrap_or("").trim();
            (!fp.is_empty()).then(|| (fp.to_string(), name.to_string()))
        })
        .collect())
}

/// What the host should know about a guest that asks to join.
pub fn note_for(known: &[(String, String)], fingerprint: &str, name: &str) -> String {
    if fingerprint.is_empty() {
        return "no certificate: the name is self-declared and proves nothing".into();
    }
    let name = clean(name);
    let same_key: Vec<&str> = known.iter().filter(|(f, _)| f == fingerprint).map(|(_, n)| n.as_str()).collect();
    if same_key.contains(&name.as_str()) {
        return "known guest (this key was approved under this name before)".into();
    }
    if let Some(prev) = same_key.first() {
        return format!("known key, approved before as \"{prev}\"");
    }
    if known.iter().any(|(f, n)| n == &name && f != fingerprint) {
        return format!("WARNING: the name \"{name}\" was approved before for a different key: this may be someone else");
    }
    "new guest key (never approved before)".into()
}

/// Remembers an approved guest (once per key and name).
pub fn remember(file: &Path, fingerprint: &str, name: &str, now: u64) -> io::Result<()> {
    if fingerprint.is_empty() {
        return Ok(());
    }
    let name = clean(name);
    if load(file)?.iter().any(|(f, n)| f == fingerprint && n == &name) {
        return Ok(());
    }
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut f = std::fs::OpenOptions::new().create(true).append(true).open(file)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = f.set_permissions(std::fs::Permissions::from_mode(0o600));
    }
    writeln!(f, "{fingerprint}\t{name}\t{now}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notes_cover_the_four_cases() {
        let known = vec![("SHA256:aa".to_string(), "alice".to_string())];
        assert!(note_for(&known, "", "alice").starts_with("no certificate"));
        assert!(note_for(&known, "SHA256:aa", "alice").starts_with("known guest"));
        assert!(note_for(&known, "SHA256:aa", "ally").starts_with("known key"));
        assert!(note_for(&known, "SHA256:bb", "alice").starts_with("WARNING"));
        assert!(note_for(&known, "SHA256:cc", "bob").starts_with("new guest key"));
    }

    #[test]
    fn remember_writes_each_pair_once() {
        let dir = std::env::temp_dir().join(format!("termira-guests-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let f = guests_path(&dir);
        remember(&f, "SHA256:aa", "al\x1b[31mice", 1).unwrap();
        // Control characters are dropped from the stored name; the same pair is never written twice.
        remember(&f, "SHA256:aa", "al[31mice", 2).unwrap();
        remember(&f, "", "x", 3).unwrap();
        assert_eq!(load(&f).unwrap(), vec![("SHA256:aa".to_string(), "al[31mice".to_string())]);
        remember(&f, "SHA256:aa", "other", 4).unwrap();
        assert_eq!(load(&f).unwrap().len(), 2);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
