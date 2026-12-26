//! Keyboard libraries the window system needs, checked before winit starts: winit loads libxkbcommon (and libxkbcommon-x11 on
//! X11) at run time and panics when they are missing, which leaves the user with a backtrace instead of a package name.

/// (library, Debian/Ubuntu package, Fedora/Arch package).
const XKB: (&str, &str, &str) = ("libxkbcommon.so.0", "libxkbcommon0", "libxkbcommon");
const XKB_X11: (&str, &str, &str) = ("libxkbcommon-x11.so.0", "libxkbcommon-x11-0", "libxkbcommon-x11");

/// Libraries needed for the session described by `wayland` / `x11` (is the variable set?): Wayland first, as winit does.
fn needed(wayland: bool, x11: bool) -> Vec<(&'static str, &'static str, &'static str)> {
    match (wayland, x11) {
        (true, _) => vec![XKB],
        (false, true) => vec![XKB, XKB_X11],
        (false, false) => Vec::new(),
    }
}

/// Message for the missing ones, `None` when everything can be loaded. `loads` says whether a library can be opened.
fn report(wayland: bool, x11: bool, loads: impl Fn(&str) -> bool) -> Option<String> {
    let missing: Vec<_> = needed(wayland, x11).into_iter().filter(|(lib, ..)| !loads(lib)).collect();
    if missing.is_empty() {
        return None;
    }
    let libs = missing.iter().map(|m| m.0).collect::<Vec<_>>().join(", ");
    let deb = missing.iter().map(|m| m.1).collect::<Vec<_>>().join(" ");
    let rpm = missing.iter().map(|m| m.2).collect::<Vec<_>>().join(" ");
    Some(format!("cannot open the window: {libs} not found; install {deb} (Debian, Ubuntu) or {rpm} (Fedora, Arch)"))
}

fn can_load(lib: &str) -> bool {
    let Ok(name) = std::ffi::CString::new(lib) else { return false };
    // SAFETY: `dlopen` with a valid C string; the handle is closed at once (the library stays loaded if winit holds it).
    unsafe {
        let h = libc::dlopen(name.as_ptr(), libc::RTLD_LAZY | libc::RTLD_LOCAL);
        if h.is_null() {
            return false;
        }
        libc::dlclose(h);
    }
    true
}

/// `Some(message)` when the window system cannot start for lack of a keyboard library.
pub fn missing() -> Option<String> {
    let set = |v: &str| std::env::var_os(v).is_some_and(|s| !s.is_empty());
    report(set("WAYLAND_DISPLAY") || set("WAYLAND_SOCKET"), set("DISPLAY"), can_load)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn x11_needs_the_x11_keyboard_library() {
        let m = report(false, true, |l| l == "libxkbcommon.so.0").unwrap();
        assert!(m.contains("libxkbcommon-x11.so.0 not found"), "{m}");
        assert!(m.contains("libxkbcommon-x11-0 (Debian, Ubuntu)"), "{m}");
        assert!(!m.contains("libxkbcommon.so.0"), "{m}");
        assert_eq!(report(false, true, |_| true), None);
    }

    #[test]
    fn wayland_needs_only_libxkbcommon() {
        assert_eq!(report(true, true, |l| l == "libxkbcommon.so.0"), None);
        assert!(report(true, false, |_| false).unwrap().contains("libxkbcommon0"));
        assert_eq!(report(false, false, |_| false), None);
    }

    #[test]
    fn libc_is_loadable() {
        // The C library under its file name: glibc, musl (Alpine; the binary must be dynamically linked) or FreeBSD.
        let libc = if cfg!(target_env = "musl") {
            format!("libc.musl-{}.so.1", std::env::consts::ARCH)
        } else if cfg!(target_os = "freebsd") {
            "libc.so.7".into()
        } else {
            "libc.so.6".into()
        };
        assert!(can_load(&libc), "{libc}");
        assert!(!can_load("libtermira-does-not-exist.so.9"));
    }
}
