# Multiplexer (`termira-mux`)

`termira-mux` generalizes the "keeper" of `termira-term` (one PTY per daemon) into a real multiplexer daemon:
one daemon per user holds N panes, the state of their terminals and the tree
sessions > windows > tabs > panes. The interface is only a client: if it crashes or
closes, the shells continue and one reattaches later. MIT license, no new dependency
(`libc`, `serde`/`serde_json` already in the workspace, `termira-term`, `termira-layout`); the architecture
is inspired by tmux, by WezTerm (domains) and by terminator-rust's `terminator-session`, without
taking any code from them.

## Architecture

```
 client GUI ──┐                       ┌─ Pane 1: PTY + shell + Term (termira-term) ─ reader
 client CLI ──┼─ unix socket 0600 ──► │─ Pane 2: …
 ssh host … mux proxy ─ stdin/stdout ─┘   tree: sessions > windows (Workspace) > tabs > panes
```

| Module | Role |
|---|---|
| `daemon` | shared state, accept loop, periodic save, restore, shutdown |
| `conn` | one connection: handshake, request/response loop, dispatch |
| `pane` | one pane: PTY, `Term` kept up to date on the daemon side, subscribers, send queue bounded per client |
| `snapshot` | `Term` -> VT stream (screen + scrollback) replayable by any emulator |
| `state` | persistent tree (`termira_layout::Workspace` for windows/tabs/splits) |
| `persist` | `layout.json` + `pane-N.snap`, atomic writes in 0600 |
| `proto`, `codec` | versioned binary messages, bounded read with no panic |
| `client`, `domain`, `proxy` | client API, unix/SSH/TLS domains, stdio proxy mode |
| `tls` | TLS 1.3 listener and client (`rustls`, RustCrypto provider), certificates, fingerprint pinning |

Each pane has a reader thread: it reads the PTY, advances the daemon's `Term` then broadcasts
the raw bytes to subscribers, all under the pane lock. Attach takes the same lock:
snapshot then subscription are therefore atomic, with no byte lost or duplicated between the two.

Default paths: `$XDG_RUNTIME_DIR/termira/mux/{mux.sock,token}` (fallback under the
temporary directory, `termira-UID`) and `$XDG_STATE_HOME/termira/mux/` (or
`~/.local/state/…`) for `layout.json` and the snapshots.

## Protocol (version 1)

Frame: `[type: u8][length: u32 LE][req: u32 LE][body]` (the length counts `req` and the body),
integers in little-endian, strings and bytes prefixed by their `u32` length, bounded lists.
`req` != 0: request (the server replies with the same `req`); `req` = 0: request with no reply
(`Input`) or server event.

Handshake: the client sends `Hello { "TRMX", min, max, token, name }`; the server keeps the
highest common version (`HelloOk`) or replies `Err(Version)`. Before authentication, frames
are limited to 4 KiB and the read to 5 s. After: frames up to 64 MiB.

Requests: `ListSessions`, `GetTree` (JSON `SessionTree`), `CreateSession`, `NewWindow`, `NewTab`,
`Split`, `KillPane`, `KillSession`, `FocusPane`, `SelectTab`, `Attach`, `Detach`, `Input`,
`Resize`, `Respawn`, `Ping`, `SaveNow`, `Shutdown`. Replies: `Ok`, `Err{code,message}`,
`Sessions`, `Tree`, `Created`, `Snapshot`, `Pong`. Events: `Output{pane,data}`,
`PaneExit`, `TreeChanged{session}` (broadcast to every client), `Title`.

`Attach` returns `Snapshot` (VT stream of the history and the screen, at most `max_lines` lines,
`cols`x`rows`, `readonly` flag), then the `Output`s follow. A client can attach to several
panes on the same connection.

### Security

* runtime directory 0700, socket 0600, token file 0600; the daemon refuses any peer whose
  UID (`SO_PEERCRED`) differs from its own;
* random 256-bit token (`/dev/urandom`) regenerated on every start, compared in constant
  time;
