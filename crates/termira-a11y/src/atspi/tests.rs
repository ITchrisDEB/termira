use super::*;
use crate::dbus::message::Kind;

fn snap() -> Snapshot {
    Snapshot {
        app_name: "termira".into(),
        version: "0.1".into(),
        window_title: "bash".into(),
        window_active: true,
        window: (0, 0, 800, 600),
        cell: (10, 20),
        panes: vec![
            PaneSnap { id: 7, name: "bash".into(), text: "hello world\nsecond line".into(), caret: 5, focused: true, selection: None, top_line: 0, rect: (0, 40, 400, 200) },
            PaneSnap { id: 9, name: "htop".into(), text: "x".into(), caret: 0, focused: false, selection: None, top_line: 0, rect: (400, 40, 400, 200) },
        ],
        ui: vec![],
    }
}

fn call(path: &str, iface: &str, member: &str, body: Vec<Value>) -> Message {
    let mut m = Message::method_call(Some(":1.5"), path, Some(iface), member, body);
    m.serial = 3;
    m.sender = Some(":1.99".into());
    m
}

fn ask(s: &Snapshot, path: &str, iface: &str, member: &str, body: Vec<Value>) -> Message {
    dispatch(s, ":1.5", &("org.a11y.atspi.Registry".to_string(), "/root".to_string()), &call(path, iface, member, body))
}

const A: &str = "org.a11y.atspi.Accessible";
const T: &str = "org.a11y.atspi.Text";
const C: &str = "org.a11y.atspi.Component";

#[test]
fn roles_et_noms() {
    let s = snap();
    assert_eq!(ask(&s, ROOT_PATH, A, "GetRole", vec![]).body, vec![Value::U32(75)]);
    assert_eq!(ask(&s, FRAME_PATH, A, "GetRole", vec![]).body, vec![Value::U32(23)]);
    assert_eq!(ask(&s, &pane_path(7), A, "GetRole", vec![]).body, vec![Value::U32(60)]);
    assert_eq!(ask(&s, &pane_path(7), A, "GetRoleName", vec![]).body, vec![Value::Str("terminal".into())]);
    let r = ask(&s, &pane_path(9), "org.freedesktop.DBus.Properties", "Get", vec![Value::Str(A.into()), Value::Str("Name".into())]);
    assert_eq!(r.body, vec![Value::variant(Value::Str("htop".into()))]);
}

#[test]
fn arbre_racine_fenetre_terminaux() {
    let s = snap();
    assert_eq!(ask(&s, ROOT_PATH, A, "GetChildren", vec![]).body[0], Value::Array(Type::Struct(vec![Type::Str, Type::ObjectPath]), vec![Value::obj_ref(":1.5", FRAME_PATH)]));
    let Value::Array(_, kids) = &ask(&s, FRAME_PATH, A, "GetChildren", vec![]).body[0] else { panic!() };
    assert_eq!(kids.len(), 2);
    assert_eq!(ask(&s, FRAME_PATH, A, "GetChildAtIndex", vec![Value::I32(1)]).body, vec![Value::obj_ref(":1.5", &pane_path(9))]);
    assert_eq!(ask(&s, FRAME_PATH, A, "GetChildAtIndex", vec![Value::I32(2)]).kind, Kind::Error);
    assert_eq!(ask(&s, FRAME_PATH, A, "GetChildAtIndex", vec![Value::I32(-1)]).kind, Kind::Error);
    assert_eq!(ask(&s, &pane_path(9), A, "GetIndexInParent", vec![]).body, vec![Value::I32(1)]);
    // Parent of the root = the registry; parent of a terminal = the window.
    let p = ask(&s, ROOT_PATH, "org.freedesktop.DBus.Properties", "Get", vec![Value::Str(A.into()), Value::Str("Parent".into())]);
    assert_eq!(p.body, vec![Value::variant(Value::obj_ref("org.a11y.atspi.Registry", "/root"))]);
    let p = ask(&s, &pane_path(7), "org.freedesktop.DBus.Properties", "Get", vec![Value::Str(A.into()), Value::Str("Parent".into())]);
    assert_eq!(p.body, vec![Value::variant(Value::obj_ref(":1.5", FRAME_PATH))]);
}

