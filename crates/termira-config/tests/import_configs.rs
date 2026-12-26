//! Configuration importers, on example files written for the tests.

use std::path::PathBuf;

use termira_config::import::alacritty::{from_alacritty, from_alacritty_with};
use termira_config::import::ghostty::{from_ghostty, from_ghostty_with};
use termira_config::import::iterm2::from_iterm2;
use termira_config::import::kitty::{from_kitty, from_kitty_with};
use termira_config::import::{fs_resolver, from_terminator, Imported, Status};
use termira_config::{BellMode, CloseOnExit, ColorMode, CursorShape, ScrollbarMode, TabBar};
use termira_layout::{Orientation, Spec};

fn dir(sub: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(sub)
}

fn read(sub: &str, name: &str) -> String {
    std::fs::read_to_string(dir(sub).join(name)).unwrap_or_else(|e| panic!("{sub}/{name}: {e}"))
}

fn assert_valid(i: &Imported) {
    i.config.validate().expect("imported configuration must validate");
    assert!(i.config.keymap().is_ok());
    // An imported configuration must survive a TOML round trip.
    let text = i.config.to_toml();
    termira_config::Config::parse(&text).expect("round trip");
}

fn has(i: &Imported, s: Status, key: &str) -> bool {
    i.report.has(s, key)
}

// ---------------------------------------------------------------------------
// Alacritty
// ---------------------------------------------------------------------------

fn alacritty() -> Imported {
    let r = fs_resolver(&dir("alacritty"));
    from_alacritty_with(&read("alacritty", "alacritty.toml"), Some(&r)).unwrap()
}

#[test]
fn alacritty_result_is_valid() {
    assert_valid(&alacritty());
}

#[test]
fn alacritty_font_and_size_override_import() {
    let i = alacritty();
    let p = &i.config.profiles["default"];
    assert_eq!(p.font_family, "JetBrains Mono");
    // 11.5 (main file) wins over 9.0 (imported).
    assert_eq!(p.font_size, 11.5);
}

#[test]
fn alacritty_scrolling_and_opacity() {
    let i = alacritty();
    let p = &i.config.profiles["default"];
    assert_eq!(p.scrollback_lines, 25000);
    assert!((p.opacity - 0.92).abs() < 1e-6);
}

#[test]
fn alacritty_env_and_shell_and_osc52() {
    let p = &alacritty().config.profiles["default"];
    assert_eq!(p.env["EDITOR"], "nvim");
    assert_eq!(p.env["TERM"], "xterm-256color");
    assert_eq!(p.shell.as_deref(), Some("/usr/bin/fish"));
    assert_eq!(p.shell_args, vec!["--login"]);
    assert!(p.osc52_write && p.osc52_read);
}

#[test]
fn alacritty_cursor_and_selection() {
    let p = &alacritty().config.profiles["default"];
    assert_eq!(p.cursor_shape, CursorShape::Beam);
    assert!(p.cursor_blink);
    assert!(p.copy_on_select);
    assert!(p.bold_is_bright);
}

#[test]
fn alacritty_window_options() {
    let i = alacritty();
    assert!(i.config.window.borderless);
    assert_eq!(i.config.profiles["default"].padding, 6.0);
    assert_eq!(i.config.profiles["default"].color_mode, ColorMode::Dark);
    assert_eq!(i.config.profiles["default"].cwd, "/srv/work");
    assert!(i.config.general.watch_config);
}

#[test]
fn alacritty_dimensions_are_approximated() {
    let i = alacritty();
    assert!(has(&i, Status::Approximated, "window.dimensions"));
    assert!(i.config.window.width > 800);
}

#[test]
fn alacritty_line_height_from_font_offset() {
    let i = alacritty();
    assert!(i.config.profiles["default"].line_height > 1.0);
    assert!(has(&i, Status::Approximated, "font.offset.y"));
}

#[test]
fn alacritty_theme_extracted() {
    let i = alacritty();
    let t = &i.config.themes["imported-alacritty"];
    assert_eq!(t.background.hex(), "#1c1e26");
    assert_eq!(t.foreground.hex(), "#d5d8e0");
    assert_eq!(t.cursor.hex(), "#f4b86a");
    assert_eq!(t.palette[1].hex(), "#e0556b");
    assert_eq!(t.palette[15].hex(), "#eef0f6");
    assert_eq!(i.config.profiles["default"].dark_theme, "imported-alacritty");
}

#[test]
fn alacritty_selection_text_cellforeground_is_unreadable() {
    let i = alacritty();
    assert!(has(&i, Status::Unmapped, "colors.selection.text"));
    // `0x3a3f52` is accepted for the selection background.
    assert_eq!(i.config.themes["imported-alacritty"].selection_bg.hex(), "#3a3f52");
}

#[test]
fn alacritty_bell_and_unmapped() {
    let i = alacritty();
    assert_eq!(i.config.profiles["default"].bell, BellMode::Visual);
    for k in ["bell.command", "window.blur", "window.dynamic_padding", "mouse.hide_when_typing", "scrolling.multiplier", "cursor.unfocused_hollow", "window.dynamic_title", "window.startup_mode", "font.bold.family", "debug.log_level"] {
        assert!(has(&i, Status::Unmapped, k), "{k} should be reported as unmapped");
    }
}

#[test]
fn alacritty_semantic_escape_chars_not_converted() {
    let i = alacritty();
    assert!(has(&i, Status::Unmapped, "selection.semantic_escape_chars"));
    assert_eq!(i.config.profiles["default"].word_chars, termira_config::Profile::default().word_chars);
}

