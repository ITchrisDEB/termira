# Command-line agents (crate `termira-agent`)

Optional, per-pane tracking of agents such as Claude Code, Codex CLI, Gemini CLI, OpenCode, Aider or any other
interactive program. No LLM, no network, no telemetry: the crate has no dependency and only reads what
the terminal displays. Pure logic: the time is passed as a parameter, I/O sits behind traits.

## States

`Running` (in progress), `Blocked` (waiting for a confirmation or an answer), `Idle` (idle), `Done` (finished),
`Error`. A pane is tracked by a `PaneAgent` (agent inferred from the command by `AgentKind::from_command`).
`tick` moves `Running` to `Idle` after a silence; `process_exited` sets `Done` (code 0) or `Error`
for good.

## Two detection sources

1. Hooks declared by the agent: OSC 9 (iTerm2), OSC 99 (kitty, including chunks `d=0`, base64 `e=1`, `p=close`,
   `o=unfocused`), OSC 777 `notify`, and `termira msg notice [--pane N] [--state S] [--title T] TEXT`
   (`msg::parse_notice_args`). The text is classified by keywords (`classify_text`) unless `--state` is given.
   OSC 9;4 (progress) is recognized separately; ConEmu subcommands 9;1..12 are ignored.
   OSC 99 `p=?` queries receive a reply (`osc99_query_reply`, real trial: `OSC 99 ; i=q1:p=? ; o=always:p=title,body ST`): title and body only, no click action, no close, no urgency, no sound, no expiry.
2. Analysis of the visible output: per-agent patterns on the last lines (configurable window), case
   insensitive. Syntax: substring, `*` wildcard, `^` start, `$` end. Priority among simultaneous states: Blocked, Error,
   Running, Done, Idle. A question gone from the screen (with new output) moves `Blocked` back to `Running`.

### Pattern file

```
[claude]                      # claude, codex, gemini, opencode, aider, generic
window = 20                   # lines examined (1..200)
replace = true                # ignore the section's default patterns
blocked = "Do you want to proceed?"
running = "esc to interrupt"  # keys: running blocked idle done error (repeatable)
```

`PatternConfig::with_user(text)` adds the file to the defaults (`defaults.rs`).

### Uncertainty about the default patterns