#[test]
fn etats() {
    let s = snap();
    let st = |path: &str| {
        let Value::Array(_, v) = &ask(&s, path, A, "GetState", vec![]).body[0] else { panic!() };
        let lo = v[0].as_u32().unwrap();
        let hi = v[1].as_u32().unwrap();
        (lo as u64) | (hi as u64) << 32
    };
    let focused = st(&pane_path(7));
    for bit in [8, 11, 12, 17, 24, 25, 30] {
        assert!(focused & (1 << bit) != 0, "expected bit {bit}");
    }
    assert_eq!(st(&pane_path(9)) & (1 << 12), 0, "the inactive terminal does not have focus");
    assert!(st(FRAME_PATH) & (1 << 1) != 0, "ACTIVE window");
    let mut s2 = snap();
    s2.window_active = false;
    let Value::Array(_, v) = &ask(&s2, &pane_path(7), A, "GetState", vec![]).body[0] else { panic!() };
    assert_eq!(v[0].as_u32().unwrap() & (1 << 12), 0, "no focus in an inactive window");
}

#[test]
fn texte() {
    let s = snap();
    let p = pane_path(7);
    assert_eq!(ask(&s, &p, T, "GetText", vec![Value::I32(0), Value::I32(5)]).body, vec![Value::Str("hello".into())]);
    assert_eq!(ask(&s, &p, T, "GetText", vec![Value::I32(0), Value::I32(-1)]).body, vec![Value::Str("hello world\nsecond line".into())]);
    assert_eq!(ask(&s, &p, T, "GetText", vec![Value::I32(9), Value::I32(3)]).body, vec![Value::Str(String::new())]);
    let r = ask(&s, &p, "org.freedesktop.DBus.Properties", "Get", vec![Value::Str(T.into()), Value::Str("CharacterCount".into())]);
    assert_eq!(r.body, vec![Value::variant(Value::I32(23))]);
    let r = ask(&s, &p, "org.freedesktop.DBus.Properties", "Get", vec![Value::Str(T.into()), Value::Str("CaretOffset".into())]);
    assert_eq!(r.body, vec![Value::variant(Value::I32(5))]);
    assert_eq!(ask(&s, &p, T, "GetCharacterAtOffset", vec![Value::I32(1)]).body, vec![Value::I32('e' as i32)]);
    assert_eq!(ask(&s, &p, T, "GetCharacterAtOffset", vec![Value::I32(99)]).body, vec![Value::I32(-1)]);
}

#[test]
fn granularites() {
    let t = "hello world\nsecond line";
    assert_eq!(string_at(t, 1, 0), ("e".into(), 1, 2));
    assert_eq!(string_at(t, 7, 1), ("world".into(), 6, 11));
    assert_eq!(string_at(t, 5, 1), (" ".into(), 5, 6));
    assert_eq!(string_at(t, 14, 3), ("second line".into(), 12, 23));
    assert_eq!(string_at(t, 3, 4), ("hello world".into(), 0, 11));
    assert_eq!(string_at("", 0, 3), (String::new(), 0, 0));
    let s = snap();
    let r = ask(&s, &pane_path(7), T, "GetStringAtOffset", vec![Value::I32(13), Value::U32(3)]);
    assert_eq!(r.body, vec![Value::Str("second line".into()), Value::I32(12), Value::I32(23)]);
    // Legacy GetTextAtOffset: 5 = line.
    let r = ask(&s, &pane_path(7), T, "GetTextAtOffset", vec![Value::I32(2), Value::U32(5)]);
    assert_eq!(r.body[0], Value::Str("hello world".into()));
}

