//! Optional built-in assistant: explains or suggests from a piece of terminal text.
//!
//! Principles:
//! * strictly opt-in: nothing in this crate runs unless the application calls [`ask`], which it
//!   only does after an explicit action and a confirmation showing the destination and a preview
//!   (first lines) of the text, which is then sent whole;
//! * HTTP/1.1 over `std::net::TcpStream`, JSON through `serde_json`;
//! * `http://` (local Ollama or gateway) and `https://` (hosted APIs): TLS through `rustls`, certificate
//!   chain and host name always verified against the system roots,
//!   TLS 1.2 or newer, no way to disable verification;
//! * a personal API key is read from an environment variable at request time, never from a file,
//!   and is only sent over `https://` or to a loopback host;
//! * the answer is untrusted text: it is sanitized and never executed.

mod http;
mod p521;
mod redact;

use std::time::Duration;

pub use http::{parse_endpoint, Endpoint};
pub use redact::{redact, sanitize};

/// Kind of server spoken to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Provider {
    /// Ollama native API: `POST /api/chat`.
    Ollama,
    /// OpenAI-compatible API: `POST {base}/chat/completions`.
    OpenAi,
}

impl Provider {
    pub fn parse(s: &str) -> Option<Provider> {
        match s {
            "ollama" => Some(Provider::Ollama),
            "openai-compatible" => Some(Provider::OpenAi),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Provider::Ollama => "Ollama",
            Provider::OpenAi => "OpenAI-compatible server",
        }
    }
}

/// Everything needed for a request.
#[derive(Debug, Clone)]
pub struct Settings {
    pub provider: Provider,
    pub endpoint: String,
    pub model: String,
    /// Name of the environment variable holding the key (empty: no key).
    pub api_key_env: String,
    pub timeout: Duration,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_block_cut_by_truncation_does_not_leak() {
        let t = "intro\n-----BEGIN RSA PRIVATE KEY-----\nSECRETLINE1\nSECRETLINE2\n-----END RSA PRIVATE KEY-----\nlast";
        // max_lines = 3 would start inside the block if truncation came first
        let out = prepare_context(t, 3);
        assert!(!out.contains("SECRETLINE"), "{out}");
        assert!(out.ends_with("last"));
    }

    #[test]
    fn context_is_bounded() {
        let big = "x".repeat(200_000);
        assert!(prepare_context(&big, 10).len() <= MAX_CONTEXT_BYTES);
        let multi = "é".repeat(100_000);
        assert!(prepare_context(&multi, 10).len() <= MAX_CONTEXT_BYTES);
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// Settings that cannot work (bad URL, key towards a remote host, no model).
    Config(String),
    Network(String),
    /// Non-200 status.
    Status(u16, String),
    /// Unexpected reply.
    Protocol(String),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Config(s) | Error::Network(s) | Error::Protocol(s) => f.write_str(s),
            Error::Status(c, s) => write!(f, "HTTP {c}: {s}"),
        }
    }
}

impl std::error::Error for Error {}

/// Largest context sent, in bytes.
pub const MAX_CONTEXT_BYTES: usize = 64 * 1024;

/// Prepares the text to send: control sequences removed, secrets masked **on the whole text first**
/// (so a key block cut by the truncation cannot leak), then only the last `max_lines` lines and
/// `MAX_CONTEXT_BYTES` bytes are kept.
pub fn prepare_context(raw: &str, max_lines: usize) -> String {
    let clean = redact(&sanitize(raw));
    let lines: Vec<&str> = clean.lines().collect();
    let tail = lines[lines.len().saturating_sub(max_lines)..].join("\n");
    if tail.len() <= MAX_CONTEXT_BYTES {
        return tail;
    }
    let mut start = tail.len() - MAX_CONTEXT_BYTES;
    while !tail.is_char_boundary(start) {
        start += 1;
    }
    tail[start..].to_string()
}

/// Validates the settings without touching the network.
pub fn check(s: &Settings) -> Result<Endpoint, Error> {
    let ep = parse_endpoint(&s.endpoint)?;
    if s.model.trim().is_empty() {
        return Err(Error::Config("assistant.model is empty".into()));
    }
    if !s.api_key_env.is_empty() && !ep.may_carry_key() {
        return Err(Error::Config("an API key is only sent over https:// or to a loopback host".into()));
    }
    Ok(ep)
}

const SYSTEM: &str = "You are a terminal assistant built into a terminal emulator. The user shares the text of a command and its output, or a selection. Explain what happened and suggest next steps concisely, in plain text without Markdown tables. Suggested commands are only suggestions: you cannot run anything.";

/// JSON body and path of the request.
pub fn build_request(s: &Settings, ep: &Endpoint, question: &str, context: &str) -> (String, String) {
    let user = format!("{question}\n\n```\n{context}\n```");
    let messages = serde_json::json!([{"role": "system", "content": SYSTEM}, {"role": "user", "content": user}]);
    match s.provider {
        Provider::Ollama => (format!("{}/api/chat", ep.base), serde_json::json!({"model": s.model, "messages": messages, "stream": false}).to_string()),
        Provider::OpenAi => (format!("{}/chat/completions", ep.base), serde_json::json!({"model": s.model, "messages": messages, "stream": false}).to_string()),
    }
}

/// Extracts the answer text from a reply body.
pub fn parse_reply(provider: Provider, body: &str) -> Result<String, Error> {
    let v: serde_json::Value = serde_json::from_str(body).map_err(|e| Error::Protocol(format!("invalid JSON reply: {e}")))?;
    let text = match provider {
        Provider::Ollama => v.pointer("/message/content"),
        Provider::OpenAi => v.pointer("/choices/0/message/content"),
    }
    .and_then(|t| t.as_str());
    match text {
        Some(t) => Ok(sanitize(t)),
        None => {
            let err = v.get("error").map(|e| e.as_str().map(str::to_string).unwrap_or_else(|| e.to_string()));
            Err(Error::Protocol(err.map(|e| sanitize(&e)).unwrap_or_else(|| "reply without an answer".into())))
        }
    }
}

/// Sends the question and the (already redacted) context, waits for the full answer.
pub fn ask(s: &Settings, question: &str, context: &str) -> Result<String, Error> {
    ask_with_roots(s, question, context, &[])
}

/// Like [`ask`], trusting `extra_roots` (DER certificates of a private CA) in addition to the usual roots.
/// Verification itself is never relaxed.
pub fn ask_with_roots(s: &Settings, question: &str, context: &str, extra_roots: &[Vec<u8>]) -> Result<String, Error> {
    let extra: Vec<rustls::pki_types::CertificateDer<'static>> = extra_roots.iter().map(|d| rustls::pki_types::CertificateDer::from(d.clone())).collect();
    let ep = check(s)?;
    let key = if s.api_key_env.is_empty() { None } else { std::env::var(&s.api_key_env).ok().filter(|k| !k.is_empty()) };
    if !s.api_key_env.is_empty() && key.is_none() {
        return Err(Error::Config(format!("environment variable {} is not set", s.api_key_env)));
    }
    let (path, body) = build_request(s, &ep, question, context);
    let reply = http::post_json(&ep, &path, &body, key.as_deref(), s.timeout, &extra)?;
    parse_reply(s.provider, &reply)
}