#[test]
fn alacritty_keybindings() {
    let k = &alacritty().config.keybindings;
    assert_eq!(k["new-window"], vec!["ctrl+shift+n"]);
    assert_eq!(k["copy"], vec!["ctrl+shift+c"]);
    assert_eq!(k["paste"], vec!["ctrl+shift+v"]);
    assert_eq!(k["font-bigger"], vec!["ctrl+plus"]);
    assert_eq!(k["scroll-page-up"], vec!["shift+pageup"]);
    assert_eq!(k["toggle-fullscreen"], vec!["f11"]);
    assert_eq!(k["quit"], vec!["ctrl+shift+q"]);
}

#[test]
fn alacritty_unsupported_bindings_reported() {
    let i = alacritty();
    assert!(has(&i, Status::Unmapped, "keyboard.bindings[6]")); // chars
    assert!(has(&i, Status::Unmapped, "keyboard.bindings[7]")); // command
    assert!(has(&i, Status::Unmapped, "keyboard.bindings[8]")); // mode
    assert!(has(&i, Status::Unmapped, "keyboard.bindings[10]")); // ClearLogNotice
    assert!(has(&i, Status::Unmapped, "keyboard.bindings[11]")); // Hide
}

#[test]
fn alacritty_missing_import_reported_not_fatal() {
    let i = alacritty();
    assert!(has(&i, Status::Unmapped, "import missing-file.toml"));
    assert!(has(&i, Status::Converted, "import base.toml"));
}

#[test]
fn alacritty_without_resolver_does_not_read_files() {
    let i = from_alacritty(&read("alacritty", "alacritty.toml")).unwrap();
    assert!(has(&i, Status::Unmapped, "import base.toml"));
    assert_eq!(i.config.profiles["default"].font_size, 11.5);
}

#[test]
fn alacritty_empty_and_invalid() {
    let i = from_alacritty("").unwrap();
    assert_valid(&i);
    assert!(i.report.entries.is_empty());
    assert!(from_alacritty("[window\nx=").is_err());
}

#[test]
fn alacritty_unknown_key_reported() {
    let i = from_alacritty("[nope]\nx = 1\n[window]\nfuture = true\n").unwrap();
    assert!(has(&i, Status::Unmapped, "nope.x"));
    assert!(has(&i, Status::Unmapped, "window.future"));
}

#[test]
fn alacritty_decorations_full_is_not_borderless() {
    let i = from_alacritty("[window]\ndecorations = \"Full\"\n").unwrap();
    assert!(!i.config.window.borderless);
    assert!(has(&i, Status::Approximated, "window.decorations"));
}

#[test]
fn alacritty_osc52_variants() {
    for (v, w, r) in [("Disabled", false, false), ("OnlyCopy", true, false), ("OnlyPaste", false, true), ("CopyPaste", true, true)] {
        let i = from_alacritty(&format!("[terminal]\nosc52 = \"{v}\"\n")).unwrap();
        let p = &i.config.profiles["default"];
        assert_eq!((p.osc52_write, p.osc52_read), (w, r), "{v}");
    }
}

#[test]
fn alacritty_cursor_shapes_and_blinking() {
    for (s, shape) in [("Block", CursorShape::Block), ("Underline", CursorShape::Underline), ("Beam", CursorShape::Beam)] {
        let i = from_alacritty(&format!("[cursor]\nstyle = {{ shape = \"{s}\" }}\n")).unwrap();
        assert_eq!(i.config.profiles["default"].cursor_shape, shape);
    }
    for (b, on) in [("Never", false), ("Off", false), ("On", true), ("Always", true)] {
        let i = from_alacritty(&format!("[cursor.style]\nblinking = \"{b}\"\n")).unwrap();
        assert_eq!(i.config.profiles["default"].cursor_blink, on, "{b}");
    }
}

#[test]
fn alacritty_bell_duration_zero_disables() {
    let i = from_alacritty("[bell]\nduration = 0\n").unwrap();
    assert_eq!(i.config.profiles["default"].bell, BellMode::None);
}

#[test]
fn alacritty_binding_conflict_is_dropped() {
    let t = "[keyboard]\nbindings = [\n { key = \"C\", mods = \"Control|Shift\", action = \"Copy\" },\n { key = \"C\", mods = \"Control|Shift\", action = \"Paste\" },\n]\n";
    let i = from_alacritty(t).unwrap();
    assert_valid(&i);
    assert!(has(&i, Status::Unmapped, "keyboard.bindings[1]"));
}

#[test]
fn alacritty_shell_as_string() {
    let i = from_alacritty("[terminal]\nshell = \"/bin/dash\"\n").unwrap();
    assert_eq!(i.config.profiles["default"].shell.as_deref(), Some("/bin/dash"));
}

#[test]
fn alacritty_import_cycle_is_bounded() {
    // A file that imports itself does not loop.
    let resolver = |_: &str| Some("[general]\nimport = [\"self.toml\"]\n[font]\nsize = 8.0\n".to_string());
    let i = from_alacritty_with("[general]\nimport = [\"self.toml\"]\n", Some(&resolver)).unwrap();
    assert!(i.report.entries.iter().any(|e| e.detail.contains("too many nested imports")));
}

// ---------------------------------------------------------------------------
// Ghostty
// ---------------------------------------------------------------------------

fn ghostty() -> Imported {
    let r = fs_resolver(&dir("ghostty"));
    from_ghostty_with(&read("ghostty", "config"), Some(&r))
}

#[test]
fn ghostty_result_is_valid() {
    assert_valid(&ghostty());
}

#[test]
fn ghostty_font_family_first_only() {
    let i = ghostty();
    assert_eq!(i.config.profiles["default"].font_family, "Iosevka Term");
    assert!(has(&i, Status::Approximated, "font-family"));
    assert_eq!(i.config.profiles["default"].font_size, 13.0);
}

#[test]
fn ghostty_line_height_percentage() {
    let p = &ghostty().config.profiles["default"];
    assert!((p.line_height - 1.1).abs() < 1e-6);
}

