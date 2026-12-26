# termira control API

Specification of the API carried by the `termira-api` crate (MCP server, authorizations, audit, IPC client) and foundation of future
scripting. The tool names, arguments and results described here are the contract: a script engine will expose them
as they are. JSON is handled by `termira-json` (RFC 8259, depth 128, lines of 4 MiB at most).

## 1. Architecture

```
agent / MCP client ──stdio──> McpServer ──> Executor ──> Backend ──IPC (termira-ipc)──> termira
                                  │            │  ├ Policy   (authorization list)
                                  │            │  ├ Audit    (timestamped log)
                                  │            │  └ Confirmer (confirmation callback)
```

- `McpServer`: JSON-RPC 2.0, one JSON message per line (stdio). No notion of a terminal.
- `Executor`: applies policy, confirmation and audit, then calls the `Backend`.
- `Backend` (trait): `version`, `list_panes`, `read_text`, `last_output`, `send_text`, `open`. `Client` implements it
  on top of the current IPC protocol (`termira_ipc::Request`/`Response`, Unix socket, one request per connection); the tests
  use a fake terminal and a fake IPC server.
- Binary: `termira-mcp --socket PATH --policy FILE [--audit FILE] [--prompt-marker TEXT]`. Without `--policy`, everything is
  refused. Confirmations are asked on `/dev/tty` (stdin and stdout carry the protocol); unreachable terminal =
  refusal.

## 2. MCP protocol

### 2.1 Versions (verified on modelcontextprotocol.io on 2026-11-27)

| Revision | Era | Supported |
|---|---|---|
| 2026-07-28 | modern: no handshake, version and identity in `params._meta` of each request, `server/discover` mandatory | yes |
| 2025-11-25, 2025-06-18, 2025-03-26, 2024-11-05 | legacy: `initialize` then `notifications/initialized` | yes |

The server is "dual-era": a request carrying `params._meta["io.modelcontextprotocol/protocolVersion"]` is served
statelessly; otherwise the legacy handshake is required before `tools/*`.

### 2.2 Legacy era

1. Client: `initialize` with `protocolVersion`, `capabilities`, `clientInfo` (all three required, otherwise `-32602`).
2. Server: the same `protocolVersion` if known, otherwise `2025-11-25` (the client decides to stay or leave);
   `capabilities: {"tools":{"listChanged":false}}`, `serverInfo`, `instructions`.
3. Client: notification `notifications/initialized` (no reply). This server accepts `tools/*` as soon as `initialize`
   has succeeded.
4. `ping` is accepted at any time; `tools/list` and `tools/call` before `initialize`: error `-32002`.

### 2.3 Modern era

- `server/discover` returns `supportedVersions`, `capabilities`, `_meta["io.modelcontextprotocol/serverInfo"]`,
  `instructions`.
- Results carry `"resultType":"complete"`.
- Unknown `_meta` version: error `-32022` with `data: {"supported":[…], "requested":"…"}`.

### 2.4 Errors

| Code | Case |
|---|---|
| -32700 | invalid JSON (precise message: line, column, byte), invalid UTF-8, depth > 128 |
| -32600 | batch (array), non-object, `jsonrpc` ≠ "2.0", `id` neither string nor integer, `method` absent or not text, line > 4 MiB |
| -32601 | unknown method |
| -32602 | invalid parameters, **unknown tool** |
| -32002 | `tools/*` before `initialize` |
| -32022 | protocol version not supported (modern era) |

Errors from running a tool (policy refusal, invalid argument, pane not found, user refusal,
terminal failure) are **not** JSON-RPC errors: result `isError: true` with an explanatory text, so that
the agent can correct it.

### 2.5 A tool's result

```json
{"content":[{"type":"text","text":"{\"panes\":[...]}"}],
 "structuredContent":{"panes":[...]}, "isError":false}
```

The text is the compact serialization of `structuredContent`. Read tools add `"untrusted": true`.

## 3. Tools

`pane` is an integer identifier (see `list_panes`); by default, the pane that has focus. Unknown arguments are
refused.

| Tool | Arguments | Result (`structuredContent`) | Write |
|---|---|---|---|
| `list_panes` | – | `{panes:[{id,tab,title,tab_title,cwd,group,focused,cols,rows,running}]}` (authorized panes only) | no |
| `get_state` | – | `{version,panes,tabs,focused,status,permissions:{tools,allow_write,writes_used,max_writes}}`; `status` is `{left,right}` of the status bar, `null` when it is hidden or the focused pane is not authorized | no |
| `read_screen` | `pane?` | `{pane,text,truncated,untrusted}` | no |
| `read_lines` | `lines` (1..`max_read_lines`), `pane?` | same (the last N lines of the history) | no |
| `read_last_output` | `pane?` | same (output of the last command block) | no |
| `send_input` | `text`, `pane?` | `{pane,sent_bytes}` | **yes** |
| `open_pane` | `kind` (`tab`\|`split`), `orientation?` (`horizontal`\|`vertical`), `pane?`, `cwd?`, `command?`, `title?` | `{id}` | **yes** |

