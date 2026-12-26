//! Test tools: in-memory fake terminal, fake IPC server on a Unix socket, MCP session driver.
#![allow(dead_code)]

use std::io::{BufRead, BufReader, Cursor, Write};
use std::os::unix::net::UnixListener;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

use termira_api::audit::SharedBuf;
use termira_api::backend::{Backend, BackendError, BackendResult, OpenKind, OpenSpec};
use termira_api::{Audit, Confirmer, Executor, McpServer, PaneInfo, Policy};
use termira_ipc::{Request, Response, Target};
use termira_json::Value;

pub fn pane(id: u64, tab: usize, title: &str, focused: bool) -> PaneInfo {
    PaneInfo { id, tab, title: title.into(), cwd: Some("/home/u".into()), group: None, focused, size: (80, 24), running: true, profile: String::new(), rules: vec![], agent: None, tab_title: String::new(), status: None }
}

pub fn default_panes() -> Vec<PaneInfo> {
    vec![pane(1, 0, "shell", true), pane(2, 0, "build", false), pane(3, 1, "logs", false)]
}

/// Shared state of a fake terminal: it records what was written or opened.
#[derive(Default)]
pub struct World {
    pub panes: Vec<PaneInfo>,
    pub screens: Vec<(u64, String)>,
    pub sent: Vec<(u64, String)>,
    pub opened: Vec<OpenSpec>,
}

pub type Shared = Arc<Mutex<World>>;

pub fn world() -> Shared {
    Arc::new(Mutex::new(World { panes: default_panes(), ..Default::default() }))
}

pub struct FakeBackend(pub Shared);

impl Backend for FakeBackend {
    fn version(&mut self) -> BackendResult<String> {
        Ok("9.9.9".into())
    }
    fn list_panes(&mut self) -> BackendResult<Vec<PaneInfo>> {
        Ok(self.0.lock().unwrap().panes.clone())
    }
    fn read_text(&mut self, pane: u64, _scrollback: bool, _lines: Option<usize>) -> BackendResult<String> {
        let w = self.0.lock().unwrap();
        w.screens.iter().find(|(i, _)| *i == pane).map(|(_, t)| t.clone()).ok_or_else(|| BackendError::new("no screen"))
    }
    fn last_output(&mut self, pane: u64) -> BackendResult<String> {
        Ok(format!("block output {pane}"))
    }
    fn send_text(&mut self, pane: u64, text: &str) -> BackendResult<()> {
        self.0.lock().unwrap().sent.push((pane, text.to_string()));
        Ok(())
    }
    fn open(&mut self, spec: &OpenSpec) -> BackendResult<u64> {
        let mut w = self.0.lock().unwrap();
        w.opened.push(spec.clone());
        Ok(100 + w.opened.len() as u64)
    }
}

/// Scripted confirmation: replies `answer` and counts the calls.
pub fn confirmer(answer: bool, calls: Arc<AtomicUsize>) -> Confirmer {
    Box::new(move |_| {
        calls.fetch_add(1, Ordering::SeqCst);
        answer
    })
}

pub struct Rig {
    pub server: McpServer,
    pub world: Shared,
    pub audit: SharedBuf,
    pub confirms: Arc<AtomicUsize>,
}

pub fn rig(policy: Policy, answer: bool) -> Rig {
    let world = world();
    let audit = SharedBuf::default();
    let confirms = Arc::new(AtomicUsize::new(0));
    let exec = Executor::new(
        Box::new(FakeBackend(world.clone())),
        policy,
        Audit::to_writer(audit.clone()).with_clock(Box::new(|| (1_795_773_600, 1))),
        confirmer(answer, confirms.clone()),
    );
    Rig { server: McpServer::new(exec), world, audit, confirms }
}

pub fn write_policy() -> Policy {
    Policy::parse(
        r#"{"allow_write":true,"tools":{
            "list_panes":{"panes":["*"]},"get_state":{"panes":["*"]},"read_screen":{"panes":["*"]},
            "read_lines":{"panes":["*"]},"read_last_output":{"panes":["*"]},
            "send_input":{"panes":["id:2"]},"open_pane":{"panes":["id:2"],"new_tab":true}}}"#,
    )
    .unwrap()
}

pub const INIT: &str = r#"{"jsonrpc":"2.0","id":0,"method":"initialize","params":{"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"test","version":"1"}}}"#;
pub const INITIALIZED: &str = r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#;

