//! Commands sent to tmux (one per line). The target is always a validated numeric id (`%n`, `@n`),
//! never a name controlled by a program in the pane; typed bytes are passed as hexadecimal (`send-keys -H`).

use crate::ids::{PaneId, WindowId};

/// Keystroke bytes per command (bounds the length of a line).
const KEYS_PER_COMMAND: usize = 64;

/// Keystrokes `data` for pane `pane`: one or more `send-keys -t %n -H xx xx…` lines.
pub fn send_keys(pane: PaneId, data: &[u8]) -> Vec<String> {
    data.chunks(KEYS_PER_COMMAND)
        .map(|c| {
            let hex: Vec<String> = c.iter().map(|b| format!("{b:02x}")).collect();
            format!("send-keys -t {pane} -H {}\n", hex.join(" "))
        })
        .collect()
}

/// Client size in cells: tmux derives pane sizes from it.
pub fn refresh_client(cols: u32, rows: u32) -> String {
    format!("refresh-client -C {}x{}\n", cols.clamp(2, 1000), rows.clamp(1, 1000))
}

pub fn kill_pane(pane: PaneId) -> String {
    format!("kill-pane -t {pane}\n")
}

pub fn kill_window(window: WindowId) -> String {
    format!("kill-window -t {window}\n")
}

pub fn new_window() -> String {
    "new-window\n".to_string()
}

/// Layouts and names of every window in the current session.
pub fn list_windows() -> String {
    "list-windows -F \"#{window_id} #{window_active} #{window_layout} #{window_name}\"\n".to_string()
}

/// Visible contents of a pane, with attributes (`-e`), to display on arrival.
pub fn capture_pane(pane: PaneId) -> String {
    format!("capture-pane -p -e -J -t {pane}\n")
}

/// Cursor position of a pane (`x y`, from 0).
pub fn cursor_position(pane: PaneId) -> String {
    format!("display-message -p -t {pane} \"#{{cursor_x}} #{{cursor_y}}\"\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_are_hex_and_chunked() {
        assert_eq!(send_keys(PaneId(3), b"ls\r"), ["send-keys -t %3 -H 6c 73 0d\n"]);
        let long = vec![b'a'; 130];
        let cmds = send_keys(PaneId(1), &long);
        assert_eq!(cmds.len(), 3);
        assert!(cmds.iter().all(|c| c.ends_with('\n') && c.lines().count() == 1));
        assert!(send_keys(PaneId(1), b"").is_empty());
    }

    #[test]
    fn nothing_typed_can_inject_a_command() {
        // even a typed newline or `;` stays hexadecimal data
        let cmds = send_keys(PaneId(2), b"x\n; kill-server\n");
        assert!(cmds.iter().all(|c| c.lines().count() == 1 && !c.contains("kill-server")));
    }

    #[test]
    fn fixed_commands_use_numeric_ids_only() {
        assert_eq!(kill_pane(PaneId(7)), "kill-pane -t %7\n");
        assert_eq!(kill_window(WindowId(2)), "kill-window -t @2\n");
        assert_eq!(refresh_client(120, 40), "refresh-client -C 120x40\n");
        assert_eq!(refresh_client(0, 0), "refresh-client -C 2x1\n");
        assert_eq!(capture_pane(PaneId(5)), "capture-pane -p -e -J -t %5\n");
        assert_eq!(cursor_position(PaneId(5)), "display-message -p -t %5 \"#{cursor_x} #{cursor_y}\"\n");
    }
}
