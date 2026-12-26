# Plugin API

Generated from the code by `cargo run -p xtask -- plugin-api` (also `termira plugin api`); do not edit by hand.
How to write and install a plugin: [PLUGINS.md](PLUGINS.md).

## Events

A plugin handles an event by defining the function of the same name, with exactly these parameters.

| Handler | When |
|---|---|
| `on_start()` | At start-up, and each time the plugin file is (re)loaded. |
| `on_command_end(command, ok, seconds)` | A command ended (shell integration, OSC 133): its first line, whether it succeeded, its duration in seconds. |
| `on_title(title)` | A program changed the title of the pane (OSC 0/2). |
| `on_bell()` | A program rang the bell. |
| `on_output_line(line)` | A finished line of output (not the alternate screen of full-screen programs), cut at 4096 bytes. Beyond 200 lines a second in a window the next ones are skipped, never queued: the display is never slowed down. |
| `on_pane_open(id)` | A pane was created (new tab, split, layout, restored session). |
| `on_pane_close(id, exit_code)` | A pane was closed; `exit_code` is -1 when it is unknown (closed by hand while running). |
| `on_focus(id)` | Another pane got the keyboard focus (also when the tab changes). |
| `on_tab(index)` | Another tab became active; `index` is 1 for the first tab. |
| `on_cwd(path)` | The directory of the pane changed (OSC 7 from the shell integration). |
| `on_ssh(user, host)` | The program in the foreground became `ssh`; `user` is empty when the command line does not give one. |
| `on_ssh_end()` | The program in the foreground is no longer `ssh`. |

## Host functions

All a plugin can do. Each call only records a request; termira checks it again and applies it after the handler returns.

| Function | Effect |
|---|---|
| `notify(message)` | Shows a notification in the window (at most one every 3 seconds). |
| `log(message)` | A line in the diagnostic log (`termira -d`); `print` and `debug` go there too. |
| `set_badge(text)` | Badge of the pane; empty removes it. |
| `set_title(text)` | Title of the pane; empty gives back the automatic title. |
| `set_tab_title(text)` | Title of the pane's tab; empty gives back the automatic title. |
| `set_status(left, right)` | Text of the status bar, per side; empty gives back that side's template. |
| `run_action(name)` | Runs a built-in action from the allow-list below (navigation, view, read-only helpers). |
| `send_text(text)` | Types printable text into the pane (at most 4096 bytes, never Enter, Escape or another control character). |
| `split(direction)` | Splits the pane `right` or `down` and starts the profile's shell in the new pane. |
| `new_tab()` | Opens a new tab with the profile's shell. |
| `set_profile(name)` | The pane takes another profile of the configuration (colours, font, badge...). |
| `open_layout(name)` | Opens the layout `[layouts.NAME]` of the configuration in new tabs. |
| `pane_id()` | Identifier of the pane the event comes from (-1 for none). |
| `cwd()` | Directory of that pane, empty when unknown. |
| `title()` | Title of that pane. |
| `profile()` | Profile of that pane. |

## Limits

- Text of a notification, badge, title, status or log line: at most 512 characters, without control, invisible or direction-changing characters.
- `send_text`: at most 4096 bytes per call. `on_output_line`: lines cut at 4096 bytes.
- At most 32 host calls per handler call.
- `split`, `new_tab`, `open_layout`: at most 4 per handler call and 20 per minute and per plugin; `split` directions: right, down.
- `set_profile` and `open_layout` accept only a profile or a layout that exists in the configuration.
- Operations, call depth, string, array and map sizes and wall-clock time are limited (`[scripting]` timeout_ms and max_operations); 3 failures in a row disable the plugin until its file changes.

## Actions allowed in `run_action`

`new-tab` `next-tab` `prev-tab` `last-tab` `focus-next` `focus-prev` `focus-up` `focus-down` `focus-left` `focus-right` `zoom-pane` `equalize-panes` `font-bigger` `font-smaller` `font-reset` `scroll-page-up` `scroll-page-down` `scroll-line-up` `scroll-line-down` `scroll-top` `scroll-bottom` `prev-prompt` `next-prompt` `block-prev` `block-next` `search` `command-palette` `toggle-tab-bar` `toggle-status-bar` `toggle-fullscreen` `copy-last-output` 