/// Runs a complete session on input lines and returns the parsed replies.
pub fn run(server: &mut McpServer, lines: &[&str]) -> Vec<Value> {
    let input = lines.join("\n") + "\n";
    let mut out = Vec::new();
    server.serve(Cursor::new(input.into_bytes()), &mut out).unwrap();
    String::from_utf8(out).unwrap().lines().map(|l| termira_json::parse(l).unwrap_or_else(|e| panic!("{l}: {e}"))).collect()
}

/// Session with a handshake, then the given calls; returns the replies after `initialize`.
pub fn session(server: &mut McpServer, calls: &[&str]) -> Vec<Value> {
    let mut all = vec![INIT, INITIALIZED];
    all.extend_from_slice(calls);
    let mut r = run(server, &all);
    assert_eq!(r[0]["id"].as_u64(), Some(0));
    r.remove(0);
    r
}

pub fn call(id: u32, tool: &str, args: &str) -> String {
    format!(r#"{{"jsonrpc":"2.0","id":{id},"method":"tools/call","params":{{"name":"{tool}","arguments":{args}}}}}"#)
}

pub fn structured(resp: &Value) -> &Value {
    &resp["result"]["structuredContent"]
}

pub fn is_error(resp: &Value) -> bool {
    resp["result"]["isError"].as_bool().unwrap_or_else(|| panic!("not a tool result: {resp}"))
}

pub fn text(resp: &Value) -> &str {
    resp["result"]["content"][0]["text"].as_str().unwrap()
}

/// Fake IPC server (`termira-ipc` protocol): one request, one reply per connection.
pub struct FakeIpc {
    pub socket: PathBuf,
    pub world: Shared,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

static COUNTER: AtomicUsize = AtomicUsize::new(0);

impl FakeIpc {
    pub fn start(world: Shared) -> FakeIpc {
        let socket = std::env::temp_dir().join(format!("trapi-{}-{}.sock", std::process::id(), COUNTER.fetch_add(1, Ordering::SeqCst)));
        let _ = std::fs::remove_file(&socket);
        let listener = UnixListener::bind(&socket).unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let (w, s) = (world.clone(), stop.clone());
        let thread = std::thread::spawn(move || {
            for conn in listener.incoming() {
                if s.load(Ordering::SeqCst) {
                    break;
                }
                let Ok(mut conn) = conn else { continue };
                let mut line = String::new();
                if BufReader::new(&conn).read_line(&mut line).is_err() {
                    continue;
                }
                let reply = match termira_ipc::decode_request(&line) {
                    Ok(req) => handle(&w, req),
                    Err(e) => Response::err(format!("invalid request: {e}")),
                };
                let _ = conn.write_all(termira_ipc::encode(&reply).as_bytes());
            }
        });
        FakeIpc { socket, world, stop, thread: Some(thread) }
    }
}

impl Drop for FakeIpc {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        let _ = std::os::unix::net::UnixStream::connect(&self.socket);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
        let _ = std::fs::remove_file(&self.socket);
    }
}

fn handle(w: &Shared, req: Request) -> Response {
    let mut w = w.lock().unwrap();
    match req {
        Request::Ping => Response::Pong { version: "0.1.0-fake".into() },
        Request::List => Response::Panes { panes: w.panes.clone() },
        Request::GetText { target: Target::Id(id), lines, .. } => match w.screens.iter().find(|(i, _)| *i == id) {
            Some((_, t)) => {
                let all: Vec<&str> = t.lines().collect();
                let n = lines.unwrap_or(all.len()).min(all.len());
                Response::Text { text: all[all.len() - n..].join("\n") }
            }
            None => Response::err(format!("pane {id} not found")),
        },
        Request::SendText { target: Target::Id(id), text } => {
            w.sent.push((id, text));
            Response::Ok
        }
        Request::NewTab { opts } => {
            w.opened.push(OpenSpec { kind: OpenKind::Tab, cwd: opts.cwd, command: opts.command, title: opts.title });
            Response::Created { id: 200 + w.opened.len() as u64 }
        }
        Request::Split { target: Target::Id(t), orientation, opts } => {
            w.opened.push(OpenSpec {
                kind: OpenKind::Split { target: t, orientation },
                cwd: opts.cwd,
                command: opts.command,
                title: opts.title,
            });
            Response::Created { id: 200 + w.opened.len() as u64 }
        }
        _ => Response::err("not supported by the fake server"),
    }
}
