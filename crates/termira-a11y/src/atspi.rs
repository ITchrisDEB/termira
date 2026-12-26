//! AT-SPI objects for the terminal, as pure functions: a [`Snapshot`] of the application state and an incoming D-Bus call
//! go in, the reply comes out. The network part is in `server`. Interfaces: `org.a11y.atspi.Accessible`, `Application`,
//! `Component`, `Text`, and `Action` (tabs and menu entries), plus `org.freedesktop.DBus.Properties`, `Introspectable`, and `Peer`.
//! Role and state numbers come from `atspi-constants.h` (AT-SPI 2.62): APPLICATION 75, FRAME 23, TERMINAL 60;
//! ACTIVE 1, ENABLED 8, FOCUSABLE 11, FOCUSED 12, MULTI_LINE 17, OPAQUE 19, SENSITIVE 24, SHOWING 25, VISIBLE 30.
//! Code original to termira (MIT), based on the AT-SPI (D-Bus) specification; no code from another project.

use crate::dbus::message::Message;
use crate::dbus::types::{Type, Value};

pub const CACHE_PATH: &str = "/org/a11y/atspi/cache";
pub const ROOT_PATH: &str = "/org/a11y/atspi/accessible/root";
pub const FRAME_PATH: &str = "/org/a11y/atspi/accessible/frame";
const NULL_PATH: &str = "/org/a11y/atspi/null";

pub const ROLE_ALERT: u32 = 2;
pub const ROLE_CHECK_MENU_ITEM: u32 = 8;
pub const ROLE_DIALOG: u32 = 16;
pub const ROLE_FRAME: u32 = 23;
pub const ROLE_LABEL: u32 = 29;
pub const ROLE_LIST: u32 = 31;
pub const ROLE_LIST_ITEM: u32 = 32;
pub const ROLE_MENU: u32 = 33;
pub const ROLE_MENU_ITEM: u32 = 35;
pub const ROLE_PAGE_TAB: u32 = 37;
pub const ROLE_PAGE_TAB_LIST: u32 = 38;
pub const ROLE_PUSH_BUTTON: u32 = 43;
pub const ROLE_POPUP_MENU: u32 = 41;
pub const ROLE_SEPARATOR: u32 = 50;
pub const ROLE_STATUS_BAR: u32 = 54;
pub const ROLE_ENTRY: u32 = 79;
pub const ROLE_TERMINAL: u32 = 60;
pub const ROLE_APPLICATION: u32 = 75;

const ST_ACTIVE: u32 = 1;
const ST_CHECKED: u32 = 4;
const ST_ENABLED: u32 = 8;
const ST_EXPANDABLE: u32 = 9;
const ST_EXPANDED: u32 = 10;
const ST_FOCUSABLE: u32 = 11;
const ST_FOCUSED: u32 = 12;
const ST_MODAL: u32 = 16;
const ST_MULTI_LINE: u32 = 17;
const ST_OPAQUE: u32 = 19;
const ST_SELECTABLE: u32 = 22;
const ST_SELECTED: u32 = 23;
const ST_SENSITIVE: u32 = 24;
const ST_SHOWING: u32 = 25;
const ST_SINGLE_LINE: u32 = 26;
const ST_VISIBLE: u32 = 30;

const I_ACCESSIBLE: &str = "org.a11y.atspi.Accessible";
const I_APPLICATION: &str = "org.a11y.atspi.Application";
const I_ACTION: &str = "org.a11y.atspi.Action";
const I_COMPONENT: &str = "org.a11y.atspi.Component";
const I_TEXT: &str = "org.a11y.atspi.Text";
const I_CACHE: &str = "org.a11y.atspi.Cache";
const I_PROPS: &str = "org.freedesktop.DBus.Properties";
const I_INTRO: &str = "org.freedesktop.DBus.Introspectable";
const I_PEER: &str = "org.freedesktop.DBus.Peer";

/// A terminal (pane) of the active tab.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct PaneSnap {
    pub id: u64,
    pub name: String,
    /// Visible text, lines separated by `\n`.
    pub text: String,
    /// Caret position, in characters from the start of `text`.
    pub caret: usize,
    pub focused: bool,
    /// Text selection: character offsets in `text` (start, exclusive end), if there is one.
    pub selection: Option<(usize, usize)>,
    /// Index of the text line shown on the first row of the screen: the lines before it are scrollback.
    pub top_line: usize,
    /// Rectangle in pixels within the window: x, y, width, height.
    pub rect: (i32, i32, i32, i32),
}

/// What a drawn element of the interface is (tab bar, menus, lists, dialogs).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UiRole {
    TabList,
    Tab,
    /// A context menu or one of its submenus.
    Menu,
    MenuItem,
    /// A menu entry with a check mark (read-only, broadcast mode).
    CheckMenuItem,
    Separator,
    List,
    ListItem,
    /// A prompt that takes text (rename, group, search).
    Prompt,
    /// A confirmation or a message: read once when it appears.
    Alert,
    /// The status bar: a polite live region (its changes are read when the screen reader is idle).
    StatusBar,
    /// A clickable part of the status bar.
    PushButton,
}

