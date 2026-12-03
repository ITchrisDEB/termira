//! iTerm2 profile importer: exported JSON (`{"Profiles": [...]}`) or XML plist
//! (`New Bookmarks` preferences, or a plist of a single profile).

use super::themes::{iterm_colors, ThemeBuilder};
use super::value::{parse_json, parse_plist, Val};
use super::{Ctx, Imported};
use crate::{BellMode, CloseOnExit, CursorShape, Profile};

/// Profile keys we know how to translate, or that we explicitly recognise as having no equivalent.
const NO_EQUIVALENT: &[(&str, &str)] = &[
    ("Triggers", "triggers (regex actions) have no equivalent"),
    ("Smart Selection Rules", "smart selection rules: port them to [hints.rules]"),
    ("Keyboard Map", "per-profile key mappings: use [keybindings]"),
    ("Badge Text", "badges are not supported"),
    ("Option Key Sends", "option-key behaviour is not configurable"),
    ("Right Option Key Sends", "option-key behaviour is not configurable"),
    ("Horizontal Spacing", "horizontal cell spacing has no equivalent"),
    ("Blur", "background blur is not supported"),
    ("Blur Radius", "background blur is not supported"),
    ("Background Image Location", "background images are not supported"),
    ("Blend", "background image blending is not supported"),
    ("Status Bar Layout", "status bar is not supported"),
    ("Bound Hosts", "automatic profile switching: see [[auto_profile]]"),
    ("Tags", "tags are not supported"),
    ("Shortcut", "per-profile shortcut: bind `launcher` entries by hand"),
    ("Terminal Type", "TERM is chosen by termira"),
    ("Initial Text", "initial text: use `send` in a layout pane"),
    ("Use Non-ASCII Font", "secondary font is not supported"),
    ("Non Ascii Font", "secondary font is not supported"),
    ("ASCII Anti Aliased", "anti-aliasing is automatic"),
    ("Use Italic Font", "italic handling is automatic"),
    ("Use Bold Font", "bold handling is automatic"),
    ("Mouse Reporting", "mouse reporting is driven by the application"),
    ("Unicode Version", "Unicode width tables are fixed"),
    ("Show Status Bar", "status bar is not supported"),
];

/// Technical keys ignored quietly.
const SILENT: &[&str] = &["Guid", "Rows", "Columns", "Name", "Default Bookmark", "Dynamic Profile Parent Name", "Dynamic Profile Parent GUID", "Custom Directory", "Working Directory", "Custom Command", "Command", "Normal Font", "Scrollback Lines", "Unlimited Scrollback", "Cursor Type", "Blinking Cursor", "Transparency", "Silence Bell", "Visual Bell", "Use Bright Bold", "Minimum Contrast", "Close Sessions On End", "Vertical Spacing", "Prompt Before Closing 2", "Prompt Before Closing"];

fn slug(name: &str) -> String {
    let mut s: String = name.chars().map(|c| if c.is_alphanumeric() { c.to_ascii_lowercase() } else { '-' }).collect();
    while s.contains("--") {
        s = s.replace("--", "-");
    }
    let s = s.trim_matches('-').to_string();
    if s.is_empty() { "profile".into() } else { s }
}

