# Input encoding: keyboard, mouse, paste

Code: `crates/termira-term/src/input/` (`mod`, `legacy`, `modifyother`, `kitty`, `mouse`, `paste`).
State comes from `TermMode`, which `Term` updates from the sequences it receives.

## API

| Function | Role |
|---|---|
| `encode_key(&Key, Mods, TermMode)` | old API: a simple press |
| `encode_key_event(&KeyEvent, TermMode)` | press / repeat / release, key without Shift, base layout, associated text |
| `encode_mouse(ev, col, row, mods, mode)` / `encode_mouse_at(ev, MousePos, ...)` | mouse; `MousePos` carries the pixels for 1016 |
| `mouse_wanted`, `alternate_scroll` | unchanged |
| `paste_bytes(text, mode)` / `sanitize_paste(text, mode)` | paste; the second also returns a `PasteWarning` |

`Mods`: ctrl 1, shift 2, alt 4, super 8 (layout of `termira_config::Mods`), plus hyper 16, meta 32,
caps_lock 64, num_lock 128. The Kitty parameter is recomputed in Kitty order (`Mods::kitty_param`).

## Mode choice

If at least one Kitty flag is set in `TermMode`, the Kitty encoder is used; otherwise the legacy mode,
with `modifyOtherKeys` (`CSI > 4 ; n m`, level read by `modify_other_level`).

## Legacy mode

xterm PC keys: arrows/Home/End as `CSI X` or `SS3 X` (application cursor mode), with modifiers
`CSI 1 ; m X`; Insert/Delete/Page as `CSI n ~`; F1-F4 as `SS3 P-S`, modified F3 as `CSI 13 ; m ~`; F5-F25 as `CSI n ~`
(F13=25 … F20=34, F21=42 … F25=46); F26-F35 have no legacy form. Alt = ESC prefix, Ctrl = C0 bytes.
Numeric keypad: text in numeric mode, `SS3 letter` in application mode (`APP_KEYPAD`), keypad navigation keys
= ordinary navigation. Keys with no legacy form (media, locks, modifiers alone, Print Screen, Pause) produce
nothing. No release is sent.

## modifyOtherKeys

Form `CSI 27 ; m ; code ~`. Level 2: any character from 0x40 to 0x7f with a modifier, any character with
Ctrl/Alt/Super, Shift + space; Enter/Tab/Backspace/Escape with any modifier. Level 1: Super only,
Ctrl+character with no classic C0, Ctrl+Shift, and Ctrl/Super on the four special keys.

## Kitty protocol

Specification: <https://sw.kovidgoyal.net/kitty/keyboard-protocol/> (kitty was not read, GPLv3).
Mode stack managed by `Term` (one stack per screen, primary/alternate): `CSI > f u` pushes, `CSI < n u` pops
(n=1 by default; popping too far empties the stack), `CSI = f ; 1|2|3 u` replaces / union / difference on the top,
`CSI ? u` replies `CSI ? f u`. `Config::kitty_keyboard = true` is required.

Flags: 1 disambiguate, 2 event types, 4 alternate keys, 8 report all as sequences, 16 associated text.

Form: `CSI code[:shifted[:base]] ; mods[:event] ; text u`. Final letters kept (`A B C D H F P Q S`) as
`CSI 1 ; mods[:ev] letter`; `~` for Insert/Delete/Page/F3/F5-F12. Events: repeat 2, release 3 (the press,
value 1, is omitted). Modifiers = bits + 1, locks included.

- Without "report all as sequences": Enter, Tab, Backspace with no modifier stay `\r`, `\t`, `0x7f`; text with
  Shift alone or locks alone stays raw text; with Ctrl/Alt/Super/Hyper/Meta: `CSI u`. Escape is always `CSI 27 u`.
- Enter, Tab, Backspace do not emit a release without "report all as sequences".
- Locks (`57358`, `57360`) and modifiers alone (`57441`-`57452`): only with "report all as sequences". The modifier
  key is included in its own modifiers on press and removed from them on release.
- Keypad: raw text with no modifier; otherwise codes `57399`-`57427`.
- F13-F35: `57376`-`57398`; media: `57428`-`57440`; Menu `57363`, Print Screen `57361`, Pause `57362`, Scroll Lock `57359`.
- Associated text: absent on release and with Alt/Ctrl/Super/Hyper/Meta; C0 controls are filtered.
- Alternate keys: the shifted key only if Shift is held; the base-layout key only if it
  differs.
- Composed text (several characters): sent as-is on press.

## Mouse

Modes: 9 (X10: presses only, no modifiers), 1000, 1002, 1003 (exclusive). Formats: legacy (`CSI M` + 3 bytes,
ceiling 223), UTF-8 (1005, ceiling 2015), SGR (1006), SGR-pixels (1016, fall back to cells with no pixels). Legacy
release = button 3. Wheels: 64 up, 65 down, 66 left, 67 right. Bits: Shift +4, Alt +8, Ctrl +16, motion +32.

## Paste

ESC, ETX (0x03), other C0 (except tab, LF, CR), DEL and C1 (U+0080-U+009F) are removed; line endings converted to CR.
`PasteWarning`: `removed_controls`, `removed_escapes`, `had_paste_end_marker` (presence of `ESC [ 201 ~`),
`multiline_unbracketed` (several lines without bracketed mode); `is_suspicious()` summarizes.

## Limits

- `handler.rs` (application) still uses the old API: key release, the base layout and multimedia
  keys are not yet passed by the graphical interface; `kitty_keyboard` is not enabled there.
- Mode 1015 (urxvt), modes 1035/1036 (keypad lock, ESC) and DECBKM are not handled.
- Pixel-to-cell conversion and dropping motions inside the same cell: the caller's job.

## Tests

`cargo test -p termira-term input`: more than 400 table-driven cases (Kitty, legacy, modifyOtherKeys, mouse, paste), an encode/test-decoder
round trip over several tens of thousands of combinations, and tests with a real `Term`.