The texts come from my knowledge of the interfaces (2025-2026), without having rechecked them on each version:
Claude Code ("Do you want to proceed?", "esc to interrupt"), Codex ("Would you like to run the following
command?", "Working (… esc to interrupt)"), Gemini ("Allow execution of", "Apply this change?", "(esc to
cancel"), OpenCode ("Permission required", "Allow once/always"), Aider ("(Y)es/(N)o … [Yes]:" at the end of the line,
"Waiting for <model>", the `>` / `ask>` / `architect>` prompt). The most fragile: OpenCode, the
`idle` patterns, and `error`. There is no reliable "finished" pattern: the end of a turn comes from the hooks or from silence.
To validate on the versions actually installed and to correct in the user file.

## Persistence (`agents.persist`)

With `general.persistence = "mux"` and `agents.enabled`, a pane started directly with an agent command (`claude`, `codex`,
`gemini`, `opencode`, `aider`) lives in the `termira-mux` daemon: closing the window leaves the agent running. On the next attach the
snapshot restores the screen and the application finds the agent again by reading the command lines under the pane's shell
(`/proc` on Linux, libproc on macOS), so the state dot comes back. An agent started by hand in an already persistent shell needs no option.
Tested on a real PTY (`agent_survit_a_la_fermeture_de_la_fenetre`); the GUI cycle with a real agent has not been tried.

## Notifications

`notify::from_change` builds a notification with the real context (agent, pane, command, turn duration,
last useful line outside frames and help). `NotifyQueue::push` applies: state filter (Blocked, Error, Done by
default; an `Idle` after a turn of at least 30 s counts as Done), rule "focused window = no notification"
(`set_window_focus`), deduplication (30 s), rate limit, capacity. `retract_pane` removes those that have become
stale.

## Guardrails

* Any text coming from an agent is sanitized (`text::strip_controls`) before display or log.
* `guard::authorize`: an action of origin `Untrusted` (output, OSC, `msg notice`) is refused without a question;
  a `User` action requires confirmation (`Confirm`; `AutoDeny` by default). Nothing ever executes a command
  read from the output.
* Bounded audit log (`AuditLog`), one clean line per decision, writing via `write_to`.

## Git worktrees per task (optional)

`WorktreeManager` creates `…/.termira-worktrees/<repo>/<task>` on branch `termira-agent/<task>` via
`git worktree add -b`, removes via `git worktree remove` (`--force` asks for a separate confirmation), and reads the
diff (`git diff HEAD` with no pager, color, external diff or textconv) rendered as a text view with statistics. Creation
and removal require confirmation and are logged; names are filtered (no option and no `..`).
No shell is used.

## Remaining integration (outside the crate)

Wire `OscParser` to the VT parser of `termira-term`, call `observe_screen` on the visible lines, display the
queue, and expose `msg notice` in `termira-cli`/`termira-ipc`. None of that is done here.

## In the application (`[agents] enabled = true`, disabled by default)

* **Tracking**: a pane is tracked when its foreground is a known agent (`AgentKind::detect`: `claude`, `codex`, `gemini`,
  `opencode`, `aider`, including behind `sh`, `node …/claude-code/cli.js`, `python3 …/bin/aider` or `uvx aider-chat`). No tracking for a persistent `keeper` terminal (it does not
  pass the command line); `msg notice` works everywhere.
* **Visible state**: colored dot in the pane title (running, waiting, idle, done, error), dot on the tab when an
  agent of a hidden tab is waiting, failing or finishing, and `termira msg list` / the API (`agent` = `claude:blocked`).
* **Notifications**: `notify-send` when the window does not have focus (`desktop_notifications`), otherwise a message in the window;
  deduplication, cap per minute, never for the active pane unless `notify_focused_pane = true`.
* **`termira msg notice [--state S] [--title T] [--text TEXT]`**: an agent or a hook declares its state; an unknown state is refused.
* **Fixed sidebar** (action `toggle-agent-sidebar`, setting `agents.sidebar`): a column on the right with one agent per line (dot, type, state, duration, pane); a click goes to the pane. Checked on screen with a fake agent.
* **Action `send-block-to-agent`**: preview of the last command block of the focused pane, confirmation, then the text is **typed**
  (bracketed paste) into an agent's pane, **without ever pressing Enter**.

* **Right-click → Agent** (also `shift+f10`), available even with tracking off:
  * *Launch …*: only the agents found on this machine, each with the full path of its program. Known agents: Claude Code
    (`claude`), Codex CLI (`codex`), Gemini CLI (`gemini`), Antigravity CLI (`agy`), OpenCode (`opencode`), Aider (`aider`),
    GitHub Copilot CLI (`copilot`), Cursor Agent (`cursor-agent`), Kiro CLI (`kiro-cli`), Qwen Code (`qwen`), Amp (`amp`),
    Goose (`goose`), Crush (`crush`), Factory Droid (`droid`), Cline (`cline`), Augment (`auggie`), Kimi Code (`kimi`),
    Continue (`cn`), Qoder CLI (`qodercli`). No directory is hard-coded; they are searched in this order:
    1. the `PATH` of your login shell (`$SHELL -l -i -c env`, read once in the background at start-up, 5 s at most), so
       Homebrew/Linuxbrew, nvm, mise or asdf set up in `.zshrc`/`.bashrc` are seen even when termira is started from the
       desktop;
    2. termira's own `PATH`;
    3. the directories named by the usual variables, in either environment: `HOMEBREW_PREFIX/bin`, `XDG_BIN_HOME`,
       `XDG_BIN_DIR`, `UV_TOOL_BIN_DIR`, `PIPX_BIN_DIR`, `CARGO_HOME/bin`, `BUN_INSTALL/bin`, `PNPM_HOME`, `VOLTA_HOME/bin`,
       `NPM_CONFIG_PREFIX/bin`, `GOBIN`, `GOPATH/bin`, `OPENCODE_INSTALL_DIR`, `AMP_HOME/bin`, `GOOSE_BIN_DIR`;
    4. `$HOME/.local/bin` (the XDG default, where most standalone installers write).

    The agent runs in the directory of the focused pane with that same search path as `PATH` (an npm or Homebrew agent finds
    `node`). When nothing is found the menu says "No agent found". `[[launch_menu]]` entries whose command starts an agent
    are listed too (e.g. `claude --permission-mode plan`).
  * *Open in*: split right (default), split down or new tab, for the next launches.
  * With tracking on: *Copy the agent context* (summary and last 20 lines of the focused pane's agent), *Send the last block
    to an agent…*, *Go to the next waiting agent*.
  * *New worktree for a task… / Show the worktree diff / Remove the worktree…* (the `agent-worktree-*` actions).
  * *Track agents* (`agents.enabled`), *Agent sidebar*, *Desktop notifications* (written to the file, comments kept),
    *Agent settings…* (the "Agents" page of the settings window).

* **OSC 9, 99 and 777** emitted by a program in the pane: read, sanitized and limited to 20 per minute per pane. With
  `[agents] enabled = true` they declare an agent's state (like `msg notice`); without, they only mark the tab and show a
  message in the window. Multi-chunk OSC 99 is assembled; `p=?` queries receive no reply.

Not done: built-in assistant.
Pattern recheck of 2026-11-30 against the installed binaries (strings): Claude Code 2.1.332 still contains "Do you want to proceed?", "esc to interrupt",
"Yes, and don't ask again", "No, and tell Claude what to do differently", "usage limit reached" (the "do you want to make this edit" and "do you want to create"
strings are no longer literal, the generic "Do you want to proceed?" covers them; "shift+tab to cycle" is assembled at run time, seen on screen); OpenCode 1.17.3 contains
"Permission required", "Allow once", "Allow always" ("esc interrupt" and "ctrl+p commands" are built from key bindings, seen on screen only). Codex and Gemini CLI are not
installed here, so their patterns are still unchecked. Aider (2026-12-04): strings read in its source (`aider/io.py` `confirm_ask` and
`get_input`, `aider/waiting.py`); Aider is line-based (no full-screen dialog), so the question pattern is anchored at the end
of the line: once answered (`[Yes]: y`) it no longer matches. Not checked against a running Aider.

How other terminals do it (checked 2026-12-04):

| Terminal | How it knows an agent's state |
|---|---|
| iTerm2 3.7 | Claude Code integration through its Python API (working, waiting, idle, done, error per tab) and "Set Tab Status" triggers: a regular expression on the output, like termira's patterns |
| Warp | Claude Code: a plugin (hooks) installed from a chip; Codex: its own notification setting; OpenCode: plugin; Gemini CLI: none yet |
| cmux | A ring on the pane for OSC 9, 99 and 777, or `cmux notify` called from the agent's hooks (`Stop`, `SubagentStop`) |
| Ghostty, kitty | Display the agent's own OSC 9 / OSC 99 notifications; Claude Code also sends OSC 9;4 progress to Ghostty 1.2+ and iTerm2 3.6.6+ |
| tmux dashboards (Herdr, bosun…) | Read the pane text or the foreground process, as termira does |

termira takes all three routes: patterns on the screen, `termira msg notice` from a hook, and OSC 9 / 99 / 777 / 9;4.
One catch: Claude Code chooses its notification sequence from `TERM_PROGRAM` and only knows iTerm2, kitty and Ghostty, so
inside termira (`TERM_PROGRAM=termira`) it sends none. Use its hooks instead (`~/.claude/settings.json`):

```json
{
  "hooks": {
    "UserPromptSubmit": [{ "hooks": [{ "type": "command", "command": "termira msg notice --state working" }] }],
    "Notification":     [{ "hooks": [{ "type": "command", "command": "termira msg notice --state waiting --title 'Claude Code'" }] }],
    "Stop":             [{ "hooks": [{ "type": "command", "command": "termira msg notice --state done --title 'Claude Code'" }] }]
  }
}
```

The command runs inside the pane, so `$TERMIRA_PANE` designates the right one; outside termira the command only prints an error (the hook does not block Claude Code).
