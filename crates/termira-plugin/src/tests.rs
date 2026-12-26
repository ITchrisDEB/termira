use std::path::PathBuf;
use std::time::{Duration, Instant};

use crate::{Effect, Event, Limits, Runtime, MAX_TEXT};

fn tmp(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("termira-plugin-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    // Independent of the umask of the machine (CI containers use 002): a group-writable directory would add a warning report.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&d, std::fs::Permissions::from_mode(0o700)).unwrap();
    }
    d
}

/// Limits for tests: the wall-clock budget is huge so a slow or loaded machine never trips it; the tests that check limits use operation or size limits.
fn lim() -> Limits {
    Limits { timeout: Duration::from_secs(60), ..Limits::default() }
}

/// A runtime with one plugin made of `src`.
fn with(tag: &str, src: &str, limits: Limits) -> (Runtime, Vec<Effect>, Vec<crate::Report>, PathBuf) {
    let dir = tmp(tag);
    std::fs::write(dir.join("t.rhai"), src).unwrap();
    let mut rt = Runtime::new(limits);
    let (fx, rep) = rt.load_dir(&dir);
    (rt, fx, rep, dir)
}

fn bell(rt: &mut Runtime) -> (Vec<Effect>, Vec<crate::Report>) {
    rt.fire(&Event::Bell)
}

#[test]
fn handlers_receive_arguments_and_effects_come_back() {
    let src = r#"
        fn on_command_end(cmd, ok, secs) { if !ok && secs >= 3 { notify("failed: " + cmd); set_badge("red"); } }
        fn on_start() { log("hello"); }
    "#;
    let (mut rt, fx, rep, _d) = with("args", src, lim());
    assert!(rep.is_empty(), "{rep:?}");
    assert_eq!(fx, vec![Effect::Log("[t] hello".into())]);
    let (fx, rep) = rt.fire(&Event::CommandEnd { command: "make".into(), ok: false, seconds: 5 });
    assert!(rep.is_empty());
    assert_eq!(fx, vec![Effect::Notify("failed: make".into()), Effect::Badge("red".into())]);
    let (fx, _) = rt.fire(&Event::CommandEnd { command: "make".into(), ok: true, seconds: 5 });
    assert!(fx.is_empty());
    assert_eq!(rt.list()[0].handlers, vec!["on_start", "on_command_end"]);
}

#[test]
fn infinite_loop_is_killed_by_the_operation_limit() {
    let l = Limits { max_operations: 10_000, ..lim() };
    let (mut rt, _, _, _d) = with("loop", "fn on_bell() { loop { } }", l);
    let (_, rep) = bell(&mut rt);
    assert_eq!(rep.len(), 1);
    assert!(rep[0].message.contains("too many operations"), "{rep:?}");
}

#[test]
fn slow_script_is_killed_by_the_wall_clock() {
    let l = Limits { max_operations: u64::MAX, timeout: Duration::from_millis(50), ..lim() };
    let (mut rt, _, _, _d) = with("clock", "fn on_bell() { let i = 0; while true { i += 1; } }", l);
    let t = Instant::now();
    let (_, rep) = bell(&mut rt);
    assert!(t.elapsed() < Duration::from_secs(5), "took {:?}", t.elapsed());
    assert!(rep[0].message.contains("timeout"), "{rep:?}");
}

#[test]
fn top_level_infinite_loop_does_not_hang_the_load() {
    let l = Limits { max_operations: 10_000, ..lim() };
    let (rt, _, rep, _d) = with("toploop", "loop { }", l);
    assert_eq!(rep.len(), 1);
    assert!(rt.is_empty());
}

#[test]
fn huge_strings_and_arrays_are_refused() {
    let l = Limits { max_string_size: 1024, max_collection_size: 100, ..lim() };
    let src = r#"
        fn on_bell() { let s = "x"; for i in 0..30 { s += s; } notify(s); }
        fn on_title(t) { let a = []; for i in 0..1000 { a.push(i); } }
    "#;
    let (mut rt, _, _, _d) = with("huge", src, l);
    let (fx, rep) = bell(&mut rt);
    assert!(fx.is_empty());
    assert!(rep[0].message.contains("too large"), "{rep:?}");
    let (_, rep) = rt.fire(&Event::Title("x".into()));
    assert!(rep[0].message.contains("too large"), "{rep:?}");
}

