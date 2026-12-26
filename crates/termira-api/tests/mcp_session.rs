//! End-to-end MCP sessions: handshake, tool list, reads, confirmed writes.

mod common;

use std::sync::atomic::Ordering;
use std::sync::Arc;

use common::*;
use termira_api::backend::{OpenKind, Orientation};
use termira_api::{Audit, Client, Executor, McpServer, Policy};

#[test]
fn handshake_and_tool_list() {
    let mut r = rig(Policy::read_only_all(), false);
    let out = run(&mut r.server, &[INIT, INITIALIZED, r#"{"jsonrpc":"2.0","id":1,"method":"tools/list"}"#]);
    assert_eq!(out.len(), 2, "no reply to the notification");
    let init = &out[0]["result"];
    assert_eq!(init["protocolVersion"].as_str(), Some("2025-11-25"));
    assert!(init["capabilities"]["tools"].as_object().is_some());
    assert_eq!(init["serverInfo"]["name"].as_str(), Some("termira"));
    let names: Vec<&str> = out[1]["result"]["tools"].as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["list_panes", "get_state", "read_screen", "read_lines", "read_last_output"]);
    for t in out[1]["result"]["tools"].as_array().unwrap() {
        assert_eq!(t["inputSchema"]["type"].as_str(), Some("object"));
        assert_eq!(t["annotations"]["readOnlyHint"].as_bool(), Some(true));
    }
}

#[test]
fn version_negotiation() {
    for (asked, expected) in [("2025-06-18", "2025-06-18"), ("2024-11-05", "2024-11-05"), ("1999-01-01", "2025-11-25"), ("2026-07-28", "2025-11-25")] {
        let mut r = rig(Policy::read_only_all(), false);
        let init = INIT.replace("2025-11-25", asked);
        let out = run(&mut r.server, &[&init]);
        assert_eq!(out[0]["result"]["protocolVersion"].as_str(), Some(expected), "{asked}");
    }
}

#[test]
fn list_panes_and_state() {
    let mut r = rig(Policy::read_only_all(), false);
    let out = session(&mut r.server, &[&call(1, "list_panes", "{}"), &call(2, "get_state", "{}")]);
    let panes = structured(&out[0])["panes"].as_array().unwrap();
    assert_eq!(panes.len(), 3);
    assert_eq!(panes[1]["title"].as_str(), Some("build"));
    assert_eq!(panes[0]["cols"].as_u64(), Some(80));
    assert!(!is_error(&out[0]));
    // The text repeats the structured content (MCP compatibility).
    assert_eq!(termira_json::parse(text(&out[0])).unwrap(), *structured(&out[0]));
    let s = structured(&out[1]);
    assert_eq!(s["version"].as_str(), Some("9.9.9"));
    assert_eq!((s["panes"].as_u64(), s["tabs"].as_u64(), s["focused"].as_u64()), (Some(3), Some(2), Some(1)));
    assert_eq!(s["permissions"]["allow_write"].as_bool(), Some(false));
}

#[test]
fn read_screen_lines_and_last_output() {
    let mut r = rig(Policy::read_only_all(), false);
    r.world.lock().unwrap().screens = vec![(1, "a\nb\nc\nd".into()), (2, "x".into())];
    let out = session(
        &mut r.server,
        &[
            &call(1, "read_screen", "{}"),
            &call(2, "read_screen", r#"{"pane":2}"#),
            &call(3, "read_lines", r#"{"lines":2}"#),
            &call(4, "read_last_output", r#"{"pane":3}"#),
            &call(5, "read_lines", r#"{"lines":0}"#),
            &call(6, "read_lines", r#"{"lines":999999}"#),
            &call(7, "read_screen", r#"{"pane":42}"#),
        ],
    );
    assert_eq!(structured(&out[0])["text"].as_str(), Some("a\nb\nc\nd"), "default: the focused pane");
    assert_eq!(structured(&out[0])["untrusted"].as_bool(), Some(true));
    assert_eq!(structured(&out[1])["text"].as_str(), Some("x"));
    assert_eq!(structured(&out[2])["text"].as_str(), Some("c\nd"));
    assert_eq!(structured(&out[3])["text"].as_str(), Some("block output 3"));
    assert!(is_error(&out[4]) && is_error(&out[5]) && is_error(&out[6]));
    assert!(text(&out[6]).contains("not found"));
}

#[test]
fn send_input_with_confirmation() {
    let mut r = rig(write_policy(), true);
    let out = session(&mut r.server, &[&call(1, "send_input", r#"{"pane":2,"text":"make test\n"}"#)]);
    assert!(!is_error(&out[0]), "{}", text(&out[0]));
    assert_eq!(r.world.lock().unwrap().sent, vec![(2, "make test\n".to_string())]);
    assert_eq!(r.confirms.load(Ordering::SeqCst), 1);
    let log = r.audit.contents();
    for ev in ["confirm_request", "approved", "executed"] {
        assert!(log.contains(&format!("\"event\":\"{ev}\"")), "{ev} missing from {log}");
    }
    assert!(log.contains("\"ts\":\"2026-11-27T10:00:00.001Z\""), "{log}");
}

#[test]
fn declined_confirmation_sends_nothing() {
    let mut r = rig(write_policy(), false);
    let out = session(&mut r.server, &[&call(1, "send_input", r#"{"pane":2,"text":"rm x\n"}"#), &call(2, "open_pane", r#"{"kind":"tab"}"#)]);
    assert!(is_error(&out[0]) && is_error(&out[1]));
    assert!(text(&out[0]).contains("denied"));
    let w = r.world.lock().unwrap();
    assert!(w.sent.is_empty() && w.opened.is_empty());
    assert_eq!(r.confirms.load(Ordering::SeqCst), 2);
    assert!(r.audit.contents().contains("\"event\":\"declined\""));
}

#[test]
fn open_tab_and_split() {
    let mut r = rig(write_policy(), true);
    let out = session(
        &mut r.server,
        &[
            &call(1, "open_pane", r#"{"kind":"tab","cwd":"/tmp","title":"t"}"#),
            &call(2, "open_pane", r#"{"kind":"split","pane":2,"orientation":"vertical","command":"htop"}"#),
            &call(3, "open_pane", r#"{"kind":"split","pane":1}"#),
            &call(4, "open_pane", r#"{"kind":"window"}"#),
        ],
    );
    assert_eq!(structured(&out[0])["id"].as_u64(), Some(101));
    assert_eq!(structured(&out[1])["id"].as_u64(), Some(102));
    assert!(is_error(&out[2]), "pane 1 is not in the list");
    assert!(is_error(&out[3]));
    let w = r.world.lock().unwrap();
    assert_eq!(w.opened[0].kind, OpenKind::Tab);
    assert_eq!(w.opened[0].cwd.as_deref(), Some("/tmp"));
    assert_eq!(w.opened[1].kind, OpenKind::Split { target: 2, orientation: Orientation::Vertical });
    assert_eq!(w.opened[1].command.as_deref(), Some("htop"));
}

#[test]
fn modern_era_without_handshake() {
    let mut r = rig(Policy::read_only_all(), false);
    let meta = r#""_meta":{"io.modelcontextprotocol/protocolVersion":"2026-07-28","io.modelcontextprotocol/clientInfo":{"name":"t","version":"1"},"io.modelcontextprotocol/clientCapabilities":{}}"#;
    let discover = format!(r#"{{"jsonrpc":"2.0","id":"d","method":"server/discover","params":{{{meta}}}}}"#);
    let list = format!(r#"{{"jsonrpc":"2.0","id":2,"method":"tools/list","params":{{{meta}}}}}"#);
    let callp = format!(r#"{{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{{"name":"list_panes","arguments":{{}},{meta}}}}}"#);
    let bad = r#"{"jsonrpc":"2.0","id":4,"method":"tools/list","params":{"_meta":{"io.modelcontextprotocol/protocolVersion":"1900-01-01"}}}"#;
    let out = run(&mut r.server, &[&discover, &list, &callp, bad]);
    assert_eq!(out[0]["result"]["supportedVersions"][0].as_str(), Some("2026-07-28"));
    assert_eq!(out[0]["result"]["_meta"]["io.modelcontextprotocol/serverInfo"]["name"].as_str(), Some("termira"));
    assert_eq!(out[1]["result"]["resultType"].as_str(), Some("complete"));
    assert_eq!(out[1]["result"]["tools"].as_array().unwrap().len(), 5);
    assert_eq!(out[2]["result"]["resultType"].as_str(), Some("complete"));
    assert_eq!(structured(&out[2])["panes"].as_array().unwrap().len(), 3);
    assert_eq!(out[3]["error"]["code"].as_i64(), Some(-32022));
    assert_eq!(out[3]["error"]["data"]["requested"].as_str(), Some("1900-01-01"));
}

#[test]
fn ping_works_before_initialize() {
    let mut r = rig(Policy::deny_all(), false);
    let out = run(&mut r.server, &[r#"{"jsonrpc":"2.0","id":9,"method":"ping"}"#]);
    assert_eq!(out[0]["result"], termira_json::parse("{}").unwrap());
}

#[test]
fn end_to_end_over_ipc_socket() {
    let world = world();
    world.lock().unwrap().screens = vec![(1, "$ ls\nfoo\nbar\n$ pwd\n/home/u\n$ ".into()), (2, "build ok".into())];
    let ipc = FakeIpc::start(world.clone());
    let client = Client::new(&ipc.socket).with_prompt_marker("$ ");
    let confirms = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let exec = Executor::new(Box::new(client), write_policy(), Audit::disabled(), confirmer(true, confirms.clone()));
    let mut server = McpServer::new(exec);
    let out = session(
        &mut server,
        &[
            &call(1, "get_state", "{}"),
            &call(2, "list_panes", "{}"),
            &call(3, "read_lines", r#"{"lines":3}"#),
            &call(4, "read_last_output", "{}"),
            &call(5, "send_input", r#"{"pane":2,"text":"echo salut\n"}"#),
            &call(6, "open_pane", r#"{"kind":"split","pane":2,"command":"top"}"#),
            &call(7, "open_pane", r#"{"kind":"tab"}"#),
        ],
    );
    assert_eq!(structured(&out[0])["version"].as_str(), Some("0.1.0-fake"));
    assert_eq!(structured(&out[1])["panes"].as_array().unwrap().len(), 3);
    assert_eq!(structured(&out[2])["text"].as_str(), Some("$ pwd\n/home/u\n$ "));
    assert_eq!(structured(&out[3])["text"].as_str(), Some("/home/u"));
    assert!(!is_error(&out[4]), "{}", text(&out[4]));
    assert_eq!(structured(&out[5])["id"].as_u64(), Some(201));
    assert_eq!(structured(&out[6])["id"].as_u64(), Some(202));
    let w = world.lock().unwrap();
    assert_eq!(w.sent, vec![(2, "echo salut\n".to_string())]);
    assert_eq!(w.opened.len(), 2);
    assert_eq!(confirms.load(Ordering::SeqCst), 3);
}

#[test]
fn tab_title_and_status_bar() {
    let mut r = rig(Policy::read_only_all(), false);
    {
        let mut w = r.world.lock().unwrap();
        w.panes[0].tab_title = "1: shell".into();
        w.panes[0].status = Some(("~/src".into(), "main 10:25".into()));
    }
    let out = session(&mut r.server, &[&call(1, "list_panes", "{}"), &call(2, "get_state", "{}")]);
    let panes = structured(&out[0])["panes"].as_array().unwrap();
    assert_eq!(panes[0]["tab_title"].as_str(), Some("1: shell"));
    let s = structured(&out[1]);
    assert_eq!((s["status"]["left"].as_str(), s["status"]["right"].as_str()), (Some("~/src"), Some("main 10:25")));
    // Status bar hidden: null.
    let mut r = rig(Policy::read_only_all(), false);
    let out = session(&mut r.server, &[&call(1, "get_state", "{}")]);
    assert!(structured(&out[0])["status"].is_null());
    // The focused pane hidden by the policy: its status text is not given either.
    let p = Policy::parse(r#"{"tools":{"get_state":{"panes":["title:build"]}}}"#).unwrap();
    let mut r = rig(p, false);
    r.world.lock().unwrap().panes[0].status = Some(("secret".into(), "x".into()));
    let out = session(&mut r.server, &[&call(1, "get_state", "{}")]);
    assert!(structured(&out[0])["status"].is_null(), "{:?}", structured(&out[0]));
}