impl UiRole {
    fn number(self) -> u32 {
        match self {
            UiRole::TabList => ROLE_PAGE_TAB_LIST,
            UiRole::Tab => ROLE_PAGE_TAB,
            UiRole::Menu => ROLE_POPUP_MENU,
            UiRole::MenuItem => ROLE_MENU_ITEM,
            UiRole::CheckMenuItem => ROLE_CHECK_MENU_ITEM,
            UiRole::Separator => ROLE_SEPARATOR,
            UiRole::List => ROLE_LIST,
            UiRole::ListItem => ROLE_LIST_ITEM,
            UiRole::Prompt => ROLE_DIALOG,
            UiRole::Alert => ROLE_ALERT,
            UiRole::StatusBar => ROLE_STATUS_BAR,
            UiRole::PushButton => ROLE_PUSH_BUTTON,
        }
    }

    fn name(self) -> &'static str {
        match self {
            UiRole::TabList => "page tab list",
            UiRole::Tab => "page tab",
            UiRole::Menu => "popup menu",
            UiRole::MenuItem => "menu item",
            UiRole::CheckMenuItem => "check menu item",
            UiRole::Separator => "separator",
            UiRole::List => "list",
            UiRole::ListItem => "list item",
            UiRole::Prompt => "dialog",
            UiRole::Alert => "alert",
            UiRole::StatusBar => "status bar",
            UiRole::PushButton => "push button",
        }
    }
}

/// A drawn element of the interface other than a terminal: a tab, an entry of the open menu or list, a dialog.
#[derive(Debug, Clone, PartialEq)]
pub struct UiNode {
    /// Stable for the lifetime of the element (the application derives it from what the element is).
    pub id: u64,
    /// Parent element; `None`: a child of the window.
    pub parent: Option<u64>,
    pub role: UiRole,
    pub name: String,
    /// Extra text read after the name (shortcut, details, what a prompt contains).
    pub description: String,
    pub selected: bool,
    pub checked: bool,
    /// A menu entry that opens a submenu: `Some(open)`.
    pub expanded: Option<bool>,
    pub focused: bool,
    /// The element has a default action (click a tab, choose a menu entry).
    pub activatable: bool,
    /// Rectangle in pixels within the window: x, y, width, height.
    pub rect: (i32, i32, i32, i32),
}

/// A screen reader's request to the application (the server does not modify anything itself).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Request {
    /// `Component.GrabFocus`: give focus to this pane.
    Focus(u64),
    /// `Text.AddSelection` / `SetSelection`: select `start..end` (character offsets).
    Select { pane: u64, start: usize, end: usize },
    /// `Text.RemoveSelection`: clear the selection.
    ClearSelection(u64),
    /// `Action.DoAction` on a drawn element (tab, menu entry, list entry).
    Activate(u64),
}

/// The request a method call expresses, if it expresses one (pure function, tested).
pub fn request_of(s: &Snapshot, call: &Message) -> Option<Request> {
    if let Some(Obj::Ui(i)) = resolve(s, call.path.as_deref()?) {
        return match (call.interface.as_deref()?, call.member.as_deref()?) {
            (I_ACTION, "DoAction") if s.ui[i].activatable && call.body.first().and_then(Value::as_i32) == Some(0) => Some(Request::Activate(s.ui[i].id)),
            _ => None,
        };
    }
    let Some(Obj::Pane(i)) = resolve(s, call.path.as_deref()?) else { return None };
    let id = s.panes[i].id;
    let n = |k: usize| call.body.get(k).and_then(Value::as_i32).filter(|v| *v >= 0).map(|v| v as usize);
    match (call.interface.as_deref()?, call.member.as_deref()?) {
        (I_COMPONENT, "GrabFocus") => Some(Request::Focus(id)),
        (I_TEXT, "AddSelection") => {
            let (a, b) = (n(0)?, n(1)?);
            Some(Request::Select { pane: id, start: a.min(b), end: a.max(b) })
        }
        (I_TEXT, "SetSelection") => {
            let (a, b) = (n(1)?, n(2)?);
            Some(Request::Select { pane: id, start: a.min(b), end: a.max(b) })
        }
        (I_TEXT, "RemoveSelection") => Some(Request::ClearSelection(id)),
        _ => None,
    }
}

/// Application state as seen by the screen reader.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Snapshot {
    pub app_name: String,
    pub version: String,
    pub window_title: String,
    pub window_active: bool,
    pub window: (i32, i32, i32, i32),
    /// Cell size in pixels (width, height).
    pub cell: (i32, i32),
    pub panes: Vec<PaneSnap>,
    /// The drawn interface: tab bar, open menu or list, dialogs.
    pub ui: Vec<UiNode>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Obj {
    Root,
    Frame,
    Pane(usize),
    /// Index into `Snapshot::ui`.
    Ui(usize),
}

pub fn pane_path(id: u64) -> String {
    format!("/org/a11y/atspi/accessible/terminal_{id}")
}

pub fn ui_path(id: u64) -> String {
    format!("/org/a11y/atspi/accessible/ui_{id}")
}

fn resolve(s: &Snapshot, path: &str) -> Option<Obj> {
    if path == ROOT_PATH {
        return Some(Obj::Root);
    }
    if path == FRAME_PATH {
        return Some(Obj::Frame);
    }
    if let Some(id) = path.strip_prefix("/org/a11y/atspi/accessible/ui_") {
        let id: u64 = id.parse().ok()?;
        return s.ui.iter().position(|u| u.id == id).map(Obj::Ui);
    }
    let id: u64 = path.strip_prefix("/org/a11y/atspi/accessible/terminal_")?.parse().ok()?;
    s.panes.iter().position(|p| p.id == id).map(Obj::Pane)
}