#[test]
fn runaway_recursion_is_refused() {
    let (mut rt, _, _, _d) = with("rec", "fn f(n) { f(n + 1) } fn on_bell() { f(0); }", lim());
    let (_, rep) = bell(&mut rt);
    assert_eq!(rep.len(), 1);
}

#[test]
fn nothing_outside_the_host_api_exists() {
    for call in ["open(\"/etc/passwd\")", "read_file(\"/etc/passwd\")", "exec(\"ls\")", "system(\"ls\")", "env(\"HOME\")", "http_get(\"x\")", "eval(\"1\")"] {
        let (mut rt, _, rep, _d) = with("forbid", &format!("fn on_bell() {{ {call}; }}"), lim());
        // An unknown function fails at call time; `eval` is not even a valid symbol (syntax error at load time).
        let failed = !rep.is_empty() || bell(&mut rt).1.len() == 1;
        assert!(failed, "{call} must fail");
    }
    // `import` is a syntax error: no module system.
    let (rt, _, rep, _d) = with("import", "import \"/etc/x\" as x;", lim());
    assert_eq!(rep.len(), 1);
    assert!(rt.is_empty());
}

#[test]
fn send_text_refuses_control_and_invisible_characters_and_oversize() {
    let src = r#"
        fn on_bell() { send_text("ok text"); }
        fn on_title(t) { send_text(t); }
        fn on_output_line(t) { let s = t; for i in 0..4 { s += s; } send_text(s); }
    "#;
    let (mut rt, _, _, _d) = with("send", src, lim());
    assert_eq!(bell(&mut rt).0, vec![Effect::SendText("ok text".into())]);
    for bad in ["a\nb", "a\rb", "\u{1b}[31m", "\u{3}", "a\u{7f}", "a\u{2028}b", "a\u{2029}b", "\u{202e}txt", "a\u{2066}b", "a\u{200b}b", "\u{feff}", "a\u{200e}", "x\u{2060}"] {
        let (fx, rep) = fresh_fire(src, Event::Title(bad.into()));
        assert!(fx.is_empty() && rep.len() == 1, "{bad:?}");
    }
    let (fx, rep) = fresh_fire(src, Event::OutputLine("x".repeat(2000)));
    assert!(fx.is_empty() && rep.len() == 1);
}

/// One event on a brand new runtime (failures are deduplicated and counted per runtime).
fn fresh_fire(src: &str, ev: Event) -> (Vec<Effect>, Vec<crate::Report>) {
    static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let (mut rt, _, _, _d) = with(&format!("fresh{}", N.fetch_add(1, std::sync::atomic::Ordering::Relaxed)), src, lim());
    rt.fire(&ev)
}

#[test]
fn titles_and_status_effects() {
    let src = "fn on_title(t) { set_title(\"T:\" + t); set_tab_title(t); set_status(\"L\", t); set_status(\"\", \"\"); }";
    let (fx, rep) = fresh_fire(src, Event::Title("vim".into()));
    assert!(rep.is_empty(), "{rep:?}");
    assert_eq!(
        fx,
        vec![Effect::Title("T:vim".into()), Effect::TabTitle("vim".into()), Effect::Status("L".into(), "vim".into()), Effect::Status(String::new(), String::new())]
    );
    // Hostile characters removed and length bounded, like the badge.
    let (fx, _) = fresh_fire("fn on_title(t) { set_title(t); set_tab_title(t); set_status(t, t); }", Event::Title("a\u{202e}b\x1b[2Jc\nd".into()));
    assert_eq!(fx, vec![Effect::Title("ab[2Jcd".into()), Effect::TabTitle("ab[2Jcd".into()), Effect::Status("ab[2Jcd".into(), "ab[2Jcd".into())]);
    let long = "x".repeat(2000);
    let (fx, _) = fresh_fire("fn on_title(t) { set_status(t, t); }", Event::Title(long));
    assert!(matches!(&fx[..], [Effect::Status(l, r)] if l.chars().count() == MAX_TEXT && r.chars().count() == MAX_TEXT));
    // Wrong number of arguments is an error report, not a crash.
    let (fx, rep) = fresh_fire("fn on_title(t) { set_status(t); }", Event::Title("x".into()));
    assert!(fx.is_empty() && !rep.is_empty());
}

