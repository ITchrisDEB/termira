//! SSH domain for real: an unprivileged `sshd` on 127.0.0.1 (throwaway keys), the real `termira mux daemon`, and
//! `Domain::Ssh` running `termira mux proxy` through it. Skipped (with a message) when `sshd` or `ssh-keygen` is missing.

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use termira_mux::proto::Msg;
use termira_mux::{Client, Domain, SpawnSpec, SshDomain};

fn find(name: &str) -> Option<PathBuf> {
    ["/usr/bin", "/usr/sbin", "/usr/local/sbin", "/usr/local/bin", "/bin", "/sbin"].iter().map(|d| Path::new(d).join(name)).find(|p| p.exists())
}

struct Guard(Vec<Child>);
impl Drop for Guard {
    fn drop(&mut self) {
        for c in &mut self.0 {
            let _ = c.kill();
            let _ = c.wait();
        }
    }
}

#[test]
fn domaine_ssh_reel_sur_sshd_local() {
    let (Some(sshd), Some(keygen)) = (find("sshd"), find("ssh-keygen")) else {
        eprintln!("[ssh] skipped: sshd / ssh-keygen not found");
        return;
    };
    let dir = std::env::temp_dir().join(format!("trssh-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mux_dir = dir.join("mux");
    let keygen_run = |f: &str| {
        assert!(Command::new(&keygen).args(["-q", "-t", "ed25519", "-N", "", "-f"]).arg(dir.join(f)).status().unwrap().success());
    };
    keygen_run("hk");
    keygen_run("ck");
    std::fs::copy(dir.join("ck.pub"), dir.join("auth")).unwrap();
    let port = {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        l.local_addr().unwrap().port()
    };
    std::fs::write(
        dir.join("sshd_config"),
        format!(
            "Port {port}\nListenAddress 127.0.0.1\nHostKey {d}/hk\nAuthorizedKeysFile {d}/auth\nPidFile {d}/pid\nUsePAM no\nPasswordAuthentication no\nStrictModes no\n",
            d = dir.display()
        ),
    )
    .unwrap();
    // `ssh` wrapper: no known_hosts, no user configuration.
    let wrapper = dir.join("ssh-wrapper");
    std::fs::write(&wrapper, "#!/bin/sh\nexec ssh -F /dev/null -o StrictHostKeyChecking=no -o UserKnownHostsFile=/dev/null -o LogLevel=ERROR \"$@\"\n").unwrap();
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&wrapper, std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    let bin = env!("CARGO_BIN_EXE_termira");
    let mut guard = Guard(Vec::new());
    guard.0.push(Command::new(&sshd).arg("-D").arg("-f").arg(dir.join("sshd_config")).arg("-E").arg(dir.join("sshd.log")).spawn().unwrap());
    guard.0.push(
        Command::new(bin).args(["mux", "daemon"]).env("TERMIRA_MUX_DIR", &mux_dir).stdin(Stdio::null()).stdout(Stdio::null()).spawn().unwrap(),
    );
    let end = Instant::now() + Duration::from_secs(10);
    while !(mux_dir.join("mux.sock").exists() || std::fs::read_dir(&mux_dir).is_ok_and(|d| d.count() > 1)) {
        assert!(Instant::now() < end, "daemon never started");
        std::thread::sleep(Duration::from_millis(100));
    }
    std::thread::sleep(Duration::from_millis(300));

    let mut d = SshDomain::new("127.0.0.1");
    d.port = Some(port);
    d.identity = Some(dir.join("ck").to_string_lossy().into_owned());
    d.ssh_program = wrapper.to_string_lossy().into_owned();
    d.remote_cmd = vec!["env".into(), format!("TERMIRA_MUX_DIR={}", mux_dir.display()), bin.into(), "mux".into(), "proxy".into()];

    // The connection is retried: sshd needs a moment to listen.
    let end = Instant::now() + Duration::from_secs(10);
    let client = loop {
        match Client::connect(&Domain::Ssh(d.clone())) {
            Ok(c) => break c,
            Err(e) => {
                assert!(Instant::now() < end, "SSH connection failed: {e}");
                std::thread::sleep(Duration::from_millis(300));
            }
        }
    };
    client.ping().unwrap();
    let spec = SpawnSpec { argv: vec!["/bin/sh".into()], cwd: Some("/".into()), env: vec![("PS1".into(), "$ ".into())], cols: 80, rows: 24 };
    let pane = client.create_session("via-ssh-reel", spec).unwrap();
    client.attach(pane, 80, 24, 10).unwrap();
    client.input(pane, b"echo reel-$((20+22))\n").unwrap();
    let mut acc = String::new();
    let end = Instant::now() + Duration::from_secs(10);
    while Instant::now() < end && !acc.contains("reel-42") {
        if let Ok(Msg::Output { pane: p, data }) = client.next_event(Duration::from_millis(200))
            && p == pane
        {
            acc.push_str(&String::from_utf8_lossy(&data));
        }
    }
    assert!(acc.contains("reel-42"), "no output through SSH: {acc:?}");
    let sessions = client.list_sessions().unwrap();
    assert!(sessions.iter().any(|s| s.name == "via-ssh-reel"));
    drop(client);
    let _ = std::fs::remove_dir_all(&dir);
}
