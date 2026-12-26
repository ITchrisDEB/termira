//! Tests that the descriptor stays in sync with the real structures, and of validation.

use std::collections::BTreeSet;

use super::*;
use crate::import::value::{parse_json, Val};
use crate::{
    BellMode, CloseOnExit, ColorMode, Config, CursorShape, HintRule, LaunchEntry, Leader, PasteConfirm, Profile, Renderer, TextEngine,
    AccessibilityMode, BadgeStyle, DomainKind, PredictMode, PersistenceBackend, ScrollbarMode, StatusBarPosition, TabBar,
};
use termira_layout::{LayoutSpec, Spec, TabSpec};
use termira_toml::ToToml;

fn is_meta(k: &Key) -> bool {
    k.category == Category::Meta
}

// ---------------------------------------------------------------------------
// Witness configuration: every optional option filled in
// ---------------------------------------------------------------------------

fn full_config() -> Config {
    let mut c = Config { leader: Some(Leader { key: "ctrl+a".into(), timeout_ms: 500 }), ..Config::default() };
    c.key_tables.insert("t".into(), [("a".to_string(), vec!["copy".to_string()])].into());
    c.launch_menu.push(LaunchEntry { name: "n".into(), command: "c".into(), cwd: Some("/".into()), profile: Some("default".into()), persistent: true });
    c.domains.push(crate::SshDomainSpec { name: "d".into(), kind: Default::default(), address: Some("h:1".into()), pin: Some("SHA256:aa".into()), client_cert: false, accept_new: false, host: "h".into(), user: Some("u".into()), port: Some(22), identity_file: Some("/k".into()), remote_command: vec!["termira".into()] });
    c.hints.rules.push(HintRule { name: "n".into(), regex: "r".into(), command: "c".into() });
    c.plugins.push(crate::Plugin { name: "p".into(), command: "true".into(), description: Some("d".into()), terminal: crate::PluginTerminal::None });
    c.triggers.push(crate::TriggerRule {
        profile: Some("default".into()),
        fg: Some("#ffffff".into()),
        bg: Some("#ff0000".into()),
        message: Some("m".into()),
        text: Some("t".into()),
        run: Some("zoom-pane".into()),
        confirm: Some(true),
        ..crate::TriggerRule::new("t", "x", crate::TriggerAction::Highlight)
    });
    let mut p = Profile { dark_theme: "dracula".into(), shell: Some("/bin/sh".into()), ..Profile::default() };
    p.env.insert("A".into(), "b".into());
    c.profiles.insert("dev".into(), p);
    let mut th = crate::theme::builtin("dracula").unwrap();
    th.selection_fg = Some(crate::theme::Rgb(1, 2, 3));
    th.background_image = Some("/x/bg.png".into());
    th.background_layout = Some(crate::BackgroundLayout::Tile);
    th.background_opacity = Some(0.5);
    th.background_tint = Some(0.25);
    th.status_bar_foreground = Some(crate::theme::Rgb(4, 5, 6));
    th.status_bar_background = Some(crate::theme::Rgb(7, 8, 9));
    c.themes.insert("x".into(), th);
    c.keybindings.insert("copy".into(), vec!["ctrl+c".into()]);
    c.window.status_bar.on_click.insert("git_branch".into(), "run:lazygit".into());
    c.layouts.insert(
        "l".into(),
        LayoutSpec { description: Some("d".into()), tabs: vec![TabSpec { title: Some("t".into()), root: Some(Spec::pane()) }] },
    );
    c
}

/// Flatten a TOML value into normalised paths like those of the descriptor.
fn flatten(v: &termira_toml::Value, path: &mut Vec<String>, out: &mut BTreeSet<String>) {
    let norm = |p: &[String]| -> String {
        let mut segs: Vec<String> = p.to_vec();
        let wild: &[(&str, usize)] = &[("profiles", 1), ("themes", 1), ("layouts", 1), ("keybindings", 1), ("key_tables", 1), ("key_tables", 2)];
        for (head, idx) in wild {
            if segs.first().map(String::as_str) == Some(head) && segs.len() > *idx {
                segs[*idx] = "*".into();
            }
        }
        if segs.len() > 2 && segs[0] == "profiles" && segs[2] == "env" && segs.len() > 3 {
            segs[3] = "*".into();
        }
        if segs.len() == 4 && segs[..3] == ["window", "status_bar", "on_click"] {
            segs[3] = "*".into();
        }
        segs.join(".")
    };
    match v {
        termira_toml::Value::Table(t) => {
            for (k, child) in t {
                path.push(k.to_string());
                // Layout subtrees are described by `layouts.*.tab[]` only.
                if path.len() == 3 && path[0] == "layouts" && path[2] == "tab" {
                    out.insert("layouts.*.tab[]".to_string());
                } else {
                    match child {
                        termira_toml::Value::Table(_) => flatten(child, path, out),
                        termira_toml::Value::Array(a) if !a.is_empty() && a.iter().all(|e| e.as_table().is_some()) => {
                            let last = path.pop().unwrap();
                            path.push(format!("{last}[]"));
                            for e in a {
                                flatten(e, path, out);
                            }
                        }
                        _ => {
                            out.insert(norm(path));
                        }
                    }
                }
                path.pop();
            }
        }
        _ => {
            out.insert(norm(path));
        }
    }
}