#[test]
fn invisible_characters_are_stripped_from_notify_badge_and_log() {
    let src = "fn on_title(t) { notify(t); set_badge(t); log(t); }";
    let (fx, rep) = fresh_fire(src, Event::Title("a\u{202e}b\u{200b}c\u{2028}d\u{7}e".into()));
    assert!(rep.is_empty());
    assert_eq!(fx, vec![Effect::Notify("abcde".into()), Effect::Badge("abcde".into()), Effect::Log("[t] abcde".into())]);
}

#[test]
fn run_action_accepts_only_the_allow_list() {
    let src = r#"fn on_title(t) { run_action(t); }"#;
    for ok in crate::ALLOWED_ACTIONS {
        assert_eq!(fresh_fire(src, Event::Title((*ok).into())).0, vec![Effect::Action((*ok).into())]);
    }
    for bad in [
        "quit", "close-tab", "close-pane", "paste", "paste-selection", "reset-terminal", "respawn-pane", "reload-config", "open-config", "broadcast-all",
        "broadcast-tab", "toggle-readonly", "toggle-passthrough", "tmux-attach", "agent-worktree-remove", "send-block-to-agent", "export-last-block",
        "plugins", "preferences", "run:rm -rf ~", "spawn:htop", "send:x", "New Tab", "", "a;b", "new-tab ", "goto-tab-1",
    ] {
        let (fx, rep) = fresh_fire(src, Event::Title(bad.into()));
        assert!(fx.is_empty() && rep.len() == 1, "{bad:?} must be refused");
    }
}

#[test]
fn allow_list_never_contains_a_destructive_name() {
    for n in crate::ALLOWED_ACTIONS {
        assert!(crate::action_allowed(n));
        for banned in ["quit", "close", "paste", "reset-terminal", "respawn", "reload", "open-config", "broadcast", "readonly", "passthrough", "tmux", "agent", "send", "export"] {
            assert!(!n.contains(banned), "{n}");
        }
    }
}

#[test]
fn a_plugin_is_disabled_after_three_failures_until_its_file_changes() {
    let l = Limits { max_operations: 10_000, ..lim() };
    let (mut rt, _, _, dir) = with("breaker", "fn on_bell() { loop { } }", l);
    let mut reports = 0;
    for _ in 0..3 {
        reports += bell(&mut rt).1.len();
    }
    // The three identical failures are deduplicated to one line, plus the `disabled` report.
    assert_eq!(reports, 2);
    let (fx, rep) = bell(&mut rt);
    assert!(fx.is_empty() && rep.is_empty());
    std::fs::write(dir.join("t.rhai"), "fn on_bell() { notify(\"back\"); }").unwrap();
    let _ = rt.load_dir(&dir);
    assert_eq!(bell(&mut rt).0, vec![Effect::Notify("back".into())]);
}

#[test]
fn a_success_resets_the_failure_count() {
    let src = "fn on_title(t) { if t == \"bad\" { throw \"no\"; } notify(\"ran\"); }";
    let (mut rt, _, _, _d) = with("reset", src, lim());
    for _ in 0..6 {
        let _ = rt.fire(&Event::Title("bad".into()));
        assert_eq!(rt.fire(&Event::Title("good".into())).0, vec![Effect::Notify("ran".into())]);
    }
}

#[test]
fn identical_reports_are_deduplicated() {
    let (mut rt, _, _, _d) = with("dedupe", "fn on_bell() { throw \"same\"; }", lim());
    assert_eq!(bell(&mut rt).1.len(), 1);
    assert_eq!(bell(&mut rt).1.len(), 0);
}