#[test]
fn ghostty_scalar_options() {
    let i = ghostty();
    let p = &i.config.profiles["default"];
    assert!((p.opacity - 0.88).abs() < 1e-6);
    assert_eq!(p.cursor_shape, CursorShape::Beam);
    assert!(p.cursor_blink);
    assert_eq!(p.shell.as_deref(), Some("/usr/bin/zsh"));
    assert_eq!(p.cwd, "~");
    assert_eq!(p.env["EDITOR"], "hx");
    assert_eq!(p.env["LANG"], "fr_FR.UTF-8");
    assert!(p.copy_on_select);
    assert!(p.osc52_read);
    assert!(!p.osc52_write, "`ask` is treated as deny");
    assert_eq!(p.minimum_contrast, 3.0);
    assert!((p.unfocused_dim - 0.2).abs() < 1e-6);
    assert!(p.bold_is_bright);
}

#[test]
fn ghostty_scrollback_bytes_estimated() {
    let i = ghostty();
    assert_eq!(i.config.profiles["default"].scrollback_lines, 20000);
    assert!(has(&i, Status::Approximated, "scrollback-limit-bytes"));
}

#[test]
fn ghostty_scrollback_lines_exact() {
    let i = from_ghostty("scrollback-limit-lines = 7777\n");
    assert_eq!(i.config.profiles["default"].scrollback_lines, 7777);
    assert!(has(&i, Status::Converted, "scrollback-limit-lines"));
}

#[test]
fn ghostty_legacy_scrollback_limit_name() {
    let i = from_ghostty("scrollback-limit = 5000000\n");
    assert_eq!(i.config.profiles["default"].scrollback_lines, 5000);
}

#[test]
fn ghostty_window_options() {
    let i = ghostty();
    assert!(i.config.window.borderless);
    let a = &i.config.profiles["default"];
    assert_eq!(a.color_mode, ColorMode::Dark);
    assert_eq!(a.padding, 8.0);
    assert!(!i.config.general.confirm_close);
    assert!(i.config.general.single_instance);
    assert!(has(&i, Status::Approximated, "window-width/height"));
}

#[test]
fn ghostty_theme_without_resolver_is_unmapped() {
    let i = from_ghostty("theme = Crepuscule\nbackground = #101010\n");
    assert!(has(&i, Status::Unmapped, "theme"));
}

#[test]
fn ghostty_theme_dark_variant_loaded_explicit_keys_win() {
    let i = ghostty();
    let t = &i.config.themes["imported-ghostty"];
    // Explicit keys of the configuration.
    assert_eq!(t.cursor.hex(), "#ff9e64");
    assert_eq!(t.selection_bg.hex(), "#2d3a55");
    assert_eq!(t.palette[1].hex(), "#e0556b");
    assert_eq!(t.palette[4].hex(), "#5a9bd5");
    // Values that come from the `Crepuscule` theme (dark variant).
    assert_eq!(t.background.hex(), "#1a1b26");
    assert_eq!(t.palette[2].hex(), "#8fbf7f");
    assert!(has(&i, Status::Converted, "theme"));
    assert!(has(&i, Status::Approximated, "theme") || i.report.entries.iter().any(|e| e.key == "theme"));
}

#[test]
fn ghostty_keybinds() {
    let k = &ghostty().config.keybindings;
    assert_eq!(k["copy"], vec!["ctrl+shift+c"]);
    assert_eq!(k["paste"], vec!["ctrl+shift+v"]);
    assert_eq!(k["new-tab"], vec!["super+t"]);
    assert_eq!(k["split-vertical"], vec!["ctrl+shift+enter"]);
    assert_eq!(k["split-horizontal"], vec!["ctrl+alt+down"]);
    assert_eq!(k["focus-left"], vec!["alt+left"]);
    assert_eq!(k["prev-tab"], vec!["ctrl+pageup"]);
    assert_eq!(k["zoom-pane"], vec!["ctrl+shift+z"]);
    assert_eq!(k["font-bigger"], vec!["ctrl+equal"]);
    assert_eq!(k["goto-tab-1"], vec!["ctrl+1"]);
    assert_eq!(k["toggle-window"], vec!["ctrl+grave"]);
    assert_eq!(k["command-palette"], vec!["ctrl+shift+p"]);
    assert_eq!(k["reload-config"], vec!["ctrl+alt+r"]);
}

#[test]
fn ghostty_unrepresentable_keybinds() {
    let i = ghostty();
    assert!(i.report.entries.iter().any(|e| e.status == Status::Unmapped && e.key.contains("ctrl+a>n")));
    assert!(i.report.entries.iter().any(|e| e.status == Status::Unmapped && e.key.contains("ctrl+shift+x=unbind")));
    assert!(i.report.entries.iter().any(|e| e.status == Status::Unmapped && e.key.contains("search:foo")));
    assert!(i.report.entries.iter().any(|e| e.status == Status::Approximated && e.key.contains("global:")));
}

#[test]
fn ghostty_unknown_and_unmapped_keys() {
    let i = ghostty();
    assert!(has(&i, Status::Unmapped, "unknown-option"));
    for k in ["background-blur", "font-feature", "mouse-hide-while-typing", "shell-integration", "selection-word-chars"] {
        assert!(has(&i, Status::Unmapped, k), "{k}");
    }
}

#[test]
fn ghostty_bell_features() {
    let i = ghostty();
    assert_eq!(i.config.profiles["default"].bell, BellMode::Visual);
}

#[test]
fn ghostty_include_later_file_wins() {
    let r = fs_resolver(&dir("ghostty"));
    let i = from_ghostty_with(&read("ghostty", "with-include.conf"), Some(&r));
    assert_eq!(i.config.profiles["default"].font_size, 16.0);
    assert_eq!(i.config.profiles["default"].cursor_shape, CursorShape::Underline);
    assert!(has(&i, Status::Converted, "config-file extra.conf"));
    assert!(has(&i, Status::Approximated, "config-file optional-missing.conf"));
    assert!(has(&i, Status::Unmapped, "config-file really-missing.conf"));
}