#[test]
fn geometrie() {
    let s = snap();
    let p = pane_path(7);
    assert_eq!(ask(&s, &p, C, "GetExtents", vec![Value::U32(0)]).body, vec![rect_val((0, 40, 400, 200))]);
    // Character 13 = line 1, column 1 → (10, 40 + 20).
    assert_eq!(ask(&s, &p, T, "GetCharacterExtents", vec![Value::I32(13), Value::U32(0)]).body, vec![Value::I32(10), Value::I32(60), Value::I32(10), Value::I32(20)]);
    // Reverse lookup: point (15, 65) → line 1, column 1 → offset 12 + 1.
    assert_eq!(ask(&s, &p, T, "GetOffsetAtPoint", vec![Value::I32(15), Value::I32(65), Value::U32(0)]).body, vec![Value::I32(13)]);
    assert_eq!(ask(&s, &p, T, "GetOffsetAtPoint", vec![Value::I32(900), Value::I32(65), Value::U32(0)]).body, vec![Value::I32(-1)]);
    assert_eq!(ask(&s, &p, C, "Contains", vec![Value::I32(10), Value::I32(50), Value::U32(0)]).body, vec![Value::Bool(true)]);
    assert_eq!(ask(&s, &p, C, "Contains", vec![Value::I32(500), Value::I32(50), Value::U32(0)]).body, vec![Value::Bool(false)]);
    let r = ask(&s, FRAME_PATH, C, "GetAccessibleAtPoint", vec![Value::I32(450), Value::I32(50), Value::U32(0)]);
    assert_eq!(r.body, vec![Value::obj_ref(":1.5", &pane_path(9))]);
}

#[test]
fn erreurs_standard() {
    let s = snap();
    let r = ask(&s, "/org/a11y/atspi/accessible/terminal_404", A, "GetRole", vec![]);
    assert_eq!(r.error_name.as_deref(), Some("org.freedesktop.DBus.Error.UnknownObject"));
    let r = ask(&s, &pane_path(7), A, "Nope", vec![]);
    assert_eq!(r.error_name.as_deref(), Some("org.freedesktop.DBus.Error.UnknownMethod"));
    let r = ask(&s, &pane_path(7), T, "GetText", vec![Value::Str("x".into())]);
    assert_eq!(r.error_name.as_deref(), Some("org.freedesktop.DBus.Error.InvalidArgs"));
    // Text interface absent from the window: GetText on the frame is rejected (no terminal).
    let r = ask(&s, FRAME_PATH, T, "GetText", vec![Value::I32(0), Value::I32(1)]);
    assert_eq!(r.kind, Kind::Error);
    assert_eq!(ask(&s, &pane_path(7), "org.freedesktop.DBus.Peer", "Ping", vec![]).kind, Kind::MethodReturn);
}

#[test]
fn interfaces_et_introspection() {
    let s = snap();
    let r = ask(&s, &pane_path(7), A, "GetInterfaces", vec![]);
    assert_eq!(r.body[0], Value::str_array(&["org.a11y.atspi.Accessible", "org.a11y.atspi.Component", "org.a11y.atspi.Text"]));
    let x = ask(&s, FRAME_PATH, "org.freedesktop.DBus.Introspectable", "Introspect", vec![]);
    let xml = x.body[0].as_str().unwrap().to_string();
    assert!(xml.contains("terminal_7") && xml.contains("terminal_9") && xml.contains("org.a11y.atspi.Component"), "{xml}");
    let all = ask(&s, ROOT_PATH, "org.freedesktop.DBus.Properties", "GetAll", vec![Value::Str("org.a11y.atspi.Application".into())]);
    let Value::Array(_, items) = &all.body[0] else { panic!() };
    assert_eq!(items.len(), 4);
}

#[test]
fn evenements_de_texte() {
    let a = snap();
    let mut b = snap();
    b.panes[0].text = "hello there\nsecond line".into();
    b.panes[0].caret = 11;
    let ev = diff_events(&a, &b, ":1.5");
    let kinds: Vec<(&str, String)> = ev.iter().map(|e| (e.2, e.3[0].as_str().unwrap_or("").to_string())).collect();
    assert_eq!(kinds, vec![("TextChanged", "delete".into()), ("TextChanged", "insert".into()), ("TextCaretMoved", String::new())]);
    // delete "world" (6, 5), insert "there" (6, 5); common prefix/suffix removed.
    assert_eq!(ev[0].3[1], Value::I32(6));
    assert_eq!(ev[0].3[3], Value::variant(Value::Str("world".into())));
    assert_eq!(ev[1].3[3], Value::variant(Value::Str("there".into())));
    assert!(diff_events(&a, &a, ":1.5").is_empty());
}

