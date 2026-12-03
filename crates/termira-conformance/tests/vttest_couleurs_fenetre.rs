//! vttest 11.6 (ISO 6429 colors: BCE, SGR without reset, scroll/insert/delete under color)
//! and 11.8 (xterm: alternate screen modes 47/1047/1048/1049, window reports `CSI Ps t`,
//! title stack). The sequences are those sent by vttest's `color.c` and `xterm.c`
//! (read as text, nothing copied); the expectations come from xterm's ctlseqs.

use termira_conformance::T;
use termira_term::term::cell::Flags;
use termira_term::vte::ansi::{Color, NamedColor};

const BLUE: Color = Color::Named(NamedColor::Blue);
const YELLOW: Color = Color::Named(NamedColor::Yellow);
const BG: Color = Color::Named(NamedColor::Background);

fn blue_screen() -> T {
    let mut t = T::new(10, 6);
    t.feed("\x1b[0;33;44m\x1b[2J\x1b[H");
    for _ in 0..6 {
        t.feed("EEEEEEEEEE");
    }
    t.feed("\x1b[H");
    t
}

#[test]
fn colors_sgr_0_with_colors_resets_then_applies() {
    // vttest's c_sgr("0") is `0;33;44`: the 0 clears, the colors then apply.
    let mut t = T::new(10, 2);
    t.feed("\x1b[1;4;5m\x1b[0;33;44mX");
    let c = t.cell(0, 0);
    assert_eq!((c.fg, c.bg), (YELLOW, BLUE));
    assert!(!c.flags.intersects(Flags::BOLD | Flags::UNDERLINE));
}

#[test]
fn colors_sgr_empty_parameter_means_zero() {
    // `1;4;;5;7`: the empty parameter is 0, so only blink + negative survive.
    let mut t = T::new(10, 2);
    t.feed("\x1b[1;4;;5;7mX");
    let f = t.cell(0, 0).flags;
    assert!(f.contains(Flags::INVERSE));
    assert!(!f.intersects(Flags::BOLD | Flags::UNDERLINE));
    // `1;4;5;0;7`: 0 in the middle: only negative remains.
    t.feed("\x1b[0m\x1b[1;4;5;0;7mY");
    let f = t.cell(0, 1).flags;
    assert!(f.contains(Flags::INVERSE));
    assert!(!f.intersects(Flags::BOLD | Flags::UNDERLINE));
}

#[test]
fn colors_iso6429_off_codes_without_sgr0() {
    let mut t = T::new(12, 2);
    t.feed("\x1b[1;4mA\x1b[22;4mB\x1b[24;1;4mC\x1b[22;24mD");
    assert!(t.cell(0, 0).flags.contains(Flags::BOLD | Flags::UNDERLINE));
    assert!(!t.cell(0, 1).flags.contains(Flags::BOLD));
    assert!(t.cell(0, 1).flags.contains(Flags::UNDERLINE));
    assert!(t.cell(0, 2).flags.contains(Flags::BOLD | Flags::UNDERLINE));
    assert!(t.cell(0, 3).flags.is_empty());
    t.feed("\x1b[8mH\x1b[28mV");
    assert!(t.cell(0, 4).flags.contains(Flags::HIDDEN));
    assert!(!t.cell(0, 5).flags.contains(Flags::HIDDEN));
}

#[test]
fn colors_39_and_49_restore_default_colors() {
    let mut t = T::new(10, 2);
    t.feed("\x1b[33;44mA\x1b[39mB\x1b[49mC");
    assert_eq!((t.cell(0, 0).fg, t.cell(0, 0).bg), (YELLOW, BLUE));
    assert_eq!(t.cell(0, 1).fg, Color::Named(NamedColor::Foreground));
    assert_eq!(t.cell(0, 1).bg, BLUE);
    assert_eq!(t.cell(0, 2).bg, BG);
}

