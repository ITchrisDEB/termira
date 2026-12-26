//! `{git_branch}` of the templates: the branch of the directory of a pane, read from `.git/HEAD` without running `git`.
//!
//! The file is read on a background thread: a directory on a slow or hung file system (NFS, sshfs, a sleeping disk) must never
//! freeze the window. Until the answer arrives the last known value (or nothing) is shown. Its content comes from whatever
//! repository the user entered, so it is treated like a title written by a program: bounded and cleaned.

use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::{Duration, Instant};

/// Largest `HEAD` (or `.git` file) read; a real one is about 50 bytes.
const MAX_FILE: u64 = 4096;
/// Parent directories climbed at most when looking for `.git`.
const MAX_DEPTH: usize = 64;
/// A value is asked again at most this often for the same directory.
const REFRESH: Duration = Duration::from_secs(2);
/// Longest branch shown, in characters.
const MAX_NAME: usize = 128;

/// Branch named by the content of a `HEAD` file: `ref: refs/heads/main` → `main`, another ref → its path after `refs/`, a
/// detached commit → its first 8 characters. `None` for anything else.
pub fn parse_head(content: &str) -> Option<String> {
    let line = content.lines().next()?.trim();
    let name = if let Some(r) = line.strip_prefix("ref:") {
        let r = r.trim();
        r.strip_prefix("refs/heads/").or_else(|| r.strip_prefix("refs/")).unwrap_or(r).to_string()
    } else if line.len() >= 8 && line.bytes().all(|b| b.is_ascii_hexdigit()) {
        line[..8].to_string()
    } else {
        return None;
    };
    let name: String = termira_config::template::clean(&name).chars().take(MAX_NAME).collect();
    (!name.is_empty()).then_some(name)
}

/// Content of a regular file (never a symbolic link), when it is small.
fn read_small(path: &Path) -> Option<String> {
    let meta = std::fs::symlink_metadata(path).ok()?;
    if !meta.file_type().is_file() || meta.len() > MAX_FILE {
        return None;
    }
    let mut s = String::new();
    std::fs::File::open(path).ok()?.take(MAX_FILE).read_to_string(&mut s).ok()?;
    Some(s)
}

/// The `HEAD` file of the repository containing `dir`: `.git/HEAD`, or for a worktree or submodule a `.git` file whose
/// `gitdir:` line points to the real directory. A `.git` that is a symbolic link is not followed.
pub fn head_file(dir: &Path) -> Option<PathBuf> {
    let mut d = Some(dir);
    for _ in 0..MAX_DEPTH {
        let here = d?;
        let git = here.join(".git");
        if let Ok(meta) = std::fs::symlink_metadata(&git) {
            if meta.is_dir() {
                return Some(git.join("HEAD"));
            }
            if meta.file_type().is_file() {
                let target = read_small(&git)?.lines().find_map(|l| l.strip_prefix("gitdir:").map(|t| t.trim().to_string()))?;
                let target = PathBuf::from(target);
                let target = if target.is_absolute() { target } else { here.join(target) };
                return Some(target.join("HEAD"));
            }
            return None;
        }
        d = here.parent();
    }
    None
}

/// Branch of the repository containing `dir`, or `None` outside a repository. Blocking: call it off the UI thread.
pub fn branch_of(dir: &Path) -> Option<String> {
    parse_head(&read_small(&head_file(dir)?)?)
}

struct Entry {
    value: Option<String>,
    asked: Option<Instant>,
    pending: bool,
}

/// Cached branches per directory, filled by a background thread; `wake` is called when an answer arrives (to redraw).
pub struct GitBranches {
    cache: HashMap<PathBuf, Entry>,
    ask: Option<mpsc::Sender<PathBuf>>,
    answers: Option<mpsc::Receiver<(PathBuf, Option<String>)>>,
    wake: Option<Box<dyn Fn() + Send + Sync>>,
}

impl GitBranches {
    pub fn new(wake: impl Fn() + Send + Sync + 'static) -> Self {
        GitBranches { cache: HashMap::new(), ask: None, answers: None, wake: Some(Box::new(wake)) }
    }