* any malformed input (magic, length, type, counter, UTF-8) closes the connection with an
  error; no decode can panic or allocate more than the frame limit;
* a client that is too slow (queue of 1024 frames full) is disconnected instead of blocking the pane; it
  will reattach and receive a snapshot.

## Persistence and daemon restart

Every 30 s (configurable, `DaemonConfig::snapshot_interval`), on `SaveNow` and on shutdown, the
daemon writes `layout.json` (tree, descriptions, next identifier) and a VT snapshot per
pane. On restart, the tree is reloaded: each pane comes back **dead and read-only**
(`dead`), with its history. A process cannot be resurrected: `Respawn` relaunches a
shell in the pane, keeping the old content above.

## Programs under a pane

`termira_mux::procs::descendant_cmdlines(pid)` lists the command lines of a shell's descendants (`/proc`); the application uses it
to re-recognize an agent in a pane that lives in the daemon (see `docs/AGENTS.md`).

## Domains

* **unix**: `Domain::Unix(Paths)`; token read from the local file.
* **ssh**: `Domain::Ssh(SshDomain)` launches `ssh -T -o BatchMode=yes … -- [user@]host termira
  mux proxy` (argv, never a shell string; host starting with `-` refused). On the remote side,
  `run_stdio_proxy` relays stdin/stdout to the daemon socket; if `Hello` carries an empty
  token, the proxy puts the local token there (SSH authentication counts as proof of identity). The remote
  daemon must be running (`ensure_daemon` on the remote side, or a user service).
  **Verified for real** (`crates/termira/tests/mux_ssh.rs`): an unprivileged `sshd` on 127.0.0.1 with throwaway keys, the real
  `termira mux daemon`, then `Domain::Ssh` -> `ssh ... termira mux proxy`: ping, session creation, input and output through SSH, session listing.
  The test is skipped when `sshd`/`ssh-keygen` are missing. (It found that the default remote command used to be the non-existent `termira mux-proxy`.)
  **From the interface** (decision 2026-11-30): declare the domain in the configuration, then `termira --domain NAME` or the launcher entry
  `domain: NAME` opens a pane in a session of the remote daemon:

  ```toml
  [[domains]]
  name = "work"
  host = "box.example"          # or a Host alias of ~/.ssh/config (ProxyJump, known_hosts, agent, FIDO keys then apply)
  user = "me"                   # optional
  port = 2222                   # optional
  identity_file = "~/.ssh/id_ed25519_sk"   # optional, given to `ssh -i`
  remote_command = []           # optional argv; empty = ["termira", "mux", "proxy"]
  ```

  Why the system `ssh`: OpenSSH is the best-supported client (host-key checking, agent, `ProxyJump`, FIDO/security keys, certificates) and our
  GPU engine is unaffected (only bytes cross the pipe). Security defaults: the command is an argv, never a shell string; `name`, `host`,
  `user`, `identity_file` and `remote_command` are validated when the configuration loads (no space, no control character, no `@`, no leading `-`),
  and `--` separates the host from the options; `BatchMode=yes` is always on, so a password or passphrase is never asked or stored
  (keys must be usable without a prompt: ssh-agent, or an agent-less key without passphrase); `StrictHostKeyChecking` and `UserKnownHostsFile` are not touched, they stay the user's
  `ssh_config` settings. The remote host needs `termira` in the non-interactive `PATH` and a running `termira mux daemon`.
  `--domain` always opens its own window (it is not forwarded to a running instance). The pane's shell and directory are the remote ones.
