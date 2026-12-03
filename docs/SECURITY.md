# Security: whatever comes from a program's output is never trusted

Audit of 2026-11-28 (code reread, behaviors covered by tests). Principle: the text and sequences a program writes into the terminal
must never be able to run something, read a file, or write outside what the user has allowed.

| Subject | Protection | Verified by |
|---|---|---|
| `msg` socket | mode 0600, the user's runtime directory; another user cannot connect to it | `ipc_server.rs` (`set_permissions`) |
| `termira-mux` daemon | directory 0700, socket and token 0600, token checked before anything, frames bounded before authentication | `termira-mux` (protocol tests) |
| MCP server | explicit policy: without `allow_write`, write tools are refused even if listed; unknown argument keys refused | `termira-api` (`exec.rs`, `policy.rs`) |
| Paste | ESC, ETX and other controls removed, paste-end marker neutralized, bracketed mode; confirmation for a multi-line broadcast, a multi-line paste without bracketed mode, or dangerous text | `paste.rs`, `broadcast.rs` (tests) |
| Titles (OSC 0/2) | control characters removed, 1024 characters at most; the title report (`CSI 21 t`) does not exist, so no title echo back to the program | `termira-conformance` (`le_titre_est_assaini_et_borne`) |
| Clipboard (OSC 52) | read disabled by default, write bounded | settings `osc52_read`, `osc52_write` |
| Notifications (OSC 9/99/777, `msg notice`) | text sanitized and truncated, 20 per minute per pane, never executed | `termira-agent` (104 tests) |
| Links (OSC 8, detected URLs) | scheme limited to http, https, ftp, ftps, mailto, file; refusal of a link that starts with `-` (an option of the opener), of a link with spaces or controls, too long | `check_openable` (tests) |
| Hints with a custom rule (`[[hints.rules]]`) | the matched text is quoted before it is inserted into the command (`sh -c`) | `app/hints.rs` |
| Paths opened from the output | a relative path is prefixed with `./` (never read as an option) | `app/hints.rs` |
| tmux control mode | untrusted stream: lines and blocks bounded, fake `%end`/`%error` rejected, `%output` decoded without controls (a program in the pane cannot forge a control line); **window names and messages**: controls removed, 256 characters at most; **at most 512 windows, 1024 panes, 64 KiB layout**; session name restricted; outgoing commands by numbers and `send-keys -H` | `termira-tmux`, `app/tmux.rs` |
| Triggers | sending text requires confirmation; actions are named actions, not shell | `triggers_run.rs` |
| File transfer (OSC 5113) | the user's agreement on every session; home directory and temporary directory only; `..` and symbolic links refused; write into a temporary file renamed at `finish` | `termira-xfer` (31 tests) |
| Agents | no command read from the output is executed; "send this block" types without submitting, after confirmation; guardrails and audit log (memory and 0600 file) | `termira-agent` |
| Git worktrees | confirmation with the exact command, git without a shell, hardened diff (no external diff or filter), controls removed before display | `app/worktree.rs` (test on a real repository) |

## Known limits

* **TLS crypto provider (2026-12-01)**: `termira-mux` (TLS transport) and `termira-assistant` (HTTPS) use `rustls-rustcrypto` 0.1.0-pre.0, a **pre-release** RustCrypto provider whose own README says "do not use in production"; neither it nor the RustCrypto primitives it uses have an independent audit or FIPS validation, and they are slower than `ring`. It was checked only by our tests and by interop against rustls + `ring` (`docs/DEPENDENCIES.md`). `ring` was removed from the product and there is no switch back; it remains only behind the test-only feature `interop-ring` (an independent rustls + `ring` peer for interop tests, off by default, never in a shipped binary). The pinned fingerprint model of the mux and the certificate verification of the assistant are in `rustls`/`rustls-webpki`, unchanged.

* tmux: closing the last window of a tmux session closes the application (behavior of a terminal whose program exits); a hostile tmux server (already trusted, it is the user's or that of their SSH connection) could therefore close it.
* `msg send-text` writes as-is into the terminal: that is its role, the protection is the 0600 socket.
* The text of `[[triggers]]` rules of type `send` comes from the configuration (trusted) but the captured text inserted into it is shown in the
  confirmation before it is sent.
* The worktree audit log is written to disk (`$XDG_STATE_HOME/termira/agent-audit.log`, append only, mode 0600, directory 0700) in addition to memory; the write is best-effort (a disk error does not block the action). No rotation.
* A program that already controls the user's shell is not contained by this terminal: it can do everything the user can do.
