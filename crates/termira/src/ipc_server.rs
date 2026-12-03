//! Control socket server: accepts `termira msg` connections and forwards each request to
//! the UI thread through a callback, then writes the reply.

use std::io::{BufRead, BufReader, Write};
#[cfg(unix)]
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::Duration;

use termira_ipc::{Request, Response};

pub struct Server {
    path: PathBuf,
}

/// Is an instance already answering on this socket?
pub fn alive(path: &Path) -> bool {
    matches!(termira_ipc::request(path, &Request::Ping, Duration::from_millis(500)), Ok(Response::Pong { .. }))
}

impl Server {
    /// Bind the socket (replacing a stale one) and serve in a background thread.
    /// `forward` must deliver the request to the UI thread and return a receiver for its reply.
    pub fn start<F>(path: PathBuf, forward: F) -> std::io::Result<Server>
    where
        F: Fn(Request) -> Option<mpsc::Receiver<Response>> + Send + Sync + 'static,
    {
        #[cfg(unix)]
        start_socket(path, forward)
    }
}

#[cfg(unix)]
fn start_socket<F>(path: PathBuf, forward: F) -> std::io::Result<Server>
where
    F: Fn(Request) -> Option<mpsc::Receiver<Response>> + Send + Sync + 'static,
{
    {
        if path.exists() {
            if alive(&path) {
                return Err(std::io::Error::new(std::io::ErrorKind::AddrInUse, "another instance is listening"));
            }
            let _ = std::fs::remove_file(&path);
        }
        if let Some(d) = path.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        let listener = UnixListener::bind(&path)?;
        // Only the owner may control the terminal.
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
        }
        let forward = std::sync::Arc::new(forward);
        std::thread::Builder::new().name("ipc".into()).spawn(move || {
            for conn in listener.incoming() {
                let Ok(conn) = conn else { continue };
                let forward = forward.clone();
                std::thread::spawn(move || handle(conn, &*forward));
            }
        })?;
        Ok(Server { path })
    }
}

#[cfg(unix)]
fn handle<F>(conn: UnixStream, forward: &F)
where
    F: Fn(Request) -> Option<mpsc::Receiver<Response>>,
{
    let _ = conn.set_read_timeout(Some(Duration::from_secs(5)));
    let mut line = String::new();
    let mut rd = BufReader::new(&conn);
    if rd.read_line(&mut line).is_err() {
        return;
    }
    let reply = match termira_ipc::decode_request(&line) {
        Err(e) => Response::err(format!("bad request: {e}")),
        Ok(req) => match forward(req) {
            None => Response::err("the application is shutting down"),
            Some(rx) => rx.recv_timeout(Duration::from_secs(10)).unwrap_or_else(|_| Response::err("timed out")),
        },
    };
    let mut w = &conn;
    let _ = w.write_all(termira_ipc::encode(&reply).as_bytes());
}

// SAFETY: the descriptor it points to is immutable and never freed.

impl Drop for Server {
    fn drop(&mut self) {
        #[cfg(unix)]
        let _ = std::fs::remove_file(&self.path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serves_requests() {
        let path = std::env::temp_dir().join(format!("termira-ipc-{}.sock", std::process::id()));
        let _srv = Server::start(path.clone(), |req| {
            let (tx, rx) = mpsc::channel();
            let r = match req {
                Request::Ping => Response::Pong { version: "t".into() },
                _ => Response::Ok,
            };
            tx.send(r).unwrap();
            Some(rx)
        })
        .unwrap();
        assert!(alive(&path));
        let r = termira_ipc::request(&path, &Request::Quit, Duration::from_secs(2)).unwrap();
        assert_eq!(r, Response::Ok);
        // a second server on the same live socket is refused
        assert!(Server::start(path.clone(), |_| None).is_err());
    }
}
