# tmux control mode

`termira msg tmux-attach [SESSION]` or the `tmux-attach` action (name entry) launches `tmux -C new-session -A -s SESSION`
(the name: letters, digits, `_` and `-`; empty = `termira`) and mirrors the session in the interface:

* each **tmux window** becomes a **tab** (title = window name, renames followed);
* each **tmux pane** becomes an application pane, whose content comes from `%output` notifications (and from a
  copy of the screen on arrival, cursor included);
* the **layout** follows `%layout-change`: tmux splits (`{}` side by side, `[]` stacked, with more than two children) become
  proportional binary splits; grids take the size decided by tmux;
* **keystrokes** go back out through `send-keys -H` (in hexadecimal: nothing that is typed can become a tmux command);
* the **size** of the area is sent with `refresh-client -C`;
* closing a pane or a tab sends `kill-pane`: tmux is the master, the tab disappears when tmux sends the layout back;
  a new window created in tmux = a new tab.

Every command sent names its target by a numeric identifier (`%n`, `@n`), never by a name (`termira_tmux::commands`).
Layout strings come from tmux: depth and pane count are bounded, a malformed string is refused without a panic.

## Verified

With tmux 3.8: a session of three panes and two windows attached for real (screenshot of the virtual KWin): two tabs, the
three-pane layout, the content, the titles, input sent to the right pane (read back with `tmux capture-pane`). Unit tests:
stream parser (20), layouts (4), commands (3), conversion to a tree (3).

## Limits

* No `%pause` / output-replay mode, no copy of the tmux clipboard, no selection of paste buffers.
* The application's pane title bars take space: the size announced to tmux is that of the whole area, so
  a grid can overflow its frame by a few lines when a tmux window is split by height.
* Only one tmux session attached at a time; detachment is done by leaving (`%exit` closes the link).
* tmux window names are displayed as-is (sanitization: those from a program in the pane may contain unusual
  characters, text drawing neutralizes them like any other title).
