//! Malformed JSON-RPC / MCP inputs: the server replies with a precise error and stays alive.

mod common;

use common::*;
use termira_api::Policy;

fn err_code(v: &termira_json::Value) -> i64 {
    v["error"]["code"].as_i64().unwrap_or_else(|| panic!("no error: {v}"))
}

#[test]
fn malformed_json_lines() {
    let mut r = rig(Policy::read_only_all(), false);
    let out = run(
        &mut r.server,
        &[
            "{not json}",
            "",
            "[1,2]",
            "42",
            "\"x\"",
            "{\"jsonrpc\":\"2.0\"}",
            "{\"jsonrpc\":\"1.0\",\"id\":1,\"method\":\"ping\"}",
            "{\"jsonrpc\":\"2.0\",\"id\":1.5,\"method\":\"ping\"}",
            "{\"jsonrpc\":\"2.0\",\"id\":null,\"method\":\"ping\"}",
            "{\"jsonrpc\":\"2.0\",\"id\":{},\"method\":\"ping\"}",
            "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":7}",
            "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"ping\",\"params\":[1]}",
            "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"ping\"} trailing",
            "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"ping\",}",
            &format!("{}1{}", "[".repeat(300), "]".repeat(300)),
            r#"{"jsonrpc":"2.0","id":"ok","method":"ping"}"#,
        ],
    );
    // The empty line is ignored; every other line produces a reply, and the last one succeeds.
    assert_eq!(out.len(), 15);
    assert_eq!(err_code(&out[0]), -32700);
    assert_eq!(err_code(&out[1]), -32600, "batch");
    // Scalars, object without a method, bad version, invalid ids (float, null, object), non-textual method.
    for (i, o) in out.iter().enumerate().take(10).skip(2) {
        assert_eq!(err_code(o), -32600, "#{i}");
    }
    assert_eq!(err_code(&out[10]), -32602, "params is not an object");
    assert_eq!(err_code(&out[11]), -32700, "text after the message");
    assert_eq!(err_code(&out[12]), -32700, "trailing comma");
    assert_eq!(err_code(&out[13]), -32700, "excessive nesting");
    assert!(out[13]["error"]["message"].as_str().unwrap().contains("depth"));
    assert_eq!(out[14]["id"].as_str(), Some("ok"));
    assert!(out[14]["result"].as_object().is_some());
    // Error reply: id is null when it is unusable.
    assert!(out[0]["id"].is_null());
}

