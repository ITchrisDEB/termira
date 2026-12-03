# VT conformance of termira-term

Suite: `crates/termira-conformance/tests/` (one file per theme, all under 500 lines). Run:
`cargo test -p termira-conformance`; to also see the known divergences: `cargo test -p termira-conformance -- --ignored`.

## Status of the sources (read this first)

- The tests are **original** (nothing is copied or ported from esctest, vttest or another project).
- The expectations are written from my knowledge of ECMA-48, DEC STD 070 and xterm ctlseqs. **These texts were not
  reread during the session**: any expectation not marked `[xterm 411 observed]` is "expectation not verified".
- Only the points marked **observed** were checked against a real `xterm` 411, launched on the machine: cursor
  position reports (CPR), DECRQM, DA1/DA2, DECXCPR, XTVERSION. No xterm screen content could be read
  (DECRQCRA with no reply). Alacritty (installed) was not run, nor was Ghostty cloned.
- The "xterm identical?" column is therefore `yes/no (observed)` or `not verified`.

## Divergences fixed in termira-term (documented in the header of `term/mod.rs` and `VENDORED.md`)

| # | Test | Expected | Obtained before | xterm 411 | Decision |
|---|---|---|---|---|---|
| C1 | `effacement::ed1_efface_du_debut_au_curseur_inclus` | ED 1 also erases line 0 when the cursor is on line 1 | line 0 kept (`> 1` instead of `> 0`) | not verified | fixed |
| C2 | `insertion_suppression::dch_compte_excessif` | DCH 99 erases from the current column to the end | the whole line erased | not verified | fixed |
| C3 | `il_ramene_…` / `dl_ramene_le_curseur_en_colonne_un` | IL/DL bring the cursor back to column 1 | column unchanged | observed: column 1 | fixed |
| C4 | `modes::decom_desactive_ramene_le_curseur_en_haut_a_gauche` | toggling DECOM puts the cursor back at (1,1) | cursor unchanged on reset | observed: (1,1) | fixed |
| C5 | `reponses::dsr6_est_relatif_a_la_region_sous_decom` | CPR relative to the top margin under DECOM | absolute position | observed: relative | fixed |
| C6 | `tabulations::decst8c_retablit_les_taquets_par_defaut` | `CSI ? 5 W` restores the stops every 8 | ignored | not verified | fixed |
| C7 | `reinitialisation_synchro::decaln_replace_le_curseur_et_reinitialise_les_marges` | DECALN: cursor (1,1) and full-page margins | cursor and margins unchanged | observed | fixed |
| C8 | `curseur::cuu_/cud_s_arrete_a_la_marge_*` | CUU/CUD bounded by the margin of the region the cursor is in | they crossed the margin | observed | fixed |
| C9 | `modes::decom_cha_ne_change_pas_la_ligne`, `decom_cuu_cud_deplacement_relatif_pur` | under DECOM, CHA/CUU/CUD/CNL/CPL do not shift the line | the region offset was applied twice | not verified (expectation not verified) | fixed |

## Open divergences (tests `#[ignore = "known divergence: Dnn …"]`)

The remaining fixes touch `vte/**` (outside the scope of this task) or are larger than a small safe fix.