fn path_of(s: &Snapshot, o: Obj) -> String {
    match o {
        Obj::Root => ROOT_PATH.into(),
        Obj::Frame => FRAME_PATH.into(),
        Obj::Pane(i) => pane_path(s.panes[i].id),
        Obj::Ui(i) => ui_path(s.ui[i].id),
    }
}

fn interfaces(s: &Snapshot, o: Obj) -> &'static [&'static str] {
    match o {
        Obj::Root => &[I_ACCESSIBLE, I_APPLICATION],
        Obj::Frame => &[I_ACCESSIBLE, I_COMPONENT],
        Obj::Pane(_) => &[I_ACCESSIBLE, I_COMPONENT, I_TEXT],
        Obj::Ui(i) if s.ui[i].activatable => &[I_ACCESSIBLE, I_ACTION, I_COMPONENT],
        Obj::Ui(_) => &[I_ACCESSIBLE, I_COMPONENT],
    }
}

fn role(s: &Snapshot, o: Obj) -> u32 {
    match o {
        Obj::Root => ROLE_APPLICATION,
        Obj::Frame => ROLE_FRAME,
        Obj::Pane(_) => ROLE_TERMINAL,
        Obj::Ui(i) => s.ui[i].role.number(),
    }
}

fn role_name(s: &Snapshot, o: Obj) -> &'static str {
    match o {
        Obj::Root => "application",
        Obj::Frame => "frame",
        Obj::Pane(_) => "terminal",
        Obj::Ui(i) => s.ui[i].role.name(),
    }
}

fn states(s: &Snapshot, o: Obj) -> u64 {
    let bit = |n: u32| 1u64 << n;
    let mut m = bit(ST_ENABLED) | bit(ST_SENSITIVE) | bit(ST_VISIBLE) | bit(ST_SHOWING);
    match o {
        Obj::Root => {}
        Obj::Frame => {
            m |= bit(ST_OPAQUE);
            if s.window_active {
                m |= bit(ST_ACTIVE);
            }
        }
        Obj::Pane(i) => {
            m |= bit(ST_FOCUSABLE) | bit(ST_MULTI_LINE) | bit(ST_OPAQUE);
            if s.panes[i].focused && s.window_active {
                m |= bit(ST_FOCUSED);
            }
        }
        Obj::Ui(i) => {
            let u = &s.ui[i];
            m |= bit(ST_OPAQUE);
            match u.role {
                UiRole::Tab | UiRole::MenuItem | UiRole::CheckMenuItem | UiRole::ListItem => m |= bit(ST_SELECTABLE),
                UiRole::Prompt => m |= bit(ST_MODAL) | bit(ST_SINGLE_LINE),
                UiRole::Alert => m |= bit(ST_MODAL),
                _ => {}
            }
            if u.selected {
                m |= bit(ST_SELECTED);
            }
            if u.checked {
                m |= bit(ST_CHECKED);
            }
            if let Some(open) = u.expanded {
                m |= bit(ST_EXPANDABLE);
                if open {
                    m |= bit(ST_EXPANDED);
                }
            }
            if u.focused && s.window_active {
                m |= bit(ST_FOCUSED);
            }
            if u.activatable || u.role == UiRole::Prompt {
                m |= bit(ST_FOCUSABLE);
            }
        }
    }
    m
}

fn rect_of(s: &Snapshot, o: Obj) -> (i32, i32, i32, i32) {
    match o {
        Obj::Root => (0, 0, 0, 0),
        Obj::Frame => s.window,
        Obj::Pane(i) => s.panes[i].rect,
        Obj::Ui(i) => s.ui[i].rect,
    }
}

fn name_of(s: &Snapshot, o: Obj) -> String {
    match o {
        Obj::Root => s.app_name.clone(),
        Obj::Frame => s.window_title.clone(),
        Obj::Pane(i) => s.panes[i].name.clone(),
        Obj::Ui(i) => s.ui[i].name.clone(),
    }
}

fn children(s: &Snapshot, o: Obj) -> Vec<Obj> {
    match o {
        Obj::Root => vec![Obj::Frame],
        Obj::Frame => (0..s.panes.len()).map(Obj::Pane).chain(s.ui.iter().enumerate().filter(|(_, u)| u.parent.is_none()).map(|(i, _)| Obj::Ui(i))).collect(),
        Obj::Pane(_) => vec![],
        Obj::Ui(i) => s.ui.iter().enumerate().filter(|(_, u)| u.parent == Some(s.ui[i].id)).map(|(k, _)| Obj::Ui(k)).collect(),
    }
}

/// Index of `o` among the children of its parent.
fn index_in_parent(s: &Snapshot, o: Obj) -> i32 {
    match o {
        Obj::Root => -1,
        Obj::Frame => 0,
        Obj::Pane(i) => i as i32,
        Obj::Ui(i) => {
            let parent = match s.ui[i].parent.and_then(|p| s.ui.iter().position(|u| u.id == p)) {
                Some(pi) => Obj::Ui(pi),
                None => Obj::Frame,
            };
            children(s, parent).iter().position(|c| *c == o).map_or(-1, |n| n as i32)
        }
    }
}

// --- D-Bus values ---