#[test]
fn descriptor_paths_equal_serialised_structure() {
    let v = ToToml::to_toml(&full_config());
    let mut real = BTreeSet::new();
    flatten(&v, &mut Vec::new(), &mut real);
    let declared: BTreeSet<String> = KEYS.iter().filter(|k| !is_meta(k)).map(|k| k.path.to_string()).collect();
    let missing: Vec<_> = real.difference(&declared).collect();
    let extra: Vec<_> = declared.difference(&real).collect();
    assert!(missing.is_empty(), "keys of the structures missing from the descriptor: {missing:?}");
    assert!(extra.is_empty(), "descriptor keys that no structure serialises: {extra:?}");
}

#[test]
fn no_duplicate_paths() {
    let mut seen = BTreeSet::new();
    for k in KEYS {
        assert!(seen.insert(k.path), "duplicate descriptor path {}", k.path);
    }
}

#[test]
fn every_key_has_description_and_valid_range() {
    for k in KEYS {
        assert!(k.description.len() > 8, "{} needs a description", k.path);
        assert!(k.description.ends_with('.') || k.description.ends_with(')'), "{}: description should be a sentence", k.path);
        if let (Some(a), Some(b)) = (k.min, k.max) {
            assert!(a <= b, "{}: min > max", k.path);
            assert!(matches!(k.kind, Kind::Int | Kind::Float), "{}: range on a non numeric key", k.path);
        }
    }
}

// ---------------------------------------------------------------------------
// Every key is accepted by the real deserialisation
// ---------------------------------------------------------------------------

fn sample(k: &Key) -> termira_toml::Value {
    use termira_toml::Value as V;
    if let Some(d) = k.default.to_value() {
        // For keys with a default, a different value proves that the key is actually read.
        if !matches!(k.kind, Kind::Bool | Kind::Enum(_)) {
            return d;
        }
    }
    match k.kind {
        Kind::Bool => V::Boolean(!matches!(k.default, Lit::Bool(true))),
        Kind::Int => V::Integer(k.min.map(|m| m as i64).unwrap_or(1).max(1)),
        Kind::Float => V::Float(k.min.unwrap_or(1.0).max(1.0).min(k.max.unwrap_or(1e9))),
        Kind::Str => V::String("x".into()),
        Kind::Enum(v) => V::String(v[v.len() - 1].into()),
        Kind::StrList | Kind::StrOrList => V::Array(vec![V::String("a".into())]),
        Kind::Color => V::String("#112233".into()),
        Kind::ColorList => V::Array((0..16).map(|_| V::String("#112233".into())).collect()),
        Kind::Any => V::Table(Default::default()),
    }
}

/// Minimal document containing the key and its required neighbours.
fn doc_for(k: &Key) -> termira_toml::Table {
    let segs = k.segments();
    let parent = &segs[..segs.len() - 1];
    let last = segs[segs.len() - 1];
    let sv = if last.ends_with("[]") { termira_toml::Value::Array(vec![sample(k)]) } else { sample(k) };
    let mut leaf: Vec<(String, termira_toml::Value)> = vec![(last.trim_end_matches("[]").to_string(), sv)];
    for sib in KEYS.iter().filter(|s| s.required && !is_meta(s)) {
        let ss = sib.segments();
        if ss.len() == segs.len() && ss[..ss.len() - 1] == *parent && sib.path != k.path {
            leaf.push((ss[ss.len() - 1].to_string(), sample(sib)));
        }
    }
    let mut tbl = termira_toml::Table::new();
    for (k, v) in leaf {
        tbl.insert(k, v);
    }
    let mut node: termira_toml::Value = termira_toml::Value::Table(tbl);
    for (i, seg) in parent.iter().enumerate().rev() {
        let name = seg.trim_end_matches("[]");
        let name = if name == "*" { "t" } else { name };
        let _ = i;
        if seg.ends_with("[]") {
            node = termira_toml::Value::Array(vec![node]);
        }
        let mut t = termira_toml::Table::new();
        t.insert(name.to_string(), node);
        node = termira_toml::Value::Table(t);
    }
    match node {
        termira_toml::Value::Table(t) => t,
        _ => unreachable!(),
    }
}