#[test]
fn ghostty_include_cycle_is_bounded() {
    let r = |_: &str| Some("config-file = loop.conf\nfont-size = 9\n".to_string());
    let i = from_ghostty_with("config-file = loop.conf\n", Some(&r));
    assert!(i.report.entries.iter().any(|e| e.detail.contains("too many nested includes")));
}

#[test]
fn ghostty_scroll_to_bottom_parsing() {
    let i = from_ghostty("scroll-to-bottom = no-keystroke,output\n");
    let p = &i.config.profiles["default"];
    assert!(!p.scroll_on_keystroke && p.scroll_on_output);
    let i = from_ghostty("scroll-to-bottom = keystroke, no-output\n");
    let p = &i.config.profiles["default"];
    assert!(p.scroll_on_keystroke && !p.scroll_on_output);
}

#[test]
fn ghostty_copy_on_select_values() {
    for (v, on) in [("true", true), ("false", false), ("none", false), ("clipboard", true), ("primary", true), ("both", true)] {
        let i = from_ghostty(&format!("copy-on-select = {v}\n"));
        assert_eq!(i.config.profiles["default"].copy_on_select, on, "{v}");
    }
}

#[test]
fn ghostty_cursor_style_block_hollow_approximated() {
    let i = from_ghostty("cursor-style = block_hollow\n");
    assert_eq!(i.config.profiles["default"].cursor_shape, CursorShape::Block);
    assert!(has(&i, Status::Approximated, "cursor-style"));
}

#[test]
fn ghostty_window_theme_values() {
    for (v, m) in [("light", ColorMode::Light), ("dark", ColorMode::Dark), ("auto", ColorMode::Auto), ("system", ColorMode::Auto)] {
        let i = from_ghostty(&format!("window-theme = {v}\n"));
        assert_eq!(i.config.profiles["default"].color_mode, m, "{v}");
    }
    assert!(has(&from_ghostty("window-theme = ghostty\n"), Status::Unmapped, "window-theme"));
}

#[test]
fn ghostty_command_prefixes_stripped() {
    assert_eq!(from_ghostty("command = direct:nvim\n").config.profiles["default"].shell.as_deref(), Some("nvim"));
    assert_eq!(from_ghostty("command = shell:fish -l\n").config.profiles["default"].shell.as_deref(), Some("fish -l"));
}

#[test]
fn ghostty_comments_blank_lines_and_bad_lines() {
    let i = from_ghostty("# comment\n\n   \nfont-size = 11\njust-a-word\n");
    assert_eq!(i.config.profiles["default"].font_size, 11.0);
    assert!(has(&i, Status::Unmapped, "just-a-word"));
}

#[test]
fn ghostty_empty_config() {
    let i = from_ghostty("");
    assert_valid(&i);
    assert_eq!(i.config.profiles["default"], termira_config::Profile::default());
}

#[test]
fn ghostty_keybind_prefixes_stack() {
    let i = from_ghostty("keybind = unconsumed:performable:ctrl+shift+c=copy_to_clipboard\n");
    assert_eq!(i.config.keybindings["copy"], vec!["ctrl+shift+c"]);
}

#[test]
fn ghostty_keybind_conflict_dropped() {
    let i = from_ghostty("keybind = ctrl+shift+y=copy_to_clipboard\nkeybind = ctrl+shift+y=paste_from_clipboard\n");
    assert_valid(&i);
    assert!(i.report.entries.iter().any(|e| e.status == Status::Unmapped && e.detail.contains("conflicts")));
}

#[test]
fn ghostty_window_padding_single_axis() {
    let i = from_ghostty("window-padding-x = 5\n");
    assert_eq!(i.config.profiles["default"].padding, 5.0);
}

#[test]
fn ghostty_cell_height_pixels() {
    let i = from_ghostty("font-size = 12\nadjust-cell-height = 3\n");
    assert!(i.config.profiles["default"].line_height > 1.0);
}

// ---------------------------------------------------------------------------
// kitty
// ---------------------------------------------------------------------------

fn kitty() -> Imported {
    let r = fs_resolver(&dir("kitty"));
    from_kitty_with(&read("kitty", "kitty.conf"), Some(&r))
}

#[test]
fn kitty_result_is_valid() {
    assert_valid(&kitty());
}

#[test]
fn kitty_include_is_overridden_by_main_file() {
    let p = &kitty().config.profiles["default"];
    // `include extra.conf` is read first: the main file wins.
    assert_eq!(p.font_size, 12.5);
    assert_eq!(p.cursor_shape, CursorShape::Beam);
    assert_eq!(p.scrollback_lines, 1_000_000);
}

#[test]
fn kitty_font_family_parsed_from_family_form() {
    assert_eq!(kitty().config.profiles["default"].font_family, "Fira Code");
}

#[test]
fn kitty_modify_font_cell_height() {
    let i = kitty();
    assert!((i.config.profiles["default"].line_height - 1.15).abs() < 1e-6);
    assert!(has(&i, Status::Approximated, "modify_font"));
}

#[test]
fn kitty_scalar_options() {
    let i = kitty();
    let p = &i.config.profiles["default"];
    assert!(p.cursor_blink);
    assert!((p.opacity - 0.9).abs() < 1e-6);
    assert_eq!(p.shell.as_deref(), Some("/usr/bin/fish"));
    assert_eq!(p.env["EDITOR"], "nvim");
    assert!(p.copy_on_select);
    assert_eq!(p.word_chars, "@-./_~?&=%+#");
    assert!(p.osc52_write && p.osc52_read);
    assert_eq!(i.config.hints.opener, "firefox");
}