#[test]
fn error_response_keeps_request_id() {
    let mut r = rig(Policy::read_only_all(), false);
    let out = run(&mut r.server, &[r#"{"jsonrpc":"2.0","id":"abc","method":"nope"}"#, r#"{"jsonrpc":"1.0","id":77,"method":"ping"}"#]);
    assert_eq!(out[0]["id"].as_str(), Some("abc"));
    assert_eq!(err_code(&out[0]), -32601);
    assert_eq!(out[1]["id"].as_u64(), Some(77));
}

#[test]
fn requests_before_initialize_are_refused() {
    let mut r = rig(Policy::read_only_all(), false);
    let out = run(&mut r.server, &[r#"{"jsonrpc":"2.0","id":1,"method":"tools/list"}"#, &call(2, "list_panes", "{}")]);
    assert_eq!(err_code(&out[0]), -32002);
    assert_eq!(err_code(&out[1]), -32002);
}

#[test]
fn bad_initialize_params() {
    let mut r = rig(Policy::read_only_all(), false);
    let out = run(
        &mut r.server,
        &[
            r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}"#,
            r#"{"jsonrpc":"2.0","id":2,"method":"initialize","params":{"protocolVersion":"2025-11-25"}}"#,
            r#"{"jsonrpc":"2.0","id":3,"method":"initialize","params":{"protocolVersion":5,"capabilities":{},"clientInfo":{}}}"#,
            r#"{"jsonrpc":"2.0","id":4,"method":"tools/list"}"#,
        ],
    );
    assert_eq!(err_code(&out[0]), -32602);
    assert_eq!(err_code(&out[1]), -32602);
    assert_eq!(err_code(&out[2]), -32602);
    assert_eq!(err_code(&out[3]), -32002, "still not initialized after invalid initialize calls");
}

#[test]
fn bad_tools_call() {
    let mut r = rig(Policy::read_only_all(), false);
    let out = session(
        &mut r.server,
        &[
            r#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{}}"#,
            r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":7}}"#,
            r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"rm_rf"}}"#,
            r#"{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"list_panes","arguments":[]}}"#,
            r#"{"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"list_panes","arguments":{"x":1}}}"#,
            r#"{"jsonrpc":"2.0","id":6,"method":"tools/call","params":{"name":"read_lines","arguments":{"lines":"3"}}}"#,
            r#"{"jsonrpc":"2.0","id":7,"method":"tools/call","params":{"name":"read_lines","arguments":{}}}"#,
            r#"{"jsonrpc":"2.0","id":8,"method":"resources/list"}"#,
            r#"{"jsonrpc":"2.0","id":9,"method":"tools/call","params":{"name":"list_panes"}}"#,
        ],
    );
    assert_eq!(err_code(&out[0]), -32602);
    assert_eq!(err_code(&out[1]), -32602);
    assert_eq!(err_code(&out[2]), -32602, "unknown tool: protocol error");
    assert!(out[2]["error"]["message"].as_str().unwrap().contains("rm_rf"));
    assert_eq!(err_code(&out[3]), -32602);
    assert!(is_error(&out[4]), "unknown argument: tool execution error");
    assert!(is_error(&out[5]) && is_error(&out[6]));
    assert_eq!(err_code(&out[7]), -32601);
    assert!(!is_error(&out[8]), "missing arguments = empty object");
}

#[test]
fn oversized_line_is_rejected_and_session_continues() {
    let mut r = rig(Policy::read_only_all(), false);
    let huge = format!(r#"{{"jsonrpc":"2.0","id":1,"method":"ping","params":{{"pad":"{}"}}}}"#, "a".repeat(termira_api::server::MAX_LINE_BYTES));
    let out = run(&mut r.server, &[&huge, r#"{"jsonrpc":"2.0","id":2,"method":"ping"}"#]);
    assert_eq!(out.len(), 2);
    assert_eq!(err_code(&out[0]), -32600);
    assert_eq!(out[1]["id"].as_u64(), Some(2));
    assert!(out[1]["result"].as_object().is_some());
}

#[test]
fn invalid_utf8_line() {
    let mut r = rig(Policy::read_only_all(), false);
    let mut input = b"{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"p\xff\"}\n".to_vec();
    input.extend_from_slice(b"{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"ping\"}\n");
    let mut out = Vec::new();
    r.server.serve(std::io::Cursor::new(input), &mut out).unwrap();
    let lines: Vec<_> = String::from_utf8(out).unwrap().lines().map(|l| termira_json::parse(l).unwrap()).collect();
    assert_eq!(err_code(&lines[0]), -32700);
    assert_eq!(lines[1]["id"].as_u64(), Some(2));
}

#[test]
fn notifications_and_responses_get_no_reply() {
    let mut r = rig(Policy::read_only_all(), false);
    let out = run(
        &mut r.server,
        &[
            r#"{"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":1}}"#,
            r#"{"jsonrpc":"2.0","method":"tools/list"}"#,
            r#"{"jsonrpc":"2.0","id":1,"result":{}}"#,
            r#"{"jsonrpc":"2.0","id":2,"error":{"code":1,"message":"x"}}"#,
        ],
    );
    assert!(out.is_empty());
}

#[test]
fn handle_line_is_usable_directly() {
    let mut r = rig(Policy::read_only_all(), false);
    assert!(r.server.handle_line(r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#).is_none());
    let reply = r.server.handle_line(r#"{"jsonrpc":"2.0","id":1,"method":"ping"}"#).unwrap();
    assert_eq!(reply, r#"{"id":1,"jsonrpc":"2.0","result":{}}"#);
}