#[test]
fn every_non_meta_key_is_accepted_by_config_parse() {
    for k in KEYS.iter().filter(|k| !is_meta(k)) {
        let doc = doc_for(k);
        let text = termira_toml::to_string(&termira_toml::Value::Table(doc.clone()));
        // `leader.timeout_ms` alone has no `key`: `required` supplies it.
        Config::parse(&text).unwrap_or_else(|e| panic!("key {} rejected by Config::parse: {e}\n{text}", k.path));
    }
}

#[test]
fn every_non_meta_key_passes_schema_validation() {
    for k in KEYS.iter().filter(|k| !is_meta(k)) {
        let doc = doc_for(k);
        let issues = validate_table(&doc);
        assert!(issues.is_empty(), "key {}: {issues:?}", k.path);
    }
}

#[test]
fn undeclared_sibling_key_is_rejected_by_both() {
    // An invented key next to each real key must be refused by Config and by the schema.
    for k in KEYS.iter().filter(|k| !is_meta(k) && !k.path.contains('*') || k.path.starts_with("profiles.*.font")) {
        let mut doc = doc_for(k);
        fn inject(v: &mut termira_toml::Value, depth: usize, target: usize) {
            match v {
                termira_toml::Value::Table(t) if depth == target => {
                    t.insert("zz_unknown_key",termira_toml::Value::Boolean(true));
                }
                termira_toml::Value::Table(t) => {
                    let keys: Vec<String> = t.keys().map(str::to_string).collect();
                    for key in keys {
                        if let Some(c) = t.get_mut(&key) {
                            inject(c, depth + 1, target);
                        }
                    }
                }
                termira_toml::Value::Array(a) => {
                    for c in a {
                        inject(c, depth, target);
                    }
                }
                _ => {}
            }
        }
        let depth = k.segments().len() - 1;
        let mut v = termira_toml::Value::Table(doc.clone());
        inject(&mut v, 0, depth);
        doc = v.as_table().unwrap().clone();
        if matches!(k.kind, Kind::Any) || k.path.starts_with("keybindings.") || k.path.starts_with("key_tables.") || k.path.contains(".env.") {
            continue; // free tables: any key is a legitimate name
        }
        let text = termira_toml::to_string(&termira_toml::Value::Table(doc.clone()));
        assert!(Config::parse(&text).is_err(), "Config accepted an unknown sibling of {}", k.path);
        assert!(validate_table(&doc).iter().any(|i| i.kind == IssueKind::Unknown), "schema accepted an unknown sibling of {}", k.path);
    }
}

// ---------------------------------------------------------------------------
// Defaults
// ---------------------------------------------------------------------------

fn lookup<'a>(v: &'a termira_toml::Value, segs: &[&str]) -> Option<&'a termira_toml::Value> {
    let mut cur = v;
    for s in segs {
        cur = cur.get(s)?;
    }
    Some(cur)
}

fn same(a: &termira_toml::Value, b: &termira_toml::Value) -> bool {
    match (a, b) {
        (termira_toml::Value::Float(x), termira_toml::Value::Float(y)) => (x - y).abs() < 1e-6,
        (termira_toml::Value::Float(x), termira_toml::Value::Integer(y)) | (termira_toml::Value::Integer(y), termira_toml::Value::Float(x)) => (x - *y as f64).abs() < 1e-6,
        _ => a == b,
    }
}

#[test]
fn declared_defaults_equal_real_defaults() {
    let real = ToToml::to_toml(&Config::default());
    for k in KEYS.iter().filter(|k| !is_meta(k)) {
        let Some(want) = k.default.to_value() else { continue };
        if k.path.contains("[]") {
            continue; // no real default value for an array element
        }
        let segs: Vec<&str> = k.segments().iter().map(|s| if *s == "*" { "default" } else { *s }).collect();
        if k.path == "leader.timeout_ms" {
            let c = Config::parse("[leader]\nkey = \"a\"\n").unwrap();
            assert_eq!(c.leader.unwrap().timeout_ms as i64, want.as_integer().unwrap());
            continue;
        }
        let got = lookup(&real, &segs).unwrap_or_else(|| panic!("no real default for {}", k.path));
        assert!(same(got, &want), "default of {}: descriptor {want:?}, real {got:?}", k.path);
    }
}