#[test]
fn kitty_window_options() {
    let i = kitty();
    let a = &i.config.window;
    assert!(a.borderless);
    assert_eq!(i.config.profiles["default"].padding, 6.0);
    assert_eq!(a.tab_bar, TabBar::Always);
    assert!(!i.config.general.confirm_close);
    assert!(has(&i, Status::Approximated, "initial_window_width/height"));
    assert!(has(&i, Status::Approximated, "window_padding_width"));
}

#[test]
fn kitty_bell_combines_visual_and_alert() {
    let i = kitty();
    assert_eq!(i.config.profiles["default"].bell, BellMode::Both);
    assert!(has(&i, Status::Unmapped, "enable_audio_bell"));
}

#[test]
fn kitty_theme_colours() {
    let i = kitty();
    let t = &i.config.themes["imported-kitty"];
    assert_eq!(t.foreground.hex(), "#d4d7e0");
    assert_eq!(t.background.hex(), "#1b1d27");
    assert_eq!(t.cursor.hex(), "#f5c06a");
    assert_eq!(t.palette[9].hex(), "#f27c8f");
    assert_eq!(t.selection_bg.hex(), "#3b4256");
    assert!(t.selection_fg.is_none());
    assert!(has(&i, Status::Unmapped, "active_tab_background"));
}

#[test]
fn kitty_keybindings_with_kitty_mod() {
    let k = &kitty().config.keybindings;
    assert_eq!(k["copy"], vec!["ctrl+alt+c"]);
    assert_eq!(k["paste"], vec!["ctrl+alt+v"]);
    assert_eq!(k["new-tab"], vec!["ctrl+shift+t"]);
    assert_eq!(k["new-window"], vec!["ctrl+shift+n"]);
    assert_eq!(k["split-vertical"], vec!["ctrl+shift+enter"]);
    assert_eq!(k["next-tab"], vec!["ctrl+shift+right"]);
    assert_eq!(k["font-bigger"], vec!["ctrl+shift+equal"]);
    assert_eq!(k["font-smaller"], vec!["ctrl+shift+minus"]);
    assert_eq!(k["font-reset"], vec!["ctrl+shift+backspace"]);
    assert_eq!(k["goto-tab-1"], vec!["ctrl+shift+1"]);
    assert_eq!(k["focus-left"], vec!["ctrl+1"]);
    assert_eq!(k["focus-up"], vec!["ctrl+2"]);
    assert_eq!(k["zoom-pane"], vec!["ctrl+shift+l"]);
    assert_eq!(k["reload-config"], vec!["f5"]);
    assert_eq!(k["toggle-fullscreen"], vec!["ctrl+shift+f11"]);
}

#[test]
fn kitty_new_window_is_approximated() {
    let i = kitty();
    assert!(i.report.entries.iter().any(|e| e.status == Status::Approximated && e.key == "map ctrl+shift+enter new_window"));
}

#[test]
fn kitty_unsupported_maps() {
    let i = kitty();
    for needle in ["ctrl+f>2", "f6 launch", "f7 no_op", "--when-focus-on"] {
        assert!(i.report.entries.iter().any(|e| e.status == Status::Unmapped && e.key.contains(needle)), "{needle}");
    }
}

#[test]
fn kitty_unmapped_directives() {
    let i = kitty();
    for k in ["bold_font", "disable_ligatures", "allow_remote_control", "macos_option_as_alt", "globinclude"] {
        assert!(has(&i, Status::Unmapped, k), "{k}");
    }
}

#[test]
fn kitty_without_resolver() {
    let i = from_kitty(&read("kitty", "kitty.conf"));
    assert!(has(&i, Status::Unmapped, "include extra.conf"));
    assert_eq!(i.config.profiles["default"].font_size, 12.5);
}

#[test]
fn kitty_scrollback_values() {
    assert_eq!(from_kitty("scrollback_lines 3000\n").config.profiles["default"].scrollback_lines, 3000);
    assert_eq!(from_kitty("scrollback_lines -1\n").config.profiles["default"].scrollback_lines, 1_000_000);
    assert_eq!(from_kitty("scrollback_lines 0\n").config.profiles["default"].scrollback_lines, 0);
}

#[test]
fn kitty_cursor_blink_zero_disables() {
    assert!(!from_kitty("cursor_blink_interval 0\n").config.profiles["default"].cursor_blink);
    assert!(from_kitty("cursor_blink_interval -1\n").config.profiles["default"].cursor_blink);
}

#[test]
fn kitty_copy_on_select_private_buffer_unmapped() {
    let i = from_kitty("copy_on_select a1\n");
    assert!(has(&i, Status::Unmapped, "copy_on_select"));
    assert!(!i.config.profiles["default"].copy_on_select);
    assert!(!from_kitty("copy_on_select no\n").config.profiles["default"].copy_on_select);
}

#[test]
fn kitty_window_size_pixels() {
    let i = from_kitty("initial_window_width 900\ninitial_window_height 500\n");
    assert_eq!(i.config.window.width, 900);
    assert_eq!(i.config.window.height, 500);
    assert!(has(&i, Status::Converted, "initial_window_width/height"));
    let i = from_kitty("initial_window_width 900\n");
    assert!(has(&i, Status::Unmapped, "initial_window_width/height"));
    let i = from_kitty("initial_window_width 80c\ninitial_window_height 500\n");
    assert!(has(&i, Status::Unmapped, "initial_window_width/height"));
}

#[test]
fn kitty_visual_bell_zero_means_none() {
    assert_eq!(from_kitty("visual_bell_duration 0\n").config.profiles["default"].bell, BellMode::None);
    assert_eq!(from_kitty("visual_bell_duration 0.3\n").config.profiles["default"].bell, BellMode::Visual);
    assert_eq!(from_kitty("window_alert_on_bell yes\n").config.profiles["default"].bell, BellMode::Both);
}

