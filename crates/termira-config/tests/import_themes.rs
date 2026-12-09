//! Colour theme importers.

use std::path::PathBuf;

use termira_config::import::themes::{detect_and_import, from_alacritty_theme, from_base16, from_ghostty_theme, from_iterm2_theme, from_kitty_theme, parse_color};
use termira_config::import::Status;
use termira_config::Rgb;

fn read(sub: &str, name: &str) -> String {
    std::fs::read_to_string(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(sub).join(name)).unwrap()
}

// --- parse_color -----------------------------------------------------------

#[test]
fn colour_formats() {
    assert_eq!(parse_color("#fff"), Some(Rgb(255, 255, 255)));
    assert_eq!(parse_color("#102030"), Some(Rgb(0x10, 0x20, 0x30)));
    assert_eq!(parse_color("102030"), Some(Rgb(0x10, 0x20, 0x30)));
    assert_eq!(parse_color("0x102030"), Some(Rgb(0x10, 0x20, 0x30)));
    assert_eq!(parse_color("\"#102030\""), Some(Rgb(0x10, 0x20, 0x30)));
    assert_eq!(parse_color("'#102030'"), Some(Rgb(0x10, 0x20, 0x30)));
    assert_eq!(parse_color("#102030ff"), Some(Rgb(0x10, 0x20, 0x30)));
    assert_eq!(parse_color("rgb:ff/80/00"), Some(Rgb(255, 128, 0)));
    assert_eq!(parse_color("rgb:f/8/0"), Some(Rgb(255, 136, 0)));
    assert_eq!(parse_color("rgb:ffff/0000/8000"), Some(Rgb(255, 0, 128)));
    assert_eq!(parse_color("  #ABCDEF "), Some(Rgb(0xab, 0xcd, 0xef)));
    assert_eq!(parse_color("black"), Some(Rgb(0, 0, 0)));
    assert_eq!(parse_color("White"), Some(Rgb(255, 255, 255)));
}

#[test]
fn colour_rejects() {
    for bad in ["", "#", "#12", "#12345", "#gggggg", "rgb:1/2", "rgb:/1/2", "rgb:12345/1/1", "notacolour", "CellForeground", "none"] {
        assert_eq!(parse_color(bad), None, "{bad:?}");
    }
}

// --- Ghostty ---------------------------------------------------------------

