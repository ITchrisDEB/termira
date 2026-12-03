//! Demo AT-SPI server: publishes a fake terminal for N seconds (try it with a real AT-SPI client).
use std::time::Duration;
use termira_a11y::atspi::{PaneSnap, Snapshot, UiNode, UiRole};

fn main() {
    let secs: u64 = std::env::args().nth(1).and_then(|s| s.parse().ok()).unwrap_or(30);
    let mut s = Snapshot {
        app_name: "termira".into(),
        version: "0.0".into(),
        window_title: "demo".into(),
        window_active: true,
        window: (0, 0, 800, 600),
        cell: (10, 20),
        panes: vec![PaneSnap { id: 1, name: "bash".into(), text: "hello world\n$ ".into(), caret: 14, focused: true, selection: None, top_line: 0, rect: (0, 30, 800, 570) }],
        ui: demo_ui(),
    };
    let h = match termira_a11y::server::start(s.clone()) {
        Ok(h) => h,
        Err(e) => {
            eprintln!("failed: {e}");
            std::process::exit(1);
        }
    };
    eprintln!("ready: {}", h.unique);
    // Half-way, the terminal text changes; meanwhile print what a screen reader asks for (activating a tab or a menu entry).
    let ticks = secs * 2;
    for t in 0..ticks {
        std::thread::sleep(Duration::from_millis(500));
        for r in h.take_requests() {
            eprintln!("request: {r:?}");
        }
        if t == ticks / 2 {
            s.panes[0].text.push_str("ls\nfile.txt\n$ ");
            s.panes[0].caret = s.panes[0].text.chars().count();
            h.update(s.clone());
        }
    }
}

fn node(id: u64, parent: Option<u64>, role: UiRole, name: &str) -> UiNode {
    UiNode { id, parent, role, name: name.into(), description: String::new(), selected: false, checked: false, expanded: None, focused: false, activatable: false, rect: (0, 0, 100, 20) }
}

/// A tab bar with two tabs and an open context menu with a submenu.
fn demo_ui() -> Vec<UiNode> {
    let tab = |id, name: &str, sel| UiNode { selected: sel, activatable: true, rect: (id as i32, 0, 90, 24), ..node(id, Some(1), UiRole::Tab, name) };
    vec![
        node(1, None, UiRole::TabList, "Tabs"),
        tab(100, "bash", true),
        tab(101, "htop", false),
        node(10_000, None, UiRole::Menu, "Context menu"),
        UiNode { activatable: true, selected: true, description: "ctrl+shift+c".into(), ..node(10_100, Some(10_000), UiRole::MenuItem, "Copy") },
        UiNode { activatable: true, expanded: Some(true), ..node(10_101, Some(10_000), UiRole::MenuItem, "Pane") },
        UiNode { activatable: true, selected: true, ..node(10_600, Some(10_101), UiRole::MenuItem, "Split horizontally") },
        UiNode { activatable: true, checked: true, ..node(10_601, Some(10_101), UiRole::CheckMenuItem, "Read-only") },
        UiNode { description: "A guest asks to join.".into(), focused: true, ..node(10_050, None, UiRole::Alert, "Allow this guest?") },
    ]
}