/// Import an iTerm2 file: JSON or XML plist (detected from the first character).
pub fn from_iterm2(text: &str) -> Result<Imported, String> {
    let t = text.trim_start();
    let doc = if t.starts_with('{') || t.starts_with('[') { parse_json(text)? } else { parse_plist(text)? };
    let profiles: Vec<&Val> = if let Some(a) = doc.get("Profiles").or_else(|| doc.get("New Bookmarks")).and_then(Val::as_arr) {
        a.iter().collect()
    } else if let Some(a) = doc.as_arr() {
        a.iter().collect()
    } else if doc.get("Name").is_some() || doc.get("Normal Font").is_some() {
        vec![&doc]
    } else {
        return Err("no iTerm2 profile found (expected `Profiles`, `New Bookmarks` or a profile)".into());
    };
    if profiles.is_empty() {
        return Err("the file contains no profile".into());
    }
    let default_guid = doc.get("Default Bookmark Guid").and_then(Val::as_str).map(str::to_string);

    let mut c = Ctx::new("iterm2");
    // Profile 0 also becomes `default` when no default profile is designated.
    let mut default_index = 0;
    for (i, p) in profiles.iter().enumerate() {
        let is_default = p.get("Default Bookmark").and_then(Val::as_bool).unwrap_or(false)
            || default_guid.as_deref().is_some_and(|g| p.get("Guid").and_then(Val::as_str) == Some(g));
        if is_default {
            default_index = i;
        }
    }
    let mut used: Vec<String> = Vec::new();
    for (i, p) in profiles.iter().enumerate() {
        let name = p.get("Name").and_then(Val::as_str).unwrap_or("profile").to_string();
        let mut id = slug(&name);
        while used.contains(&id) {
            id.push('2');
        }
        used.push(id.clone());
        let before = c.rep.entries.len();
        let (prof, theme, window) = convert_profile(&name, p, &mut c);
        // iTerm2's documentation (Dynamic Profiles) only lists `Profiles`, `Guid`, `Name`, and
        // the parent keys; the other key names come from looking at exports and are
        // not verified: a profile-key conversion is therefore never "exact".
        for e in &mut c.rep.entries[before..] {
            let is_color = e.key.ends_with(" Color");
            if e.status == super::Status::Converted && !is_color {
                e.status = super::Status::Approximated;
                e.detail.push_str(" [key name not verified against iTerm2 documentation]");
            }
        }
        let tname = format!("imported-iterm2-{id}");
        let mut prof = prof;
        if theme.touched() {
            let th = theme.finish(&mut c.rep);
            c.cfg.themes.insert(tname.clone(), th);
            prof.theme = Some(tname);
        }
        if i == default_index {
            c.cfg.profiles.insert("default".into(), prof.clone());
            if let Some((cols, rows)) = window {
                c.cfg.profiles.insert(id.clone(), prof);
                c.set_window_cells("Columns/Rows", cols, rows);
            } else {
                c.cfg.profiles.insert(id.clone(), prof);
            }
        } else {
            c.cfg.profiles.insert(id, prof);
        }
    }
    c.rep.converted("Profiles", format!("{} profile(s) imported", profiles.len()));
    Ok(c.finish())
}