#[test]
fn keys_without_declared_default_are_optional_or_required() {
    // Keys with no declared default are absent from the default configuration.
    let real = ToToml::to_toml(&Config::default());
    for k in KEYS.iter().filter(|k| !is_meta(k) && matches!(k.default, Lit::None) && !k.path.contains("[]") && !k.path.contains("*.")) {
        let segs: Vec<&str> = k.segments();
        if segs.contains(&"*") {
            continue;
        }
        assert!(lookup(&real, &segs).is_none() || segs[0] == "keybindings", "{} has a default but none is declared", k.path);
    }
    // Profiles: Options with no default are indeed absent from the default profile.
    let prof = ToToml::to_toml(&Profile::default());
    for k in KEYS.iter().filter(|k| k.path.starts_with("profiles.*.") && !k.path.contains(".env") && !is_meta(k)) {
        let name = k.path.trim_start_matches("profiles.*.");
        assert_eq!(prof.get(name).is_some(), !matches!(k.default, Lit::None), "profile key {name}");
    }
}

// ---------------------------------------------------------------------------
// Enumerations: exhaustiveness checked at compile time
// ---------------------------------------------------------------------------

fn variants<T: ToToml>(all: &[T]) -> BTreeSet<String> {
    all.iter().map(|v| v.to_toml().as_str().unwrap().to_string()).collect()
}

#[test]
fn enum_variants_are_complete() {
    // Each `match` without a wildcard fails to compile if a variant is added.
    fn _cursor(v: CursorShape) {
        match v {
            CursorShape::Block | CursorShape::Beam | CursorShape::Underline => {}
        }
    }
    fn _mode(v: ColorMode) {
        match v {
            ColorMode::Auto | ColorMode::Dark | ColorMode::Light => {}
        }
    }
    fn _bell(v: BellMode) {
        match v {
            BellMode::None | BellMode::Visual | BellMode::Urgent | BellMode::Both => {}
        }
    }
    fn _tab(v: TabBar) {
        match v {
            TabBar::Auto | TabBar::Always | TabBar::Never => {}
        }
    }
    fn _engine(v: TextEngine) {
        match v {
            TextEngine::Fontdue | TextEngine::Cosmic => {}
        }
    }
    fn _rend(v: Renderer) {
        match v {
            Renderer::Auto | Renderer::Gpu | Renderer::Software => {}
        }
    }
    fn _badge(v: BadgeStyle) {
        match v {
            BadgeStyle::Tag | BadgeStyle::Watermark => {}
        }
    }
    fn _persist(v: PersistenceBackend) {
        match v {
            PersistenceBackend::Keeper | PersistenceBackend::Mux => {}
        }
    }
    fn _predict(v: PredictMode) {
        match v {
            PredictMode::Never | PredictMode::Adaptive | PredictMode::Always => {}
        }
    }
    fn _dkind(v: DomainKind) {
        match v {
            DomainKind::Ssh | DomainKind::Tls => {}
        }
    }
    fn _a11y(v: AccessibilityMode) {
        match v {
            AccessibilityMode::Auto | AccessibilityMode::Always | AccessibilityMode::Never => {}
        }
    }
    fn _sb(v: ScrollbarMode) {
        match v {
            ScrollbarMode::Auto | ScrollbarMode::Always | ScrollbarMode::Never => {}
        }
    }
    fn _paste(v: PasteConfirm) {
        match v {
            PasteConfirm::Never | PasteConfirm::Multiline | PasteConfirm::Always => {}
        }
    }
    fn _close(v: CloseOnExit) {
        match v {
            CloseOnExit::Always | CloseOnExit::Clean | CloseOnExit::Never => {}
        }
    }
    fn _sbpos(v: StatusBarPosition) {
        match v {
            StatusBarPosition::Bottom | StatusBarPosition::Top => {}
        }
    }
    let decl = |p: &str| -> BTreeSet<String> {
        match find(p).unwrap().kind {
            Kind::Enum(v) => v.iter().map(|s| s.to_string()).collect(),
            _ => panic!("{p} is not an enum"),
        }
    };
    assert_eq!(decl("profiles.*.cursor_shape"), variants(&[CursorShape::Block, CursorShape::Beam, CursorShape::Underline]));
    assert_eq!(decl("profiles.*.color_mode"), variants(&[ColorMode::Auto, ColorMode::Dark, ColorMode::Light]));
    assert_eq!(decl("profiles.*.bell"), variants(&[BellMode::None, BellMode::Visual, BellMode::Urgent, BellMode::Both]));
    assert_eq!(decl("window.tab_bar"), variants(&[TabBar::Auto, TabBar::Always, TabBar::Never]));
    assert_eq!(decl("window.text_engine"), variants(&[TextEngine::Fontdue, TextEngine::Cosmic]));
    assert_eq!(decl("window.renderer"), variants(&[Renderer::Auto, Renderer::Gpu, Renderer::Software]));
    assert_eq!(decl("profiles.*.badge_style"), variants(&[BadgeStyle::Tag, BadgeStyle::Watermark]));
    assert_eq!(decl("general.persistence"), variants(&[PersistenceBackend::Keeper, PersistenceBackend::Mux]));
    assert_eq!(decl("general.predict"), variants(&[PredictMode::Never, PredictMode::Adaptive, PredictMode::Always]));
    assert_eq!(decl("domains[].kind"), variants(&[DomainKind::Ssh, DomainKind::Tls]));
    assert_eq!(decl("general.accessibility"), variants(&[AccessibilityMode::Auto, AccessibilityMode::Always, AccessibilityMode::Never]));
    assert_eq!(decl("profiles.*.scrollbar"), variants(&[ScrollbarMode::Auto, ScrollbarMode::Always, ScrollbarMode::Never]));
    assert_eq!(decl("broadcast.paste_confirm"), variants(&[PasteConfirm::Never, PasteConfirm::Multiline, PasteConfirm::Always]));
    assert_eq!(decl("profiles.*.close_on_exit"), variants(&[CloseOnExit::Always, CloseOnExit::Clean, CloseOnExit::Never]));
    assert_eq!(decl("window.status_bar.position"), variants(&[StatusBarPosition::Bottom, StatusBarPosition::Top]));
}