#[test]
fn a_panic_in_a_call_is_contained() {
    let r = crate::runtime_guard_for_test(|| {
        if true {
            panic!("boom")
        }
    });
    assert!(r.is_err());
}

#[cfg(unix)]
#[test]
fn symlinks_are_refused_and_loose_directories_reported() {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let dir = tmp("links");
    let real = tmp("links-real");
    std::fs::write(real.join("x.rhai"), "fn on_bell() { notify(\"x\"); }").unwrap();
    symlink(real.join("x.rhai"), dir.join("link.rhai")).unwrap();
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o777)).unwrap();
    let mut rt = Runtime::new(lim());
    let (_, rep) = rt.load_dir(&dir);
    assert!(rt.is_empty(), "symlinked plugin loaded");
    assert!(rep.iter().any(|r| r.message.contains("writable by group or others")), "{rep:?}");
    assert!(rt.check_file(&dir.join("link.rhai")).is_err());
}

#[test]
fn oversize_plugin_files_are_refused() {
    let dir = tmp("big");
    std::fs::write(dir.join("big.rhai"), " ".repeat(crate::MAX_FILE as usize + 10)).unwrap();
    let mut rt = Runtime::new(lim());
    let (_, rep) = rt.load_dir(&dir);
    assert!(rep.iter().any(|r| r.message.contains("larger")), "{rep:?}");
}

#[test]
fn too_many_host_calls_in_one_handler_are_cut() {
    let (mut rt, _, _, _d) = with("many", "fn on_bell() { for i in 0..100 { log(\"x\"); } }", lim());
    let (fx, rep) = bell(&mut rt);
    assert_eq!(fx.len(), crate::MAX_EFFECTS);
    assert_eq!(rep.len(), 1);
}

#[test]
fn a_failing_plugin_does_not_stop_the_others() {
    let dir = tmp("others");
    std::fs::write(dir.join("a.rhai"), "fn on_bell() { throw \"boom\"; }").unwrap();
    std::fs::write(dir.join("b.rhai"), "fn on_bell() { notify(\"b\"); }").unwrap();
    std::fs::write(dir.join("c.rhai"), "fn broken( {").unwrap();
    std::fs::write(dir.join("ignored.txt"), "x").unwrap();
    let mut rt = Runtime::new(lim());
    let (_, rep) = rt.load_dir(&dir);
    assert_eq!(rep.len(), 1);
    assert_eq!(rep[0].plugin, "c");
    let (fx, rep) = rt.fire(&Event::Bell);
    assert_eq!(fx, vec![Effect::Notify("b".into())]);
    assert_eq!(rep.len(), 1);
    assert_eq!(rep[0].plugin, "a");
}

#[test]
fn hot_reload_picks_up_changes() {
    let (mut rt, _, _, dir) = with("reload", "fn on_bell() { notify(\"one\"); }", lim());
    assert_eq!(bell(&mut rt).0, vec![Effect::Notify("one".into())]);
    std::fs::write(dir.join("t.rhai"), "fn on_bell() { notify(\"two!\"); }").unwrap();
    // The scan is throttled: force it by loading the directory again.
    let _ = rt.load_dir(&dir);
    assert_eq!(bell(&mut rt).0, vec![Effect::Notify("two!".into())]);
    std::fs::remove_file(dir.join("t.rhai")).unwrap();
    let _ = rt.load_dir(&dir);
    assert!(rt.is_empty());
}

#[test]
fn check_reports_syntax_errors_and_handlers() {
    let rt = Runtime::new(lim());
    assert_eq!(rt.check_source("fn on_bell() {}").unwrap(), vec!["on_bell"]);
    assert!(rt.check_source("fn on_bell( {").is_err());
    // Wrong arity: not a handler.
    assert!(rt.check_source("fn on_bell(x) {}").unwrap().is_empty());
}

