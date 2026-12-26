//! Programs running under a pane's shell, read from `/proc` (Linux), libproc (macOS) or sysctl (FreeBSD).
//!
//! A pane that lives in the daemon has no local PTY on the application side, so the application
//! cannot ask for its foreground program; it asks for the command lines of the shell's
//! descendants instead (used to recognize an agent after a reattach).

use std::collections::HashMap;

/// Command lines (words joined by spaces) of every descendant of `pid`, children before grandchildren.
/// Empty if `/proc` is not available or `pid` has no child.
pub fn descendant_cmdlines(pid: u32) -> Vec<String> {
    let Some(children) = children_map() else { return Vec::new() };
    let mut out = Vec::new();
    let mut level = vec![pid];
    for _ in 0..8 {
        let mut next = Vec::new();
        for p in &level {
            for c in children.get(p).into_iter().flatten() {
                if let Some(cmd) = cmdline(*c) {
                    out.push(cmd);
                }
                next.push(*c);
            }
        }
        if next.is_empty() {
            break;
        }
        level = next;
    }
    out
}

#[cfg(not(any(target_os = "macos", target_os = "freebsd")))]
fn children_map() -> Option<HashMap<u32, Vec<u32>>> {
    let dir = std::fs::read_dir("/proc").ok()?;
    let mut children: HashMap<u32, Vec<u32>> = HashMap::new();
    for e in dir.flatten() {
        let Some(p) = e.file_name().to_str().and_then(|n| n.parse::<u32>().ok()) else { continue };
        if let Some(pp) = parent_of(p) {
            children.entry(pp).or_default().push(p);
        }
    }
    Some(children)
}

#[cfg(not(any(target_os = "macos", target_os = "freebsd")))]
fn parent_of(pid: u32) -> Option<u32> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    // `pid (comm) S ppid ...`: comm may contain spaces and parentheses, so cut after the last `)`.
    let after = &stat[stat.rfind(')')? + 1..];
    after.split_whitespace().nth(1)?.parse().ok()
}

#[cfg(not(any(target_os = "macos", target_os = "freebsd")))]
fn cmdline(pid: u32) -> Option<String> {
    let raw = std::fs::read(format!("/proc/{pid}/cmdline")).ok()?;
    let words: Vec<String> = raw.split(|b| *b == 0).filter(|w| !w.is_empty()).map(|w| String::from_utf8_lossy(w).into_owned()).collect();
    (!words.is_empty()).then(|| words.join(" "))
}

// macOS: no /proc. Every process and its parent come from libproc (`proc_listallpids`, `PROC_PIDTBSDINFO`), the command line
// from sysctl `KERN_PROCARGS2` (shared with termira-term).
#[cfg(target_os = "macos")]
fn children_map() -> Option<HashMap<u32, Vec<u32>>> {
    // SAFETY: a null buffer only asks for the number of processes.
    let n = unsafe { libc::proc_listallpids(std::ptr::null_mut(), 0) };
    if n <= 0 {
        return None;
    }
    let mut pids = vec![0 as libc::pid_t; n as usize + 64]; // room for processes started in between
    let bytes = (pids.len() * std::mem::size_of::<libc::pid_t>()) as libc::c_int;
    // SAFETY: the buffer is `bytes` long; the result is a number of pids.
    let n = unsafe { libc::proc_listallpids(pids.as_mut_ptr().cast(), bytes) };
    if n <= 0 {
        return None;
    }
    pids.truncate((n as usize).min(pids.len()));
    let mut children: HashMap<u32, Vec<u32>> = HashMap::new();
    for p in pids.into_iter().filter(|p| *p > 0) {
        // SAFETY: plain-data structure filled by proc_pidinfo, which is told its exact size.
        let mut info: libc::proc_bsdinfo = unsafe { std::mem::zeroed() };
        let size = std::mem::size_of::<libc::proc_bsdinfo>() as libc::c_int;
        let r = unsafe { libc::proc_pidinfo(p, libc::PROC_PIDTBSDINFO, 0, (&mut info as *mut libc::proc_bsdinfo).cast(), size) };
        if r == size {
            children.entry(info.pbi_ppid).or_default().push(p as u32);
        }
    }
    Some(children)
}

// FreeBSD: no /proc by default. Every process comes from sysctl `kern.proc.proc` (an array of `kinfo_proc` whose
// stride is `ki_structsize`), the command line from `kern.proc.args` (shared with termira-term).
#[cfg(target_os = "freebsd")]
fn children_map() -> Option<HashMap<u32, Vec<u32>>> {
    let mib = [libc::CTL_KERN, libc::KERN_PROC, libc::KERN_PROC_PROC, 0];
    let mut buf = Vec::new();
    for _ in 0..4 {
        let mut size: libc::size_t = 0;
        // SAFETY: first call only asks for the required size.
        if unsafe { libc::sysctl(mib.as_ptr(), 3, std::ptr::null_mut(), &mut size, std::ptr::null(), 0) } != 0 {
            return None;
        }
        size += size / 8; // room for processes started in between
        buf = vec![0u8; size];
        // SAFETY: the buffer is `size` bytes long.
        if unsafe { libc::sysctl(mib.as_ptr(), 3, buf.as_mut_ptr().cast(), &mut size, std::ptr::null(), 0) } == 0 {
            buf.truncate(size);
            break;
        }
        buf.clear();
    }
    let read_i32 = |b: &[u8], at: usize| b.get(at..at + 4).map(|v| i32::from_ne_bytes(v.try_into().unwrap()));
    let (pid_at, ppid_at) = (std::mem::offset_of!(libc::kinfo_proc, ki_pid), std::mem::offset_of!(libc::kinfo_proc, ki_ppid));
    let mut children: HashMap<u32, Vec<u32>> = HashMap::new();
    let mut rest = &buf[..];
    while let Some(stride) = read_i32(rest, 0).filter(|s| *s as usize > ppid_at + 4).map(|s| s as usize) {
        if let (Some(pid), Some(ppid)) = (read_i32(rest, pid_at), read_i32(rest, ppid_at)) {
            if pid > 0 && ppid >= 0 {
                children.entry(ppid as u32).or_default().push(pid as u32);
            }
        }
        rest = rest.get(stride..).unwrap_or_default();
    }
    (!children.is_empty()).then_some(children)
}

#[cfg(any(target_os = "macos", target_os = "freebsd"))]
fn cmdline(pid: u32) -> Option<String> {
    termira_term::pty::process_cmdline(pid as i32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_a_child_and_a_grandchild() {
        let mut c = std::process::Command::new("/bin/sh").args(["-c", "sleep 30 & wait"]).spawn().unwrap();
        let mut found = Vec::new();
        for _ in 0..100 {
            found = descendant_cmdlines(c.id());
            if found.iter().any(|l| is_sleep(l)) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        let _ = c.kill();
        let _ = c.wait();
        assert!(found.iter().any(|l| is_sleep(l)), "{found:?}");
    }

    /// `sleep 30`, or its form on systems where `sleep` is a script run by a multi-call binary
    /// (AlmaLinux, Rocky: `/usr/bin/coreutils --coreutils-prog-shebang=sleep /usr/bin/sleep 30`).
    fn is_sleep(l: &str) -> bool {
        l == "sleep 30" || l.ends_with("/sleep 30")
    }

    #[test]
    fn no_child_no_result() {
        assert!(descendant_cmdlines(u32::MAX - 1).is_empty());
    }
}