#[test]
fn status_bar_and_tab_template_keys() {
    let c = Config::parse("[window]\ntab_title_template = \"{index}: {title}\"\n[window.status_bar]\nenabled = true\nposition = \"top\"\nleft = \"L\"\nright = \"R\"\nrefresh_ms = 250\n").unwrap();
    assert_eq!(c.window.tab_title_template, "{index}: {title}");
    let sb = &c.window.status_bar;
    assert_eq!((sb.enabled, sb.position, sb.left.as_str(), sb.right.as_str(), sb.refresh_ms), (true, StatusBarPosition::Top, "L", "R", 250));
    assert!(c.validate().is_ok());
    let k = find("window.status_bar.refresh_ms").unwrap();
    assert_eq!((k.min, k.max), (Some(250.0), Some(60_000.0)));
    for (ms, ok) in [(249, false), (250, true), (60_000, true), (60_001, false)] {
        let c = Config::parse(&format!("[window.status_bar]\nrefresh_ms = {ms}\n")).unwrap();
        assert_eq!(c.validate().is_ok(), ok, "refresh_ms = {ms}");
    }
    // Defaults: nothing changes on screen.
    let d = Config::default();
    assert!(d.window.tab_title_template.is_empty() && !d.window.status_bar.enabled);
    assert!(Config::parse("[window.status_bar]\nenabeld = true\n").is_err(), "typo rejected");
}

#[test]
fn invalid_enum_value_rejected_everywhere() {
    for k in KEYS.iter().filter(|k| matches!(k.kind, Kind::Enum(_)) && !is_meta(k)) {
        let mut doc = doc_for(k);
        fn set(v: &mut termira_toml::Value, segs: &[&str]) {
            if let Some((h, rest)) = segs.split_first() {
                let h = h.trim_end_matches("[]");
                let h = if h == "*" { "t" } else { h };
                match v {
                    termira_toml::Value::Table(t) => {
                        if rest.is_empty() {
                            t.insert(h, termira_toml::Value::String("nonsense".into()));
                        } else if let Some(c) = t.get_mut(h) {
                            set(c, rest);
                        }
                    }
                    termira_toml::Value::Array(a) => {
                        for e in a {
                            set(e, segs);
                        }
                    }
                    _ => {}
                }
            }
        }
        let mut v = termira_toml::Value::Table(doc.clone());
        set(&mut v, &k.segments());
        doc = v.as_table().unwrap().clone();
        let text = termira_toml::to_string(&termira_toml::Value::Table(doc.clone()));
        assert!(Config::parse(&text).is_err(), "{}: Config accepted an invalid variant", k.path);
        assert!(validate_table(&doc).iter().any(|i| i.kind == IssueKind::Enum), "{}: schema accepted an invalid variant", k.path);
    }
}

// ---------------------------------------------------------------------------
// Bounds applied by Config::validate
// ---------------------------------------------------------------------------

#[test]
fn bounds_match_config_validate() {
    for (field, key) in [("opacity", "profiles.*.opacity"), ("font_size", "profiles.*.font_size"), ("minimum_contrast", "profiles.*.minimum_contrast")] {
        let k = find(key).unwrap();
        let (lo, hi) = (k.min.unwrap(), k.max.unwrap());
        let check = |x: f64| -> bool {
            let text = format!("[profiles.default]\n{field} = {x:?}\n");
            Config::parse(&text).unwrap().validate().is_ok()
        };
        assert!(check(lo), "{key}: lower bound {lo} should be valid");
        assert!(check(hi), "{key}: upper bound {hi} should be valid");
        assert!(!check(lo - 0.01), "{key}: below the lower bound should be invalid");
        assert!(!check(hi + 0.01), "{key}: above the upper bound should be invalid");
    }
}