Read texts are truncated at 1 MiB (`truncated: true`). `send_input` writes the text as-is: a newline
submits the command.

### 3.1 Known limit: last command block

The terminal knows the blocks (OSC 133) but the current IPC protocol has no request to read them (and `termira-ipc` must
not change here). `Client` therefore infers the output from the text between the two last lines starting with a
prompt marker (`--prompt-marker`, e.g. `"$ "`). Without a marker, `read_last_output` fails with a clear message.
Target: a dedicated IPC request, and the `Backend` trait will not have to change.

## 4. Authorizations

JSON file, strict (any unknown key or tool is a load error):

```json
{
  "allow_write": false,
  "max_read_lines": 2000,
  "max_input_bytes": 4096,
  "max_writes": 100,
  "refuse_echoed_input": true,
  "tools": {
    "list_panes":  { "panes": ["*"] },
    "read_screen": { "panes": ["id:3", "title:build", "group:ci"] },
    "send_input":  { "panes": ["id:3"] },
    "open_pane":   { "panes": ["id:3"], "new_tab": true }
  }
}
```

- **Explicit list**: an absent tool is refused and is not announced by `tools/list`. With no file: everything refused.
- **Per pane**: selectors `*`, `id:N` (or integer), `title:T` (exact), `group:G`. `list_panes` and `get_state` show
  only the authorized panes. The default pane (focus) is checked like the others, after resolution to an
  identifier.
- **Read-only by default**: `send_input` and `open_pane` require `allow_write: true` **in addition** to being listed.
  `open_pane` with `kind:"tab"` requires `new_tab: true` (a tab is tied to no pane).
- `max_writes`: cap on writes per session; `max_input_bytes`: size of `send_input`.
- An action refused by the policy never asks the user.

## 5. Confirmation and untrusted output

- Every write calls the `Confirmer` callback (`FnMut(&ConfirmRequest) -> bool`) with the tool, the pane,
  a summary sentence and the exact text. **There is no automatic mode**; `confirm::deny_all()` is the safe
  value, `confirm::tty_confirmer()` asks the question on `/dev/tty` (escaped text, never interpreted).
- **Never an implicit execution of a command read from an output**: the server never turns an output into
  input. It also remembers what was read (256 KiB): an input or command that copies a piece of it (≥ 4
  characters, per line or whole) is refused without a question (`refuse_echoed_input: true`, default), or submitted for
  confirmation with `echoed_from_output = true` if the option is disabled. This is a defense-in-depth
  heuristic; the guarantee remains the mandatory confirmation. Tool descriptions remind the agent that
  outputs are data.

## 6. Audit log

One JSON line per event, append-only, file created in mode 0600:

```json
{"ts":"2026-11-27T10:00:00.001Z","event":"approved","tool":"send_input","pane":2,"detail":null}
```

Events: `session_start`, `initialize`, `call`, `confirm_request`, `approved`, `declined`, `denied`, `executed`,
`error`, `result`, `session_end`. Input and commands are logged only by length and a 200-character
escaped preview. **Fail closed**: if the log is active and its write fails, the call is refused.

## 7. Library client

```rust
let mut c = termira_api::Client::new("/run/user/1000/termira.sock").with_prompt_marker("$ ");
let panes = c.list_panes()?;                       // Backend trait
c.send_text(panes[0].id, "ls\n")?;
let r = c.call(&termira_ipc::Request::Ping)?;           // raw IPC request
```

## 8. Toward scripting

A script engine will call `Executor::call(name, arguments)`: same tools, same authorizations, same
confirmation, same audit. The `Backend` trait allows a host built into the application without going through the socket.

## 9. Not verified

- The exact behavior of MCP clients faced with `listChanged: false` or with the absence of `resultType` in the legacy era.
- The code `-32002` (not initialized) comes from common practice, not from the specification.
- The exact form of `server/discover` outside the published examples; the "input required" mechanism (MRTR) and the
  tasks of revision 2026-07-28 are not implemented (not needed: no tool is asynchronous).
- A **scripted client** (JSON-RPC over stdio, written for the trial) was played against `termira-mcp` and the real application on 2026-11-28: `tools/list` before `initialize` → `-32002`; `initialize` (version `2025-11-25`, `serverInfo`, `tools` capability); `tools/list` (4 read tools only with a read-only policy: `send_input` and `open_pane` are not announced); `list_panes` and `read_screen` (real text of the screen, `untrusted: true`); `send_input` refused by the policy; unknown tool → `-32602`; unknown argument → `isError`. On 2026-11-30 an **off-the-shelf MCP client** was tried: Claude Code 2.1.332 (`claude -p --strict-mcp-config --mcp-config …`, read-only policy, real application under virtual KWin): the stdio server was started, the handshake and `tools/list` accepted (the model saw exactly `list_panes` and `read_screen`), `list_panes` then `read_screen` returned the real screen (the marker echoed in the pane was found); the audit log shows the two calls with `is_error: false`. Other clients (Cursor, Zed, MCP Inspector…) remain untried.
