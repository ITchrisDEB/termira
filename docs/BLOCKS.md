# Command blocks (`termira-blocks`)

The `crates/termira-blocks` crate turns the OSC 133 marks ("semantic prompts") of `termira-term` into **blocks**:
a prompt, the typed command, the output, the exit code, the duration. It depends only on `termira-term`.
Code of this project (MIT); Ghostty, WezTerm, Contour, iTerm2 and Warp served as inspiration for the ideas
only, no code is taken.

## Marks and model

| Mark | Meaning | Use |
|---|---|---|
| `A` | start of the prompt | start of the block |
| `B` | start of input | command text = from `B` to `C` |
| `C` | start of the output | output = from `C` to `D` |
| `D;n` | end, code `n` | status, duration = `D - C` |

Each `ShellMark` of `termira-term` now carries the cursor **column** and the **arrival timestamp**
(`time_ms`, ms since the epoch). These are the only two modifications of `term/mod.rs`, plus reflow tracking
(see below) in `term/marks.rs`; they are recorded in `VENDORED.md`.

A block ([`Block`]) contains the four marks (all optional), `exit`, a `status`, the start point
`first` and the closing point `close` (exclusive: `D`, start of the next block, or cursor for the last one).

### Statuses and gutter

| `BlockStatus` | Case | `Gutter` |
|---|---|---|
| `Succeeded` | `D;0` | Success |
| `Failed(n)` | `D;n`, `n != 0` (`130` = Ctrl-C) | Failure |
| `Finished` | `D` with no code | Neutral |
| `Running` | `C` received, no `D` (last block) | Running |
| `Editing` | `A`/`B` only (last block) | Neutral |
| `Aborted` | new prompt with no `C` (Ctrl-C during input, empty Enter) | Neutral |
| `Interrupted` | new prompt with no `D` while output had started | Failure |

## API

* `Blocks::new(&term)` / `Blocks::with_now(&term, now_ms)`: snapshot; `all()`, `commands()`, `get(id)`,
  `last_command()`, `integration()` (`None` / `Partial` / `Full`).
* Point -> block: `at_line(Line)` (grid line, negative in the history), `at_row(i64)`,
  `row_of(Line)`, `line_of(row)`.
* Copy: `command_text`, `output_text`, `copy(id, CopyKind::{Command, Output, Both})`.
* Navigation: `prev`, `next`, `step(id, Dir, pred)`, `step_from_row(row, Dir, pred)`, `step_failed`.
* Search and filter: `search(&Query, book)` -> occurrences (`Hit`), `filter(&Query, book)` -> blocks.
  `Query::text` (escaped literal) or `Query::regex` (`termira_term::minire`), `.ignore_case()`, `.scope(Scope)`
  (command, output, label/annotations), `.status(StatusFilter)`. Search by logical line (lines
  wrapped by the terminal are joined). Empty pattern: no occurrence; `filter` then keeps only the state.
* User state: `BlockBook` (fold, label, marker, annotations), indexed by `BlockId`, separate from the `Term`.
  `prune(&blocks)` forgets blocks that have left the scrollback.
* Fold: `FoldMap::compute(&blocks, &book)` gives the hidden ranges (`Hidden`, whole output lines;
  the command line stays visible), `is_hidden`, `hidden_before`, `visible_index`, `visible_rows`,
  `Hidden::placeholder()`. Only finished commands (with `D`) fold.
* Share: `export_text`, `export_markdown`, `export_markdown_many` with `ExportOptions` (output, line
  limit, status/duration, label/annotations). The Markdown fence grows if the output contains
  backticks.

## Edge cases

* **Shell with no integration**: no marks, `Blocks::all()` is empty, `integration() == None`, copies/exports
  return `BlockError::NoIntegration`: the interface must fall back to classic selection and hide the
  gutter.
* **Missing marks**: without `A`, the block is `partial`; without `B`, `command_text` falls back to the text of the
  included prompt (from `A` to `C`); with neither `B` nor `A`, `BlockError::NoCommand` (the output stays available). An orphan
  `D` (before any `A`, like fish/kitty at startup): ignored.
* **Interrupted commands**: see statuses `Aborted`, `Interrupted` and `Failed(130)`; `Block::was_interrupted()`.
* **Alternate screen**: `termira-term` ignores marks sent during the alternate screen. Blocks read the
  primary grid (`Term::primary_grid`): vim/less content never enters an output, and the text
  stays readable while the application is running. `at_line` returns `None` when the alternate screen is shown.
* **Truncated scrollback**: marks that have left the history are removed by `termira-term`. A block whose
  start is lost becomes `partial`; text that has entirely left gives `BlockError::Scrolled`, text that has
  partly left is truncated (`Blocks::is_truncated`).
* **Resize / reflow**: marks are anchored at `scrolled_total + Line`, which does not follow reflow.
  `term/marks.rs` re-anchors them to a logical position (nth logical line, offset in cells) before and after
  each `Term::resize`. `BlockId`s contain no line number: they come from the arrival timestamp
  of the first mark (plus an ordinal for the same millisecond) and survive reflow,
  scrolling and truncation; `BlockBook` and `FoldMap` therefore stay valid.

## Known limits

* Reflow tracking counts logical lines from the top of the history: if the history is truncated
  *during* the reflow itself, marks can shift by one logical line (rare, with a full scrollback).
* Two blocks whose first mark arrives in the same millisecond are told apart by order; if a mark
  of that group leaves the history, the ordinal of the following ones changes.
* A right prompt (RPROMPT) or input that contains text displayed after `B` on the same line is read
  as part of the command.
* The timestamp is that of the bytes' arrival in `Term`, not that of execution: the duration includes the
  PTY read latency and, for a last block, the reread time (`duration_ms(now_ms)`).
* Blocks are not persisted (`BlockBook` is not serialized); a terminal attached again rebuilds
  its blocks from the replayed marks, but with new timestamps and therefore new `BlockId`s.
* No interface: the crate provides the model; gutter, shortcuts and fold display remain to be wired.

## Limit observed for real (2026-11-27)

With zsh and a custom prompt (powerlevel10k), a block's output and exit code are correct (`export-last-block`
does give "Status: success (code 0)" and the output), but the **command text stays empty**: the `B` mark (start of
input) is not emitted in the right place by this prompt. `copy-last-command` then copies nothing. Prompts that
do not include the `B` mark need a shell-integration setting; not fixed.

## Command text: sent by the shell

Rereading the input on screen (between marks B and C) fails when the theme **redraws the prompt** after the command (powerlevel10k in
"transient prompt", which replaces the two-line prompt with a plain `❯`): the mark positions no longer point at the input and
the text came out empty or with the prompt glyph. The **zsh** and **fish** integrations now attach the command line to the
C mark (`OSC 133 ; C ; cmdline_url=…`, percent-encoded value, like kitty); the terminal decodes it, replaces control characters with
spaces, bounds it to 4096 characters and never executes it. `Blocks::command_text` uses it first, and rereads the screen only without this
information (every supported shell now sends it). Verified for real with zsh and powerlevel10k: three commands, exact text, accents included.

Known limit with a "transient prompt": the gutter bars and the folds follow the mark lines, which are not
moved when the theme erases and redraws the prompt; only the first block after a redraw is reliable.
