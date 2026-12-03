//! The client against a fake local HTTP server (a real TCP socket on 127.0.0.1).

use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::mpsc;
use std::time::Duration;

use termira_assistant::{ask, Error, Provider, Settings};

/// Serves one connection: returns the raw request through the channel, answers with `reply`.
fn serve(reply: Vec<u8>) -> (u16, mpsc::Receiver<String>) {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let (mut s, _) = l.accept().unwrap();
        let mut req = Vec::new();
        let mut buf = [0u8; 4096];
        loop {
            let n = s.read(&mut buf).unwrap();
            req.extend_from_slice(&buf[..n]);
            let text = String::from_utf8_lossy(&req).into_owned();
            if let Some(h) = text.find("\r\n\r\n") {
                let len = text.lines().find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length:").map(|v| v.trim().parse::<usize>().unwrap())).unwrap_or(0);
                if req.len() >= h + 4 + len {
                    break;
                }
            }
        }
        tx.send(String::from_utf8_lossy(&req).into_owned()).unwrap();
        s.write_all(&reply).unwrap();
    });
    (port, rx)
}

fn http(status: &str, body: &str) -> Vec<u8> {
    format!("HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).into_bytes()
}

fn settings(provider: Provider, port: u16, base: &str) -> Settings {
    Settings { provider, endpoint: format!("http://127.0.0.1:{port}{base}"), model: "m1".into(), api_key_env: String::new(), timeout: Duration::from_secs(5) }
}

#[test]
fn ollama_round_trip() {
    let (port, rx) = serve(http("200 OK", r#"{"message":{"role":"assistant","content":"Try \u001b[31mcargo clean"}}"#));
    let a = ask(&settings(Provider::Ollama, port, ""), "Explain", "error: boom").unwrap();
    assert_eq!(a, "Try cargo clean", "escape sequences of the answer are removed");
    let req = rx.recv().unwrap();
    assert!(req.starts_with("POST /api/chat HTTP/1.1\r\n"), "{req}");
    assert!(!req.to_lowercase().contains("authorization"));
    let body: serde_json::Value = serde_json::from_str(req.split("\r\n\r\n").nth(1).unwrap()).unwrap();
    assert_eq!(body["model"], "m1");
    assert_eq!(body["stream"], false);
    assert!(body["messages"][1]["content"].as_str().unwrap().contains("error: boom"));
}

#[test]
fn openai_compatible_with_key_from_env_and_chunked_reply() {
    let body = r#"{"choices":[{"message":{"content":"ok chunked"}}]}"#;
    let (a, b) = body.split_at(10);
    let reply = format!("HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n{:x}\r\n{a}\r\n{:x}\r\n{b}\r\n0\r\n\r\n", a.len(), b.len());
    let (port, rx) = serve(reply.into_bytes());
    // SAFETY-free: a variable name unique to this test.
    unsafe { std::env::set_var("TERMIRA_TEST_ASSISTANT_KEY", "s3cret") };
    let mut s = settings(Provider::OpenAi, port, "/v1");
    s.api_key_env = "TERMIRA_TEST_ASSISTANT_KEY".into();
    assert_eq!(ask(&s, "q", "c").unwrap(), "ok chunked");
    let req = rx.recv().unwrap();
    assert!(req.starts_with("POST /v1/chat/completions HTTP/1.1\r\n"), "{req}");
    assert!(req.contains("Authorization: Bearer s3cret\r\n"));
}

#[test]
fn http_error_and_json_error() {
    let (port, _rx) = serve(http("404 Not Found", r#"{"error":"model 'm1' not found"}"#));
    match ask(&settings(Provider::Ollama, port, ""), "q", "c") {
        Err(Error::Status(404, m)) => assert!(m.contains("not found")),
        o => panic!("{o:?}"),
    }
    let (port, _rx) = serve(http("200 OK", r#"{"error":"loading"}"#));
    assert!(matches!(ask(&settings(Provider::Ollama, port, ""), "q", "c"), Err(Error::Protocol(m)) if m == "loading"));
    let (port, _rx) = serve(http("200 OK", "not json"));
    assert!(matches!(ask(&settings(Provider::Ollama, port, ""), "q", "c"), Err(Error::Protocol(_))));
}

#[test]
fn silent_server_times_out() {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    let mut s = settings(Provider::Ollama, port, "");
    s.timeout = Duration::from_millis(300);
    let t = std::time::Instant::now();
    assert!(matches!(ask(&s, "q", "c"), Err(Error::Network(_))));
    assert!(t.elapsed() < Duration::from_secs(3));
    drop(l);
}

#[test]
fn refused_before_any_network_use() {
    let mut s = settings(Provider::Ollama, 1, "");
    s.endpoint = "ftp://api.example.com".into();
    assert!(matches!(ask(&s, "q", "c"), Err(Error::Config(_))));
    s.endpoint = "http://example.org:8080".into();
    s.api_key_env = "HOME".into();
    assert!(matches!(ask(&s, "q", "c"), Err(Error::Config(m)) if m.contains("loopback")), "a key never leaves for a remote host");
    s.endpoint = "http://127.0.0.1:1".into();
    s.api_key_env = "TERMIRA_TEST_UNSET_VAR".into();
    assert!(matches!(ask(&s, "q", "c"), Err(Error::Config(m)) if m.contains("not set")));
    s.api_key_env.clear();
    s.model.clear();
    assert!(matches!(ask(&s, "q", "c"), Err(Error::Config(_))));
}
