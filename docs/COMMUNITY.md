# What the community asks for, and where it stands

Sources: gnome-terminator/terminator issue tracker (sorted by reactions and comments, November 2026), Launchpad
tickets (#1301605 tmux, #1237327 shared session), 2026 terminal comparisons, kitty, Ghostty and
WezTerm features. The numbers are those of Terminator's GitHub tickets.

| Request | Ticket(s) | Status in termira |
|---|---|---|
| Highlight **all** search results | #4, #545, #792, #872 | Done (`search`, regex, case) |
| Keyboard selection, copy without a mouse | #648, #908 | Done (`keyboard-select`, vi mode) |
| Several shortcuts for one action | #371, #983 | Done (`[keybindings]` = lists) |
| Always show the tab bar | #457 | Done (`tab_bar = "always"`) |
| Light/dark theme following the system | #72, #775 | Done (`color_mode = "auto"`) |
| Minimum text contrast | #894 | Done (`minimum_contrast`) |
| kitty-style hints (URLs, paths) | #669, #382, #957 | Done (`hints`, click with Ctrl) |
| Jump to the last prompt / output | #71 | Done with shell integration (OSC 133) |
| Command palette | #689 | Done (`command-palette`) |
| Save / restore the full session | #417, #563, #1020 | Done (`[session]`, `--restore`) |
| Duplicated input while broadcasting | #78, #596, #623 | Fixed: one send per pane |
| Multi-line paste while broadcasting | — | Configurable confirmation |
| Open a split / a command from the CLI | Launchpad #668290 | Done (`--split`, `msg split`) |
| Close/open a specific layout, launcher | #933, #935, #946, #947 | `layout-launcher`, `msg layout` |
| Script / remote control (remotinator broken) | #942, #1116 | `termira msg …` (Unix socket) |
| Read-only / pinned pane | #936 | `toggle-readonly` |
| Dynamic title, title templates | #959 | `title_template` |
| Toggle borders and title bars | #913 | `toggle-titlebars`, `--borderless` |
| Dim inactive panes | #74 | `unfocused_dim` |
| Native Wayland, transparency | Launchpad, Fedora, Ubuntu 26.04 (#1132) | winit: native Wayland and X11; real opacity |
| Plugin manager | #1126, #1134 | No: replaced by hint rules and `msg` |
| tmux control mode (iTerm2) | #79, Launchpad #1301605 | No, see the roadmap |
| Shared session between two panes | Launchpad #1237327 | No |
| Horizontal scrolling | #868 | No |
| Background blur | #116 | No (depends on the compositor); opacity yes |
| Session persistence (tmux-less) | Launchpad #1237327, WezTerm domains, terminator-rust keeper | Done: `keeper`, `persistent = true` |
| Leader key / key tables | WezTerm | Done: `[leader]`, `[key_tables.*]` |
| Launcher (SSH, commands) | WezTerm launcher | Done: `launcher`, `[[launch_menu]]` |
| Notification dot on a tab | terminator-rust `notice` | Done: `msg notice`, bell/exit in the background |
| Clipboard history | rt | Done: `clipboard-history` |
