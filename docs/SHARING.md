# Session sharing and roaming

Two features of the multiplexer (`termira-mux`, `general.persistence = "mux"`):

* **Sharing**: other people attach to one of your sessions, as read-only viewers or read-write, with an invite, an expiry and
  your explicit approval for every guest.
* **Roaming**: a client survives a network change, a sleep or a dead SSH connection and resumes the same session; the
  prediction engine shows typed characters, underlined, before the server echoes them.

Status: protocol, daemon, library and `termira mux` commands are implemented and tested against real shells (unix sockets,
a relay that adds latency, swallows traffic or cuts the link). **Not done**: the graphical application does not yet show the
consent prompt, the "who is attached" indicator, nor the predicted characters (see "What remains"). Real SSH and real
network changes were not tried.

## Using it

```toml
[general]
share = true            # off by default: without it the daemon refuses to create invites
```

```sh
termira mux daemon &                       # or any session created through the application with persistence = "mux"
termira mux share dev --ttl 600            # read-only; add --rw for a guest that may type
#   prints the secret on stdout, then asks "Allow? [y/N]" for every join request
termira mux join SECRET                    # guest, same machine and same user
termira mux join SECRET --ssh host         # guest, through `ssh host termira mux proxy`
termira mux peers                          # invites and guests
termira mux revoke ID                      # remove an invite or disconnect a guest
```

`termira mux share` must stay open: it is the *watcher* that receives the prompts. With no watcher the guest is refused at
once, which is how "no silent sharing" is enforced.

### Giving guests SSH access

The daemon only accepts connections of its own Unix user (`SO_PEERCRED`), so a remote guest reaches it through SSH as that
user. Give the guest a **dedicated key** restricted to the guest proxy in `~/.ssh/authorized_keys`:

```
restrict,command="termira mux proxy --guest" ssh-ed25519 AAAA... guest
```

`proxy --guest` never puts your daemon token in the guest's `Hello`: the guest must present an invite, and whatever it asks
afterwards is limited by its grant. Without `--guest`, an SSH login of that user is the owner (this is the pre-existing rule
for SSH domains). Revoke the key when the session is over; the invite secret alone is useless without an SSH way in.

## Protocol

New requests (owner only): `ShareCreate`, `ShareWatch`, `ShareList`, `ShareRevoke`, `ShareAnswer`. New messages:
`ShareInvite`, `Shares` (list, and change event for the watchers), `ShareRequest` (prompt for the watchers), `Granted` (to the
guest, right after `HelloOk`). New error code `Forbidden` (11). The protocol version stays 1: the additions are new types,
which an old peer rejects as unknown.

Flow: the owner creates an invite -> the guest sends the secret as the `Hello` token -> the daemon consumes the invite and
sends `ShareRequest` to every watcher -> a watcher answers `ShareAnswer` -> `HelloOk` + `Granted { resume, .. }` to the guest,
`Shares` to the watchers (the indicator).

## Threat model

Assets: the shells of the host (anything a read-write guest types runs as the host), and everything displayed in the
panes (a viewer sees what the host sees, including secrets that appear on screen).