#[test]
fn new_events_reach_their_handlers_with_their_arguments() {
    let src = r#"
        fn on_pane_open(id) { log("open " + id); }
        fn on_pane_close(id, code) { log("close " + id + " " + code); }
        fn on_focus(id) { log("focus " + id); }
        fn on_tab(i) { log("tab " + i); }
        fn on_cwd(p) { log("cwd " + p); }
        fn on_ssh(u, h) { log("ssh " + u + "@" + h); }
        fn on_ssh_end() { log("ssh end"); }
        fn on_output_line(l) { log("line " + l.len); }
    "#;
    let (mut rt, _, rep, _d) = with("events", src, lim());
    assert!(rep.is_empty(), "{rep:?}");
    let cases = [
        (Event::PaneOpen(3), "open 3"),
        (Event::PaneClose { id: 3, code: -1 }, "close 3 -1"),
        (Event::Focus(4), "focus 4"),
        (Event::Tab(2), "tab 2"),
        (Event::Cwd("/srv".into()), "cwd /srv"),
        (Event::Ssh { user: "root".into(), host: "prod".into() }, "ssh root@prod"),
        (Event::SshEnd, "ssh end"),
        (Event::OutputLine("é".repeat(5000)), "line 2048"), // 4096 bytes = 2048 two-byte characters
    ];
    for (ev, want) in cases {
        assert!(rt.handles(&ev), "{ev:?}");
        let (fx, rep) = rt.fire(&ev);
        assert!(rep.is_empty(), "{rep:?}");
        assert_eq!(fx, vec![Effect::Log(format!("[t] {want}"))], "{ev:?}");
    }
    assert_eq!(rt.list()[0].handlers.len(), 8);
}

#[test]
fn every_handler_has_an_event_and_a_documentation_entry() {
    use crate::{EVENTS, HANDLERS};
    assert_eq!(HANDLERS.len(), EVENTS.len());
    for ((h, arity), e) in HANDLERS.iter().zip(EVENTS) {
        assert_eq!(*h, e.name);
        assert_eq!(e.signature.matches(',').count() + usize::from(*arity > 0), *arity, "{}", e.signature);
        let args: Vec<String> = (0..*arity).map(|i| if i == 1 && *h == "on_command_end" { "true".into() } else { "1".into() }).collect();
        let ev = Event::parse(h, &args).unwrap();
        assert_eq!(ev.handler(), (*h, *arity));
    }
    assert!(Event::parse("on_nothing", &[]).is_err());
    assert!(Event::parse("on_focus", &[]).is_err());
    assert!(Event::parse("on_focus", &["x".into()]).is_err());
}

#[test]
fn every_host_function_is_documented_and_exists() {
    let rt = Runtime::new(lim());
    for f in crate::FUNCTIONS {
        let call = f.signature.replace("(direction)", "(\"right\")").replace("(name)", "(\"x\")").replace("(left, right)", "(\"a\", \"b\")");
        let call = call.replace("(message)", "(\"m\")").replace("(text)", "(\"t\")");
        assert!(rt.check_source(&format!("fn on_bell() {{ {call}; }}")).is_ok(), "{call}");
    }
    let md = crate::api_markdown();
    assert!(crate::FUNCTIONS.iter().all(|f| md.contains(f.signature)) && crate::EVENTS.iter().all(|e| md.contains(e.signature)));
}

#[test]
fn pane_context_is_readable_during_the_call_only() {
    let src = r#"fn on_bell() { log(pane_id() + " " + cwd() + " " + title() + " " + profile()); }"#;
    let (mut rt, _, _, _d) = with("ctx", src, lim());
    let ctx = crate::PaneContext { pane_id: 7, cwd: "/tmp".into(), title: "vim".into(), profile: "work".into() };
    let (fx, rep) = rt.fire_in(&Event::Bell, &ctx, &|_| true);
    assert!(rep.is_empty(), "{rep:?}");
    assert_eq!(fx, vec![Effect::Log("[t] 7 /tmp vim work".into())]);
    let (fx, _) = rt.fire(&Event::Bell);
    assert_eq!(fx, vec![Effect::Log("[t] -1   ".into())]);
}