#[test]
fn evenements_de_focus_et_de_fenetre() {
    let a = snap();
    let mut b = snap();
    b.panes[0].focused = false;
    b.panes[1].focused = true;
    b.window_title = "htop".into();
    let ev = diff_events(&a, &b, ":1.5");
    let names: Vec<(&str, &str)> = ev.iter().map(|e| (e.2, e.3[0].as_str().unwrap())).collect();
    assert!(names.contains(&("StateChanged", "focused")));
    assert!(names.contains(&("PropertyChange", "accessible-name")));
    let lost = ev.iter().find(|e| e.0 == pane_path(7)).unwrap();
    assert_eq!(lost.3[1], Value::I32(0));
    let gained = ev.iter().find(|e| e.0 == pane_path(9)).unwrap();
    assert_eq!(gained.3[1], Value::I32(1));
    let mut c = snap();
    c.window_active = false;
    let ev = diff_events(&a, &c, ":1.5");
    assert!(ev.iter().any(|e| e.0 == FRAME_PATH && e.3[0] == Value::Str("active".into())));
}

#[test]
fn cache_liste_tous_les_objets() {
    let s = snap();
    let r = ask(&s, CACHE_PATH, "org.a11y.atspi.Cache", "GetItems", vec![]);
    let Value::Array(_, items) = &r.body[0] else { panic!() };
    assert_eq!(items.len(), 4, "root, window, two terminals");
    let Value::Struct(f) = &items[3] else { panic!() };
    assert_eq!(f[0], Value::obj_ref(":1.5", &pane_path(9)));
    assert_eq!(f[3], Value::I32(1));
    assert_eq!(f[6], Value::Str("htop".into()));
    assert_eq!(f[7], Value::U32(60));
    // The full signature is the one libatspi expects.
    assert_eq!(r.body[0].sig(), "a((so)(so)(so)iiassusau)");
}

#[test]
fn evenements_d_ouverture_et_de_fermeture_de_panneau() {
    let a = snap();
    let mut b = snap();
    b.panes.push(PaneSnap { id: 11, name: "new".into(), text: String::new(), caret: 0, focused: false, selection: None, top_line: 0, rect: (0, 0, 10, 10) });
    let ev = diff_events(&a, &b, ":1.5");
    let add: Vec<_> = ev.iter().filter(|e| e.2 == "ChildrenChanged").collect();
    assert_eq!(add.len(), 1);
    assert_eq!(add[0].0, FRAME_PATH);
    assert_eq!((add[0].3[0].as_str(), add[0].3[1].clone()), (Some("add"), Value::I32(2)));
    assert_eq!(add[0].3[3], Value::variant(Value::obj_ref(":1.5", &pane_path(11))));
    // Closing the first pane.
    let mut c = snap();
    c.panes.remove(0);
    let ev = diff_events(&a, &c, ":1.5");
    let rm: Vec<_> = ev.iter().filter(|e| e.2 == "ChildrenChanged").collect();
    assert_eq!(rm.len(), 1);
    assert_eq!((rm[0].3[0].as_str(), rm[0].3[1].clone()), (Some("remove"), Value::I32(0)));
    assert_eq!(rm[0].3[3], Value::variant(Value::obj_ref(":1.5", &pane_path(7))));
}

#[test]
fn selection_lue_et_demandes_d_ecriture() {
    let mut s = snap();
    s.panes[0].selection = Some((6, 11));
    assert_eq!(ask(&s, &pane_path(7), T, "GetNSelections", vec![]).body, vec![Value::I32(1)]);
    assert_eq!(ask(&s, &pane_path(7), T, "GetSelection", vec![Value::I32(0)]).body, vec![Value::I32(6), Value::I32(11)]);
    assert_eq!(ask(&s, &pane_path(7), T, "GetSelection", vec![Value::I32(1)]).kind, Kind::Error);
    assert_eq!(ask(&s, &pane_path(9), T, "GetNSelections", vec![]).body, vec![Value::I32(0)]);
    // Requests: focus, selection (bounds reordered), clearing.
    let req = |path: &str, iface: &str, member: &str, body: Vec<Value>| request_of(&s, &call(path, iface, member, body));
    assert_eq!(req(&pane_path(9), C, "GrabFocus", vec![]), Some(Request::Focus(9)));
    assert_eq!(req(&pane_path(7), T, "SetSelection", vec![Value::I32(0), Value::I32(8), Value::I32(2)]), Some(Request::Select { pane: 7, start: 2, end: 8 }));
    assert_eq!(req(&pane_path(7), T, "AddSelection", vec![Value::I32(1), Value::I32(4)]), Some(Request::Select { pane: 7, start: 1, end: 4 }));
    assert_eq!(req(&pane_path(7), T, "RemoveSelection", vec![Value::I32(0)]), Some(Request::ClearSelection(7)));
    assert_eq!(req(&pane_path(7), T, "AddSelection", vec![Value::I32(-1), Value::I32(4)]), None);
    assert_eq!(req(FRAME_PATH, C, "GrabFocus", vec![]), None);
}