#[test]
fn colors_all_64_pairs() {
    // show_test_pattern: every 3f;4b pair is kept on the cell.
    let mut t = T::new(80, 2);
    for f in 0..8 {
        for b in 0..8 {
            t.feed(&format!("\x1b[3{f};4{b}mH\x1b[0m"));
        }
    }
    let named = |n: usize| Color::Indexed(n as u8);
    for i in 0..64 {
        let (f, b) = (i / 8, i % 8);
        let c = t.cell(0, i);
        let norm = |col: Color| match col {
            Color::Named(n) => Color::Indexed(n as u8),
            o => o,
        };
        assert_eq!(norm(c.fg), named(f), "fg of pair {i}");
        assert_eq!(norm(c.bg), named(b), "bg of pair {i}");
    }
}

#[test]
fn bce_simple_test_erasures_take_blue() {
    // ED 1, EL 0, ED 0, EL 1 all paint the current background (BCE).
    let mut t = blue_screen();
    t.feed("\x1b[0m\x1b[33;40m\x1b[3;3H\x1b[1J\x1b[0K\x1b[0J\x1b[2;2H\x1b[1K");
    // After 33;40 the erased cells are black (background 0), not default.
    assert_eq!(t.cell(0, 0).c, ' ');
    assert_eq!(t.cell(0, 0).bg, Color::Named(NamedColor::Black));
    assert_eq!(t.cell(5, 9).bg, Color::Named(NamedColor::Black));
}

#[test]
fn bce_ech_and_dch_fill_with_current_background() {
    let mut t = blue_screen();
    t.feed("\x1b[1;1H\x1b[0;37;41m\x1b[3X"); // ECH 3
    for c in 0..3 {
        assert_eq!(t.cell(0, c).c, ' ');
        assert_eq!(t.cell(0, c).bg, Color::Named(NamedColor::Red));
    }
    assert_eq!(t.cell(0, 3).bg, BLUE);
    // DCH shifts left and fills the right end with the current background.
    t.feed("\x1b[2;1H\x1b[0;37;42m\x1b[2P");
    assert_eq!(t.cell(1, 9).bg, Color::Named(NamedColor::Green));
    assert_eq!(t.cell(1, 8).bg, Color::Named(NamedColor::Green));
    assert_eq!(t.cell(1, 7).bg, BLUE);
    assert_eq!(t.cell(1, 7).c, 'E');
}

#[test]
fn bce_ich_fills_with_current_background() {
    let mut t = blue_screen();
    t.feed("\x1b[1;1H\x1b[0;37;41m\x1b[2@");
    assert_eq!(t.cell(0, 0).bg, Color::Named(NamedColor::Red));
    assert_eq!(t.cell(0, 1).bg, Color::Named(NamedColor::Red));
    assert_eq!(t.cell(0, 2).bg, BLUE);
}

#[test]
fn bce_scrolling_and_line_edits_use_current_background() {
    // fancy_bce_shifts: DL, RI (scrolls down at the top), then IL.
    let mut t = blue_screen();
    t.feed("\x1b[0;37;41m\x1b[1;1H\x1b[M"); // DL 1: bottom line becomes red
    assert_eq!(t.cell(5, 0).bg, Color::Named(NamedColor::Red));
    assert_eq!(t.cell(5, 9).c, ' ');
    assert_eq!(t.cell(0, 0).bg, BLUE);
    t.feed("\x1b[0;37;42m\x1b[1;1H\x1bM"); // RI at the top: new top line green
    assert_eq!(t.cell(0, 0).bg, Color::Named(NamedColor::Green));
    assert_eq!(t.cell(1, 0).bg, BLUE);
    t.feed("\x1b[0;37;43m\x1b[3;1H\x1b[L"); // IL
    assert_eq!(t.cell(2, 5).bg, Color::Named(NamedColor::Yellow));
    // Scroll up (SU) and index at the bottom also fill with the background.
    t.feed("\x1b[0;37;46m\x1b[S");
    assert_eq!(t.cell(5, 3).bg, Color::Named(NamedColor::Cyan));
}

#[test]
fn bce_ed2_fills_whole_screen() {
    let mut t = blue_screen();
    t.feed("\x1b[0;37;40m\x1b[2J");
    for r in 0..6 {
        assert_eq!(t.cell(r, 7).bg, Color::Named(NamedColor::Black));
    }
}

