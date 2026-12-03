//! Stdio proxy mode (`termira mux proxy`): relays stdin/stdout to the local daemon
//! socket. Started by `ssh host termira mux proxy`. SSH authentication stands in as
//! proof of identity: if the client sends an empty token in `Hello`, the proxy puts the
//! remote user's local token there (it reads the token file, mode 0600).

use std::io::{self, Read, Write};
use std::os::unix::net::UnixStream;

use crate::codec::{encode_frame, read_frame, MAX_PREAUTH_FRAME};
use crate::paths::{read_token, Paths};
use crate::proto::Request;

/// Relays `input` -> daemon and daemon -> `output` until one side ends.
pub fn run_proxy<R, W>(paths: &Paths, input: R, output: W) -> io::Result<()>
where
    R: Read + Send + 'static,
    W: Write + Send + 'static,
{
    run_proxy_as(paths, input, output, false)
}

/// `guest`: an empty token is forwarded as such (and refused by the daemon) instead of being replaced by the
/// owner's. Use it for SSH keys given to guests, who must present an invite.
pub fn run_proxy_as<R, W>(paths: &Paths, input: R, output: W, guest: bool) -> io::Result<()>
where
    R: Read + Send + 'static,
    W: Write + Send + 'static,
{
    run_proxy_peer(paths, input, output, guest, None)
}

/// [`run_proxy_as`] with the fingerprint of the peer's certificate when the transport verified one (TLS): it is sent to the
/// daemon as `Attest` before the peer's `Hello`. An `Attest` coming from the peer itself is refused: only the proxy attests.
pub fn run_proxy_peer<R, W>(paths: &Paths, mut input: R, mut output: W, guest: bool, attested: Option<&str>) -> io::Result<()>
where
    R: Read + Send + 'static,
    W: Write + Send + 'static,
{
    let sock = UnixStream::connect(paths.socket())?;
    let mut sock_w = sock.try_clone()?;
    let first = read_frame(&mut input, MAX_PREAUTH_FRAME)?;
    if matches!(Request::decode(&first), Ok(Request::Attest { .. })) {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "a peer cannot attest its own identity"));
    }
    if let Some(fp) = attested {
        let (ty, body) = Request::Attest { fingerprint: fp.to_string() }.encode();
        sock_w.write_all(&encode_frame(ty, 0, &body))?;
    }
    let out = match Request::decode(&first) {
        Ok(Request::Hello { min, max, token, client }) if token.is_empty() && !guest => {
            let (ty, body) = Request::Hello { min, max, token: read_token(paths)?, client }.encode();
            encode_frame(ty, first.req, &body)
        }
        // Token provided (or invalid message): forwarded as-is; the daemon will decide.
        _ => encode_frame(first.ty, first.req, &first.body),
    };
    sock_w.write_all(&out)?;
    let mut back = sock.try_clone()?;
    let down = std::thread::spawn(move || {
        let mut buf = vec![0u8; 1 << 16];
        loop {
            match back.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    if output.write_all(&buf[..n]).and_then(|_| output.flush()).is_err() {
                        break;
                    }
                }
            }
        }
    });
    // Upstream direction in a detached thread: it cannot be interrupted during a blocking `read`
    // on stdin, but the process exits as soon as the daemon closes the connection.
    let mut up = sock.try_clone()?;
    std::thread::spawn(move || {
        let mut buf = vec![0u8; 1 << 16];
        loop {
            match input.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    if up.write_all(&buf[..n]).is_err() {
                        break;
                    }
                }
            }
        }
        let _ = up.shutdown(std::net::Shutdown::Write);
    });
    let _ = down.join();
    let _ = sock.shutdown(std::net::Shutdown::Both);
    Ok(())
}

/// Process entry point: the real stdin and stdout.
pub fn run_stdio_proxy(paths: &Paths) -> io::Result<()> {
    run_proxy(paths, io::stdin(), io::stdout())
}

/// Like [`run_stdio_proxy`], optionally as a guest proxy.
pub fn run_stdio_proxy_as(paths: &Paths, guest: bool) -> io::Result<()> {
    run_proxy_as(paths, io::stdin(), io::stdout(), guest)
}