| Threat | Measure |
|---|---|
| Invite secret guessed | 256 bits from `/dev/urandom`; constant-time comparison; single use; expires (default 900 s, bounded by `share_max_ttl_secs`) |
| Invite secret leaked or forwarded | Useless without the host's approval of that join request; the host sees the guest's self-declared name, the role and, over TLS, the guest key fingerprint with a note (new / known / name reused with another key); the name alone is *not* authenticated |
| Silent sharing | Disabled by default; no watcher = refusal; no answer within 30 s = refusal; invite burned even when refused; prompts are never shown to guests |
| Guest escalates | Server-side gate on every request: a guest can only `Ping`, `ListSessions` (own session only), `GetTree` (own session), `Attach`/`Detach` and, if read-write, `Input`, all on panes of its session. Spawning, killing, resizing, sharing, watching, shutting down and saving are `Forbidden`. A guest can never resize a pane (its size is ignored) |
| Viewer types | `Input` from a read-only guest is refused server-side, the client cannot opt out |
| History leak | A guest's snapshot is the visible screen only unless `share_history_lines` allows more |
| Terminal-escape injection in the prompt | Guest name and label are stripped of control characters and truncated before they reach the host |
| Guest keeps access | Guest access ends at the invite's expiry; `revoke` closes the connection at once; killing the session revokes its guests (a session recreated under the same name is not inherited) |
| Stolen resume secret | It is only sent over the authenticated transport, is valid 5 minutes after a disconnect and never beyond the expiry, and dies with `revoke` |
| Too many guests / prompt flooding | `share_max_guests`; at most 8 pending prompts; pre-auth frames stay limited to 4 KiB |
| Owner token reaching a guest | `connect_as_guest` never reads the token file; `proxy --guest` never injects it |
| Eavesdropping | Not provided by the protocol itself: use SSH (encrypted) or `--listen-tls` (TLS 1.3, `docs/MUX.md`). A local Unix socket is protected by file mode and `SO_PEERCRED` |
| Man in the middle on TLS | No CA: the client pins the server certificate's SHA-256 fingerprint (`--pin`, or trust on first use in `known_hosts`); a changed fingerprint is always refused, expired certificates too. The first `--accept-new` is only as safe as the channel on which you compared the fingerprint |
| Stranger on the TLS port | Handshake within 10 s, 64 connections at most, then the same token or invite check as everywhere; with `--allow-client` a listed client certificate is required before anything is read. A guest invite or resume secret never travels in clear |
| Stolen client certificate key | It is the owner: protect `<state>/tls/client.key` (mode 0600) and remove its fingerprint from `--allow-client`, then restart the daemon |

Not covered: a malicious guest account on a host where you gave the guest the *owner* SSH key; a read-write guest running
commands that you then regret (it is a shared keyboard: watch the indicator); the host's own screen recording; display of
the guest list in the application window.

## Roaming

`termira_mux::roam::RoamClient` wraps a client with a supervisor thread:

1. **Detection**: any frame counts as life; after `heartbeat` of silence a ping is sent; no answer within `dead_after`, a read
   error or a closed socket = the link is lost (half-open TCP after sleep or an IP change is covered by the ping).
2. **Reconnection** with exponential backoff over the same kind of transport (`Connector`), dropping the dead one (an
   `ssh` child is killed).
3. **Resumption**: the panes are re-attached and a fresh snapshot per pane replaces what was displayed (`RoamEvent::Resumed`).
   The shells never stopped: output produced during the outage is in the snapshot. A guest presents `resume:SECRET` and is
   not asked about again; a refusal (`Auth`/`Forbidden`, e.g. after `revoke`) is final (`RoamEvent::Refused`).
4. **Input**: typed while disconnected, it is kept at most `input_max_age` (5 s) and 4 KiB, then discarded: stale
   keystrokes replayed minutes later would be dangerous. Delivery is *at most once*: bytes written to a transport that was
   already dead without the sender knowing are lost, not replayed (replaying could run a command twice).

Difference with Mosh: Mosh runs its own UDP protocol (SSP) and survives address changes of a *live* flow; here the transport
is whatever carries the mux protocol (SSH, Unix socket, TLS), and a changed address means a new connection that
resumes the session at the application level.

## Speculative local echo

`termira_mux::predict::Predictor` (independent of rendering):

* `on_input(bytes, screen, now)` records, for each printable character, the cell where the echo should appear;
* `on_output(screen, now)` after each server update confirms a prediction when the cell holds the character *and* the cursor
  moved past it, measures the echo delay, drops wrong guesses;
* `overlay()` returns the cells to draw **underlined**.

Rules (the epoch idea of the Mosh paper): predictions of an epoch are displayed only after one of them was confirmed, so a
password prompt (no echo), a full-screen program (alternate screen, never predicted) or a line that wraps never shows invented
text; Enter, Tab, arrows and control characters start a new epoch; Backspace removes an unechoed prediction; a prediction
older than 2 s, or contradicted by the screen, resets everything. Modes: `Never`, `Adaptive` (shown when the echo delay is
above 30 ms, hidden below 20 ms), `Always`.

## Prior art and licences

No code was copied. Mosh (GPL-3.0, not compatible with the MIT code base) and its paper were read for the ideas only
(state synchronisation, epochs, tentative display); the implementation is new. WezTerm's mux (MIT) and `quinn` (QUIC, async,
many dependencies) were considered: the mux protocol of this repository already does the job of the former over the same
transports, and the latter would break the "minimal dependencies" rule for a transport that SSH already provides. Nothing
is vendored for this feature, so `VENDORED.md` is unchanged.