#[test]
fn accept_filters_plugins_by_name() {
    let dir = tmp("accept");
    std::fs::write(dir.join("a.rhai"), "fn on_bell() { log(\"a\"); }").unwrap();
    std::fs::write(dir.join("b.rhai"), "fn on_bell() { log(\"b\"); }").unwrap();
    let mut rt = Runtime::new(lim());
    rt.load_dir(&dir);
    let (fx, _) = rt.fire_in(&Event::Bell, &crate::PaneContext::default(), &|n| n == "b");
    assert_eq!(fx, vec![Effect::Log("[b] b".into())]);
    assert!(rt.has("a") && !rt.has("c"));
}

#[test]
fn layout_effects_are_checked_and_capped() {
    let (fx, rep) = fresh_fire(r#"fn on_bell() { split("right"); new_tab(); set_profile("work"); open_layout("dev"); }"#, Event::Bell);
    assert!(rep.is_empty(), "{rep:?}");
    assert_eq!(fx, vec![Effect::Split("right".into()), Effect::NewTab, Effect::SetProfile("work".into()), Effect::OpenLayout("dev".into())]);
    let (fx, rep) = fresh_fire(r#"fn on_bell() { split("diagonal"); }"#, Event::Bell);
    assert!(fx.is_empty() && rep[0].message.contains("direction"), "{rep:?}");
    let (_, rep) = fresh_fire("fn on_bell() { set_profile(\"a\u{202E}b\"); }", Event::Bell);
    assert!(rep[0].message.contains("invalid profile name"), "{rep:?}");
    // Per call: the fifth pane-creating call fails, the four before it are kept.
    let (fx, rep) = fresh_fire(r#"fn on_bell() { for i in 0..10 { split("down"); } }"#, Event::Bell);
    assert_eq!(fx.len(), crate::MAX_SPAWN_PER_CALL);
    assert!(rep[0].message.contains("too many split"), "{rep:?}");
    // Per minute: 4 per call, so the sixth call goes past 20 and is cut.
    let (mut rt, _, _, _d) = with("perminute", r#"fn on_bell() { new_tab(); new_tab(); new_tab(); new_tab(); }"#, lim());
    let mut total = 0;
    let mut capped = false;
    for _ in 0..6 {
        let (fx, rep) = bell(&mut rt);
        total += fx.len();
        capped |= rep.iter().any(|r| r.message.contains("in a minute"));
    }
    assert_eq!(total, crate::MAX_SPAWN_PER_MINUTE);
    assert!(capped);
}

#[test]
fn run_once_returns_the_effects_without_installing_anything() {
    let dir = tmp("runonce");
    let f = dir.join("p.rhai");
    std::fs::write(&f, r#"log("top"); fn on_title(t) { set_tab_title(t + "!"); }"#).unwrap();
    let mut rt = Runtime::new(lim());
    let fx = rt.run_once(&f, &Event::Title("vim".into()), &crate::PaneContext::default()).unwrap();
    assert_eq!(fx, vec![Effect::Log("[p] top".into()), Effect::TabTitle("vim!".into())]);
    assert!(rt.is_empty());
    let e = rt.run_once(&f, &Event::Bell, &crate::PaneContext::default()).unwrap_err();
    assert!(e.contains("does not define on_bell"), "{e}");
}

#[test]
fn published_plugin_api_is_up_to_date() {
    // `docs/PLUGIN_API.md` is generated (`cargo run -p xtask -- plugin-api`, or `TERMIRA_UPDATE_GOLDEN=1 cargo test -p termira-plugin`).
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..").join("docs").join("PLUGIN_API.md");
    let current = crate::api_markdown();
    if std::env::var_os("TERMIRA_UPDATE_GOLDEN").is_some() {
        std::fs::write(&path, &current).unwrap();
    }
    let published = std::fs::read_to_string(&path).expect("docs/PLUGIN_API.md");
    assert_eq!(published, current, "docs/PLUGIN_API.md is stale: cargo run -p xtask -- plugin-api");
}
