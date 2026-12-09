# Ideas from Ptyxis (ideas only)

Ptyxis is GPL-licensed: **no code, text or assets were read or copied**. This list comes from its public feature description and
general knowledge, not from its source; details may be inexact. Each line is an idea to evaluate on its own merits for termira.

| Idea | Status in termira |
|---|---|
| New tabs/windows directly inside Podman, Toolbox or Distrobox containers, with a per-container profile | Not done: a `connections` entry of kind command can approximate it (`podman exec -it`); no auto-detection. Worth doing. |
| Tab overview (grid of live thumbnails of every tab) | Not done. |
| Progress shown on the tab (OSC 9;4 / ConEmu) | Recognized by `termira-agent`; not drawn on the tab. Worth doing. |
| Notification when a long command ends in an unfocused window | Done (`agents.command_done_notify`). |
| Profile palette and opacity per profile, with light/dark following the desktop | Done (themes, `color_mode`). |
| Terminal inspector (shows size, modes, last escape sequences) | Not done; `instant-replay` and conformance tools are partial equivalents. |
| Session restore of tabs and working directories | Done (`save-session`, persistent panes). |
| Custom shortcut for opening a new tab in a given profile or command | Done (`launcher`, launch menu). |
| Kinetic (inertial) scrolling | Partial (`smooth_scroll` of the profile). |
| Tab color per profile or per host | Not done. Cheap to add. |

Candidates to schedule: container detection and launch, progress on the tab, tab overview.