## Tests

`crates/termira-mux/tests/share.rs` (14): disabled by default, no host, decline, timeout, single use, expiry (invite and
connected guest), revocation, resume, read-only gate (every forbidden request), other sessions invisible, history cap, guest
limit, session end, guest proxy. `crates/termira-mux/tests/roam.rs` (7): silent loss detected and resumed (output produced
during the outage is in the snapshot), hard cut with queued input, stale input dropped, guest resumes without a new prompt,
revoked guest refused for good, prediction displayed one round trip before the echo (150 ms relay), nothing predicted when the
program does not echo. Unit tests in `share.rs`, `predict.rs`, `proto.rs`.

## In the window

With `general.share = true` and a daemon connection (`general.persistence = "mux"`), the window watches the daemon's sharing events:

* **Consent**: a join request opens a confirmation overlay (session, read-only or read-write, guest name, invite label); Enter or `y` admits, Esc or `n` refuses; with no answer the daemon refuses after `consent_timeout`. Requests wait while another overlay is open.
* **Indicator**: the tab bar shows `SHARED n guests (a read-only, b read-write)` while guests are connected (broadcast mode takes the place when active); the title of a pane whose session has guests shows `n guests, ro` or `n guests, k rw`.
* **Revocation**: action `share-guests` (palette) lists the guests (name, session, role, state); Enter removes one (the daemon closes its connection; the same as `termira mux revoke ID`).
* **Remote panes** (`[[domains]]`): the link is supervised by `RoamClient` (heartbeat `general.roam_heartbeat_secs`, silence limit `general.roam_timeout_secs`, backoff); the pane title shows `CONNECTED`, `RECONNECTING` or `REFUSED`. After a reconnection the pane is reset and replaced by the fresh snapshot, and the size is sent again.
* **Prediction**: `general.predict` (`never`, `adaptive` default, `always`) applies to remote panes only; characters typed through the keyboard path are drawn underlined over the screen until the server echoes them (policy and tests in `termira_mux::predict`; drawing in `render/predict.rs`). Not predicted: pastes, terminal replies, full-screen applications.

## What remains

* Application, wired in code 2026-12-01 but **not seen on a real screen** (the tree did not build for `cargo run -p xtask -- shot` while other work was in progress): consent prompt, guest indicator, `share-guests` palette, underlined prediction, link badge. See "In the window" below.
* Real SSH (forced-command key, `proxy --guest`) and a real network change (Wi-Fi switch, suspend) were not tried.
* TLS (`--listen-tls`, `[[domains]] kind = "tls"`) was exercised on 127.0.0.1 only (see `docs/MUX.md`).
* Each window opens its own connection to the daemon, hence its own watcher and its own copy of each join request. `Multi::share_sync` (`handler/multi.rs`) makes only the focused window (else the first) show the prompt, and a request answered in one window is dropped from the others' queues and closes their prompt. Unit-tested on the dispatch logic only (host choice, queue pruning), not tried with several real windows.
* The prompt shows the name the guest declared (the daemon strips control characters) and, when the guest connected over TLS, the fingerprint of its **guest key**. `termira mux join --tls` presents a persistent P-256 key of its own (`~/.local/state/termira/tls/guest.*`, created on first use); the TLS handshake proves the peer owns it, and the proxy that terminates TLS (never the peer) hands the fingerprint to the daemon (`Request::Attest`, refused when it comes from the peer). The host also sees a note computed from `tls/guests` (one line per approved key and name, owner-only): *new guest key*, *known guest*, *known key approved before as "other name"*, **WARNING: the name was approved before for a different key** (someone may be impersonating), or *no certificate* (SSH and local guests: the name proves nothing). The list only informs the prompt, it never approves anyone: every join still needs the invite secret and the host's answer. Revoking a key (`termira mux tls-revoke SHA256:...`) refuses it at the handshake and cuts its open connection. With `--allow-clients` (owner certificates) the listener accepts only those certificates, so guests over TLS need a listener without that list.
* A guest cannot ask the host for a different role; the host creates a new invite.