fn oref(unique: &str, path: &str) -> Value {
    Value::obj_ref(unique, path)
}
fn null_ref() -> Value {
    Value::obj_ref("", NULL_PATH)
}
fn refs(unique: &str, paths: Vec<String>) -> Value {
    Value::Array(Type::Struct(vec![Type::Str, Type::ObjectPath]), paths.iter().map(|p| oref(unique, p)).collect())
}
fn dict_sv(items: Vec<(&str, Value)>) -> Value {
    Value::Array(
        Type::Dict(Box::new(Type::Str), Box::new(Type::Variant)),
        items.into_iter().map(|(k, v)| Value::DictEntry(Box::new(Value::Str(k.into())), Box::new(Value::variant(v)))).collect(),
    )
}
fn rect_val(r: (i32, i32, i32, i32)) -> Value {
    Value::Struct(vec![Value::I32(r.0), Value::I32(r.1), Value::I32(r.2), Value::I32(r.3)])
}

fn parent_ref(s: &Snapshot, unique: &str, registry: &(String, String), o: Obj) -> Value {
    match o {
        Obj::Root => {
            if registry.0.is_empty() {
                null_ref()
            } else {
                oref(&registry.0, &registry.1)
            }
        }
        Obj::Frame => oref(unique, ROOT_PATH),
        Obj::Pane(_) => oref(unique, FRAME_PATH),
        Obj::Ui(i) => match s.ui[i].parent.and_then(|p| s.ui.iter().find(|u| u.id == p)) {
            Some(p) => oref(unique, &ui_path(p.id)),
            None => oref(unique, FRAME_PATH),
        },
    }
}

// --- text ---

/// Splits `text` into lines with their starting offset (in characters).
fn lines_of(text: &str) -> Vec<(usize, String)> {
    let mut out = Vec::new();
    let mut start = 0;
    for l in text.split('\n') {
        out.push((start, l.to_string()));
        start += l.chars().count() + 1;
    }
    out
}

fn char_count(text: &str) -> i32 {
    text.chars().count() as i32
}

fn slice_chars(text: &str, a: i32, b: i32) -> String {
    let n = char_count(text);
    let a = a.clamp(0, n);
    let b = if b < 0 { n } else { b.clamp(0, n) };
    if b <= a {
        return String::new();
    }
    text.chars().skip(a as usize).take((b - a) as usize).collect()
}

/// Text around `off` for an AT-SPI granularity (0 character, 1 word, 2 sentence, 3 line, 4 paragraph): (text, start, end).
pub fn string_at(text: &str, off: i32, granularity: u32) -> (String, i32, i32) {
    let n = char_count(text);
    let off = off.clamp(0, n);
    match granularity {
        0 => {
            let end = (off + 1).min(n);
            (slice_chars(text, off, end), off, end)
        }
        1 => {
            let chars: Vec<char> = text.chars().collect();
            let word = |c: char| !c.is_whitespace();
            let mut a = off as usize;
            let mut b = off as usize;
            if a < chars.len() && word(chars[a]) {
                while a > 0 && word(chars[a - 1]) {
                    a -= 1;
                }
                while b < chars.len() && word(chars[b]) {
                    b += 1;
                }
            } else {
                b = (a + 1).min(chars.len());
            }
            (chars[a..b].iter().collect(), a as i32, b as i32)
        }
        _ => {
            // Sentence, line, and paragraph: the terminal line.
            for (start, l) in lines_of(text).into_iter().rev() {
                if off as usize >= start {
                    let end = start + l.chars().count();
                    return (l, start as i32, end as i32);
                }
            }
            (String::new(), 0, 0)
        }
    }
}

/// The unit (same granularity as [`string_at`]) just before the one containing `off`; empty at the start.
pub fn text_before(text: &str, off: i32, granularity: u32) -> (String, i32, i32) {
    let (_, a, _) = string_at(text, off, granularity);
    if a <= 0 { (String::new(), 0, 0) } else { string_at(text, a - 1, granularity) }
}

/// The unit just after the one containing `off` (a line unit skips the `\n` that ends it); empty at the end.
pub fn text_after(text: &str, off: i32, granularity: u32) -> (String, i32, i32) {
    let n = char_count(text);
    let (_, _, b) = string_at(text, off, granularity);
    let next = if granularity >= 2 { b + 1 } else { b };
    if (granularity >= 2 && next > n) || (granularity < 2 && next >= n) { (String::new(), n, n) } else { string_at(text, next, granularity) }
}

/// (line, column) of an offset.
fn line_col(text: &str, off: i32) -> (i32, i32) {
    let mut line = 0;
    let mut col = 0;
    for (i, c) in text.chars().enumerate() {
        if i as i32 >= off {
            break;
        }
        if c == '\n' {
            line += 1;
            col = 0;
        } else {
            col += 1;
        }
    }
    (line, col)
}

fn char_extents(s: &Snapshot, i: usize, off: i32) -> (i32, i32, i32, i32) {
    let p = &s.panes[i];
    let (l, c) = line_col(&p.text, off);
    // Scrollback lines lie above the pane (negative `y`), as in a scrolled view.
    let l = l - p.top_line as i32;
    (p.rect.0 + c * s.cell.0, p.rect.1 + l * s.cell.1, s.cell.0, s.cell.1)
}

fn offset_at(s: &Snapshot, i: usize, x: i32, y: i32) -> i32 {
    let p = &s.panes[i];
    if s.cell.0 <= 0 || s.cell.1 <= 0 {
        return -1;
    }
    let (rx, ry) = (x - p.rect.0, y - p.rect.1);
    if rx < 0 || ry < 0 || rx >= p.rect.2 || ry >= p.rect.3 {
        return -1;
    }
    let (line, col) = (ry / s.cell.1 + p.top_line as i32, rx / s.cell.0);
    for (l, (start, text)) in lines_of(&p.text).into_iter().enumerate() {
        if l as i32 == line {
            return start as i32 + col.min(text.chars().count() as i32);
        }
    }
    -1
}