#[test]
fn annonce_immediate_osc_202() {
    let (path, iface, member, body) = announcement_event(7, "Option 2 of 3");
    assert_eq!(path, pane_path(7));
    assert_eq!(iface, "org.a11y.atspi.Event.Object");
    assert_eq!(member, "Announcement");
    assert_eq!(body[0], Value::Str(String::new()));
    assert_eq!(body[1], Value::I32(2));
    assert_eq!(body[3], Value::variant(Value::Str("Option 2 of 3".into())));
}

#[test]
fn texte_avant_apres() {
    let t = "ab cd\nline two\nthree";
    assert_eq!(text_before(t, 8, 3), ("ab cd".to_string(), 0, 5));
    assert_eq!(text_before(t, 2, 3), (String::new(), 0, 0));
    assert_eq!(text_after(t, 2, 3), ("line two".to_string(), 6, 14));
    assert_eq!(text_after(t, 8, 3), ("three".to_string(), 15, 20));
    assert_eq!(text_after(t, 17, 3), (String::new(), 20, 20));
    assert_eq!(text_after(t, 0, 0), ("b".to_string(), 1, 2));
    assert_eq!(text_before(t, 0, 0), (String::new(), 0, 0));
    assert_eq!(text_after(t, 19, 0), (String::new(), 20, 20));
    assert_eq!(text_before(t, 7, 1), ("\n".to_string(), 5, 6));
}

/// 300 lines of scrollback plus a 2-line screen: counts, offsets and geometry cover the whole text.
#[test]
fn scrollback_comptage_et_geometrie() {
    let mut s = snap();
    let mut text: String = (0..300).map(|i| format!("old {i}\n")).collect();
    let screen_start = text.chars().count();
    text.push_str("screen one\nscreen two");
    let p = &mut s.panes[0];
    p.text = text.clone();
    p.top_line = 300;
    p.caret = text.chars().count();
    let n = text.chars().count() as i32;
    let path = pane_path(7);
    let props = "org.freedesktop.DBus.Properties";
    assert_eq!(ask(&s, &path, props, "Get", vec![Value::Str(T.into()), Value::Str("CharacterCount".into())]).body, vec![Value::variant(Value::I32(n))]);
    assert_eq!(ask(&s, &path, T, "GetText", vec![Value::I32(0), Value::I32(5)]).body, vec![Value::Str("old 0".into())]);
    assert_eq!(ask(&s, &path, T, "GetText", vec![Value::I32(screen_start as i32), Value::I32(-1)]).body, vec![Value::Str("screen one\nscreen two".into())]);
    // GetStringAtOffset / Before / After on a scrollback line (granularity 3 = line; legacy boundary 5 = line).
    let r = ask(&s, &path, T, "GetStringAtOffset", vec![Value::I32(8), Value::U32(3)]);
    assert_eq!(r.body, vec![Value::Str("old 1".into()), Value::I32(6), Value::I32(11)]);
    let r = ask(&s, &path, T, "GetTextBeforeOffset", vec![Value::I32(8), Value::U32(5)]);
    assert_eq!(r.body, vec![Value::Str("old 0".into()), Value::I32(0), Value::I32(5)]);
    let r = ask(&s, &path, T, "GetTextAfterOffset", vec![Value::I32(8), Value::U32(5)]);
    assert_eq!(r.body, vec![Value::Str("old 2".into()), Value::I32(12), Value::I32(17)]);
    // The first screen row is at the top of the pane; scrollback rows are above it.
    let r = ask(&s, &path, T, "GetCharacterExtents", vec![Value::I32(screen_start as i32), Value::U32(0)]);
    assert_eq!(r.body, vec![Value::I32(0), Value::I32(40), Value::I32(10), Value::I32(20)]);
    let r = ask(&s, &path, T, "GetCharacterExtents", vec![Value::I32(screen_start as i32 - 2), Value::U32(0)]);
    assert_eq!(r.body[1], Value::I32(20));
    // A point on the first screen row maps back to the first screen offset.
    let r = ask(&s, &path, T, "GetOffsetAtPoint", vec![Value::I32(0), Value::I32(41), Value::U32(0)]);
    assert_eq!(r.body, vec![Value::I32(screen_start as i32)]);
}

