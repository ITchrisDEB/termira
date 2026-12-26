# Accessibility: AT-SPI (screen readers)

The terminal exposes itself to Linux screen readers through AT-SPI, written by hand in the `termira-a11y` crate (no dependency:
D-Bus, messages, authentication and AT-SPI objects are in the repository).

## Setting

`general.accessibility`: `auto` (default), `always`, `never`.

* `auto`: the server starts only if the desktop reports a screen reader (`org.a11y.Status`: `ScreenReaderEnabled` or `IsEnabled`).
  The check is repeated every 15 s, to follow a reader started after the terminal.
* `always`: always exposed (useful for trials). `never`: never.

## What is exposed

| Object | AT-SPI role | Interfaces |
|---|---|---|
| Application | `application` (75) | Accessible, Application |
| Window | `frame` (23) | Accessible, Component |
| Each terminal of the active tab | `terminal` (60) | Accessible, Component, Text |

* States of a terminal: enabled, sensitive, visible, showing, focusable, multi-line, opaque, and `focused` for the active pane of an active window.
* Text: the last 2000 lines of scrollback followed by the screen (one text line per grid row; the text always ends with the live screen, it does not follow the
  user's scroll position), `GetText`, `GetCharacterAtOffset`, `GetStringAtOffset` / `GetTextAtOffset` / `GetTextBeforeOffset` / `GetTextAfterOffset` (character,
  word, line), `GetCharacterExtents`, `GetOffsetAtPoint`, `CharacterCount`, `CaretOffset` (position of the terminal cursor).
* Cache: `org.a11y.atspi.Cache.GetItems` (libatspi asks for it on connection).
* Events emitted: `TextChanged` (insert / delete, computed by diff with the previous screen), `TextCaretMoved`,
  `ChildrenChanged` (`add`/`remove` of a pane, on the window), `StateChanged` (`focused`, `active`) and `PropertyChange` (`accessible-name`, window title). Published at most every 150 ms.

* Selection: `GetNSelections` / `GetSelection` read the on-screen selection; `AddSelection`, `SetSelection`, `RemoveSelection` and `Component.GrabFocus`
  are passed to the application through a request queue (`Handle::take_requests`), which applies them on its next wake-up.

## What is verified

* Unit tests of the model (`crates/termira-a11y/src/atspi/tests.rs`): tree, roles, states, text, granularities, geometry, standard errors,
  cache, events.
* **With a real libatspi client** (Python `Atspi`, 2.62) on the real accessibility bus: the demonstration server
  (`cargo run -p termira-a11y --example serve`) appears on the desktop, the application → window → terminal tree can be walked, the text, the cursor, the
  states and the extent can be read, and an event listener receives `text-changed:insert` and `text-caret-moved`.
* **The application itself** (`general.accessibility = "always"`, under virtual KWin): the terminal text, including a typed command, is read
  by the libatspi client, with the `focused` state.

* Selection and focus: with the real libatspi client on the real bus, `get_n_selections` = 1, `get_selection` = `'world'`, and `grab_focus`, `set_selection`,
  `remove_selection` result in the right requests on the server side (trial with the demonstration server). **Not tried** end to end in the real
  application (the selection changed by the reader was not observed on screen).

## Screen-reader control sequence (Microsoft Terminal spec #13666)

Source read: `doc/specs/#13666 - VT Sequence for Screen Reader Control.md` (microsoft/terminal), which quotes the terminal-wg proposal (issue 18):
`OSC Ps ; Pt ST`.

* `Ps = 200`: stop announcing incoming data; `Pt` (optional) is announced immediately. Output resumes on any key press.
* `Ps = 201`: resume announcing; `Pt` (optional) is announced immediately.
* `Ps = 202`: announce `Pt` immediately.

In termira: `termira-term` parses them (`Term::sr_paused`, `Event::Announce`); while paused, the pane keeps the text and caret last published
over AT-SPI, so no `TextChanged` events are sent; any key press or `OSC 201` (or a full reset) clears the pause. `Pt` is sent as an AT-SPI
`Object:Announcement` signal (assertive) on the pane. Control characters are stripped from `Pt` and it is cut at 1024 characters.
Tests: `crates/termira-conformance/tests/screen_reader.rs`, `termira-a11y` (`annonce_immediate_osc_202`). Not specified by the text, so a
choice of ours: the AT-SPI signal used for the announcement, and the 1024-character limit.