| # | Test(s) | Expected | Obtained | xterm identical? | Decision |
|---|---|---|---|---|---|
| D02 | `curseur::decsc_sauve_le_mode_origine` | DEC STD 070: DECRC restores DECOM | not restored | **yes (observed: CPR 1;1)** | accept |
| D08 | `tabulations::ht_n_ecrit_rien_dans_les_cellules` | HT writes no character | one cell receives `\t` (upstream choice for copy) | not verified | accept (documented) |
| D10 | `jeux_caracteres::g2_g3_et_decalages_verrouilles_ls2_ls3` | ESC n / ESC o invoke G2/G3 | **fixed on 2026-11-28** (LS2, LS3, and SS2/SS3 `ESC N` / `ESC O`) | not verified | fixed |
| D11 | `jeux_caracteres::jeu_national_britannique_…` | ESC ( A: `#` becomes `£` | **fixed on 2026-11-28** (British set; the other national sets stay absent) | not verified | fixed |

Total: 20 divergences fixed (C1–C9, then D03, D04, D05, D06, D07, D09, D12, D13, D14, D15, D16), 4 open (D02, D08, D10, D11: documented choices; 4 tests ignored).

Findings with no divergence (observed on xterm 411, identical to termira-term): DECAWM cut then restored keeps the pending
wrap; DECSC/DECRC restores the pending wrap. Identity differences (not bugs): DA1 xterm
`?64;1;2;6;9;15;17;18;21;22;28c` against `?62;4;22c` (VT220, Sixel, color; was `?6c` before the vttest pass of 2026-11-28), DA2 `>41;411;0c`; DECRQM 2026 is 0 on xterm 411, 2 on termira-term.


## Divergences fixed afterwards (2026-11-28)

| # | Fix | Verification |
|---|---|---|
| D03 | DECSCA (`CSI Ps " q`), DECSED (`CSI ? Ps J`), DECSEL (`CSI ? Ps K`): cell flag `PROTECTED`, selective erases spare it | 4 tests re-enabled |
| D04 | EL 0 while pending a wrap erases the last cell | test re-enabled (expectation not verified on xterm) |
| D05 | No orphan half of a wide character after ICH, DCH and ECH | 2 tests re-enabled |
| D06 | LNM (mode 20): LF, VT and FF also do CR; IND (`ESC D`) does not, like xterm (observed) | test re-enabled |
| D07 | Modes 47 and 1047 recognized (alternate screen without cursor save; 1047 erased on exit), DECRQM | 4 tests re-enabled |
| D12 | SGR 21 = double underline | test re-enabled |
| D13 | CAN and SUB cancel an OSC string (no command executed) | test re-enabled |
| D14 | DECXCPR (`CSI ? 6 n`) replies `CSI ? l;c;1 R` | test re-enabled |
| D15 | XTVERSION (`CSI > 0 q`) replies `DCS > | termira(version) ST` | test re-enabled |
| D16 | DECSTR (`CSI ! p`): modes, region, attributes and character sets reset, screen and cursor kept | 3 tests re-enabled |
| D17 | Rectangular area operations: DECERA (`CSI Pt;Pl;Pb;Pr $ z`), DECSERA (`$ {`), DECFRA (`CSI Pch;Pt;Pl;Pb;Pr $ x`), DECCRA (`$ v`, overlap-safe, clipped), DECCARA (`$ r`), DECRARA (`$ t`) and DECSACE (`CSI Ps * x`, stream or rectangle extent); origin mode relative to the margins; module `term/rect.rs`. DECRQCRA (checksum report, attribute bits not added; not compared with xterm, which does not answer it here). Not done: pages | 18 tests in `tests/rectangles.rs` |
| D18 | VT320 status line: DECSSDT (`CSI Ps $ ~`, 0 none, 1 indicator, 2 host-writable) and DECSASD (`CSI Ps $ }`, 1 sends the output to the status line, 0 back to the screen); CR, BS, cursor moves along the row, EL, ED and ECH act on the row, every other control is ignored there, the screen and its cursor are untouched; a full reset removes the line; module `term/status.rs`. Not done: the indicator line is not drawn, no attributes or colours on the row, wide characters take one cell | `tests/ligne_etat.rs` (5 tests), 6 unit tests in `term/status_tests.rs` |

Still open: D02 (DECRC and DECOM, identical to observed xterm: accepted) and D08 (documented choice). D10 and D11 fixed afterwards.

| D09 | DECLRMM (mode 69) and DECSLRM (`CSI Pl ; Pr s`): left and right margins that confine writing, wrap, carriage return, ICH, DCH, SU, SD, IL and DL; `CSI s` alone restores the full width under mode 69 (SCOSC otherwise); module `term/margins.rs` | 4 tests re-enabled + 4 extra tests; a wrong expectation of the old test (ICH) fixed from xterm's definition |

(Limits of D09: cursor moves CUF/CUB are not bounded by the margins, DECOM is not relative to the left margin, ECH is not bounded.)

## Fuzzing

See `fuzz/README.md` and `crates/termira-conformance/tests/fuzz_deterministe.rs`.

## vttest

`which vttest`: **absent** from this machine, nothing was run or invented. To integrate it once installed:
vttest is interactive (keyboard menus); run it in a PTY opened with `termira_term::pty`, send it the
wanted menu keys, feed a `Term` with the output and compare the screen obtained to a reference capture
reread by hand (vttest has its own license: copy nothing from it into the repository, only call it). Not implemented.

## Deterministic protocol fuzzing (2026-11-28)

`crates/termira-conformance/tests/fuzz_protocoles.rs` (6 fixed seeds, several thousand inputs per target, no nightly, replayable everywhere) complements
`fuzz_deterministe.rs` (VT parser): tmux control mode (priority), parsing and **state machine** of file transfer (structured commands, check
that no temporary file is left behind), frames and messages of the multiplexer daemon (round trip of a valid frame), graphics (Kitty, PNG, base64), TOML and
JSON. The VT fuzzer's fragments now cover OSC 66, OSC 5113, multiple cursors, unscrolling, Kitty graphics and margins.

* **Bug found and fixed**: an OSC 66 block could overflow the right of the grid (panic "index out of bounds") when the block-skip loop
  ran out without the block fitting; regression test added (`texte_agrandi.rs`).
* Guardrail of the fuzzer itself: the transfer test checks that it reaches the state machine (more than 500 valid commands, more than 20 agreement requests), because a
  purely random generator produced only 34 out of 18,000.
* **Not done**: `cargo-fuzz` (libFuzzer, nightly, coverage-guided): the tool and its `libfuzzer-sys` dependency have to be installed; `fuzz/` contains the historical
  targets but is not run here. vttest, esctest (GPL) and ucs-detect (external interactive tools) not run: the cases were rewritten in `termira-conformance`.

## ucs-detect (Unicode widths measured on the terminal)

`crates/termira-conformance/tests/ucs_detect.rs` (ignored by default) launches the external `ucs-detect` tool in a real session and records its JSON:
`UCS_DETECT=/path/ucs-detect cargo test -p termira-conformance --test ucs_detect -- --ignored --nocapture`. Measured on 2026-11-28 in a Debian 13 container
(2000 code points and 500 graphemes per category, not the whole set):

| category | before | after |
|---|---|---|
| emoji VS15, VS16, ZWJ sequences, flag pairs | 100% | 100% |
| narrow characters | 99.25% (15 errors) | 100% |
| wide characters | 97.97% (31 errors) | 100% |
| isolated regional indicator | 0% (26) | 100% |
| isolated skin-tone modifier | 0% (5) | 100% |

Fixed: prepended concatenation marks (U+0600…) and halfwidth katakana marks (U+FF9E, U+FF9F): one cell each; regional indicator:
2 cells from the first one (the pair stays at 2); skin-tone modifier after a space (or alone): 2 cells of its own, whereas after a letter it stays
in the cluster (UAX #29 rule, imposed by the official GraphemeBreakTest cases). New `Emoji_Modifier_Base` bit in the generated tables.

Limit of the measurement: 2000 code points and 500 graphemes per category, not the whole Unicode space (to fit in a few minutes; `UCS_DETECT_LIMIT=0` lifts the limit).

## vttest (pass of 2026-11-28)

`crates/termira-conformance/tests/vttest.rs` (ignored by default) drives `vttest` 2.7 in a real session and shows the text of each screen:
`VTTEST=/usr/bin/vttest VTTEST_KEYS='6 <cr> 4' cargo test -p termira-conformance --test vttest -- --ignored --nocapture`.

Read by hand, matching what each screen describes: menu 1 (cursor movement, borders, automatic wrap), menu 2 (wrap, tabs,
80/132 columns, light/dark background), menu 8 (insert/delete line accordion, insert mode, character deletion), menu 11.5 (HPA, CBT, CHA, CHT,
HPR, VPA, CNL, CPL, VPR). Three bugs found in menu 6 (reports) and fixed:

* DA1 replied `?6c` (VT102): now `?62;4;22c` (VT220, Sixel, color);
* DA3 (`CSI = c`) stayed unanswered: now `DCS ! | 00000000 ST`;
* DECREQTPARM (`CSI 0 x`, `CSI 1 x`) stayed unanswered: now xterm's reply.

Menu 3 (character sets) walked: VT100 sets (ASCII, special graphics) correct; British set, LS2/LS3 and SS2/SS3 were absent, fixed. Not done: , designation of 96-character sets (`ESC - A`, `ESC . A`: Latin-1 in G1 to G3), GR shifts (8-bit bytes: useless in UTF-8).

Menu 7 (VT52): the mode did not exist (the sequences were displayed as text). Added: `CSI ? 2 l` to enter it, `ESC <` to leave it, `ESC A B C D H I J K`,
direct addressing `ESC Y`, graphics `ESC F` / `ESC G`, identification `ESC Z` (reply `ESC / Z`), no automatic wrap (`crates/termira-conformance/tests/vt52.rs`).
Under `vttest`, identification, both character sets, addressing and the first screen (rectangle of `*`, "Foobar" erased) are correct. The "Foobar" bug came from `ESC Y` addressing: in VT52 a coordinate off the screen is **ignored axis by axis** (the cursor does not move on that axis), whereas I was clamping it to the edge the way CUP does; source: Microsoft Terminal's design note on VT52 sequences and Thomas Dickey's remark quoted by the mintty tracker (issue 1299), read on the internet, and the code of vttest's `vt52.c`.

Menu 4 (double size: DECDWL, DECDHL, `ESC # 3/4/5/6`): **not supported** (the text is shown at normal size). Menu 9 (historical VT100 bugs): not applicable to an emulator,
the scrolling tested is correct. Other menus **not walked**: menus 4 (double size), 5 (keyboard: needs real keys), 7 (VT52), 9, 10, 11.1 to 11.4 and 11.6 to 11.8
(VT220 to VT520, ISO colors, xterm). "New line" mode (LNM) is not tested by this driver, which writes bytes without going through the keyboard encoder.

## Follow-up of the vttest pass (2026-11-29)

* **Menu 4, double size**: double-width lines (`ESC # 6`) and double-height lines (`ESC # 3` / `ESC # 4`), back to normal (`ESC # 5`). Line attribute in the grid, half the columns
  usable, rendering by stretching the drawn line (seen on screen). Limits: the attribute is not kept in the compacted history; the GPU engine keeps these lines at normal size;
  the stretch is nearest-neighbor (text a bit jagged). Tests: `tests/double_taille.rs`.
* **Menu 11.1.1.1, 11.3.7.3 (DSR reports)**: replies added to the private DSRs: printer (15), programmable keys (25), keyboard (26), macro space (62), checksum (63), integrity (75), multiple sessions (85).
* **Menu 11.7 (ECMA-48)**: REP, SD, SL, SR, SU correct. **Menu 11.1.3** (8-bit S8C1T controls): no effect in UTF-8, like xterm.
* **Not walked or not feasible**: 11.2.5.3 (DECCIR, DECTABSR: "VT200 only" reports), 11.6 (ISO colors: visual judgment), menu 5 (keyboard: real keys),
  11.8 (window, mouse).

## DECRQPSR (2026-11-30)

`CSI 2 $ w` (DECTABSR, vttest 11.2.5.3) is answered with `DCS 2 $ u c1/c2/... ST` (1-based tab columns); test `dectabsr_reports_the_tab_stops`. `CSI 1 $ w` (DECCIR, 2026-12-01) is answered with `DCS 1 $ u Pr;Pc;Pp;Srend;Satt;Sflag;Pgl;Pgr;Scss;Sdesig ST` (row/column relative to the region under DECOM, page 1, `0x40`-based rendition/attribute/flag bytes: bold, underline, inverse, DECSCA, DECOM, SS2/SS3, wrap pending; Pgl = active G set, Pgr = 2, G0-G3 designators). Written from the VT420 programming manual layout (xterm's page only names DECCIR and says "refer to the manual"); no code was copied (xterm's C implementation was not read); blink is not tracked (bit stays 0). Tests: `tests/deccir_clavier.rs`. vttest itself is not installed, so the menu was not walked.

### vttest menu 5 (keyboard), 2026-12-01
Keyboard-side behaviours added and tested in `tests/deccir_clavier.rs` (the key encoder, `termira-term::input`): DECARM (`?8`: with the mode reset, auto-repeat key events produce nothing), DECBKM (`?67`: Backarrow sends BS, Ctrl+Backarrow DEL), DECNKM (`?66`, same state as DECKPAM/DECKPNM), VT52 keys (arrows `ESC A-D`, PF1-PF4 `ESC P-S`, application keypad `ESC ? x`), Return sends CR LF under LNM (`CSI 20 h`). LEDs (DECLL) and key click are not modelled. **11.6** (colours): no change, SGR colours are covered by `tests/sgr.rs` (visual judgement not made). **11.8** (window ops, Tektronix, mouse) not done; Tektronix is out of scope.

### vttest 11.6 and 11.8 (2026-12-01)
Tests in `tests/vttest_couleurs_fenetre.rs`, written from the sequences `color.c` / `xterm.c` send (read as text) and xterm ctlseqs. 11.6: `0;33;44` style SGR, empty SGR parameter = 0, ISO 6429 off-codes, 39/49, all 64 `3f;4b` pairs, BCE for ED/EL/ECH/DCH/ICH/DL/IL/RI/SU. 11.8: alternate screen 47/1047/1048/1049 with CPR check, `CSI Ps t` reports, title push/pop, XTVERSION, mouse-mode DECRQM. Fix: `CSI 11/15/16/19 t` were unanswered; now `CSI 1 t`, `CSI 5;h;w t`, `CSI 6;h;w t`, `CSI 9;rows;cols t` (`CSI 13 t` answers `3;0;0`: Wayland gives no window position). Not covered: window move/resize/iconify, real-pointer mouse, and everything that needs a visual judgement (colour rendering, blink).