* **tls**: `Domain::Tls(TlsDomain)`, implemented in `tls.rs` with `rustls` (pure-Rust RustCrypto provider; **TLS 1.3 only**; see `docs/DEPENDENCIES.md`).
  * Server: `termira mux daemon --listen-tls ADDR` (library: `DaemonConfig::tls`). A self-signed ECDSA P-256 certificate
    is generated on first run in `<state>/tls/server.crt` (DER) and `server.key` (PKCS#8, mode 0600), valid 5 years; the
    fingerprint (`SHA256:aa:bb:...`) is printed at every start. There is **no plaintext TCP listener at all**: TCP is TLS or nothing,
    so there is no plaintext mode to refuse on non-loopback addresses. At most 64 simultaneous connections, 10 s handshake deadline,
    TCP keep-alive; the protocol's own 5 s pre-authentication timeout and 4 KiB pre-auth frames still apply behind it.
  * Trust (client): no certificate authority. `Trust::Pin(fingerprint)` (`--pin`) or `Trust::KnownHosts` (file
    `<state>/tls/known_hosts`, lines `ADDR sha256:HEX`): an address already listed must match; an unknown address is refused unless
    `--accept-new`, which records it after a successful handshake (trust on first use, like SSH). A changed fingerprint is always
    refused. The pinned certificate's validity period is still enforced (expired or not-yet-valid: refused).
  * Authentication: either the owner token in `Hello` (`TERMIRA_MUX_TOKEN` for the CLI; the file is on the daemon's machine), or a **client
    certificate**: `--allow-client FP,FP` on the daemon makes a certificate mandatory and the listed ones the owner (the same proxy as for SSH
    fills in the token); `termira mux tls-id [--client]` creates the identity and prints its fingerprint; the client side uses `--client-cert`. Without
    `--allow-client`, every TLS client is a guest: an empty token is refused, an invite (`docs/SHARING.md`) works as on the other transports.
  * Reuse: the daemon side is `run_proxy_as` on a socket pair (so authentication, the guest gate, consent and `resume:` secrets are exactly
    those of the Unix socket and SSH); the client side hands the other end of a socket pair to `Client`, so `RoamClient`
    reconnects over TLS like over any other `Connector`. A pump thread (non-blocking TCP, `poll`) does the TLS I/O.
  * CLI: `termira mux list|join --tls ADDR [--pin FP | --accept-new]`. **Verified for real**: `crates/termira-mux/tests/tls.rs`
    (127.0.0.1 sockets, real PTY shell): handshake, session round trip with a sniffing relay proving that neither the typed text nor the token
    cross the wire in clear, wrong fingerprint, expired and not-yet-valid certificates, TOFU and a changed key, non-TLS bytes on the port,
    missing and wrong token, client certificates (listed, absent, unlisted), invite with host consent over TLS.
  * Not done: no certificate rotation command (delete `server.crt`/`.key` and restart; clients must re-pin), no revocation list for client
    certificates other than editing `--allow-client`, no SNI/hostname checks (identity is the pin), no config-file option (flags only),
    no application (GUI) use of TLS domains (same gap as SSH, see below), not tried across a real network or against another TLS implementation.

### TLS from the configuration, rotation and revocation

* `general.mux_tls_listen = "0.0.0.0:7890"` makes `termira mux daemon` listen for TLS 1.3 without `--listen-tls` (the option wins); `general.mux_tls_allow_clients = ["SHA256:..."]` lists the client certificates that are the owner (then a client certificate is mandatory).
* `[[domains]]` with `kind = "tls"`: `address = "host:port"`, `pin = "SHA256:..."` (or the mux `known_hosts` file, `accept_new = true` to record a first-seen server), `client_cert = true` to present `termira mux tls-id --client`. `host`, `user`, `port`, `identity_file`, `remote_command` are for `kind = "ssh"` (the default).
* `termira mux tls-rotate [--client] [--revoke-old]`: new key and certificate; prints the new fingerprint. A running daemon serves a rotated server certificate from its next connection (no restart); clients must pin the new fingerprint. A rotated client certificate has to be listed again (`--allow-client` / `mux_tls_allow_clients`); `--revoke-old` adds the old one to the revocation list.
* `termira mux tls-revoke FINGERPRINT [--reason TEXT]` appends to `tls/revoked` (one fingerprint per line); `termira mux tls-revoke` alone prints the list. The daemon reads the file at every handshake: revocation takes effect for the next connection without a restart; a connection already open is cut too: each live TLS connection checks the file (mtime/size) every 250 ms and, when its client certificate is now listed, sends `close_notify`, closes the socket and ends its session (pane attachments are released, panes keep running), with a line logged on the daemon's stderr; the bound is about one second, B's connection is untouched. An unreadable list refuses every client at the handshake (an open connection stays until the list is readable again). No control request: polling the file is enough.
* Tests: `crates/termira-mux/tests/tls.rs` (`certificat_client_revoque_refuse_sans_redemarrage`, `revocation_coupe_la_connexion_ouverte_sans_toucher_aux_autres`, `rotation_du_certificat_serveur_sans_redemarrage`) and unit tests in `tls.rs`. Loopback only.

## Wiring of the subcommands (to be done by the application)

* `mux daemon`: `Daemon::run_foreground(DaemonConfig::new(Paths::default_for_user()))`
* `mux proxy`: `run_stdio_proxy(&Paths::default_for_user())`
* `mux list|new|attach|kill…`: `ensure_daemon(exe, &paths)` then `Client::connect(&Domain::local())`.
  An interface client replays `SnapshotMsg::data` into its own `Term` then feeds that
  with the `Output`s.

## Sharing and roaming

Invites for guests, host consent, reconnection and local-echo prediction: see `docs/SHARING.md`.

## Known limits

* Snapshot: hyperlinks, underline color, OSC 133 marks and cursor styles are
  not kept; on the alternate screen, only that one is captured (not the hidden primary).
* Sizes: several clients of different sizes share a single PTY; the last
  resize wins (like tmux without `aggressive-resize`). Cells are assumed to be 8x16 px.
* Replies to color queries (OSC 4/10/11): neutral values, the daemon ignores the theme.
* With no client, OSC 52 clipboards and the bell are lost.
* A restarted daemon does not relaunch the shells; a daemon shutdown (`Shutdown`) ends them
  (SIGHUP then SIGKILL after 2 s).
* A single daemon per user; no migration between `layout.json` versions (unknown
  version: start refused rather than silent loss).
* Linux/Unix only (`SO_PEERCRED`, PTY).
* The test `protocole_mal_forme_rejete_sans_panique` lasts ~10 s (handshake timeouts).

## In the application (`general.persistence = "mux"`)

Setting `general.persistence`: `keeper` (default, a small daemon per pane) or `mux` (this multiplexer daemon). With `mux`, a persistent pane
(`persistent = true` in the profile or `--persistent`) is a daemon session; the application is a client of it (`app/mux_pane.rs`):
* the daemon is launched if it is not running (`mux daemon`, detached), a single connection is shared by every pane;
* on open: create the session, or attach if it exists, with the **snapshot** (screen and history) replayed before the following bytes,
  in order and with no loss (bytes that arrived while the snapshot was being written are set aside then replayed);
* closing the application only detaches: the shell continues in the daemon; closing a pane on purpose ends its session;
* the list of persistent sessions is saved with the layout (`[session] restore`) and found again on the next launch.
* `TERMIRA_MUX_DIR`: explicit base directory of the daemon (trials, multiple instances) instead of the XDG locations.
* Verified for real (virtual KWin): launch 1 (command + background task), the application exits, the daemon and the shell survive
  (`mux list`: 1 session, 0 attached); launch 2: same screen found again, a single session, no duplicate.
* The "attach a persistent session" palette (`attach-session`) lists the daemon's sessions when `general.persistence = "mux"` (name, pane count, detached or
  "attached elsewhere (n)"; it never starts a daemon); verified on screen under virtual KWin with a session left detached by a previous launch.
* **Layout operations (2026-12-01)**: `Request::Layout { session, window, op }` with `LayoutOp` (`SetRatio`, `Equalize`, `Rotate`, `Swap`, `ToggleZoom`, `CloseTab`, `MoveTab`, and since 2026-12-01 `MovePane` and `SetTree`) applied by the daemon on the `termira_layout::Workspace` (nothing re-implemented), re-broadcast with `TreeChanged`, refused for guests; `Client::layout`. Test with real PTYs: `disposition_modifiee_et_conservee_au_rattachement` (the tree and the shells survive a client leaving).
* **The GUI uses the tree (2026-12-01, `app/mux_tree.rs`)**: with `mux`, every persistent pane of a window is a pane of ONE daemon session (`termira-tree-…`), no longer a one-pane session. A new tab is `NewTab`, a split is `Split` (next to the nearest sibling already in the tree); closing a pane or a tab kills the daemon pane. The GUI stays the master while it runs: after any change of the workspace (action, mouse, IPC) the event loop compares it with `GetTree` and sends what differs: `SetRatio` (drag or keyboard resize, equalize), `ToggleZoom`, `SelectTab` + `MoveTab`, `FocusPane` (active tab and per-tab focus), and `MovePane` + `SetTree` for the rest (below); not while a drag is in progress. `session.toml` records the session name; on the next launch (or after the window was closed) the workspace is rebuilt from the daemon's tree (tabs, split shape, ratios, orientation, zoom, focus, active tab) and each pane attaches to its live shell with its snapshot. Anything else falls back to the old restore. Test with real PTYs and a real daemon: `the_gui_layout_is_mirrored_and_restored_with_live_shells` (`cargo test -p termira`). Not tried: a real window under a compositor (the unit test drives the same sync and restore code, not the event loop). `keeper` mode and the explicit session attach (palette) are unchanged; Windows keeps a stub.
* **Moving panes and exact trees (2026-12-01)**: `LayoutOp::MovePane { pane, tab, vertical }` moves a pane (of any session) into a tab of the request's session and window, splitting that tab's focused pane (`NEW_TAB`: a tab of its own); a session that does not exist is created with the pane (a session made of that one pane is renamed); the tab or session the pane leaves goes away if it was the last one, and the shell and its history are untouched (same process). `LayoutOp::SetTree { tab, items }` replaces a tab's whole split tree (preorder `TreeItem`s, ratios in permille) provided it holds exactly the tab's panes. Both are refused for guests (like every layout op) and tested with real shells (`deplacer_un_panneau_entre_onglets_et_sessions_garde_les_shells`, plus the guest refusals in `tests/share.rs`). The GUI sync first moves panes until each GUI tab is one daemon tab (`move-pane-to-new-tab`, a tab handed to a new window: its panes join a session of the new window, which the old window's keeper names still point to), then sends `SetTree` for every tab whose tree differs in any way, so nested grids (`open_layout`) and anything built by splits, swaps, rotations and drags are mirrored exactly (compared as `tree_items`, same ratios to the permille). Tests: `a_nested_grid_is_mirrored_exactly`, `a_pane_moved_to_another_tab_or_window_is_mirrored_and_restored` (`cargo test -p termira`).
* **Every window is recorded (2026-12-01)**: window 0 writes `session.toml`; window N writes `session-N.toml` (same directory) when its layout is a daemon tree, each with its own daemon session (`termira-tree-…`). At the next start, window 0 restores its tree, queues the other files (renumbered 1..k, duplicates and stale files dropped) and the event loop opens one window per file, each rebuilt from its own session with its panes in the window's id range. Test: `every_window_records_its_own_session_file` (the file scan and numbering; the window opening itself, like `Multi`, is not exercised without a compositor).
* **Limits of the tree**: panes that are not persistent are not in the tree and are not restored; a pane moves to the next or previous window with `move-pane-to-next-window` / `move-pane-to-prev-window` (context menu: Pane, when several windows are open; shell and history kept, seen on screen with a virtual KWin and two windows, 2026-12-01), a whole tab with `detach-tab`; a window whose restore fails opens a fresh shell; the attach palette lists tree sessions but attaches only their first pane.
* **Not done**: SSH domains
  are connected to the interface; TLS domains are in the configuration code (`kind = "tls"`) but were not tried in a real window.
