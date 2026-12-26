//! Screenshots of the application with no real screen: a virtual KWin in an isolated D-Bus session, so
//! independent of the lock, the screensaver, and the user's display. Nothing is sent to the real session.
//!
//! Usage: `cargo run -p xtask -- shot PREFIX [--bin PATH] [--config FILE] [--size LxH] [--env K=V]... [--] [APPLICATION ARGS] -- STEPS...`
//! Steps: `wait:SECONDS`, `msg:ARG|ARG|…` (`termira msg` command, arguments separated by `|`), `shot:NAME` (writes PREFIX-NAME.png).
//! Needs `kwin_wayland`, `dbus-run-session`, and `spectacle`. Works under KDE; there is no simulated keyboard input:
//! drive it with `msg action …` and, for the global search overlay, `msg overlay-key KEY` (its reply is printed).

use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitCode, Stdio};
use std::time::Duration;

const SOCKET: &str = "termira-shot";

struct Options {
    prefix: PathBuf,
    bin: PathBuf,
    config: Option<PathBuf>,
    size: (u32, u32),
    env: Vec<(String, String)>,
    app_args: Vec<String>,
    steps: Vec<String>,
}

fn parse(args: &[String], root: &Path) -> Result<Options, String> {
    let mut it = args.iter();
    let prefix = PathBuf::from(it.next().ok_or("missing output prefix")?);
    let mut o = Options { prefix, bin: root.join("target/debug/termira"), config: None, size: (1400, 900), env: vec![], app_args: vec![], steps: vec![] };
    let mut rest: Vec<&String> = Vec::new();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--bin" => o.bin = PathBuf::from(it.next().ok_or("--bin expects a path")?),
            "--config" => o.config = Some(PathBuf::from(it.next().ok_or("--config expects a file")?)),
            "--size" => {
                let v = it.next().ok_or("--size expects LxH")?;
                let (w, h) = v.split_once('x').ok_or("--size: LxH")?;
                o.size = (w.parse().map_err(|_| "invalid width")?, h.parse().map_err(|_| "invalid height")?);
            }
            "--env" => {
                let v = it.next().ok_or("--env expects K=V")?;
                let (k, val) = v.split_once('=').ok_or("--env: K=V")?;
                o.env.push((k.to_string(), val.to_string()));
            }
            _ => rest.push(a),
        }
    }
    // `a -- b`: before `--`, the application arguments; after, the steps.
    // The last group (separated by `--`) is the step list; the group before it, if any, is the application arguments.
    let groups: Vec<Vec<String>> = rest.split(|a| a.as_str() == "--").map(|g| g.iter().map(|s| s.to_string()).collect()).collect();
    o.steps = groups.last().cloned().unwrap_or_default();
    if groups.len() >= 2 {
        o.app_args = groups[groups.len() - 2].clone();
    }
    if o.steps.is_empty() {
        o.steps.push("wait:4".into());
        o.steps.push("shot:main".into());
    }
    Ok(o)
}

