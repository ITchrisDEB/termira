# Creating a custom theme

A complete, working example: a theme called `ocean`, a profile that uses it, and the main file that
selects it. Every variable that touches the look of the terminal is listed, with a comment.
Copy the three files into your home profile, run `termira config validate`, and the running
window reloads by itself (hot reload).

## Files to create and where

Everything lives in `~/.config/termira/` (or `$XDG_CONFIG_HOME/termira/`, or the file given
with `--config` / `$TERMIRA_CONFIG`). `termira config path` prints the main file.

```
~/.config/termira/
├── config.toml            main file: window look + which theme is used     (file 1)
├── themes/
│   └── ocean.toml         the theme: colours only                          (file 2)
└── profiles/
    └── work.toml          a profile: font, cursor, opacity… and its theme  (file 3)
```

Everything can also be written inline in `config.toml` (`[themes.ocean]`, `[profiles.work]`); the files and
the inline tables are merged. A theme file contains the keys of `[themes.NAME]` directly, without the
table header, and the file name (without `.toml`) is the theme name.

## File 2 — `~/.config/termira/themes/ocean.toml`

The theme holds colours only. A colour is `#rrggbb` (or the short form `#rgb`).

```toml
# ~/.config/termira/themes/ocean.toml
# Theme "ocean". The file name is the theme name.

foreground   = "#c0caf5"   # default text colour                        (required)
background   = "#0f1b2d"   # default background colour                  (required)
cursor       = "#7dcfff"   # cursor colour                              (required)
selection_bg = "#274472"   # background of selected text                (required)
selection_fg = "#ffffff"   # text colour inside a selection (optional: omit to keep the text colour)

# The 16 ANSI colours, exactly 16 entries: 8 normal, then 8 bright.
# Order of each group: black, red, green, yellow, blue, magenta, cyan, white.
palette = [
  # normal                                                       (ANSI 0-7)
  "#15202e",   #  0 black
  "#f7768e",   #  1 red
  "#9ece6a",   #  2 green
  "#e0af68",   #  3 yellow
  "#7aa2f7",   #  4 blue
  "#bb9af7",   #  5 magenta
  "#7dcfff",   #  6 cyan
  "#a9b1d6",   #  7 white
  # bright                                                       (ANSI 8-15)
  "#3b4a63",   #  8 bright black (also used for dim text and comments)
  "#ff8fa3",   #  9 bright red
  "#b9f27c",   # 10 bright green
  "#ffd08a",   # 11 bright yellow
  "#9dbcff",   # 12 bright blue
  "#d2b8ff",   # 13 bright magenta
  "#a4e8ff",   # 14 bright cyan
  "#e6ebff",   # 15 bright white
]
```

## File 3 — `~/.config/termira/profiles/work.toml`

A profile holds everything that can differ from one pane to another. Every key is optional: a missing key
takes its default, or the value of the profile named in `extends`.

```toml
# ~/.config/termira/profiles/work.toml
# Profile "work". The file name is the profile name.

extends = "default"        # inherit every key from another profile, then override the ones below

# ---- Colours -----------------------------------------------------------------
theme            = "ocean" # theme of this profile (built-in name or a theme file/table); it overrides the
                           # light/dark choice made in [appearance]
minimum_contrast = 4.5     # minimum WCAG contrast between text and background, 1 = off, 4.5 = readable (1 to 21)
bold_is_bright   = false   # draw bold text with the bright colours (ANSI 8-15)
opacity          = 0.95    # background opacity, 1.0 = opaque (0 to 1; real transparency needs a compositor)
unfocused_dim    = 0.15    # dim panes that do not have the focus by this fraction, 0 = off (0 to 1)

# ---- Text and cursor ---------------------------------------------------------
font_family      = "monospace"  # any installed monospace font (`termira config list-fonts`)
font_size        = 10.0         # in points (4 to 200); 10 matches WezTerm's setting
line_height      = 1.0          # multiplier of the cell height (0.5 to 3)
cursor_shape     = "block"      # block | beam | underline
cursor_blink     = false        # blink the cursor

# ---- Decorations of the pane -------------------------------------------------
badge            = "{profile}"  # small label in a corner; {title}, {cwd} and {profile} are replaced ("" = none)
badge_style      = "tag"        # tag (small label) | watermark (large faint text, top right)
title_template   = "{title}"    # pane title; placeholders: {title} {cwd} {command} {id}
bell             = "visual"     # none | visual | urgent | both

# ---- Behaviour (not colours, but often set together) ------------------------
scrollback_lines     = 10000    # lines of history (0 to 10 000 000)
scroll_on_output     = false    # jump to the bottom when output arrives
scroll_on_keystroke  = true     # jump to the bottom when a key is pressed
copy_on_select       = false    # copy as soon as text is selected
paste_on_middle_click = true    # paste the primary selection on middle click
word_chars           = "-,./?%&#:_=+@~"  # extra characters that belong to a word (double-click)
close_on_exit        = "always" # always | clean (only exit status 0) | never
cwd                  = "inherit" # start directory, or "inherit" to follow the focused pane
shell                = "/bin/zsh"   # default: $SHELL
shell_args           = []           # arguments given to the shell
login_shell          = false        # start it as a login shell
persistent           = false        # keep the terminals alive when the window closes
osc52_write          = true         # let programs write the clipboard
osc52_read           = false        # let programs read the clipboard (off by default for safety)

[env]                               # extra environment variables for the shell
EDITOR = "nvim"
```

## File 1 — `~/.config/termira/config.toml`

The main file chooses the profile and sets the look of the window itself.