    fn worker(&mut self) -> Option<&mpsc::Sender<PathBuf>> {
        if self.ask.is_none() {
            let (ask_tx, ask_rx) = mpsc::channel::<PathBuf>();
            let (ans_tx, ans_rx) = mpsc::channel();
            let wake = self.wake.take()?;
            let spawned = std::thread::Builder::new().name("termira-git".into()).spawn(move || {
                for dir in ask_rx {
                    let b = branch_of(&dir);
                    if ans_tx.send((dir, b)).is_err() {
                        return;
                    }
                    wake();
                }
            });
            if spawned.is_err() {
                return None;
            }
            self.ask = Some(ask_tx);
            self.answers = Some(ans_rx);
        }
        self.ask.as_ref()
    }

    /// Takes in the answers that arrived; true if a shown value changed.
    pub fn collect(&mut self) -> bool {
        let Some(rx) = &self.answers else { return false };
        let mut changed = false;
        while let Ok((dir, value)) = rx.try_recv() {
            let e = self.cache.entry(dir).or_insert(Entry { value: None, asked: None, pending: false });
            e.pending = false;
            changed |= e.value != value;
            e.value = value;
        }
        changed
    }

    /// Branch of `dir` as last known (never blocks); asks the background thread again when the value is older than 2 s.
    pub fn get(&mut self, dir: &Path, now: Instant) -> Option<String> {
        let stale = match self.cache.get(dir) {
            Some(e) => !e.pending && e.asked.is_none_or(|t| now.duration_since(t) >= REFRESH),
            None => true,
        };
        if stale {
            let sent = self.worker().is_some_and(|tx| tx.send(dir.to_path_buf()).is_ok());
            let e = self.cache.entry(dir.to_path_buf()).or_insert(Entry { value: None, asked: None, pending: false });
            e.asked = Some(now);
            e.pending = sent;
        }
        if self.cache.len() > 256 {
            self.cache.retain(|_, e| e.asked.is_some_and(|t| now.duration_since(t) < REFRESH * 30));
        }
        self.cache.get(dir).and_then(|e| e.value.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("termira-git-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn parses_heads() {
        assert_eq!(parse_head("ref: refs/heads/main\n").as_deref(), Some("main"));
        assert_eq!(parse_head("ref: refs/heads/feature/x").as_deref(), Some("feature/x"));
        assert_eq!(parse_head("ref: refs/remotes/origin/dev").as_deref(), Some("remotes/origin/dev"));
        assert_eq!(parse_head("0123456789abcdef0123456789abcdef01234567\n").as_deref(), Some("01234567"));
        assert_eq!(parse_head("garbage"), None);
        assert_eq!(parse_head(""), None);
        assert_eq!(parse_head("ref: "), None);
        assert_eq!(parse_head("ref: refs/heads/a\u{202E}b\x1b[31mc").as_deref(), Some("ab[31mc"), "hostile characters removed");
        assert_eq!(parse_head(&format!("ref: refs/heads/{}", "x".repeat(1000))).map(|s| s.len()), Some(MAX_NAME));
    }

    #[test]
    fn finds_the_repository_from_a_subdirectory() {
        let d = tmp("sub");
        std::fs::create_dir_all(d.join(".git")).unwrap();
        std::fs::write(d.join(".git/HEAD"), "ref: refs/heads/dev\n").unwrap();
        std::fs::create_dir_all(d.join("a/b")).unwrap();
        assert_eq!(branch_of(&d.join("a/b")).as_deref(), Some("dev"));
        assert_eq!(branch_of(&d).as_deref(), Some("dev"));
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn worktree_file_and_detached_head() {
        let d = tmp("wt");
        std::fs::create_dir_all(d.join("real/worktrees/w")).unwrap();
        std::fs::write(d.join("real/worktrees/w/HEAD"), "89abcdef0123456789abcdef0123456789abcdef").unwrap();
        std::fs::create_dir_all(d.join("w")).unwrap();
        std::fs::write(d.join("w/.git"), "gitdir: ../real/worktrees/w\n").unwrap();
        assert_eq!(branch_of(&d.join("w")).as_deref(), Some("89abcdef"));
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn no_repository_big_file_and_links_give_nothing() {
        let d = tmp("none");
        assert_eq!(branch_of(&d), None, "no .git here nor above in the temporary directory");
        std::fs::create_dir_all(d.join("big/.git")).unwrap();
        std::fs::write(d.join("big/.git/HEAD"), format!("ref: refs/heads/{}", "x".repeat(10_000))).unwrap();
        assert_eq!(branch_of(&d.join("big")), None, "HEAD larger than 4 KiB is not read");
        #[cfg(unix)]
        {
            std::fs::create_dir_all(d.join("target/.git")).unwrap();
            std::fs::write(d.join("target/.git/HEAD"), "ref: refs/heads/secret\n").unwrap();
            std::fs::create_dir_all(d.join("link")).unwrap();
            std::os::unix::fs::symlink(d.join("target/.git"), d.join("link/.git")).unwrap();
            assert_eq!(branch_of(&d.join("link")), None, "a .git symbolic link is not followed");
            std::fs::create_dir_all(d.join("headlink/.git")).unwrap();
            std::os::unix::fs::symlink(d.join("target/.git/HEAD"), d.join("headlink/.git/HEAD")).unwrap();
            assert_eq!(branch_of(&d.join("headlink")), None, "a HEAD symbolic link is not followed");
        }
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn cache_answers_in_the_background_and_never_blocks() {
        let d = tmp("cache");
        std::fs::create_dir_all(d.join(".git")).unwrap();
        std::fs::write(d.join(".git/HEAD"), "ref: refs/heads/one\n").unwrap();
        let wakes = Arc::new(AtomicUsize::new(0));
        let w = wakes.clone();
        let mut g = GitBranches::new(move || {
            w.fetch_add(1, Ordering::SeqCst);
        });
        let t0 = Instant::now();
        assert_eq!(g.get(&d, t0), None, "first call returns at once, before the answer");
        let deadline = Instant::now() + Duration::from_secs(5);
        while !g.collect() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(g.get(&d, t0), Some("one".into()));
        assert!(wakes.load(Ordering::SeqCst) >= 1);
        // Within 2 s the cached value is kept, even if the file changed; after, it is asked again.
        std::fs::write(d.join(".git/HEAD"), "ref: refs/heads/two\n").unwrap();
        assert_eq!(g.get(&d, t0 + Duration::from_secs(1)), Some("one".into()));
        assert_eq!(g.get(&d, t0 + Duration::from_secs(3)), Some("one".into()), "old value shown while the new one is read");
        let deadline = Instant::now() + Duration::from_secs(5);
        while !g.collect() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(g.get(&d, t0 + Duration::from_secs(3)), Some("two".into()));
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn a_hung_lookup_does_not_block_the_caller() {
        // A FIFO named HEAD would block a reader forever; it is not a regular file, so it is never opened.
        #[cfg(unix)]
        {
            let d = tmp("fifo");
            std::fs::create_dir_all(d.join(".git")).unwrap();
            let p = std::ffi::CString::new(d.join(".git/HEAD").to_str().unwrap()).unwrap();
            // SAFETY: plain mkfifo on a path we own.
            assert_eq!(unsafe { libc::mkfifo(p.as_ptr(), 0o600) }, 0);
            let t = Instant::now();
            assert_eq!(branch_of(&d), None);
            assert!(t.elapsed() < Duration::from_secs(1));
            std::fs::remove_dir_all(&d).unwrap();
        }
        // And the UI side never waits for the thread: with a pending request, `get` returns at once.
        let mut g = GitBranches::new(|| {});
        let t = Instant::now();
        for i in 0..100 {
            let _ = g.get(Path::new(&format!("/nonexistent/{i}")), Instant::now());
        }
        assert!(t.elapsed() < Duration::from_millis(500));
    }
}
