//! JSON-RPC 2.0: strict parsing of incoming messages, construction of replies.

use termira_json::Value;

pub const PARSE_ERROR: i64 = -32700;
pub const INVALID_REQUEST: i64 = -32600;
pub const METHOD_NOT_FOUND: i64 = -32601;
pub const INVALID_PARAMS: i64 = -32602;
pub const INTERNAL_ERROR: i64 = -32603;
/// Server not initialized (code from common MCP server practice, not fixed by the specification).
pub const NOT_INITIALIZED: i64 = -32002;
/// `UnsupportedProtocolVersionError` from the 2026-07-28 revision.
pub const UNSUPPORTED_VERSION: i64 = -32022;

#[derive(Debug, Clone, PartialEq)]
pub enum Incoming {
    Request { id: Value, method: String, params: Value },
    Notification { method: String, params: Value },
    /// A client's reply to a server request: ignored (this server does not emit any).
    Response,
    /// Unusable message: we reply with `id` (null if unknown).
    Bad { id: Value, code: i64, message: String },
}

fn bad(id: Value, code: i64, message: impl Into<String>) -> Incoming {
    Incoming::Bad { id, code, message: message.into() }
}

pub fn parse_message(line: &str) -> Incoming {
    let v = match termira_json::parse(line) {
        Ok(v) => v,
        Err(e) => return bad(Value::Null, PARSE_ERROR, format!("invalid JSON: {e}")),
    };
    let Some(obj) = v.as_object() else {
        let what = if v.as_array().is_some() { "JSON-RPC batches are not supported" } else { "a JSON-RPC object is expected" };
        return bad(Value::Null, INVALID_REQUEST, what);
    };
    // Identifier: string or integer; echoed as-is in errors when it is usable.
    let id = match obj.get("id") {
        None => None,
        Some(i @ Value::String(_)) => Some(i.clone()),
        Some(Value::Number(n)) if !n.is_float() => Some(Value::Number(*n)),
        Some(_) => return bad(Value::Null, INVALID_REQUEST, "\"id\" must be a string or an integer"),
    };
    if obj.get("jsonrpc").and_then(Value::as_str) != Some("2.0") {
        return bad(id.unwrap_or(Value::Null), INVALID_REQUEST, "\"jsonrpc\" must be \"2.0\"");
    }
    let Some(method) = obj.get("method") else {
        if obj.contains_key("result") || obj.contains_key("error") {
            return Incoming::Response;
        }
        return bad(id.unwrap_or(Value::Null), INVALID_REQUEST, "missing \"method\"");
    };
    let Some(method) = method.as_str() else {
        return bad(id.unwrap_or(Value::Null), INVALID_REQUEST, "\"method\" must be a string");
    };
    let params = match obj.get("params") {
        None => Value::Object(Default::default()),
        Some(p @ Value::Object(_)) => p.clone(),
        Some(_) => return bad(id.unwrap_or(Value::Null), INVALID_PARAMS, "\"params\" must be an object"),
    };
    match id {
        Some(id) => Incoming::Request { id, method: method.to_string(), params },
        None => Incoming::Notification { method: method.to_string(), params },
    }
}

pub fn result_line(id: &Value, result: Value) -> String {
    let msg = Value::object([("jsonrpc", "2.0".into()), ("id", id.clone()), ("result", result)]);
    termira_json::to_string(&msg)
}

pub fn error_line(id: &Value, code: i64, message: &str, data: Option<Value>) -> String {
    let mut err = Value::object([("code", Value::from(code)), ("message", message.into())]);
    if let (Some(d), Some(o)) = (data, err.as_object_mut()) {
        o.insert("data".into(), d);
    }
    let msg = Value::object([("jsonrpc", "2.0".into()), ("id", id.clone()), ("error", err)]);
    termira_json::to_string(&msg)
}