#[test]
fn ghostty_theme_file() {
    let t = from_ghostty_theme(&std::fs::read_to_string(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/ghostty/themes/Crepuscule")).unwrap()).unwrap();
    assert_eq!(t.theme.background.hex(), "#1a1b26");
    assert_eq!(t.theme.foreground.hex(), "#c5c9d3");
    assert_eq!(t.theme.cursor.hex(), "#c5c9d3");
    assert_eq!(t.theme.selection_bg.hex(), "#33384a");
    assert_eq!(t.theme.selection_fg.map(|c| c.hex()), Some("#eef0f6".into()));
    assert_eq!(t.theme.palette.len(), 16);
    assert_eq!(t.theme.palette[0].hex(), "#1a1b26");
    assert_eq!(t.theme.palette[15].hex(), "#eef0f6");
    assert_eq!(t.report.count(Status::Unmapped), 0);
}

#[test]
fn ghostty_theme_partial_fills_gaps_and_reports() {
    let t = from_ghostty_theme("background = #000000\nforeground = ffffff\n").unwrap();
    assert!(t.report.has(Status::Approximated, "colors.palette"));
    assert!(t.report.has(Status::Approximated, "colors.cursor"));
    assert!(t.report.has(Status::Approximated, "colors.selection"));
    assert_eq!(t.theme.cursor.hex(), "#ffffff");
    assert_eq!(t.theme.palette.len(), 16);
}

#[test]
fn ghostty_theme_bad_palette_entries() {
    let t = from_ghostty_theme("background = #000000\npalette = 99=#ffffff\npalette = nonsense\npalette = 3=zzz\n").unwrap();
    assert!(t.report.has(Status::Unmapped, "palette[99]"));
    assert!(t.report.has(Status::Unmapped, "palette"));
    assert!(t.report.has(Status::Unmapped, "palette[3]"));
}

#[test]
fn ghostty_theme_unknown_key_and_cursor_text() {
    let t = from_ghostty_theme("background = #000000\ncursor-text = #ffffff\nfont-size = 12\n").unwrap();
    assert!(t.report.has(Status::Unmapped, "cursor-text"));
    assert!(t.report.has(Status::Unmapped, "font-size"));
}

#[test]
fn ghostty_theme_rejects_non_theme() {
    assert!(from_ghostty_theme("font-size = 12\n").is_err());
    assert!(from_ghostty_theme("").is_err());
}

#[test]
fn ghostty_theme_quoted_values_and_comments() {
    let t = from_ghostty_theme("# c\nbackground = \"#101010\"\n\nforeground=#eeeeee\n").unwrap();
    assert_eq!(t.theme.background.hex(), "#101010");
    assert_eq!(t.theme.foreground.hex(), "#eeeeee");
}

// --- Alacritty -------------------------------------------------------------

#[test]
fn alacritty_theme_file() {
    let t = from_alacritty_theme(&read("alacritty", "theme.toml")).unwrap();
    assert_eq!(t.theme.background.hex(), "#23272e");
    assert_eq!(t.theme.foreground.hex(), "#cfd3da");
    assert_eq!(t.theme.cursor.hex(), "#ffcc66");
    assert_eq!(t.theme.selection_bg.hex(), "#37404d");
    assert_eq!(t.theme.selection_fg.map(|c| c.hex()), Some("#ffffff".into()));
    assert_eq!(t.theme.palette[0].hex(), "#23272e");
    assert_eq!(t.theme.palette[7].hex(), "#c4c8d0");
    assert_eq!(t.theme.palette[8].hex(), "#556070");
    assert_eq!(t.theme.palette[15].hex(), "#f2f4f8");
}

#[test]
fn alacritty_theme_extra_sections_reported() {
    let t = from_alacritty_theme("[colors.primary]\nbackground=\"#000\"\nforeground=\"#fff\"\ndim_foreground=\"#888\"\n[colors.search.matches]\nforeground=\"#000\"\nbackground=\"#ff0\"\n[colors.indexed_colors]\n").unwrap_or_else(|e| panic!("{e}"));
    assert!(t.report.has(Status::Unmapped, "colors.primary.dim_foreground"));
    assert!(t.report.has(Status::Unmapped, "colors.search"));
}

#[test]
fn alacritty_theme_bad_colour_name() {
    let t = from_alacritty_theme("[colors.normal]\nblack=\"#000000\"\nturquoise=\"#00ffff\"\nred=\"oops\"\n").unwrap();
    assert!(t.report.has(Status::Unmapped, "colors.normal.turquoise"));
    assert!(t.report.has(Status::Unmapped, "colors.normal.red"));
}

#[test]
fn alacritty_theme_errors() {
    assert!(from_alacritty_theme("[window]\nopacity = 1\n").is_err());
    assert!(from_alacritty_theme("[colors").is_err());
}

// --- kitty -----------------------------------------------------------------

#[test]
fn kitty_theme_file() {
    let t = from_kitty_theme(&read("kitty", "theme.conf")).unwrap();
    assert_eq!(t.theme.foreground.hex(), "#3b3a36");
    assert_eq!(t.theme.background.hex(), "#f4efe6");
    assert_eq!(t.theme.cursor.hex(), "#b5523a");
    assert_eq!(t.theme.selection_bg.hex(), "#d9cfb8");
    assert_eq!(t.theme.selection_fg.map(|c| c.hex()), Some("#3b3a36".into()));
    assert_eq!(t.theme.palette[4].hex(), "#3a6ea5");
    assert_eq!(t.theme.palette[15].hex(), "#f4efe6");
    assert!(t.report.has(Status::Unmapped, "url_color"));
    assert!(t.report.has(Status::Unmapped, "active_tab_foreground"));
}

#[test]
fn kitty_theme_none_values() {
    let t = from_kitty_theme("foreground #fff\nbackground #000\ncursor none\nselection_foreground none\n").unwrap();
    assert!(t.report.has(Status::Approximated, "cursor"));
    assert!(t.report.has(Status::Approximated, "selection_foreground"));
    assert!(t.theme.selection_fg.is_none());
}

#[test]
fn kitty_theme_high_colours_unmapped() {
    let t = from_kitty_theme("background #000\ncolor16 #123456\n").unwrap();
    assert!(t.report.has(Status::Unmapped, "color16"));
}

#[test]
fn kitty_theme_rejects_non_theme() {
    assert!(from_kitty_theme("font_size 12\n").is_err());
}

// --- iTerm2 ----------------------------------------------------------------

#[test]
fn iterm2_theme_file() {
    let t = from_iterm2_theme(&read("iterm2", "sample.itermcolors")).unwrap();
    assert_eq!(t.theme.background.hex(), "#1a1f26");
    assert_eq!(t.theme.foreground.hex(), "#c4c7cc");
    assert_eq!(t.theme.palette[0].hex(), "#1a1f26");
    assert_eq!(t.theme.palette[1].hex(), "#e64d66");
    assert_eq!(t.theme.palette[15].hex(), "#edf2f7");
    assert_eq!(t.theme.selection_bg.hex(), "#33384d");
    assert_eq!(t.theme.selection_fg.map(|c| c.hex()), Some("#ffffff".into()));
}

#[test]
fn iterm2_theme_non_srgb_is_approximated() {
    let t = from_iterm2_theme(&read("iterm2", "sample.itermcolors")).unwrap();
    assert!(t.report.has(Status::Approximated, "Cursor Color"));
    assert!(t.report.has(Status::Converted, "Ansi 3 Color"));
}

#[test]
fn iterm2_theme_unmapped_colours() {
    let t = from_iterm2_theme(&read("iterm2", "sample.itermcolors")).unwrap();
    assert!(t.report.has(Status::Unmapped, "Cursor Guide Color"));
}

#[test]
fn iterm2_theme_errors() {
    assert!(from_iterm2_theme("").is_err());
    assert!(from_iterm2_theme("<plist><dict></dict></plist>").is_err());
    assert!(from_iterm2_theme("<plist><dict><key>Ansi 0 Color</key></dict></plist>").is_err());
}

// --- base16 ----------------------------------------------------------------

#[test]
fn base16_flat_format() {
    let t = from_base16(&read("base16", "scheme-flat.yaml")).unwrap();
    assert_eq!(t.name.as_deref(), Some("Marais"));
    assert_eq!(t.theme.background.hex(), "#1d2021");
    assert_eq!(t.theme.foreground.hex(), "#c8d0d2");
    assert_eq!(t.theme.cursor.hex(), "#c8d0d2");
    assert_eq!(t.theme.selection_bg.hex(), "#3d4345");
}

#[test]
fn base16_ansi_mapping_follows_the_spec_table() {
    let t = from_base16(&read("base16", "scheme-flat.yaml")).unwrap();
    let p = &t.theme.palette;
    let hex = |h: &str| h.to_string();
    // base08 -> ANSI 1 and 9 ; base0B -> 2 and 10 ; base0A -> 3 and 11 ; base0D -> 4 and 12.
    assert_eq!(p[1].hex(), hex("#d2655a"));
    assert_eq!(p[9].hex(), hex("#d2655a"));
    assert_eq!(p[2].hex(), hex("#7aa56a"));
    assert_eq!(p[10].hex(), hex("#7aa56a"));
    assert_eq!(p[3].hex(), hex("#d6b24f"));
    assert_eq!(p[4].hex(), hex("#5b8fc4"));
    assert_eq!(p[5].hex(), hex("#a478b8"));
    assert_eq!(p[6].hex(), hex("#5aa9a0"));
    // base00 -> ANSI 0 ; base05 -> 7 ; base03 -> 8 ; base07 -> 15.
    assert_eq!(p[0].hex(), hex("#1d2021"));
    assert_eq!(p[7].hex(), hex("#c8d0d2"));
    assert_eq!(p[8].hex(), hex("#5b6366"));
    assert_eq!(p[15].hex(), hex("#f4f7f7"));
}

#[test]
fn base16_nested_palette_format() {
    let t = from_base16(&read("base16", "scheme-nested.yaml")).unwrap();
    assert_eq!(t.name.as_deref(), Some("Estuaire"));
    assert_eq!(t.theme.background.hex(), "#10181f");
    assert_eq!(t.theme.palette[1].hex(), "#e06a6a");
}

#[test]
fn base16_incomplete_or_wrong() {
    assert!(from_base16("base00: \"000000\"\nbase01: \"111111\"\n").unwrap_err().contains("incomplete"));
    assert!(from_base16("name: x\n").is_err());
    assert!(from_base16("").is_err());
}

#[test]
fn base16_inline_comments() {
    let mut s = String::new();
    for i in 0..16 {
        s.push_str(&format!("base{i:02X}: \"{i:02x}{i:02x}{i:02x}\" # c{i}\n"));
    }
    let t = from_base16(&s).unwrap();
    assert_eq!(t.theme.background.hex(), "#000000");
    assert_eq!(t.theme.foreground.hex(), "#050505");
}

// --- Detection -------------------------------------------------------------

#[test]
fn detect_each_format() {
    let cases = [
        ("ghostty", std::fs::read_to_string(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/ghostty/themes/Crepuscule")).unwrap()),
        ("alacritty", read("alacritty", "theme.toml")),
        ("kitty", read("kitty", "theme.conf")),
        ("iterm2", read("iterm2", "sample.itermcolors")),
        ("base16", read("base16", "scheme-flat.yaml")),
        ("base16", read("base16", "scheme-nested.yaml")),
    ];
    for (want, text) in cases {
        let (got, t) = detect_and_import(&text).unwrap_or_else(|e| panic!("{want}: {e}"));
        assert_eq!(got, want);
        assert_eq!(t.theme.palette.len(), 16);
    }
}

#[test]
fn detect_unknown() {
    assert!(detect_and_import("hello world").is_err());
    assert!(detect_and_import("").is_err());
}

#[test]
fn imported_theme_is_usable_in_a_config() {
    let t = from_kitty_theme(&read("kitty", "theme.conf")).unwrap();
    let mut cfg = termira_config::Config::default();
    cfg.themes.insert("sable".into(), t.theme);
    cfg.profiles.get_mut("default").unwrap().light_theme = "sable".into();
    cfg.validate().unwrap();
    let text = cfg.to_toml();
    let issues = termira_config::schema::validate_str(&text);
    assert!(issues.is_empty(), "{issues:?}");
    assert_eq!(termira_config::Config::parse(&text).unwrap().themes["sable"].background.hex(), "#f4efe6");
}