#[test]
fn kitty_tab_bar_hidden() {
    assert_eq!(from_kitty("tab_bar_style hidden\n").config.window.tab_bar, TabBar::Never);
}

#[test]
fn kitty_family_forms() {
    assert_eq!(from_kitty("font_family monospace\n").config.profiles["default"].font_family, "monospace");
    assert_eq!(from_kitty("font_family auto\n").config.profiles["default"].font_family, "monospace");
    assert_eq!(from_kitty("font_family JetBrains Mono\n").config.profiles["default"].font_family, "JetBrains Mono");
}

#[test]
fn kitty_env_unset_form_unmapped() {
    let i = from_kitty("env LOGNAME\nenv A=b\n");
    assert!(has(&i, Status::Unmapped, "env"));
    assert_eq!(i.config.profiles["default"].env["A"], "b");
}

#[test]
fn kitty_comments_and_empty() {
    let i = from_kitty("# only comments\n\n   # indented\n");
    assert_valid(&i);
    assert!(i.report.entries.is_empty());
}

#[test]
fn kitty_clipboard_control_ask_is_not_allow() {
    let i = from_kitty("clipboard_control write-clipboard read-clipboard-ask\n");
    let p = &i.config.profiles["default"];
    assert!(p.osc52_write);
    assert!(!p.osc52_read);
}

#[test]
fn kitty_modify_font_other_keys_unmapped() {
    assert!(has(&from_kitty("modify_font underline_position 2\n"), Status::Unmapped, "modify_font"));
}

#[test]
fn kitty_map_sequences_with_kitty_mod_default() {
    let i = from_kitty("map kitty_mod+k scroll_line_up\n");
    assert_eq!(i.config.keybindings["scroll-line-up"], vec!["ctrl+shift+k"]);
}

// ---------------------------------------------------------------------------
// iTerm2
// ---------------------------------------------------------------------------

fn iterm_json() -> Imported {
    from_iterm2(&read("iterm2", "profiles.json")).unwrap()
}

#[test]
fn iterm2_json_valid_and_profiles_present() {
    let i = iterm_json();
    assert_valid(&i);
    assert!(i.config.profiles.contains_key("travail"));
    assert!(i.config.profiles.contains_key("serveur-prod-ssh"));
    // Duplicate name: a suffix.
    assert!(i.config.profiles.contains_key("travail2"));
    assert_eq!(i.config.profiles["default"], i.config.profiles["travail"]);
}

#[test]
fn iterm2_json_profile_values() {
    let p = &iterm_json().config.profiles["travail"];
    assert_eq!(p.font_family, "FiraCode");
    assert_eq!(p.font_size, 14.0);
    assert_eq!(p.scrollback_lines, 8000);
    assert_eq!(p.cursor_shape, CursorShape::Beam);
    assert!(p.cursor_blink);
    assert!((p.opacity - 0.85).abs() < 1e-6);
    assert_eq!(p.shell.as_deref(), Some("/bin/zsh -l"));
    assert_eq!(p.cwd, "/Users/example/src");
    assert_eq!(p.bell, BellMode::Visual);
    assert!(p.bold_is_bright);
    assert!((p.minimum_contrast - 6.0).abs() < 1e-4);
    assert_eq!(p.close_on_exit, CloseOnExit::Always);
    assert!((p.line_height - 1.1).abs() < 1e-6);
}

#[test]
fn iterm2_json_second_profile() {
    let p = &iterm_json().config.profiles["serveur-prod-ssh"];
    assert_eq!(p.scrollback_lines, 1_000_000);
    assert_eq!(p.cursor_shape, CursorShape::Block);
    assert_eq!(p.cwd, "inherit");
    assert_eq!(p.bell, BellMode::None);
    assert_eq!(p.font_family, "Menlo");
}

#[test]
fn iterm2_json_third_profile_directory_no() {
    let p = &iterm_json().config.profiles["travail2"];
    assert_eq!(p.cursor_shape, CursorShape::Underline);
    assert_eq!(p.cwd, "~");
}

#[test]
fn iterm2_json_colours_become_a_theme() {
    let i = iterm_json();
    let p = &i.config.profiles["travail"];
    let name = p.dark_theme.as_str();
    let t = &i.config.themes[name];
    assert_eq!(t.background.hex(), "#1a1c24");
    assert_eq!(t.palette[1].hex(), "#e0596b");
}

#[test]
fn iterm2_json_key_names_are_flagged_unverified() {
    let i = iterm_json();
    // Profile keys are never "converted": their names are not verified.
    assert!(i.report.entries.iter().filter(|e| e.key.contains("Scrollback Lines")).all(|e| e.status == Status::Approximated && e.detail.contains("not verified")));
    // Colours (structure confirmed by a real .itermcolors file) are converted.
    assert!(i.report.entries.iter().any(|e| e.status == Status::Converted && e.key.ends_with("Ansi 1 Color")));
}

#[test]
fn iterm2_json_unmapped_keys() {
    let i = iterm_json();
    assert!(i.report.entries.iter().any(|e| e.status == Status::Unmapped && e.key.contains("Badge Text")));
    assert!(i.report.entries.iter().any(|e| e.status == Status::Unmapped && e.key.contains("Triggers")));
    assert!(i.report.entries.iter().any(|e| e.status == Status::Unmapped && e.key.contains("Bound Hosts")));
    assert!(i.report.entries.iter().any(|e| e.status == Status::Unmapped && e.key.contains("other keys") && e.detail.contains("Some Unknown Key")));
}

#[test]
fn iterm2_json_window_size_from_columns_rows() {
    assert!(has(&iterm_json(), Status::Approximated, "Columns/Rows"));
}