#[test]
fn leader_timeout_bound_matches_validate() {
    let k = find("leader.timeout_ms").unwrap();
    assert_eq!(k.min, Some(1.0));
    assert!(Config::parse("[leader]\nkey = \"ctrl+a\"\ntimeout_ms = 0\n").unwrap().validate().is_err());
    assert!(Config::parse("[leader]\nkey = \"ctrl+a\"\ntimeout_ms = 1\n").unwrap().validate().is_ok());
}

// ---------------------------------------------------------------------------
// Document validation
// ---------------------------------------------------------------------------

#[test]
fn example_config_has_no_issue() {
    let issues = validate_str(crate::EXAMPLE_CONFIG);
    assert!(issues.is_empty(), "{issues:?}");
}

#[test]
fn full_config_serialised_has_no_issue() {
    let text = full_config().to_toml();
    let issues = validate_str(&text);
    assert!(issues.is_empty(), "{issues:?}");
}

#[test]
fn typo_gets_a_suggestion() {
    let i = validate_str("[profiles.dev]\nfont_sise = 12\n");
    assert_eq!(i.len(), 1);
    assert_eq!(i[0].kind, IssueKind::Unknown);
    assert_eq!(i[0].suggestion.as_deref(), Some("font_size"));
    assert_eq!(i[0].path, "profiles.dev.font_sise");
    assert!(i[0].to_string().contains("did you mean `font_size`"));
}

#[test]
fn typo_in_top_level_table() {
    let i = validate_str("[apearance]\npadding = 1\n");
    assert_eq!(i.len(), 1);
    assert_eq!(i[0].path, "apearance.padding");
    assert_eq!(i[0].kind, IssueKind::Unknown);
}

#[test]
fn far_typo_has_no_suggestion() {
    let i = validate_str("[general]\nzzzzzzzz = 1\n");
    assert_eq!(i[0].suggestion, None);
}

#[test]
fn type_errors() {
    let i = validate_str("[general]\nconfirm_close = \"yes\"\n[appearance]\nwindow_width = 10.5\npadding = \"a\"\n[profiles.default]\nshell_args = \"x\"\n");
    let kinds: Vec<_> = i.iter().map(|x| x.kind).collect();
    assert_eq!(kinds.iter().filter(|k| **k == IssueKind::Type).count(), 4, "{i:?}");
}

#[test]
fn range_errors() {
    let i = validate_str("[profiles.default]\nopacity = 1.5\nfont_size = 2\nscrollback_lines = -1\n");
    assert_eq!(i.iter().filter(|x| x.kind == IssueKind::Range).count(), 3, "{i:?}");
}

#[test]
fn integer_accepted_for_float_keys() {
    assert!(validate_str("[profiles.default]\nfont_size = 14\nopacity = 1\n").is_empty());
}

#[test]
fn enum_and_colour_errors() {
    let i = validate_str("[profiles.default]\ncursor_shape = \"star\"\n[themes.x]\nforeground = \"red!\"\nbackground = \"#000000\"\ncursor = \"#000000\"\nselection_bg = \"#000000\"\npalette = [\"#000000\"]\n");
    assert!(i.iter().any(|x| x.kind == IssueKind::Enum));
    assert_eq!(i.iter().filter(|x| x.kind == IssueKind::Color).count(), 2, "{i:?}");
}

#[test]
fn syntax_error_is_one_issue() {
    let i = validate_str("this is = = not toml");
    assert_eq!(i.len(), 1);
}

#[test]
fn free_tables_accept_any_name() {
    let t = "[keybindings]\nanything-goes = [\"ctrl+x\"]\n[profiles.default.env]\nFOO = \"1\"\nBAR_BAZ = \"2\"\n";
    assert!(validate_str(t).is_empty());
}

#[test]
fn array_tables_are_checked() {
    let i = validate_str("[[launch_menu]]\nname = \"a\"\ncommand = \"b\"\nbogus = 1\n");
    assert_eq!(i.len(), 1);
    assert_eq!(i[0].path, "launch_menu[].bogus");
    let i = validate_str("[[hints.rules]]\nname = \"a\"\nregex = \"b\"\ncommand = 3\n");
    assert_eq!(i[0].kind, IssueKind::Type);
}

#[test]
fn layouts_subtree_is_not_descended() {
    let t = "[layouts.dev]\ndescription = \"x\"\n[[layouts.dev.tab]]\ntitle = \"a\"\n[layouts.dev.tab.root]\ncommand = \"vim\"\n";
    assert!(validate_str(t).is_empty());
}

#[test]
fn meta_keys_are_known() {
    let t = "version = 1\ninclude = [\"a.toml\"]\n[profiles.p]\nextends = \"default\"\n[[auto_profile]]\nhost = \"a*\"\nprofile = \"p\"\npriority = 3\n[auto_profile.override]\nopacity = 0.5\n";
    assert!(validate_str(t).is_empty());
}