// --- properties ---

fn property(s: &Snapshot, unique: &str, registry: &(String, String), o: Obj, iface: &str, name: &str) -> Option<Value> {
    match (iface, name) {
        (I_ACCESSIBLE, "Name") => Some(Value::Str(name_of(s, o))),
        (I_ACCESSIBLE, "Description") => Some(Value::Str(match o {
            Obj::Ui(i) => s.ui[i].description.clone(),
            _ => String::new(),
        })),
        (I_ACCESSIBLE, "Parent") => Some(parent_ref(s, unique, registry, o)),
        (I_ACCESSIBLE, "ChildCount") => Some(Value::I32(children(s, o).len() as i32)),
        (I_ACCESSIBLE, "Locale") => Some(Value::Str(String::new())),
        (I_ACCESSIBLE, "AccessibleId") => Some(Value::Str(String::new())),
        (I_APPLICATION, "ToolkitName") if o == Obj::Root => Some(Value::Str("termira".into())),
        (I_APPLICATION, "Version") if o == Obj::Root => Some(Value::Str(s.version.clone())),
        (I_APPLICATION, "AtspiVersion") if o == Obj::Root => Some(Value::Str("2.1".into())),
        (I_APPLICATION, "Id") if o == Obj::Root => Some(Value::I32(0)),
        (I_TEXT, "CharacterCount") => match o {
            Obj::Pane(i) => Some(Value::I32(char_count(&s.panes[i].text))),
            _ => None,
        },
        (I_TEXT, "CaretOffset") => match o {
            Obj::Pane(i) => Some(Value::I32(s.panes[i].caret as i32)),
            _ => None,
        },
        _ => None,
    }
}

const PROPS: &[(&str, &[&str])] = &[
    (I_ACCESSIBLE, &["Name", "Description", "Parent", "ChildCount", "Locale", "AccessibleId"]),
    (I_APPLICATION, &["ToolkitName", "Version", "AtspiVersion", "Id"]),
    (I_TEXT, &["CharacterCount", "CaretOffset"]),
];

fn introspect(s: &Snapshot, o: Obj) -> String {
    let mut x = String::from("<!DOCTYPE node PUBLIC \"-//freedesktop//DTD D-BUS Object Introspection 1.0//EN\" \"http://www.freedesktop.org/standards/dbus/1.0/introspect.dtd\">\n<node>\n");
    for i in interfaces(s, o).iter().chain([I_PROPS, I_INTRO, I_PEER].iter()) {
        x.push_str(&format!("  <interface name=\"{i}\"/>\n"));
    }
    for c in children(s, o) {
        let p = path_of(s, c);
        x.push_str(&format!("  <node name=\"{}\"/>\n", p.rsplit('/').next().unwrap_or("")));
    }
    x.push_str("</node>\n");
    x
}

/// `org.a11y.atspi.Cache.GetItems`: every object at once, `a((so)(so)(so)iiassusau)` (libatspi uses this for its cache).
fn cache_items(s: &Snapshot, unique: &str, registry: &(String, String)) -> Value {
    let mut all = vec![Obj::Root, Obj::Frame];
    all.extend((0..s.panes.len()).map(Obj::Pane));
    all.extend((0..s.ui.len()).map(Obj::Ui));
    let item_ty = Type::Struct(vec![
        Type::Struct(vec![Type::Str, Type::ObjectPath]),
        Type::Struct(vec![Type::Str, Type::ObjectPath]),
        Type::Struct(vec![Type::Str, Type::ObjectPath]),
        Type::I32,
        Type::I32,
        Type::Array(Box::new(Type::Str)),
        Type::Str,
        Type::U32,
        Type::Str,
        Type::Array(Box::new(Type::U32)),
    ]);
    let items = all
        .into_iter()
        .map(|o| {
            let m = states(s, o);
            let idx = index_in_parent(s, o);
            let mut ifaces: Vec<&str> = interfaces(s, o).to_vec();
            ifaces.sort();
            Value::Struct(vec![
                oref(unique, &path_of(s, o)),
                oref(unique, ROOT_PATH),
                parent_ref(s, unique, registry, o),
                Value::I32(idx),
                Value::I32(children(s, o).len() as i32),
                Value::str_array(&ifaces),
                Value::Str(name_of(s, o)),
                Value::U32(role(s, o)),
                Value::Str(String::new()),
                Value::Array(Type::U32, vec![Value::U32(m as u32), Value::U32((m >> 32) as u32)]),
            ])
        })
        .collect();
    Value::Array(item_ty, items)
}

fn err_reply(call: &Message, name: &str, text: &str) -> Message {
    Message::error_reply(call, name, text)
}