/// Entry point: re-run the command inside an isolated D-Bus session.
pub fn run(root: &Path, args: &[String]) -> ExitCode {
    if let Err(e) = parse(args, root) {
        eprintln!("xtask shot: {e}");
        return ExitCode::from(2);
    }
    let Ok(me) = std::env::current_exe() else { return ExitCode::from(1) };
    // Private runtime directory for the whole capture bus, including activated services. Without it, a service started by the private bus
    // (for example the AT-SPI launcher) inherits the real `XDG_RUNTIME_DIR` and replaces the real session's sockets
    // (observed: `/run/user/UID/at-spi/bus_0` replaced, so no screen reader or accessibility left).
    sweep_stale();
    let rt = std::env::temp_dir().join(format!("termira-shot-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&rt);
    let _ = std::fs::set_permissions(&rt, std::os::unix::fs::PermissionsExt::from_mode(0o700));
    let status = Command::new("dbus-run-session")
        .arg("--")
        .arg(me)
        .arg("shot-inner")
        .args(args)
        .env("XDG_RUNTIME_DIR", &rt)
        .env("TERMIRA_SHOT_RT", &rt)
        .env("DBUS_SYSTEM_BUS_ADDRESS", "unix:path=/nonexistent/termira-no-system-bus")
        .stderr(Stdio::null())
        .status();
    let _ = std::fs::remove_dir_all(&rt);
    match status {
        Ok(s) if s.success() => ExitCode::SUCCESS,
        Ok(_) => ExitCode::from(1),
        Err(e) => {
            eprintln!("xtask shot: dbus-run-session not found ({e})");
            ExitCode::from(1)
        }
    }
}

fn kill(c: &mut Child) {
    // SIGTERM first: `timeout` forwards it to the real process (a SIGKILL on `timeout` would leave that process orphaned).
    let _ = Command::new("kill").arg("-TERM").arg(c.id().to_string()).stdout(Stdio::null()).stderr(Stdio::null()).status();
    for _ in 0..30 {
        if matches!(c.try_wait(), Ok(Some(_))) {
            return;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    let _ = c.kill();
    let _ = c.wait();
}

/// Start a process in the capture session. Safeguards so the real session is never touched:
/// - no access to the system bus (so neither logind nor PowerDevil: no sleep inhibitor is possible);
/// - `setpriv --pdeathsig KILL` (util-linux, when present): the process dies with xtask, even if interrupted (Ctrl-C, deadline exceeded);
/// - `timeout`: bounded lifetime (`life`, computed from the steps).
fn isolated(program: impl AsRef<std::ffi::OsStr>, life: u64) -> Command {
    let has_setpriv = Command::new("setpriv").arg("--version").stdout(Stdio::null()).stderr(Stdio::null()).status().map(|s| s.success()).unwrap_or(false);
    // `kwin_wayland` carries file capabilities: the kernel then clears `pdeathsig` at exec. `timeout --signal=KILL`
    // therefore bounds its lifetime no matter what happens to xtask.
    let mut c = Command::new("timeout");
    c.arg("--signal=KILL").arg(life.to_string());
    if has_setpriv {
        c.args(["setpriv", "--pdeathsig", "KILL", "--"]);
    }
    c.arg(program);
    c.env("DBUS_SYSTEM_BUS_ADDRESS", "unix:path=/nonexistent/termira-no-system-bus");
    c
}

/// Remove `termira-shot-PID` directories from old captures whose process no longer exists (xtask killed by SIGKILL).
fn sweep_stale() {
    let Ok(rd) = std::fs::read_dir(std::env::temp_dir()) else { return };
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        let Some(pid) = name.strip_prefix("termira-shot-").and_then(|p| p.parse::<u32>().ok()) else { continue };
        if !Path::new(&format!("/proc/{pid}")).exists() {
            let _ = std::fs::remove_dir_all(e.path());
        }
    }
}

/// Guard: kill the capture processes whatever happens (early return, panic).
struct Guard(Vec<Child>, PathBuf);

impl Drop for Guard {
    fn drop(&mut self) {
        for c in self.0.iter_mut().rev() {
            kill(c);
        }
        let _ = &self.1;
    }
}

/// Inside the isolated session: virtual KWin, the application, the steps.
pub fn inner(root: &Path, args: &[String]) -> ExitCode {
    let o = match parse(args, root) {
        Ok(o) => o,
        Err(e) => {
            eprintln!("xtask shot: {e}");
            return ExitCode::from(2);
        }
    };
    // The private runtime directory is created by `run`; without it (a direct call to `shot-inner`), refuse to run rather than
    // touching the real session.
    let Some(rt) = std::env::var_os("TERMIRA_SHOT_RT").map(PathBuf::from).filter(|p| p.starts_with(std::env::temp_dir())) else {
        eprintln!("xtask shot: `shot-inner` is only started by `shot`");
        return ExitCode::from(2);
    };
    let sock = rt.join("app.sock");
    let (w, h) = o.size;
    // Maximum process lifetime: 30 s of margin + the waits + 15 s per step.
    let waits: f32 = o.steps.iter().filter_map(|st| st.strip_prefix("wait:")).filter_map(|v| v.parse::<f32>().ok()).sum();
    let life = 30 + waits.ceil() as u64 + 15 * o.steps.len() as u64;
    let kwin = match isolated("kwin_wayland", life)
        .args(["--virtual", "--socket", SOCKET, "--width", &w.to_string(), "--height", &h.to_string(), "--no-lockscreen", "--no-global-shortcuts"])
        .env("XDG_RUNTIME_DIR", &rt)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    {
        Ok(k) => k,
        Err(e) => {
            eprintln!("xtask shot: kwin_wayland not found ({e})");
            return ExitCode::from(1);
        }
    };
    let mut guard = Guard(vec![kwin], rt.clone());
    for _ in 0..100 {
        if rt.join(SOCKET).exists() {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    let mut app = isolated(&o.bin, life);
    app.env("XDG_RUNTIME_DIR", &rt).env("WAYLAND_DISPLAY", SOCKET).env_remove("DISPLAY").env_remove("TERMIRA_PANE").env_remove("TERMIRA_SOCKET").arg("--socket").arg(&sock);
    if let Some(c) = &o.config {
        app.arg("--config").arg(c);
    }
    for (k, v) in &o.env {
        app.env(k, v);
    }
    // `<prefix>-app.log` keeps the terminal's messages (with `-d`: the renderer actually used).
    let log = std::fs::File::create(format!("{}-app.log", o.prefix.display())).map(Stdio::from).unwrap_or_else(|_| Stdio::null());
    match app.args(&o.app_args).stdout(Stdio::null()).stderr(log).spawn() {
        Ok(a) => guard.0.push(a),
        Err(e) => {
            eprintln!("xtask shot: cannot start {} ({e})", o.bin.display());
            return ExitCode::from(1);
        }
    };
    std::thread::sleep(Duration::from_secs(3));
    let mut ok = true;
    for step in &o.steps {
        let (kind, arg) = step.split_once(':').unwrap_or((step.as_str(), ""));
        match kind {
            "wait" => std::thread::sleep(Duration::from_secs_f32(arg.parse().unwrap_or(1.0))),
            "msg" => {
                // Arguments separated by `|` (the text to send may contain spaces).
                let words: Vec<&str> = arg.split('|').collect();
                // Launched from inside a termira pane, the variables of that real session would pick its pane ids.
                let _ = Command::new(&o.bin).env_remove("TERMIRA_PANE").env_remove("TERMIRA_SOCKET").arg("--socket").arg(&sock).arg("msg").args(words).stdin(Stdio::null()).stdout(Stdio::inherit()).stderr(Stdio::inherit()).status();
                std::thread::sleep(Duration::from_millis(500));
            }
            "shot" => {
                let out = PathBuf::from(format!("{}-{arg}.png", o.prefix.display()));
                if let Some(d) = out.parent() {
                    let _ = std::fs::create_dir_all(d);
                }
                let st = isolated("spectacle", 60).args(["-b", "-n", "-f", "-o"]).arg(&out).env("XDG_RUNTIME_DIR", &rt).env("WAYLAND_DISPLAY", SOCKET).env_remove("DISPLAY").stdout(Stdio::null()).stderr(Stdio::null()).status();
                if st.map(|s| s.success()).unwrap_or(false) && out.exists() {
                    println!("{}", out.display());
                } else {
                    eprintln!("xtask shot: capture {arg} failed");
                    ok = false;
                }
            }
            other => {
                eprintln!("xtask shot: unknown step `{other}`");
                ok = false;
            }
        }
    }
    drop(guard);
    if ok { ExitCode::SUCCESS } else { ExitCode::from(1) }
}
