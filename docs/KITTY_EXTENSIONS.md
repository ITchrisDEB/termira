# Supported kitty extensions

Written from kitty's protocol documents (read online on 2026-11-28: `unscroll`, `multiple-cursors-protocol`). No kitty code
(GPLv3) is taken: only the description of the sequences. Test expectations **not checked against a real kitty**.

## Unscrolling: `CSI n + T`

Like SD (scroll down), but the `n` lines that appear at the top come from the history instead of being blank.
* Main screen, full scroll region: the `n` last lines of the history come back at the top; the bottom lines leave;
  the lines brought back leave the history (nothing is duplicated).
* If there are fewer history lines than requested, they come back flush with the content and the rest, above, is blank.
* Alternate screen, partial scroll region, or active left/right margins: plain SD (blank lines).
* Limit: 128 lines at most per call (the uncompacted history area); beyond that, the rest is blank.

## Multiple cursors: `CSI > SHAPE ; TYPE:COORD… SP q`

Shapes: `0` none, `1` block, `2` bar, `3` underline, `29` like the main cursor. Coordinate types: `0` the main cursor, `2` pairs
`line:column` (origin 1,1), `4` rectangles `top:left:bottom:right` (with no count: the whole screen). What falls off the screen and extra
coordinates are ignored. Colors: `30` (text under the cursor) and `40` (cursor) with color space `0` default, `1` special (reverse video),
`2` RGB, `5` indexed.
* Queries: `CSI > SP q` (support → `CSI > 1;2;3;29;30;40;100;101 SP q`), `CSI > 100 SP q` (placed cursors), `CSI > 101 SP q` (colors).
* Extra cursors follow the blinking of the main cursor and do not depend on its visibility. They disappear on
  screen erase (ED 2, 3), on reset, on screen change, and those that fall off the screen on resize.
  They do not follow scrolling. Not shown when the screen is scrolled up into the history.
* Not done: placing cursors on bidirectional text (visual column), blink animation.

## Text size: `OSC 66 ; metadata ; text ST`

Keys: `s` scale 1 to 7, `w` width in cells (0 to 7), `n`/`d` fractional scale (`d` > `n`), `v` vertical alignment (0 top, 1 bottom, 2 center),
`h` horizontal alignment (0 left, 1 right, 2 center). The text occupies a block of `s·w` columns by `s` lines (with `w=0`, a block of `s×s`
per text cell). Text limited to 4096 bytes, with no control characters; `s=1` with neither `w` nor a fraction stays ordinary text.
* Model: a list of blocks anchored on absolute lines (scrolling does not move them); the grid contains only spaces under the
  block, except the top-left cell, which holds the text (copy and search). Rendering draws the text at the right size on top.
* Wrap if the block does not fit (DECAWM), backspace without automatic wrap, screen scroll if the block goes past the bottom, block too large
  for the screen ignored.
* Overwrite (specification rules): writing on the top-left cell erases the block; on the rest of the top row, replaces it
  with spaces; on a following row, the cursor jumps over the block.
* Erases: ECH, EL, ED, ICH, DCH remove the blocks they touch; IL/DL and region scrolls move whole blocks and erase
  those that are cut. Alternate screen: a separate block list; reset and a too-small resize remove them.
* Verified: 21 conformance tests, 4 off-screen render tests (scale 3 three times as tall, `v`/`h` alignments, shrink to fit) and one
  real capture (scale 2 and 3, superscript, bottom text).
* **Not done**: drawing part of a character (`x`, `y`, `c`, `r`: the sequence is ignored entirely, which the specification provides as a
  sign of no support), grapheme segmentation for `w=0` (split character by character), bidirectional text around a block,
  GPU engine (blocks are drawn only by the software renderer), history detail: a block partly scrolled into the history is drawn
  truncated but its off-screen rows are rendered empty on copy.

## File transfer over the TTY: `OSC 5113 ; key=value ; … ST`

Crate `termira-xfer` (state machine with no external dependency) connected to the application. Settings: `general.file_transfer` (default `true`) and
`general.file_transfer_password` (empty: agreement is always requested; otherwise the specification's `bypass=sha256:…` fingerprint skips the prompt).
* **User agreement** on every session, through an overlay ("Enter / y: yes, Esc / n: no"), with the program involved and what it will be able to do.
  Any command received before agreement abandons the session.
* **Send** (the program writes on our side) and **receive** (it reads on our side) of files and directories, `compression=zlib` in both directions
  (on receive the zlib stream is "stored", so valid but uncompressed), `quiet`, `cancel`, metadata (permissions, date).
* **Security**: only the home directory and the temporary directory are reachable; `..` refused; a symbolic link cannot leave these
  directories; on receive, only paths announced in the list are readable; data of a send goes into a neighboring temporary file
  renamed only at `finish` (a cancel or a failure leaves the old content intact).
* **Not supported**: links (`symlink`, `link`) on send, `rsync` deltas (the terminal does not announce them; a delta request on receive is
  refused), kitty's own public-key scheme.
* Verified: 31 crate tests (state machine, paths, SHA-256 on the NIST vectors and the specification example, zlib), and a real trial in
  the application under virtual KWin: send of a directory and of files (including 300,000 bytes compressed with real zlib) then read back, identical byte
  for byte; the confirmation overlay shown on screen. Pressing "y" could not be simulated (no keyboard input in a virtual session).