fn convert_profile(name: &str, p: &Val, c: &mut Ctx) -> (Profile, ThemeBuilder, Option<(u32, u32)>) {
    let mut prof = Profile::default();
    let k = |s: &str| format!("{name}: {s}");
    let get = |key: &str| p.get(key);

    if let Some(f) = get("Normal Font").and_then(Val::as_str) {
        // "PostScriptName Size", e.g. `FiraCode-Retina 13`.
        let (face, size) = match f.rsplit_once(' ') {
            Some((a, b)) if b.parse::<f32>().is_ok() => (a, b.parse::<f32>().ok()),
            _ => (f, None),
        };
        let family = face.split('-').next().unwrap_or(face);
        prof.font_family = family.to_string();
        if let Some(s) = size {
            prof.font_size = s;
        }
        c.rep.approximated(&k("Normal Font"), format!("PostScript name `{face}` reduced to family `{family}`"));
    }
    if let Some(v) = get("Vertical Spacing").and_then(Val::as_f64) {
        prof.line_height = (v as f32).clamp(0.5, 3.0);
        c.rep.converted(&k("Vertical Spacing"), format!("{v}"));
    }
    if get("Unlimited Scrollback").and_then(Val::as_bool) == Some(true) {
        prof.scrollback_lines = 1_000_000;
        c.rep.approximated(&k("Unlimited Scrollback"), "limited to 1 000 000 lines");
    } else if let Some(n) = get("Scrollback Lines").and_then(Val::as_f64) {
        prof.scrollback_lines = n.max(0.0) as usize;
        c.rep.converted(&k("Scrollback Lines"), format!("{}", n as u64));
    }
    if let Some(t) = get("Cursor Type").and_then(Val::as_f64) {
        // 0 = soulignement, 1 = barre verticale, 2 = bloc.
        prof.cursor_shape = match t as i64 {
            0 => CursorShape::Underline,
            1 => CursorShape::Beam,
            _ => CursorShape::Block,
        };
        c.rep.converted(&k("Cursor Type"), format!("{t}"));
    }
    if let Some(b) = get("Blinking Cursor").and_then(Val::as_bool) {
        prof.cursor_blink = b;
        c.rep.converted(&k("Blinking Cursor"), b.to_string());
    }
    if let Some(t) = get("Transparency").and_then(Val::as_f64) {
        prof.opacity = (1.0 - t as f32).clamp(0.0, 1.0);
        c.rep.converted(&k("Transparency"), format!("opacity {:.2}", prof.opacity));
    }
    match get("Custom Command").and_then(Val::as_str) {
        Some("Yes") => {
            if let Some(cmd) = get("Command").and_then(Val::as_str) {
                prof.shell = Some(cmd.to_string());
                c.rep.converted(&k("Command"), cmd);
            }
        }
        Some("Custom Shell") => {
            if let Some(cmd) = get("Command").and_then(Val::as_str) {
                prof.shell = Some(cmd.to_string());
                c.rep.converted(&k("Command"), cmd);
            }
        }
        _ => {}
    }
    match get("Custom Directory").and_then(Val::as_str) {
        Some("Yes") => {
            if let Some(d) = get("Working Directory").and_then(Val::as_str) {
                prof.cwd = d.to_string();
                c.rep.converted(&k("Working Directory"), d);
            }
        }
        Some("Recycle") => {
            prof.cwd = "inherit".into();
            c.rep.converted(&k("Custom Directory"), "Recycle -> inherit");
        }
        Some("Advanced") => {
            c.rep.unmapped(&k("Custom Directory"), "advanced per-window/tab/split directories are not supported");
        }
        Some("No") => {
            prof.cwd = "~".into();
            c.rep.approximated(&k("Custom Directory"), "home directory");
        }
        _ => {}
    }
    let silent = get("Silence Bell").and_then(Val::as_bool).unwrap_or(false);
    if get("Silence Bell").is_some() || get("Visual Bell").is_some() {
        // No audible bell: "visual" whenever it is not turned off.
        prof.bell = if silent { BellMode::None } else { BellMode::Visual };
        c.rep.approximated(&k("Bell"), "audible bell is not supported: visual or none");
    }
    if let Some(b) = get("Use Bright Bold").and_then(Val::as_bool) {
        prof.bold_is_bright = b;
        c.rep.converted(&k("Use Bright Bold"), b.to_string());
    }
    if let Some(m) = get("Minimum Contrast").and_then(Val::as_f64) {
        // 0..1 in iTerm2; WCAG ratio 1..21 here (linear interpolation).
        prof.minimum_contrast = (1.0 + m as f32 * 20.0).clamp(1.0, 21.0);
        if m > 0.0 {
            c.rep.approximated(&k("Minimum Contrast"), format!("{m} mapped linearly to ratio {:.1}", prof.minimum_contrast));
        }
    }
    if let Some(b) = get("Close Sessions On End").and_then(Val::as_bool) {
        prof.close_on_exit = if b { CloseOnExit::Always } else { CloseOnExit::Never };
        c.rep.converted(&k("Close Sessions On End"), b.to_string());
    }
    for key in ["Prompt Before Closing 2", "Prompt Before Closing"] {
        if get(key).is_some() {
            c.rep.unmapped(&k(key), "use general.confirm_close");
        }
    }

    let mut tb = ThemeBuilder::default();
    let mut tmp = super::Report::new("iterm2");
    iterm_colors(p, &mut tb, &mut tmp);
    for e in tmp.entries {
        c.rep.entries.push(super::Entry { key: k(&e.key), ..e });
    }

    let mut unknown: Vec<&str> = Vec::new();
    if let Some(items) = p.as_obj() {
        for (key, _) in items {
            if SILENT.contains(&key.as_str()) || key.ends_with(" Color") || key.ends_with(" Color (Light)") || key.ends_with(" Color (Dark)") {
                continue;
            }
            if let Some((_, why)) = NO_EQUIVALENT.iter().find(|(n, _)| n == key) {
                c.rep.unmapped(&k(key), *why);
            } else {
                unknown.push(key);
            }
        }
    }
    if !unknown.is_empty() {
        let shown: Vec<&str> = unknown.iter().take(6).copied().collect();
        c.rep.unmapped(
            &k("other keys"),
            format!("{} key(s) without equivalent ({}{})", unknown.len(), shown.join(", "), if unknown.len() > 6 { ", ..." } else { "" }),
        );
    }
    let window = match (get("Columns").and_then(Val::as_f64), get("Rows").and_then(Val::as_f64)) {
        (Some(co), Some(ro)) if co > 0.0 && ro > 0.0 => Some((co as u32, ro as u32)),
        _ => None,
    };
    (prof, tb, window)
}