// ---- drawn interface: tabs, menus, lists, dialogs ----

const ACT: &str = "org.a11y.atspi.Action";

fn node(id: u64, parent: Option<u64>, role: UiRole, name: &str) -> UiNode {
    UiNode { id, parent, role, name: name.into(), description: String::new(), selected: false, checked: false, expanded: None, focused: false, activatable: false, rect: (0, 0, 100, 20) }
}

/// Tab bar with two tabs, and an open context menu whose "Pane" entry has an open submenu.
fn ui_snap() -> Snapshot {
    let mut s = snap();
    let tab = |id, name: &str, sel| UiNode { selected: sel, activatable: true, ..node(id, Some(1), UiRole::Tab, name) };
    s.ui = vec![
        node(1, None, UiRole::TabList, "Tabs"),
        tab(100, "bash", true),
        tab(101, "htop", false),
        node(10, None, UiRole::Menu, "Context menu"),
        UiNode { activatable: true, selected: false, description: "ctrl+shift+c".into(), ..node(1000, Some(10), UiRole::MenuItem, "Copy") },
        node(1001, Some(10), UiRole::Separator, ""),
        UiNode { activatable: true, selected: true, expanded: Some(true), ..node(1002, Some(10), UiRole::MenuItem, "Pane") },
        UiNode { activatable: true, selected: true, ..node(2000, Some(1002), UiRole::MenuItem, "Split horizontally") },
        UiNode { activatable: true, checked: true, ..node(2001, Some(1002), UiRole::CheckMenuItem, "Read-only") },
    ];
    s
}

#[test]
fn the_drawn_interface_is_part_of_the_tree() {
    let s = ui_snap();
    // The window holds the terminals, then the top-level elements (tab list, open menu).
    let Value::Array(_, kids) = &ask(&s, FRAME_PATH, A, "GetChildren", vec![]).body[0] else { panic!() };
    assert_eq!(kids.len(), 4);
    assert_eq!(ask(&s, FRAME_PATH, A, "GetChildAtIndex", vec![Value::I32(2)]).body, vec![Value::obj_ref(":1.5", &ui_path(1))]);
    // Tabs are children of the tab list, entries of the menu, a submenu's entries of their entry.
    let Value::Array(_, tabs) = &ask(&s, &ui_path(1), A, "GetChildren", vec![]).body[0] else { panic!() };
    assert_eq!(tabs.len(), 2);
    let Value::Array(_, sub) = &ask(&s, &ui_path(1002), A, "GetChildren", vec![]).body[0] else { panic!() };
    assert_eq!(sub.len(), 2);
    assert_eq!(ask(&s, &ui_path(101), A, "GetIndexInParent", vec![]).body, vec![Value::I32(1)]);
    let p = ask(&s, &ui_path(2000), "org.freedesktop.DBus.Properties", "Get", vec![Value::Str(A.into()), Value::Str("Parent".into())]);
    assert_eq!(p.body, vec![Value::variant(Value::obj_ref(":1.5", &ui_path(1002)))]);
    let p = ask(&s, &ui_path(100), "org.freedesktop.DBus.Properties", "Get", vec![Value::Str(A.into()), Value::Str("Parent".into())]);
    assert_eq!(p.body, vec![Value::variant(Value::obj_ref(":1.5", &ui_path(1)))]);
    // The cache lists them all (libatspi reads it first).
    let Value::Array(_, items) = &ask(&s, CACHE_PATH, "org.a11y.atspi.Cache", "GetItems", vec![]).body[0] else { panic!() };
    assert_eq!(items.len(), 2 + 2 + s.ui.len());
}