## Known limits (honest)

* **IME** (2026-12-01): `Ime::Preedit` is shown at the cursor of the focused pane (background, underline, IME cursor bar; pushed left when it would pass the right edge), cleared on `Commit`/`Disabled`, and `set_ime_cursor_area` is called every frame with the cursor cell (the whole preedit run while composing) so the candidate window opens below it. The placement maths are in `crates/termira/src/ime.rs` (7 unit tests: wide characters, right edge, clamping, non-boundary cursor ranges). Original code (small; no open-source equivalent adapted: Alacritty does the same with winit but its code is tied to its own renderer). **Not verified with a real input method** (no fcitx/ibus here), nor drawn on screen.
* **Preferences are not `egui`/`iced`**: the specification's `term-ui` asks for one of them; preferences are the in-house overlay generated from the config schema
  (no extra GUI dependency, same renderer as the terminal). This is a deliberate gap, not a defect.
  **Decision (delegated to us, 2026-11-30): keep the generated overlay.** Reasons: (1) no toolkit dependency (`egui`/`iced` would add a large tree and a second
  renderer to vendor and audit); (2) the same renderer draws it on the GPU and on the software path, so it works where no graphics card exists;
  (3) it is keyboard-only and exposed through the AT-SPI tree like the rest of the window, which a toolkit canvas would not be; (4) it is generated from the
  configuration schema, so every setting, its range and its default are there without hand-written forms and cannot drift from `config validate`.
  Revisit only if a feature needs widgets the overlay cannot draw.

* Scrollback is exposed up to 2000 lines (`SCROLLBACK_LINES` in `crates/termira/src/app/a11y.rs`); older lines are not. Rows of scrollback have negative `y` extents
  (above the pane). Verified by unit tests only (`termira-a11y` model tests, `a11y_rows` tests on a real `Term`), not re-run against a real libatspi client. No `SetCaretOffset` (the cursor belongs to the terminal's program, not to the reader).
* Coordinates are those of the window: under Wayland an application does not know its position on the screen.
* The status bar (`[window.status_bar]`, 1.6.4) is a `status bar` (54) whose name is the text shown (left — right), with the attributes `live: polite` and `container-live: polite`: a change emits `PropertyChange accessible-name`, which a screen reader can read without interrupting. Model unit test in `termira-a11y`; not verified with a screen reader that speaks.
* Terminals of hidden tabs are not exposed; terminals of hidden tabs are exposed only once the tab is shown.
* The screen-reader control sequence is implemented (see below).
* The drawn interface is exposed too (2026-12-01): the tab bar (`page tab list` with one `page tab` per tab: name, number of panes, `selected`, default action *click* = go to the tab), the open context menu (`popup menu` with `menu item` / `check menu item` / `separator`: shortcut as description, `selected`, `checked`, `expandable`/`expanded` for a submenu whose entries are children of their entry), the command palette and the preferences (`list` with `list item`, at most 60 around the selection), prompts (`dialog` with the typed text as description) and confirmations or messages (`alert`, `modal`). Elements appear and disappear with `ChildrenChanged`; `selected`, `checked`, `focused`, `expanded` and the name emit `StateChanged` / `PropertyChange`. Tabs and menu or list entries have one action (`Action.DoAction(0)`), which does what a click does. **A confirmation (for example the join request of a guest) can be read but has no action**: only the keyboard answers it, so no program on the accessibility bus can accept a guest. Verified with a real libatspi client (Python `Atspi`) against the demonstration server (`cargo run -p termira-a11y --example serve`): tree, roles, names, descriptions, states, and `do_action` reaching the request queue; model unit tests in `termira-a11y`. Not verified with a screen reader that speaks.

## Bug found along the way (screenshots)

The captures (`xtask shot`) launched a private session bus that activated the AT-SPI launcher **with the real runtime directory**: it
replaced `/run/user/UID/at-spi/bus_0`, which cut accessibility for the whole real session. Fixed: the whole capture bus now
has its own `XDG_RUNTIME_DIR` (verified: `bus_0` unchanged before/after a capture). Reproduced by hand before the fix.