#[test]
fn iterm2_plist_profiles_and_default_guid() {
    let i = from_iterm2(&read("iterm2", "profile.plist")).unwrap();
    assert_valid(&i);
    assert!(i.config.profiles.contains_key("first"));
    assert!(i.config.profiles.contains_key("second-default"));
    // `Default Bookmark Guid` designates the second profile.
    assert!((i.config.profiles["default"].opacity - 0.6).abs() < 1e-6);
    assert_eq!(i.config.profiles["first"].font_family, "Hack");
    assert_eq!(i.config.profiles["first"].cursor_shape, CursorShape::Block);
    assert!(!i.config.profiles["first"].cursor_blink);
}

#[test]
fn iterm2_errors() {
    assert!(from_iterm2("not json or plist").is_err());
    assert!(from_iterm2("{}").is_err());
    assert!(from_iterm2("{\"Profiles\": []}").is_err());
    assert!(from_iterm2("{\"Profiles\": [").is_err());
    assert!(from_iterm2("<plist><dict></dict></plist>").is_err());
}

#[test]
fn iterm2_single_profile_object() {
    let i = from_iterm2("{\"Name\": \"Solo\", \"Normal Font\": \"Monaco 11\"}").unwrap();
    assert_eq!(i.config.profiles["solo"].font_size, 11.0);
    assert_eq!(i.config.profiles["default"].font_family, "Monaco");
}

#[test]
fn iterm2_array_of_profiles() {
    let i = from_iterm2("[{\"Name\": \"A\"}, {\"Name\": \"B\"}]").unwrap();
    assert!(i.config.profiles.contains_key("a") && i.config.profiles.contains_key("b"));
}

// ---------------------------------------------------------------------------
// Terminator
// ---------------------------------------------------------------------------

fn terminator() -> Imported {
    from_terminator(&read("terminator", "config"))
}

#[test]
fn terminator_result_is_valid() {
    assert_valid(&terminator());
}

#[test]
fn terminator_default_profile() {
    let p = &terminator().config.profiles["default"];
    assert_eq!(p.font_family, "Fira Code");
    assert_eq!(p.font_size, 13.0);
    assert_eq!(p.scrollback_lines, 5000);
    assert_eq!(p.cursor_shape, CursorShape::Beam);
    assert!(!p.cursor_blink);
    assert!((p.opacity - 0.8).abs() < 1e-6);
    assert_eq!(p.close_on_exit, CloseOnExit::Never);
    assert!(p.scroll_on_output);
    assert_eq!(p.word_chars, "-,./?%&#:_=+@~");
    assert_eq!(p.bell, BellMode::Visual);
    assert!(p.login_shell);
    assert!(p.bold_is_bright);
}

#[test]
fn terminator_theme_with_own_cursor_colour() {
    let i = terminator();
    let t = &i.config.themes["imported-default"];
    assert_eq!(t.foreground.hex(), "#c0c0c0");
    assert_eq!(t.background.hex(), "#101010");
    assert_eq!(t.cursor.hex(), "#ffcc00");
    assert_eq!(t.palette[1].hex(), "#cc0000");
}

#[test]
fn terminator_second_profile() {
    let i = terminator();
    let p = &i.config.profiles["ops"];
    assert_eq!(p.shell.as_deref(), Some("ssh ops"));
    assert_eq!(p.close_on_exit, CloseOnExit::Never);
    assert!(p.copy_on_select);
    assert_eq!((p.dark_theme.as_str(), p.light_theme.as_str()), ("default-dark", "default-light"), "use_theme_colors keeps the light/dark themes");
    assert!(has(&i, Status::Approximated, "profiles.ops.exit_action"));
}

#[test]
fn terminator_profile_unmapped_keys() {
    let i = terminator();
    assert!(has(&i, Status::Unmapped, "profiles.default.weird_profile_key"));
    assert!(has(&i, Status::Unmapped, "profiles.default.backspace_binding"));
}

#[test]
fn terminator_global_options() {
    let i = terminator();
    let a = &i.config.window;
    assert!(a.borderless);
    assert_eq!(a.tab_bar, TabBar::Never);
    assert_eq!(a.separator_width, 4.0);
    assert!(!a.pane_titlebars);
    assert_eq!(i.config.profiles["default"].scrollbar, ScrollbarMode::Never);
    assert!(!i.config.general.confirm_close);
    assert!(!i.config.profiles["default"].paste_on_middle_click);
    assert!((i.config.profiles["default"].unfocused_dim - 0.3).abs() < 1e-6);
}

#[test]
fn terminator_global_unmapped() {
    let i = terminator();
    assert!(has(&i, Status::Unmapped, "global_config.focus"));
    assert!(has(&i, Status::Unmapped, "global_config.window_state"));
    assert!(has(&i, Status::Unmapped, "global_config.broadcast_default"));
    assert!(has(&i, Status::Unmapped, "global_config.strange_option"));
}

#[test]
fn terminator_keybindings() {
    let k = &terminator().config.keybindings;
    assert_eq!(k["new-tab"], vec!["ctrl+shift+t"]);
    assert_eq!(k["split-vertical"], vec!["ctrl+shift+e", "super+d"]);
    assert_eq!(k["goto-tab-2"], vec!["alt+2"]);
    assert_eq!(k["toggle-scrollbar"], vec!["ctrl+shift+s"]);
    assert_eq!(k["paste-selection"], vec!["ctrl+shift+insert"]);
    assert_eq!(k["rename-window"], vec!["ctrl+alt+w"]);
    assert_eq!(k["rename-pane"], vec!["ctrl+alt+t"]);
    assert!(k["close-pane"].is_empty(), "None unbinds");
}

#[test]
fn terminator_keybinding_unmapped() {
    let i = terminator();
    assert!(has(&i, Status::Unmapped, "keybindings.unknown_action"));
    assert!(has(&i, Status::Unmapped, "keybindings.new_terminator"));
}

