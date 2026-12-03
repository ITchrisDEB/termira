//! OSC 9, 99, and 777 notifications: the raw body reaches the application, bounded, and nothing else.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use termira_term::session::{PaneEvent, Session, SessionOptions, Sink, ThemeColors};

fn run(script: &str) -> Vec<Vec<u8>> {
    let got: Arc<Mutex<Vec<Vec<u8>>>> = Arc::default();
    let g = got.clone();
    let sink: Sink = Arc::new(move |e| {
        if let PaneEvent::Notify(b) = e {
            g.lock().unwrap().push(b);
        }
    });
    let _s = Session::spawn(
        SessionOptions {
            id: 1,
            argv: vec!["sh".into(), "-c".into(), script.into()],
            cwd: None,
            env: vec![("TERM".into(), "xterm-256color".into())],
            cols: 60,
            rows: 10,
            cell_width: 8,
            cell_height: 16,
            scrollback: 100,
            osc52_write: false,
            osc52_read: false,
            colors: ThemeColors::default(),
        },
        sink,
    )
    .unwrap();
    let t = Instant::now();
    while got.lock().unwrap().is_empty() && t.elapsed() < Duration::from_secs(5) {
        std::thread::sleep(Duration::from_millis(10));
    }
    std::thread::sleep(Duration::from_millis(150));
    std::mem::take(&mut *got.lock().unwrap())
}

#[test]
fn the_three_notification_sequences_reach_the_application() {
    let v = run(r"printf '\033]9;done\007\033]99;i=1:d=0;Title\033\\\033]777;notify;T;Body\007'");
    assert_eq!(v.len(), 3, "{v:?}");
    assert_eq!(v[0], b"9;done");
    assert_eq!(v[1], b"99;i=1:d=0;Title");
    assert_eq!(v[2], b"777;notify;T;Body");
}

#[test]
fn other_sequences_are_not_notifications() {
    let v = run(r"printf '\033]0;title\007\033]7;file:///tmp\007\033]9;ok\007'");
    assert_eq!(v, vec![b"9;ok".to_vec()]);
}

#[test]
fn an_oversized_body_is_truncated() {
    let v = run(r"printf '\033]777;notify;T;'; head -c 9000 /dev/zero | tr '\0' x; printf '\007'");
    assert_eq!(v.len(), 1);
    assert!(v[0].len() <= 4096, "{}", v[0].len());
}

/// OSC 22: the pointer shape reaches the terminal; `default` returns it to the application; an unknown name is ignored.
#[test]
fn pointer_shape_osc_22() {
    use termira_term::event::VoidListener;
    use termira_term::grid::Dimensions;
    use termira_term::term::{Config, Term};
    use termira_term::vte::ansi::cursor_icon::CursorIcon;
    use termira_term::vte::ansi::{Processor, StdSyncHandler};
    struct Sz;
    impl Dimensions for Sz {
        fn total_lines(&self) -> usize {
            5
        }
        fn screen_lines(&self) -> usize {
            5
        }
        fn columns(&self) -> usize {
            20
        }
    }
    let mut t = Term::new(Config::default(), &Sz, VoidListener);
    let mut p: Processor<StdSyncHandler> = Processor::new();
    assert_eq!(t.mouse_icon, None);
    p.advance(&mut t, b"\x1b]22;pointer\x07");
    assert_eq!(t.mouse_icon, Some(CursorIcon::Pointer));
    p.advance(&mut t, b"\x1b]22;nonexistent-shape\x07");
    assert_eq!(t.mouse_icon, Some(CursorIcon::Pointer));
    p.advance(&mut t, b"\x1b]22;col-resize\x1b\\");
    assert_eq!(t.mouse_icon, Some(CursorIcon::ColResize));
    p.advance(&mut t, b"\x1b]22;default\x07");
    assert_eq!(t.mouse_icon, None);
}