#[test]
fn roles_names_descriptions_and_states_of_the_drawn_interface() {
    let s = ui_snap();
    let role = |id| ask(&s, &ui_path(id), A, "GetRole", vec![]).body;
    assert_eq!(role(1), vec![Value::U32(ROLE_PAGE_TAB_LIST)]);
    assert_eq!(role(100), vec![Value::U32(ROLE_PAGE_TAB)]);
    assert_eq!(role(10), vec![Value::U32(ROLE_POPUP_MENU)]);
    assert_eq!(role(1000), vec![Value::U32(ROLE_MENU_ITEM)]);
    assert_eq!(role(2001), vec![Value::U32(ROLE_CHECK_MENU_ITEM)]);
    assert_eq!(role(1001), vec![Value::U32(ROLE_SEPARATOR)]);
    assert_eq!(ask(&s, &ui_path(100), A, "GetRoleName", vec![]).body, vec![Value::Str("page tab".into())]);
    let name = ask(&s, &ui_path(1000), "org.freedesktop.DBus.Properties", "Get", vec![Value::Str(A.into()), Value::Str("Name".into())]);
    assert_eq!(name.body, vec![Value::variant(Value::Str("Copy".into()))]);
    let desc = ask(&s, &ui_path(1000), "org.freedesktop.DBus.Properties", "Get", vec![Value::Str(A.into()), Value::Str("Description".into())]);
    assert_eq!(desc.body, vec![Value::variant(Value::Str("ctrl+shift+c".into()))]);
    let st = |id| {
        let Value::Array(_, w) = &ask(&s, &ui_path(id), A, "GetState", vec![]).body[0] else { panic!() };
        if let Value::U32(v) = w[0] { v } else { 0 }
    };
    let has = |m: u32, bit: u32| m & (1 << bit) != 0;
    assert!(has(st(100), ST_SELECTED) && has(st(100), ST_SELECTABLE) && has(st(100), ST_FOCUSABLE));
    assert!(!has(st(101), ST_SELECTED));
    assert!(has(st(1002), ST_EXPANDABLE) && has(st(1002), ST_EXPANDED));
    assert!(has(st(2001), ST_CHECKED));
    assert!(!has(st(1000), ST_CHECKED) && !has(st(1000), ST_EXPANDABLE));
}

#[test]
fn tabs_and_entries_have_one_action_that_goes_through_the_queue() {
    let s = ui_snap();
    let n = ask(&s, &ui_path(101), ACT, "GetNActions", vec![]);
    assert_eq!(n.body, vec![Value::I32(1)]);
    assert_eq!(ask(&s, &ui_path(101), ACT, "GetName", vec![Value::I32(0)]).body, vec![Value::Str("click".into())]);
    assert_eq!(ask(&s, &ui_path(101), ACT, "GetName", vec![Value::I32(1)]).kind, Kind::Error);
    assert_eq!(ask(&s, &ui_path(101), ACT, "DoAction", vec![Value::I32(0)]).body, vec![Value::Bool(true)]);
    let c = call(&ui_path(101), ACT, "DoAction", vec![Value::I32(0)]);
    assert_eq!(request_of(&s, &c), Some(Request::Activate(101)));
    // Wrong index, or an element with no action (separator, list, dialog): no request, and no Action interface.
    assert_eq!(request_of(&s, &call(&ui_path(101), ACT, "DoAction", vec![Value::I32(1)])), None);
    assert_eq!(request_of(&s, &call(&ui_path(1001), ACT, "DoAction", vec![Value::I32(0)])), None);
    assert_eq!(ask(&s, &ui_path(1001), ACT, "GetNActions", vec![]).kind, Kind::Error);
    let ifaces = ask(&s, &ui_path(1001), A, "GetInterfaces", vec![]).body;
    assert!(!format!("{ifaces:?}").contains("Action"));
    // `GrabFocus` never runs a menu entry.
    assert_eq!(request_of(&s, &call(&ui_path(1000), C, "GrabFocus", vec![])), None);
}

