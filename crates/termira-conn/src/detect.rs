//! Serial-port detection: `/dev/ttyUSB*`, `/dev/ttyACM*`, `/dev/ttyS*` (only real UARTs,
//! from `/sys/class/tty/<n>/type` ≠ 0) and stable links under `/dev/serial/by-id`.

use std::path::{Path, PathBuf};

/// A detected port.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DetectedPort {
    /// Path of the device node (`/dev/ttyUSB0`).
    pub path: PathBuf,
    /// Stable link `/dev/serial/by-id/...` pointing at this node, if one exists.
    pub by_id: Option<PathBuf>,
}

/// Detects the machine's ports (standard roots).
pub fn detect_ports() -> Vec<DetectedPort> {
    detect_in(Path::new("/dev"), Path::new("/sys/class/tty"))
}

/// Parameterized variant (`/dev` and sysfs roots), used by the tests.
pub fn detect_in(dev: &Path, sys_tty: &Path) -> Vec<DetectedPort> {
    let mut out: Vec<DetectedPort> = Vec::new();
    if let Ok(rd) = std::fs::read_dir(dev) {
        let mut names: Vec<String> = rd.flatten().filter_map(|e| e.file_name().into_string().ok()).collect();
        names.sort_by_key(|a| natural_key(a));
        for n in names {
            let usb = n.starts_with("ttyUSB") || n.starts_with("ttyACM");
            let uart = n.starts_with("ttyS") && n[4..].chars().all(|c| c.is_ascii_digit()) && n.len() > 4;
            if usb || (uart && is_real_uart(sys_tty, &n)) {
                out.push(DetectedPort { path: dev.join(&n), by_id: None });
            }
        }
    }
    if let Ok(rd) = std::fs::read_dir(dev.join("serial/by-id")) {
        let mut links: Vec<PathBuf> = rd.flatten().map(|e| e.path()).collect();
        links.sort();
        for l in links {
            let Ok(target) = std::fs::canonicalize(&l) else { continue };
            match out.iter_mut().find(|p| std::fs::canonicalize(&p.path).ok().as_deref() == Some(target.as_path())) {
                Some(p) => {
                    if p.by_id.is_none() {
                        p.by_id = Some(l);
                    }
                }
                None => out.push(DetectedPort { path: target, by_id: Some(l) }),
            }
        }
    }
    out
}

/// A `ttyS*` is a real UART if sysfs reports a non-zero type; without a `type` file, it is
/// excluded (the case of phantom `ttyS` devices).
fn is_real_uart(sys_tty: &Path, name: &str) -> bool {
    std::fs::read_to_string(sys_tty.join(name).join("type"))
        .ok()
        .and_then(|s| s.trim().parse::<u32>().ok())
        .is_some_and(|t| t != 0)
}

/// "Natural" sort key: prefix then number (ttyUSB2 before ttyUSB10).
fn natural_key(n: &str) -> (String, u32) {
    let i = n.find(|c: char| c.is_ascii_digit()).unwrap_or(n.len());
    (n[..i].to_string(), n[i..].parse().unwrap_or(0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_nodes_and_filters_fake_uarts() {
        let root = std::env::temp_dir().join(format!("trconn-detect-{}", std::process::id()));
        let (dev, sys) = (root.join("dev"), root.join("sys"));
        for n in ["ttyUSB10", "ttyUSB2", "ttyACM0", "ttyS0", "ttyS1", "tty0", "null"] {
            std::fs::create_dir_all(&dev).unwrap();
            std::fs::write(dev.join(n), "").unwrap();
        }
        std::fs::create_dir_all(sys.join("ttyS0")).unwrap();
        std::fs::write(sys.join("ttyS0/type"), "0\n").unwrap();
        std::fs::create_dir_all(sys.join("ttyS1")).unwrap();
        std::fs::write(sys.join("ttyS1/type"), "4\n").unwrap();
        std::fs::create_dir_all(dev.join("serial/by-id")).unwrap();
        std::os::unix::fs::symlink(dev.join("ttyACM0"), dev.join("serial/by-id/usb-Foo_Bar-if00")).unwrap();
        let names: Vec<String> = detect_in(&dev, &sys).iter().map(|p| p.path.file_name().unwrap().to_string_lossy().into()).collect();
        assert_eq!(names, ["ttyACM0", "ttyS1", "ttyUSB2", "ttyUSB10"]);
        let found = detect_in(&dev, &sys);
        assert!(found[0].by_id.as_ref().unwrap().ends_with("usb-Foo_Bar-if00"));
        let _ = std::fs::remove_dir_all(&root);
    }
}