```toml
# ~/.config/termira/config.toml
# The main file. Every key is optional; unknown keys are errors (reported with their line).

default_profile = "work"     # profile used when none is requested (default: "default")

[appearance]
# ---- Which theme -------------------------------------------------------------
color_mode  = "auto"            # auto = follow the desktop light/dark setting | dark | light
dark_theme  = "ocean"           # theme used in dark mode (built-in name or your own)
light_theme = "default-light"   # theme used in light mode
# A profile's own `theme` (file 3) wins over these two.

# ---- Window and panes --------------------------------------------------------
tab_bar          = "auto"       # auto (two or more tabs) | always | never
pane_titlebars   = true         # a title strip on every pane
scrollbar        = "auto"       # auto | always | never
separator_width  = 3.0          # width of the dividers between panes, in pixels (0 to 50)
separator_color  = "#1e90ff"    # colour of the dividers, "" = derived from the theme
padding          = 2.0          # inner margin of a pane, in pixels (0 to 200)
borderless       = false        # remove the window decorations
ui_font_size     = 11.0         # font size of tabs and title bars, in points (4 to 72)
window_width     = 1000         # initial window size in pixels
window_height    = 640
blur             = false        # blur what is behind a translucent window (compositor permitting)
renderer         = "auto"       # auto | gpu | software

# ---- Command blocks and extras ----------------------------------------------
block_gutter     = 5.0          # width of the coloured bar showing each command's status, 0 = off (0 to 50)
block_timestamps = false        # show the time at which each command block started
ruler_column     = 0            # draw a vertical ruler at this column, 0 = none
smooth_scroll    = false        # spread wheel scrolling over a few frames

# A theme can also be written inline instead of in themes/ocean.toml
# (same keys; if both exist the two are merged, the main file winning):
#
# [themes.ocean]
# foreground = "#c0caf5"
# background = "#0f1b2d"
# cursor = "#7dcfff"
# selection_bg = "#274472"
# palette = ["#15202e", "#f7768e", "#9ece6a", "#e0af68", "#7aa2f7", "#bb9af7", "#7dcfff", "#a9b1d6",
#            "#3b4a63", "#ff8fa3", "#b9f27c", "#ffd08a", "#9dbcff", "#d2b8ff", "#a4e8ff", "#e6ebff"]
```

## Check and use it

```sh
termira config validate          # reports any error with its line
termira config list-themes       # your theme appears next to the built-in ones
termira config show --effective  # the configuration actually used, defaults included
termira --theme ocean            # try a theme for one run without touching the files
```

The window reloads when a file changes (`general.watch_config = true`, the default). If the new file is
invalid, the running window keeps the previous configuration and shows the error. The preferences window
(`ctrl+comma`) edits the colours of an existing theme with a live preview and writes them back
**keeping your comments**; it cannot create a theme from nothing, which is what this page is for.

## Background image and theme packs

A PNG or baseline JPEG (not progressive) can be drawn under the text, on the default background only: coloured cells,
selections and the cursor stay opaque. It is decoded by termira itself (no dependency), scaled once for the window size
and blended with the theme background, so it costs nothing per frame. Software renderer only; the GPU renderer ignores it.

```toml
[appearance]
background_image   = "~/Pictures/wall.jpg"   # empty = none; "~/" is expanded
background_layout  = "fill"                   # center | fit | fill (default) | tile
background_opacity = 1.0                      # weight of the image against the theme background
background_tint    = 0.5                      # share of the theme background laid back over the image
```

`background_tint` is the readability knob: 0 shows the image as is, 1 hides it. A theme can set the same four keys
(`background_image`, `background_layout`, `background_opacity`, `background_tint`) and then wins over `[appearance]`.
A bad file is reported once on stderr and the plain background is used.

A **theme pack** is a directory holding the theme and its image; it is found automatically:

```
~/.config/termira/themes/ocean/
├── theme.toml     the theme keys, plus  background_image = "bg.png"  (relative to this directory)
└── bg.png
```

Select it like any theme (`dark_theme = "ocean"`). Termira ships no artwork: point the keys at your own images
(wallpapers you own; protected works are deliberately not bundled).

## Built-in themes

`default-dark`, `default-light`, `tango`, `solarized-dark`, `solarized-light`, `dracula`, `gruvbox-dark`,
`nord`, `one-dark`, `tokyo-night`, `catppuccin-mocha`, `catppuccin-latte`, `high-contrast`.
A theme of yours with one of these names replaces the built-in one.

## Reusing a theme from another terminal

`termira config import <alacritty|ghostty|kitty|iterm2|terminator> FILE` converts the colours of
another terminal's configuration to TOML on stdout, with a report of what has no equivalent. Redirect it
into `themes/NAME.toml` and trim it down to the six keys above.

## Where each colour is used

| Key | Used for |
|---|---|
| `foreground`, `background` | default text and background; the window background uses `profiles.*.opacity` |
| `cursor` | the text cursor |
| `selection_bg`, `selection_fg` | selected text |
| `palette[0..7]` | ANSI colours 30-37 / 40-47 (and 90-97 / 100-107 are `palette[8..15]`) |
| `background`, `foreground`, `palette[4]`, `palette[1]` | the interface drawn by the terminal (tabs, title bars, menus) is derived from them: bars are the background lightened or darkened, `palette[4]` (blue) is the accent, `palette[1]` (red) the warnings |
| `appearance.separator_color` | dividers between panes; empty = the theme background lightened or darkened |

See [`OPTIONS.md`](OPTIONS.md) for every setting with its type, default and range, and
[`CONFIG.md`](CONFIG.md) for the file layout, inheritance and the other kinds of files (layouts, key bindings).