// ---------------------------------------------------------------------------
// Recherche, aide, rubriques
// ---------------------------------------------------------------------------

#[test]
fn find_with_concrete_and_wildcard_paths() {
    assert!(find("profiles.dev.font_size").is_some());
    assert!(find("profiles.*.font_size").is_some());
    assert!(find("launch_menu[].name").is_some());
    assert!(find("profiles.dev.nope").is_none());
    assert!(find("nope").is_none());
    assert_eq!(find("general.watch_config").unwrap().default, Lit::Bool(true));
}

#[test]
fn help_for_key() {
    let h = help_for("profiles.dev.opacity").unwrap();
    assert!(h.contains("profiles.*.opacity"));
    assert!(h.contains("range: 0 .. 1"));
    assert!(h.contains("default: 1.0"));
    assert!(help_for("bogus").is_none());
}

#[test]
fn help_text_lists_every_key_and_category() {
    let h = help_text();
    for k in KEYS {
        assert!(h.contains(k.path), "{} missing from help", k.path);
    }
    for (c, keys) in by_category() {
        assert_eq!(h.contains(c.title()), !keys.is_empty());
    }
}

#[test]
fn every_category_is_used_and_all_keys_categorised() {
    let total: usize = by_category().iter().map(|(_, k)| k.len()).sum();
    assert_eq!(total, KEYS.len());
    for c in Category::ALL {
        assert!(KEYS.iter().any(|k| k.category == *c), "category {c:?} unused");
    }
}

#[test]
fn levenshtein_basics() {
    assert_eq!(levenshtein("abc", "abc"), 0);
    assert_eq!(levenshtein("abc", "abd"), 1);
    assert_eq!(levenshtein("", "abc"), 3);
    assert_eq!(levenshtein("kitten", "sitting"), 3);
}

// ---------------------------------------------------------------------------
// JSON Schema
// ---------------------------------------------------------------------------

fn walk<'a>(v: &'a Val, segs: &[&str]) -> Option<&'a Val> {
    let Some((h, rest)) = segs.split_first() else { return Some(v) };
    let arr = h.ends_with("[]");
    let name = h.trim_end_matches("[]");
    let mut cur = v;
    if name == "*" {
        cur = cur.get("additionalProperties")?;
    } else {
        cur = cur.get("properties")?.get(name)?;
    }
    if arr {
        cur = cur.get("items").unwrap_or(cur);
    }
    walk(cur, rest)
}

#[test]
fn json_schema_is_valid_json_and_covers_every_key() {
    let s = json_schema();
    let v = parse_json(&s).expect("generated schema must be valid JSON");
    assert_eq!(v.get("$schema").and_then(Val::as_str), Some("https://json-schema.org/draft/2020-12/schema"));
    assert_eq!(v.get("type").and_then(Val::as_str), Some("object"));
    assert_eq!(v.get("additionalProperties").and_then(Val::as_bool), Some(false));
    for k in KEYS {
        let segs = k.segments();
        let node = walk(&v, &segs).unwrap_or_else(|| panic!("{} missing from the JSON schema", k.path));
        if !matches!(k.kind, Kind::Any) {
            assert!(node.get("description").is_some(), "{} has no description in the schema", k.path);
        }
    }
}

#[test]
fn json_schema_types_bounds_defaults_enums() {
    let v = parse_json(&json_schema()).unwrap();
    let p = |path: &str| walk(&v, &find(path).unwrap().segments()).unwrap().clone();
    let fs = p("profiles.*.font_size");
    assert_eq!(fs.get("type").and_then(Val::as_str), Some("number"));
    assert_eq!(fs.get("minimum").and_then(Val::as_f64), Some(4.0));
    assert_eq!(fs.get("maximum").and_then(Val::as_f64), Some(200.0));
    assert_eq!(fs.get("default").and_then(Val::as_f64), Some(10.0));
    let ww = p("window.width");
    assert_eq!(ww.get("type").and_then(Val::as_str), Some("integer"));
    let cs = p("profiles.*.cursor_shape");
    assert_eq!(cs.get("enum").and_then(Val::as_arr).map(|a| a.len()), Some(3));
    let cb = p("profiles.*.cursor_blink");
    assert_eq!(cb.get("type").and_then(Val::as_str), Some("boolean"));
    assert_eq!(cb.get("default").and_then(Val::as_bool), Some(false));
    let pal = p("themes.*.palette");
    assert_eq!(pal.get("minItems").and_then(Val::as_f64), Some(16.0));
    let sa = p("profiles.*.shell_args");
    assert_eq!(sa.get("type").and_then(Val::as_str), Some("array"));
}