/// Replies to a method call. `unique`: our name on the a11y bus; `registry`: parent of the root (reply to `Embed`).
/// `None`: the call is not for us (neither the path nor the interface is known): the caller will return the standard error.
pub fn dispatch(s: &Snapshot, unique: &str, registry: &(String, String), call: &Message) -> Message {
    let path = call.path.as_deref().unwrap_or("");
    let iface = call.interface.as_deref().unwrap_or("");
    let member = call.member.as_deref().unwrap_or("");
    if path == CACHE_PATH {
        return match (iface, member) {
            (I_CACHE, "GetItems") => Message::method_return(call, vec![cache_items(s, unique, registry)]),
            (I_PEER, "Ping") => Message::method_return(call, vec![]),
            _ => err_reply(call, "org.freedesktop.DBus.Error.UnknownMethod", &format!("{iface}.{member} does not exist on {path}")),
        };
    }
    let Some(o) = resolve(s, path) else {
        return err_reply(call, "org.freedesktop.DBus.Error.UnknownObject", &format!("no object {path}"));
    };
    let ret = |v: Vec<Value>| Message::method_return(call, v);
    let int = |i: usize| call.body.get(i).and_then(Value::as_i32);
    let uint = |i: usize| call.body.get(i).and_then(Value::as_u32);
    let bad = || err_reply(call, "org.freedesktop.DBus.Error.InvalidArgs", "invalid arguments");
    let pane = if let Obj::Pane(i) = o { Some(i) } else { None };

    match (iface, member) {
        (I_PEER, "Ping") => ret(vec![]),
        (I_INTRO, "Introspect") => ret(vec![Value::Str(introspect(s, o))]),
        (I_PROPS, "Get") => {
            let (Some(i), Some(n)) = (call.body.first().and_then(Value::as_str), call.body.get(1).and_then(Value::as_str)) else { return bad() };
            match property(s, unique, registry, o, i, n) {
                Some(v) => ret(vec![Value::variant(v)]),
                None => err_reply(call, "org.freedesktop.DBus.Error.UnknownProperty", &format!("{i}.{n}")),
            }
        }
        (I_PROPS, "GetAll") => {
            let Some(i) = call.body.first().and_then(Value::as_str) else { return bad() };
            let names = PROPS.iter().find(|(n, _)| *n == i).map(|(_, p)| *p).unwrap_or(&[]);
            let items = names.iter().filter_map(|n| property(s, unique, registry, o, i, n).map(|v| (*n, v))).collect();
            ret(vec![dict_sv(items)])
        }
        (I_PROPS, "Set") => err_reply(call, "org.freedesktop.DBus.Error.PropertyReadOnly", "read-only"),

        (I_ACCESSIBLE, "GetChildAtIndex") => {
            let Some(i) = int(0) else { return bad() };
            match children(s, o).get(i.max(0) as usize).filter(|_| i >= 0) {
                Some(c) => ret(vec![oref(unique, &path_of(s, *c))]),
                None => err_reply(call, "org.freedesktop.DBus.Error.InvalidArgs", "index out of bounds"),
            }
        }
        (I_ACCESSIBLE, "GetChildren") => ret(vec![refs(unique, children(s, o).into_iter().map(|c| path_of(s, c)).collect())]),
        (I_ACCESSIBLE, "GetIndexInParent") => {
            ret(vec![Value::I32(index_in_parent(s, o))])
        }
        (I_ACCESSIBLE, "GetRelationSet") => ret(vec![Value::Array(Type::Struct(vec![Type::U32, Type::Array(Box::new(Type::Struct(vec![Type::Str, Type::ObjectPath])))]), vec![])]),
        (I_ACCESSIBLE, "GetRole") => ret(vec![Value::U32(role(s, o))]),
        (I_ACCESSIBLE, "GetRoleName") | (I_ACCESSIBLE, "GetLocalizedRoleName") => ret(vec![Value::Str(role_name(s, o).into())]),
        (I_ACCESSIBLE, "GetState") => {
            let m = states(s, o);
            ret(vec![Value::Array(Type::U32, vec![Value::U32(m as u32), Value::U32((m >> 32) as u32)])])
        }
        (I_ACCESSIBLE, "GetAttributes") => {
            // The status bar is a polite live region: its text changes are read without interrupting.
            let live = matches!(o, Obj::Ui(i) if s.ui[i].role == UiRole::StatusBar);
            let attrs = if live { vec![("live", "polite"), ("container-live", "polite")] } else { vec![] };
            let items = attrs.into_iter().map(|(k, v)| Value::DictEntry(Box::new(Value::Str(k.into())), Box::new(Value::Str(v.into())))).collect();
            ret(vec![Value::Array(Type::Dict(Box::new(Type::Str), Box::new(Type::Str)), items)])
        }
        (I_ACCESSIBLE, "GetApplication") => ret(vec![oref(unique, ROOT_PATH)]),
        (I_ACCESSIBLE, "GetInterfaces") => {
            let mut v: Vec<&str> = interfaces(s, o).to_vec();
            v.sort();
            ret(vec![Value::str_array(&v)])
        }

        (I_APPLICATION, "GetLocale") if o == Obj::Root => ret(vec![Value::Str(String::new())]),
        (I_APPLICATION, "GetApplicationBusAddress") if o == Obj::Root => ret(vec![Value::Str(String::new())]),

        (I_COMPONENT, "GetExtents") => ret(vec![rect_val(rect_of(s, o))]),
        (I_COMPONENT, "GetPosition") => {
            let r = rect_of(s, o);
            ret(vec![Value::I32(r.0), Value::I32(r.1)])
        }
        (I_COMPONENT, "GetSize") => {
            let r = rect_of(s, o);
            ret(vec![Value::I32(r.2), Value::I32(r.3)])
        }
        (I_COMPONENT, "Contains") => {
            let (Some(x), Some(y)) = (int(0), int(1)) else { return bad() };
            let r = rect_of(s, o);
            ret(vec![Value::Bool(x >= r.0 && y >= r.1 && x < r.0 + r.2 && y < r.1 + r.3)])
        }
        (I_COMPONENT, "GetAccessibleAtPoint") => {
            let (Some(x), Some(y)) = (int(0), int(1)) else { return bad() };
            let hit = children(s, o).into_iter().find(|c| {
                let r = rect_of(s, *c);
                x >= r.0 && y >= r.1 && x < r.0 + r.2 && y < r.1 + r.3
            });
            ret(vec![match hit {
                Some(c) => oref(unique, &path_of(s, c)),
                None => null_ref(),
            }])
        }
        (I_COMPONENT, "GetLayer") => ret(vec![Value::U32(if o == Obj::Frame { 7 } else { 3 })]),
        (I_COMPONENT, "GetMDIZOrder") => ret(vec![Value::I16(0)]),
        (I_COMPONENT, "GetAlpha") => ret(vec![Value::F64(1.0)]),
        (I_COMPONENT, "GrabFocus") => ret(vec![Value::Bool(pane.is_some())]),

        // Action: one default action on tabs and menu or list entries; the doing goes through the request queue.
        (I_ACTION, _) if !interfaces(s, o).contains(&I_ACTION) => err_reply(call, "org.freedesktop.DBus.Error.UnknownMethod", &format!("{iface}.{member} does not exist on {path}")),
        (I_ACTION, "GetNActions") => ret(vec![Value::I32(matches!(o, Obj::Ui(i) if s.ui[i].activatable) as i32)]),
        (I_ACTION, "GetName") | (I_ACTION, "GetLocalizedName") => match (o, int(0)) {
            (Obj::Ui(i), Some(0)) if s.ui[i].activatable => ret(vec![Value::Str("click".into())]),
            _ => bad(),
        },
        (I_ACTION, "GetDescription") | (I_ACTION, "GetKeyBinding") => match (o, int(0)) {
            (Obj::Ui(i), Some(0)) if s.ui[i].activatable => ret(vec![Value::Str(String::new())]),
            _ => bad(),
        },
        (I_ACTION, "DoAction") => ret(vec![Value::Bool(matches!((o, int(0)), (Obj::Ui(i), Some(0)) if s.ui[i].activatable))]),

        (I_TEXT, "GetText") => {
            let (Some(i), Some(a), Some(b)) = (pane, int(0), int(1)) else { return bad() };
            ret(vec![Value::Str(slice_chars(&s.panes[i].text, a, b))])
        }
        (I_TEXT, "GetCharacterAtOffset") => {
            let (Some(i), Some(off)) = (pane, int(0)) else { return bad() };
            let c = s.panes[i].text.chars().nth(off.max(0) as usize).filter(|_| off >= 0).map(|c| c as i32).unwrap_or(-1);
            ret(vec![Value::I32(c)])
        }
        (I_TEXT, "GetStringAtOffset") | (I_TEXT, "GetTextAtOffset") | (I_TEXT, "GetTextBeforeOffset") | (I_TEXT, "GetTextAfterOffset") => {
            let (Some(i), Some(off), Some(g)) = (pane, int(0), uint(1)) else { return bad() };
            // The legacy methods take a boundary type: 0 character, 1/2 word, 3/4 sentence, 5 line; map it back to the granularity.
            let g = if member == "GetStringAtOffset" {
                g
            } else {
                match g {
                    0 => 0,
                    1 | 2 => 1,
                    3 | 4 => 2,
                    _ => 3,
                }
            };
            let (t, a, b) = match member {
                "GetTextBeforeOffset" => text_before(&s.panes[i].text, off, g),
                "GetTextAfterOffset" => text_after(&s.panes[i].text, off, g),
                _ => string_at(&s.panes[i].text, off, g),
            };
            ret(vec![Value::Str(t), Value::I32(a), Value::I32(b)])
        }
        (I_TEXT, "SetCaretOffset") => ret(vec![Value::Bool(false)]),
        (I_TEXT, "GetNSelections") => {
            let Some(i) = pane else { return bad() };
            ret(vec![Value::I32(s.panes[i].selection.is_some() as i32)])
        }
        (I_TEXT, "GetSelection") => {
            let (Some(i), Some(n)) = (pane, int(0)) else { return bad() };
            match s.panes[i].selection {
                Some((a, b)) if n == 0 => ret(vec![Value::I32(a as i32), Value::I32(b as i32)]),
                _ => err_reply(call, "org.freedesktop.DBus.Error.InvalidArgs", "no selection"),
            }
        }
        // Writes (selection, focus) go through the server's request queue: the reply only says the request was understood.
        (I_TEXT, "AddSelection") | (I_TEXT, "SetSelection") | (I_TEXT, "RemoveSelection") => ret(vec![Value::Bool(pane.is_some())]),
        (I_TEXT, "GetOffsetAtPoint") => {
            let (Some(i), Some(x), Some(y)) = (pane, int(0), int(1)) else { return bad() };
            ret(vec![Value::I32(offset_at(s, i, x, y))])
        }
        (I_TEXT, "GetCharacterExtents") => {
            let (Some(i), Some(off)) = (pane, int(0)) else { return bad() };
            let r = char_extents(s, i, off);
            ret(vec![Value::I32(r.0), Value::I32(r.1), Value::I32(r.2), Value::I32(r.3)])
        }
        (I_TEXT, "GetDefaultAttributes") => ret(vec![Value::Array(Type::Dict(Box::new(Type::Str), Box::new(Type::Str)), vec![])]),
        _ => err_reply(call, "org.freedesktop.DBus.Error.UnknownMethod", &format!("{iface}.{member} does not exist on {path}")),
    }
}