#[test]
fn terminator_layout_default() {
    let i = terminator();
    let l = &i.config.layouts["default"];
    assert_eq!(l.tabs.len(), 2);
    assert_eq!(l.tabs[0].title.as_deref(), Some("Edition"));
    assert_eq!(l.tabs[1].title.as_deref(), Some("Logs"));
    match l.tabs[0].root.as_ref().unwrap() {
        Spec::Split { split, ratio, children } => {
            assert_eq!(*split, Orientation::Vertical);
            assert!((ratio - 0.6).abs() < 1e-6);
            assert_eq!(children.len(), 2);
            match &children[0] {
                Spec::Pane(p) => {
                    assert_eq!(p.command.as_deref(), Some("nvim"));
                    assert_eq!(p.profile.as_deref(), Some("default"));
                }
                _ => panic!("first child is a pane"),
            }
            match &children[1] {
                Spec::Split { split, children, .. } => {
                    assert_eq!(*split, Orientation::Horizontal);
                    assert_eq!(children.len(), 2);
                    match &children[0] {
                        Spec::Pane(p) => {
                            assert_eq!(p.cwd.as_deref(), Some("/var/log"));
                            assert_eq!(p.group.as_deref(), Some("logs"));
                            assert_eq!(p.title.as_deref(), Some("syslog"));
                        }
                        _ => panic!("pane expected"),
                    }
                }
                _ => panic!("second child is a split"),
            }
        }
        _ => panic!("expected a split"),
    }
    assert!(matches!(l.tabs[1].root.as_ref().unwrap(), Spec::Pane(_)));
}

#[test]
fn terminator_layout_window_state_unmapped() {
    let i = terminator();
    assert!(has(&i, Status::Unmapped, "layouts.default.size"));
    assert!(has(&i, Status::Unmapped, "layouts.default.maximised"));
}

#[test]
fn terminator_empty_layout_skipped_and_second_window_reported() {
    let i = terminator();
    assert!(!i.config.layouts.contains_key("empty"));
    assert!(has(&i, Status::Unmapped, "layouts.empty"));
    assert!(i.config.layouts.contains_key("two_windows"));
    assert_eq!(i.config.layouts["two_windows"].tabs.len(), 1);
    assert!(has(&i, Status::Unmapped, "layouts.two_windows.w2"));
}

#[test]
fn terminator_plugins_reported() {
    assert!(has(&terminator(), Status::Unmapped, "plugins.CustomCommandsMenu"));
}

#[test]
fn terminator_empty_input() {
    let i = from_terminator("");
    assert_valid(&i);
}

#[test]
fn terminator_focus_click_is_converted() {
    let i = from_terminator("[global_config]\n  focus = click\n");
    assert!(has(&i, Status::Converted, "global_config.focus"));
}

#[test]
fn terminator_handle_size_out_of_range_keeps_default() {
    let i = from_terminator("[global_config]\n  handle_size = 99\n");
    assert_eq!(i.config.window.separator_width, termira_config::Config::default().window.separator_width);
}

#[test]
fn terminator_bell_combinations() {
    let t = |a: &str, v: &str, u: &str| {
        from_terminator(&format!("[profiles]\n  [[default]]\n    audible_bell = {a}\n    visible_bell = {v}\n    urgent_bell = {u}\n")).config.profiles["default"].bell
    };
    assert_eq!(t("False", "True", "True"), BellMode::Both);
    assert_eq!(t("False", "False", "True"), BellMode::Urgent);
    assert_eq!(t("False", "False", "False"), BellMode::None);
    assert_eq!(t("False", "True", "False"), BellMode::Visual);
}

#[test]
fn terminator_cursor_default_ignores_custom_cursor_colour() {
    let i = from_terminator("[profiles]\n  [[default]]\n    cursor_color_default = True\n    cursor_bg_color = \"#123456\"\n    foreground_color = \"#ffffff\"\n    background_color = \"#000000\"\n");
    let t = &i.config.themes["imported-default"];
    assert_ne!(t.cursor.hex(), "#123456");
}

#[test]
fn terminator_unreadable_palette() {
    let i = from_terminator("[profiles]\n  [[default]]\n    palette = \"#fff:#000\"\n");
    assert!(has(&i, Status::Unmapped, "profiles.default.palette"));
}

#[test]
fn terminator_report_renders_three_sections() {
    let text = terminator().report.render();
    assert!(text.contains("converted (") && text.contains("approximated (") && text.contains("unmapped ("));
}

#[test]
fn kitty_tab_title_template() {
    let conv = |line: &str| from_kitty(line);
    // Fields with an equivalent are kept, styling dropped.
    let i = conv("tab_title_template \"{fmt.fg.red}{bell_symbol}{activity_symbol}{fmt.fg.tab}{index}: {title}\"\n");
    assert_eq!(i.config.window.tab_title_template, "{index}: {title}");
    assert!(has(&i, Status::Converted, "tab_title_template"));
    assert_valid(&i);
    // kitty's default is termira's default: no template.
    let i = conv("tab_title_template \"{fmt.fg.red}{bell_symbol}{activity_symbol}{fmt.fg.tab}{title}\"\n");
    assert_eq!(i.config.window.tab_title_template, "");
    // Other fields renamed.
    let i = conv("tab_title_template {index} [{num_windows}] {tab.active_wd} {tab.active_exe}\n");
    assert_eq!(i.config.window.tab_title_template, "{index} [{panes}] {cwd} {command}");
    // Python expressions are dropped and reported as approximated.
    let i = conv("tab_title_template \"{index}:{title[:10]}{'*' if layout_name == 'stack' else ''}\"\n");
    assert_eq!(i.config.window.tab_title_template, "{index}:");
    assert!(has(&i, Status::Approximated, "tab_title_template"));
    assert_valid(&i);
    let i = conv("active_tab_title_template \"{title}*\"\n");
    assert!(has(&i, Status::Unmapped, "active_tab_title_template"));
    assert_eq!(i.config.window.tab_title_template, "");
}