#[test]
fn json_schema_required_and_closed_objects() {
    let v = parse_json(&json_schema()).unwrap();
    let theme = v.get("properties").unwrap().get("themes").unwrap().get("additionalProperties").unwrap();
    let req: Vec<&str> = theme.get("required").and_then(Val::as_arr).unwrap().iter().filter_map(Val::as_str).collect();
    assert!(req.contains(&"foreground") && req.contains(&"palette") && !req.contains(&"selection_fg"));
    let prof = v.get("properties").unwrap().get("profiles").unwrap().get("additionalProperties").unwrap();
    assert_eq!(prof.get("additionalProperties").and_then(Val::as_bool), Some(false));
    let general = v.get("properties").unwrap().get("general").unwrap();
    assert_eq!(general.get("additionalProperties").and_then(Val::as_bool), Some(false));
    let lm = v.get("properties").unwrap().get("launch_menu").unwrap();
    assert_eq!(lm.get("type").and_then(Val::as_str), Some("array"));
}

#[test]
fn json_schema_is_deterministic() {
    assert_eq!(json_schema(), json_schema());
    assert!(json_schema().ends_with("}\n"));
}

#[test]
fn json_escaping() {
    assert_eq!(json::esc_for_test("a\"b\\c\nd"), "\"a\\\"b\\\\c\\nd\"");
}

#[test]
fn published_json_schema_is_up_to_date() {
    // `docs/config.schema.json` is generated; `TERMIRA_UPDATE_GOLDEN=1 cargo test -p termira-config` refreshes it.
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..").join("docs").join("config.schema.json");
    let current = json_schema();
    if std::env::var_os("TERMIRA_UPDATE_GOLDEN").is_some() {
        std::fs::write(&path, &current).unwrap();
    }
    let published = std::fs::read_to_string(&path).expect("docs/config.schema.json");
    assert_eq!(published, current, "docs/config.schema.json is stale");
}

#[test]
fn separator_color_valide_et_refuse_ce_qui_n_est_pas_une_couleur() {
    let ok = Config::parse("[window]\nseparator_color = \"#1e90ff\"\n").unwrap();
    assert_eq!(ok.window.separator_color, "#1e90ff");
    assert!(ok.validate().is_ok());
    let mauvais = Config::parse("[window]\nseparator_color = \"bleu\"\n").unwrap();
    assert!(mauvais.validate().is_err());
    assert_eq!(Config::default().window.separator_color, "");
}

#[test]
fn fond_d_image_valeurs_par_defaut_et_priorite_du_theme() {
    let c = Config::default();
    let p = c.profile(None).clone();
    assert_eq!(p.background_image, "");
    assert_eq!(p.background_layout, crate::BackgroundLayout::Fill);
    assert!(c.background(&p, &c.theme("default-dark").unwrap()).is_none());

    let c = Config::parse("[profiles.default]\nbackground_image = \"/a.png\"\nbackground_layout = \"tile\"\nbackground_opacity = 0.4\n").unwrap();
    let p = c.profile(None).clone();
    let th = c.theme("default-dark").unwrap();
    let b = c.background(&p, &th).unwrap();
    assert_eq!((b.path.as_str(), b.layout, b.opacity, b.tint), ("/a.png", crate::BackgroundLayout::Tile, 0.4, 0.5));

    let over = crate::Theme { background_image: Some("/t.jpg".into()), background_layout: Some(crate::BackgroundLayout::Fit), background_tint: Some(0.9), ..th };
    let b = c.background(&p, &over).unwrap();
    assert_eq!((b.path.as_str(), b.layout, b.opacity, b.tint), ("/t.jpg", crate::BackgroundLayout::Fit, 0.4, 0.9));
}

#[test]
fn fond_d_image_refuse_les_valeurs_hors_plage() {
    assert!(Config::parse("[profiles.default]\nbackground_tint = 2.0\n").is_err() || Config::parse("[profiles.default]\nbackground_tint = 2.0\n").unwrap().validate().is_err());
    assert!(Config::parse("[profiles.default]\nbackground_layout = \"stretch\"\n").is_err());
}

#[test]
fn files_written_before_version_2_still_load() {
    let c = Config::parse("[appearance]\nrenderer = \"software\"\npadding = 7.0\nwindow_width = 900\n[profiles.root]\ntheme = \"nord\"\n").unwrap();
    assert_eq!(c.window.renderer, crate::Renderer::Software);
    assert_eq!(c.window.width, 900);
    assert_eq!(c.profiles["default"].padding, 7.0);
    assert_eq!(c.profiles["root"].padding, 7.0);
    assert_eq!((c.profiles["root"].dark_theme.as_str(), c.profiles["root"].light_theme.as_str()), ("nord", "nord"));
    assert!(validate_str("[appearance]\npadding = 7.0\n").is_empty());
}