/// `Object:Announcement` signal (AT-SPI 2.46+): `text` is spoken at once, assertively (detail1 = 2 =
/// `ATSPI_LIVE_ASSERTIVE`), on the pane `pane`. Used for `OSC 200/201/202` with a `Pt`.
pub fn announcement_event(pane: u64, text: &str) -> (String, &'static str, &'static str, Vec<Value>) {
    let body = vec![Value::Str(String::new()), Value::I32(2), Value::I32(0), Value::variant(Value::Str(text.into())), dict_sv(vec![])];
    (pane_path(pane), "org.a11y.atspi.Event.Object", "Announcement", body)
}

/// Events to emit when the state changes: (path, interface, member, body).
pub fn diff_events(old: &Snapshot, new: &Snapshot, unique: &str) -> Vec<(String, &'static str, &'static str, Vec<Value>)> {
    const OBJ: &str = "org.a11y.atspi.Event.Object";
    let mut out = Vec::new();
    let ev = |kind: &str, d1: i32, d2: i32, any: Value| vec![Value::Str(kind.into()), Value::I32(d1), Value::I32(d2), Value::variant(any), dict_sv(vec![])];
    // Panes opened or closed: `ChildrenChanged` on the window (detail 1 = index, any_data = child reference).
    for (i, p) in new.panes.iter().enumerate() {
        if !old.panes.iter().any(|q| q.id == p.id) {
            out.push((FRAME_PATH.into(), OBJ, "ChildrenChanged", ev("add", i as i32, 0, Value::obj_ref(unique, &pane_path(p.id)))));
        }
    }
    for (i, q) in old.panes.iter().enumerate() {
        if !new.panes.iter().any(|p| p.id == q.id) {
            out.push((FRAME_PATH.into(), OBJ, "ChildrenChanged", ev("remove", i as i32, 0, Value::obj_ref(unique, &pane_path(q.id)))));
        }
    }
    // Drawn elements (tabs, menu and list entries, dialogs) appear and disappear under their parent.
    let parent_path = |s: &Snapshot, u: &UiNode| u.parent.filter(|p| s.ui.iter().any(|x| x.id == *p)).map_or_else(|| FRAME_PATH.to_string(), ui_path);
    for (i, u) in new.ui.iter().enumerate() {
        if !old.ui.iter().any(|q| q.id == u.id) {
            out.push((parent_path(new, u), OBJ, "ChildrenChanged", ev("add", index_in_parent(new, Obj::Ui(i)), 0, Value::obj_ref(unique, &ui_path(u.id)))));
        }
    }
    for (i, q) in old.ui.iter().enumerate() {
        if !new.ui.iter().any(|u| u.id == q.id) {
            out.push((parent_path(old, q), OBJ, "ChildrenChanged", ev("remove", index_in_parent(old, Obj::Ui(i)), 0, Value::obj_ref(unique, &ui_path(q.id)))));
        }
    }
    for u in &new.ui {
        let Some(o) = old.ui.iter().find(|q| q.id == u.id) else { continue };
        let path = ui_path(u.id);
        for (name, was, now) in [("selected", o.selected, u.selected), ("checked", o.checked, u.checked), ("focused", o.focused && old.window_active, u.focused && new.window_active), ("expanded", o.expanded == Some(true), u.expanded == Some(true))] {
            if was != now {
                out.push((path.clone(), OBJ, "StateChanged", ev(name, now as i32, 0, Value::I32(0))));
            }
        }
        if o.name != u.name {
            out.push((path, OBJ, "PropertyChange", ev("accessible-name", 0, 0, Value::Str(u.name.clone()))));
        }
    }
    for (i, p) in new.panes.iter().enumerate() {
        let path = pane_path(p.id);
        let Some(o) = old.panes.iter().find(|q| q.id == p.id) else { continue };
        if o.text != p.text {
            let (a, b): (Vec<char>, Vec<char>) = (o.text.chars().collect(), p.text.chars().collect());
            let pre = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
            let suf = a[pre..].iter().rev().zip(b[pre..].iter().rev()).take_while(|(x, y)| x == y).count();
            let (del, ins) = (&a[pre..a.len() - suf], &b[pre..b.len() - suf]);
            if !del.is_empty() {
                out.push((path.clone(), OBJ, "TextChanged", ev("delete", pre as i32, del.len() as i32, Value::Str(del.iter().collect()))));
            }
            if !ins.is_empty() {
                out.push((path.clone(), OBJ, "TextChanged", ev("insert", pre as i32, ins.len() as i32, Value::Str(ins.iter().collect()))));
            }
        }
        if o.caret != p.caret || o.text != p.text {
            out.push((path.clone(), OBJ, "TextCaretMoved", ev("", p.caret as i32, 0, Value::I32(0))));
        }
        let (of, nf) = (o.focused && old.window_active, p.focused && new.window_active);
        if of != nf {
            out.push((path.clone(), OBJ, "StateChanged", ev("focused", nf as i32, 0, Value::I32(0))));
        }
        let _ = i;
    }
    if old.window_active != new.window_active {
        out.push((FRAME_PATH.into(), OBJ, "StateChanged", ev("active", new.window_active as i32, 0, Value::I32(0))));
    }
    if old.window_title != new.window_title {
        out.push((FRAME_PATH.into(), OBJ, "PropertyChange", ev("accessible-name", 0, 0, Value::Str(new.window_title.clone()))));
    }
    out
}

#[cfg(test)]
mod tests;