#[test]
fn sgr_0_test_black_on_black_is_kept() {
    // test_SGR_0: `30;40` then text is invisible-but-present; `0` resets to defaults.
    let mut t = T::new(10, 2);
    t.feed("\x1b[30;40mA\x1b[0mB");
    assert_eq!((t.cell(0, 0).fg, t.cell(0, 0).bg), (Color::Named(NamedColor::Black), Color::Named(NamedColor::Black)));
    assert_eq!(t.cell(0, 1).bg, BG);
    t.feed("\x1b[37;47mC\x1b[mD");
    assert_eq!(t.cell(0, 3).bg, BG);
}

// ---- 11.8: xterm ----

#[test]
fn altscreen_47_keeps_cursor_position_of_the_main_screen() {
    // tst_altscrn: DECSC, ?47h, fill, ?47l, DECRC, then CPR reports the saved position.
    let mut t = T::new(20, 8);
    t.feed("\x1b[7;5H\x1b7\x1b[?47hEEEE\x1b[?47l\x1b8\x1b[6n");
    assert_eq!(t.reply(), "\x1b[7;5R");
    assert!(!t.row(0).contains('E'));
}

#[test]
fn altscreen_1047_with_1048_cursor_save() {
    let mut t = T::new(20, 12);
    t.feed("\x1b[9;7H\x1b[?1048h\x1b[?1047hEEEE\x1b[?1047l\x1b[?1048l\x1b[6n");
    assert_eq!(t.reply(), "\x1b[9;7R");
    assert!(!t.row(0).contains('E'));
}

#[test]
fn altscreen_1049_restores_cursor_and_main_content() {
    let mut t = T::new(20, 8);
    t.feed("main\x1b[8;1H\x1b[?1049h\x1b#8\x1b[?1049l\x1b[6n");
    assert_eq!(t.reply(), "\x1b[8;1R");
    assert_eq!(t.row(0), "main");
    assert!(!t.row(3).contains('E'));
}

#[test]
fn window_reports_csi_t() {
    let mut t = T::new(30, 10);
    t.feed("\x1b[18t");
    assert_eq!(t.reply(), "\x1b[8;10;30t");
    t.feed("\x1b[11t");
    assert_eq!(t.reply(), "\x1b[1t");
    t.feed("\x1b[13t");
    assert_eq!(t.reply(), "\x1b[3;0;0t");
    t.feed("\x1b[14t");
    assert_eq!(t.reply(), "\x1b[4;200;300t");
    t.feed("\x1b[16t");
    assert_eq!(t.reply(), "\x1b[6;20;10t");
}

#[test]
fn window_report_screen_size_cell_size_and_chars() {
    let mut t = T::new(30, 10);
    // The harness fakes 10x20 pixel cells.
    t.feed("\x1b[15t");
    assert_eq!(t.reply(), "\x1b[5;200;300t");
    t.feed("\x1b[19t");
    assert_eq!(t.reply(), "\x1b[9;10;30t");
}

#[test]
fn window_title_stack_push_pop() {
    use termira_term::event::Event;
    let mut t = T::new(20, 4);
    t.feed("\x1b]0;one\x07\x1b[22;0t\x1b]0;two\x07\x1b[23;0t");
    let titles: Vec<String> = t
        .take_events()
        .into_iter()
        .filter_map(|e| match e {
            Event::Title(s) => Some(s),
            _ => None,
        })
        .collect();
    assert_eq!(titles.last().map(String::as_str), Some("one"), "{titles:?}");
}

#[test]
fn xtversion_both_forms() {
    let mut t = T::new(20, 4);
    t.feed("\x1b[>q");
    let a = t.reply();
    t.feed("\x1b[>0q");
    let b = t.reply();
    assert!(a.starts_with("\x1bP>|") && a.ends_with("\x1b\\"), "{a:?}");
    assert_eq!(a, b);
}

#[test]
fn mouse_modes_reported_by_decrqm_after_set_and_reset() {
    let mut t = T::new(20, 4);
    for m in [9, 1000, 1002, 1003, 1006] {
        t.feed(&format!("\x1b[?{m}h\x1b[?{m}$p"));
        assert_eq!(t.reply(), format!("\x1b[?{m};1$y"), "mode {m} set");
        t.feed(&format!("\x1b[?{m}l\x1b[?{m}$p"));
        assert_eq!(t.reply(), format!("\x1b[?{m};2$y"), "mode {m} reset");
    }
}