#[test]
fn a_confirmation_can_be_read_but_not_answered_through_accessibility() {
    let mut s = snap();
    s.ui = vec![UiNode { description: "A guest asks to join the session `dev`.".into(), focused: true, ..node(30, None, UiRole::Alert, "Allow this guest?") }];
    let ifaces = ask(&s, &ui_path(30), A, "GetInterfaces", vec![]).body;
    assert!(!format!("{ifaces:?}").contains("Action"), "{ifaces:?}");
    assert_eq!(request_of(&s, &call(&ui_path(30), ACT, "DoAction", vec![Value::I32(0)])), None);
    assert_eq!(ask(&s, &ui_path(30), A, "GetRole", vec![]).body, vec![Value::U32(ROLE_ALERT)]);
}

#[test]
fn events_for_the_drawn_interface() {
    let old = snap();
    let new = ui_snap();
    let ev = diff_events(&old, &new, ":1.5");
    // The tab list and the menu join the window; the tabs join the list; the entries the menu.
    let adds: Vec<&str> = ev.iter().filter(|(_, _, m, b)| *m == "ChildrenChanged" && b[0] == Value::Str("add".into())).map(|(p, ..)| p.as_str()).collect();
    assert!(adds.iter().filter(|p| **p == FRAME_PATH).count() >= 2, "{adds:?}");
    assert!(adds.contains(&ui_path(1).as_str()) && adds.contains(&ui_path(10).as_str()) && adds.contains(&ui_path(1002).as_str()), "{adds:?}");
    // Moving the selection to the other tab: two state changes, nothing else.
    let mut moved = new.clone();
    moved.ui[1].selected = false;
    moved.ui[2].selected = true;
    let ev = diff_events(&new, &moved, ":1.5");
    assert_eq!(ev.len(), 2, "{ev:?}");
    assert!(ev.iter().all(|(_, _, m, b)| *m == "StateChanged" && b[0] == Value::Str("selected".into())));
    assert!(ev.iter().any(|(p, _, _, b)| *p == ui_path(101) && b[1] == Value::I32(1)));
    // The menu closes: its entries and the menu leave.
    let ev = diff_events(&new, &old, ":1.5");
    let removed = ev.iter().filter(|(_, _, m, b)| *m == "ChildrenChanged" && b[0] == Value::Str("remove".into())).count();
    assert_eq!(removed, new.ui.len());
    // A renamed tab.
    let mut renamed = new.clone();
    renamed.ui[1].name = "vim".into();
    let ev = diff_events(&new, &renamed, ":1.5");
    assert!(ev.iter().any(|(p, _, m, _)| *p == ui_path(100) && *m == "PropertyChange"), "{ev:?}");
}

#[test]
fn the_status_bar_is_a_polite_live_region() {
    let mut s = snap();
    s.ui = vec![node(2, None, UiRole::StatusBar, "~/projet — main 10:25")];
    assert_eq!(ask(&s, &ui_path(2), A, "GetRole", vec![]).body, vec![Value::U32(ROLE_STATUS_BAR)]);
    assert_eq!(ask(&s, &ui_path(2), A, "GetRoleName", vec![]).body, vec![Value::Str("status bar".into())]);
    let attrs = format!("{:?}", ask(&s, &ui_path(2), A, "GetAttributes", vec![]).body);
    assert!(attrs.contains("\"live\"") && attrs.contains("\"polite\"") && attrs.contains("container-live"), "{attrs}");
    // Other objects keep an empty attribute set.
    let none = format!("{:?}", ask(&s, &pane_path(7), A, "GetAttributes", vec![]).body);
    assert!(!none.contains("polite"), "{none}");
    // A new text is announced as a name change of that node.
    let mut later = s.clone();
    later.ui[0].name = "~/projet — main 10:26".into();
    let ev = diff_events(&s, &later, ":1.5");
    assert!(ev.iter().any(|(p, _, m, b)| *p == ui_path(2) && *m == "PropertyChange" && b[0] == Value::Str("accessible-name".into())), "{ev:?}");
}
