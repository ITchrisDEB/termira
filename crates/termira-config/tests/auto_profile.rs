//! Automatic profiles: patterns, resolution, validation.

use std::path::PathBuf;

use termira_config::auto_profile::{in_hours, parse_days, parse_hours, check_pattern, glob, matching, parse_rules, resolve, resolve_profile, validate_rules, AutoProfile, Context};
use termira_config::migrate::load_file;
use termira_config::Config;

fn rules(text: &str) -> Vec<AutoProfile> {
    let t: termira_toml::Table = parse_table(text);
    parse_rules(&t["auto_profile"]).unwrap()
}

fn ctx(host: Option<&str>, user: Option<&str>, cwd: Option<&str>, cmd: Option<&str>) -> Context {
    Context {
        host: host.map(Into::into),
        user: user.map(Into::into),
        cwd: cwd.map(Into::into),
        command: cmd.map(Into::into),
        home: Some("/home/user".into()),
        ..Context::default()
    }
}

fn fixture() -> termira_config::migrate::Loaded {
    load_file(&PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/auto_profile/rules.toml")).unwrap()
}

// --- glob ------------------------------------------------------------------

#[test]
fn glob_star_and_question() {
    assert!(glob("*", "anything", false, false));
    assert!(glob("a*", "abc", false, false));
    assert!(glob("a*c", "abbbc", false, false));
    assert!(glob("a*c", "ac", false, false));
    assert!(!glob("a*c", "abd", false, false));
    assert!(glob("a?c", "abc", false, false));
    assert!(!glob("a?c", "ac", false, false));
    assert!(glob("*.example.com", "prod-1.example.com", false, false));
    assert!(!glob("*.example.com", "example.com", false, false));
    assert!(glob("", "", false, false));
    assert!(!glob("", "x", false, false));
}

#[test]
fn glob_classes() {
    assert!(glob("host[0-9]", "host7", false, false));
    assert!(!glob("host[0-9]", "hostx", false, false));
    assert!(glob("host[!0-9]", "hostx", false, false));
    assert!(glob("[abc]x", "bx", false, false));
    assert!(!glob("[abc]x", "dx", false, false));
    assert!(glob("[a-cx-z]!", "y!", false, false));
    assert!(!glob("[^a]", "a", false, false));
}

#[test]
fn glob_braces() {
    assert!(glob("{a,b}c", "ac", false, false));
    assert!(glob("{a,b}c", "bc", false, false));
    assert!(!glob("{a,b}c", "cc", false, false));
    assert!(glob("10.0.{1,2}.*", "10.0.2.15", false, false));
    assert!(!glob("10.0.{1,2}.*", "10.0.3.15", false, false));
    assert!(glob("x{a,{b,c}}y", "xcy", false, false));
    assert!(glob("{,pre}fix", "fix", false, false));
}

#[test]
fn glob_path_mode_star_stops_at_slash() {
    assert!(glob("/home/*/src", "/home/user/src", true, false));
    assert!(!glob("/home/*/src", "/home/user/deep/src", true, false));
    assert!(glob("/home/**/src", "/home/user/deep/src", true, false));
    assert!(glob("/work/**", "/work/a/b/c", true, false));
    assert!(!glob("/work/*", "/work/a/b", true, false));
    assert!(!glob("/a?b", "/a/b", true, false));
    assert!(glob("a?b", "a/b", false, false), "text mode: ? crosses /");
}

#[test]
fn glob_case_folding_only_on_request() {
    assert!(glob("PROD-*", "prod-1", false, true));
    assert!(!glob("PROD-*", "prod-1", false, false));
}

#[test]
fn glob_escape() {
    assert!(glob("a\\*b", "a*b", false, false));
    assert!(!glob("a\\*b", "axb", false, false));
}

#[test]
fn glob_pathological_pattern_terminates() {
    let pat = "*a*a*a*a*a*a*a*a*b";
    assert!(!glob(pat, &"a".repeat(40), false, false));
}

#[test]
fn pattern_syntax_check() {
    assert!(check_pattern("ok-*").is_ok());
    assert!(check_pattern("!neg-*").is_ok());
    assert!(check_pattern("{a,b}").is_ok());
    assert!(check_pattern("").is_err());
    assert!(check_pattern("!").is_err());
    assert!(check_pattern("{a,b").is_err());
    assert!(check_pattern("a}").is_err());
    assert!(check_pattern("[abc").is_err());
}

// --- Parsing rules ---------------------------------------------------------

#[test]
fn string_or_list_forms() {
    let r = rules("[[auto_profile]]\nhost = \"a\"\nuser = [\"b\", \"c\"]\nprofile = \"x\"\n");
    assert_eq!(r[0].host.0, vec!["a"]);
    assert_eq!(r[0].user.0, vec!["b", "c"]);
    assert_eq!(r[0].priority, 0);
}

#[test]
fn unknown_rule_key_is_rejected() {
    let t: termira_toml::Table = parse_table("[[auto_profile]]\nhots = \"a\"\n");
    assert!(parse_rules(&t["auto_profile"]).is_err());
}

#[test]
fn override_table_is_kept() {
    let r = rules("[[auto_profile]]\nhost = \"a\"\n[auto_profile.override]\nopacity = 0.5\n");
    assert_eq!(r[0].overrides.as_ref().unwrap()["opacity"].as_float(), Some(0.5));
}

// --- Correspondance --------------------------------------------------------

#[test]
fn criteria_combine_with_and() {
    let r = rules("[[auto_profile]]\nhost = \"prod-*\"\nuser = \"root\"\nprofile = \"x\"\n");
    assert!(r[0].matches(&ctx(Some("prod-1"), Some("root"), None, None)));
    assert!(!r[0].matches(&ctx(Some("prod-1"), Some("user"), None, None)));
    assert!(!r[0].matches(&ctx(Some("dev-1"), Some("root"), None, None)));
    assert!(!r[0].matches(&ctx(Some("prod-1"), None, None, None)), "a missing value cannot satisfy a criterion");
}

#[test]
fn rule_without_criteria_never_matches() {
    let r = rules("[[auto_profile]]\nprofile = \"x\"\n");
    assert!(!r[0].matches(&ctx(Some("a"), Some("b"), Some("/"), Some("c"))));
}

#[test]
fn host_is_case_insensitive_user_is_not() {
    let r = rules("[[auto_profile]]\nhost = \"Prod-*\"\n");
    assert!(r[0].matches(&ctx(Some("PROD-9"), None, None, None)));
    let r = rules("[[auto_profile]]\nuser = \"Root\"\n");
    assert!(!r[0].matches(&ctx(None, Some("root"), None, None)));
}

#[test]
fn list_is_or() {
    let r = rules("[[auto_profile]]\nhost = [\"a*\", \"b*\"]\n");
    assert!(r[0].matches(&ctx(Some("a1"), None, None, None)));
    assert!(r[0].matches(&ctx(Some("b1"), None, None, None)));
    assert!(!r[0].matches(&ctx(Some("c1"), None, None, None)));
}

#[test]
fn negation_excludes() {
    let r = rules("[[auto_profile]]\nhost = [\"*.example.com\", \"!test-*\"]\n");
    assert!(r[0].matches(&ctx(Some("prod.example.com"), None, None, None)));
    assert!(!r[0].matches(&ctx(Some("test-1.example.com"), None, None, None)));
    // A list that is only negative accepts everything that is not excluded.
    let r = rules("[[auto_profile]]\nhost = [\"!test-*\"]\n");
    assert!(r[0].matches(&ctx(Some("prod"), None, None, None)));
    assert!(!r[0].matches(&ctx(Some("test-1"), None, None, None)));
}

#[test]
fn cwd_tilde_expansion_and_globstar() {
    let r = rules("[[auto_profile]]\ncwd = \"~/work/**\"\n");
    assert!(r[0].matches(&ctx(None, None, Some("/home/user/work/proj/src"), None)));
    assert!(!r[0].matches(&ctx(None, None, Some("/home/user/other"), None)));
    let r = rules("[[auto_profile]]\ncwd = \"~\"\n");
    assert!(r[0].matches(&ctx(None, None, Some("/home/user"), None)));
    assert!(!r[0].matches(&ctx(None, None, Some("/home/user/x"), None)));
}

#[test]
fn tilde_without_home_stays_literal() {
    let r = rules("[[auto_profile]]\ncwd = \"~/x\"\n");
    let mut c = ctx(None, None, Some("/home/user/x"), None);
    c.home = None;
    assert!(!r[0].matches(&c));
}

#[test]
fn command_matches_whole_line() {
    let r = rules("[[auto_profile]]\ncommand = \"ssh *\"\n");
    assert!(r[0].matches(&ctx(None, None, None, Some("ssh root@prod"))));
    assert!(!r[0].matches(&ctx(None, None, None, Some("mosh root@prod"))));
    assert!(!r[0].matches(&ctx(None, None, None, Some("ssh"))));
}

// --- Priority --------------------------------------------------------------

#[test]
fn priority_orders_matches_ties_go_to_first() {
    let r = rules("[[auto_profile]]\nname=\"a\"\nhost=\"*\"\npriority=1\n[[auto_profile]]\nname=\"b\"\nhost=\"*\"\npriority=5\n[[auto_profile]]\nname=\"c\"\nhost=\"*\"\npriority=5\n");
    let m = matching(&r, &ctx(Some("h"), None, None, None));
    let names: Vec<_> = m.iter().map(|(_, r)| r.name.as_deref().unwrap()).collect();
    assert_eq!(names, vec!["b", "c", "a"]);
    assert_eq!(resolve(&r, &ctx(Some("h"), None, None, None)).unwrap().name.as_deref(), Some("b"));
}

#[test]
fn negative_priority_loses() {
    let r = rules("[[auto_profile]]\nname=\"low\"\nhost=\"*\"\npriority=-3\n[[auto_profile]]\nname=\"mid\"\nhost=\"*\"\n");
    assert_eq!(resolve(&r, &ctx(Some("h"), None, None, None)).unwrap().name.as_deref(), Some("mid"));
}

#[test]
fn no_match_gives_none() {
    let r = rules("[[auto_profile]]\nhost=\"a\"\n");
    assert!(resolve(&r, &ctx(Some("z"), None, None, None)).is_none());
    assert!(resolve(&[], &ctx(None, None, None, None)).is_none());
}

// --- Profile resolution ----------------------------------------------------

#[test]
fn fixture_loads_and_validates() {
    let l = fixture();
    assert_eq!(l.auto_profiles.len(), 4);
    validate_rules(&l.config, &l.auto_profiles).unwrap();
}

#[test]
fn prod_ssh_selects_profile_and_inherits_overrides_of_lower_rules() {
    let l = fixture();
    let c = Context::from_command_line("ssh root@prod-3.example.com");
    let r = resolve_profile(&l.config, &l.auto_profiles, &c, None).unwrap();
    assert_eq!(r.profile_name, "prod");
    assert_eq!(r.profile.opacity, 0.9);
    // The `any-ssh-warn` rule (priority 1) also matches: its override applies.
    assert_eq!(r.profile.unfocused_dim, 0.4);
    assert_eq!(r.matched, vec!["prod-ssh", "any-ssh-warn"]);
}

#[test]
fn other_ssh_host_gets_only_the_override() {
    let l = fixture();
    let c = Context::from_command_line("ssh user@staging.example.com");
    let r = resolve_profile(&l.config, &l.auto_profiles, &c, None).unwrap();
    assert_eq!(r.profile_name, "default");
    assert_eq!(r.profile.unfocused_dim, 0.4);
    assert_eq!(r.profile.opacity, 1.0);
}

#[test]
fn cwd_rule_with_exclusion() {
    let l = fixture();
    let mut c = ctx(None, None, Some("/home/user/work/app"), None);
    assert_eq!(resolve_profile(&l.config, &l.auto_profiles, &c, None).unwrap().profile_name, "dev");
    c.cwd = Some("/home/user/work/archive/old".into());
    assert_eq!(resolve_profile(&l.config, &l.auto_profiles, &c, None).unwrap().profile_name, "default");
}

#[test]
fn command_override_without_profile_keeps_base_profile() {
    let l = fixture();
    let c = ctx(None, None, None, Some("nvim main.rs"));
    let r = resolve_profile(&l.config, &l.auto_profiles, &c, Some("prod")).unwrap();
    assert_eq!(r.profile_name, "prod", "the requested base profile is kept");
    assert_eq!(r.profile.font_size, 15.0);
    assert_eq!(r.profile.scrollback_lines, 500);
    assert_eq!(r.profile.opacity, 0.9);
}

#[test]
fn no_rule_returns_the_plain_profile() {
    let l = fixture();
    let r = resolve_profile(&l.config, &l.auto_profiles, &ctx(None, None, None, None), None).unwrap();
    assert_eq!(r.profile, l.config.profiles["default"]);
    assert!(r.matched.is_empty());
}

#[test]
fn higher_priority_override_wins_when_both_set_the_same_field() {
    let cfg = Config::default();
    let r = rules("[[auto_profile]]\nname=\"lo\"\nhost=\"*\"\npriority=1\n[auto_profile.override]\nopacity=0.5\nfont_size=10.0\n[[auto_profile]]\nname=\"hi\"\nhost=\"*\"\npriority=9\n[auto_profile.override]\nopacity=0.7\n");
    let out = resolve_profile(&cfg, &r, &ctx(Some("h"), None, None, None), None).unwrap();
    assert_eq!(out.profile.opacity, 0.7);
    assert_eq!(out.profile.font_size, 10.0);
}

#[test]
fn override_can_set_optional_and_map_fields() {
    let cfg = Config::default();
    let r = rules("[[auto_profile]]\nhost=\"*\"\n[auto_profile.override]\nshell=\"/bin/zsh\"\n[auto_profile.override.env]\nA=\"1\"\n");
    let out = resolve_profile(&cfg, &r, &ctx(Some("h"), None, None, None), None).unwrap();
    assert_eq!(out.profile.shell.as_deref(), Some("/bin/zsh"));
    assert_eq!(out.profile.env["A"], "1");
}

#[test]
fn unknown_profile_is_an_error() {
    let cfg = Config::default();
    assert!(resolve_profile(&cfg, &[], &ctx(None, None, None, None), Some("nope")).is_err());
}

// --- Validation ------------------------------------------------------------

fn check(rules_text: &str) -> Result<(), String> {
    let mut cfg = Config::default();
    cfg.profiles.insert("p".into(), Default::default());
    validate_rules(&cfg, &rules(rules_text))
}

#[test]
fn validation_errors() {
    assert!(check("[[auto_profile]]\nprofile=\"p\"\n").unwrap_err().contains("at least one of"));
    assert!(check("[[auto_profile]]\nhost=\"a\"\n").unwrap_err().contains("needs `profile` or `override`"));
    assert!(check("[[auto_profile]]\nhost=\"a\"\nprofile=\"zzz\"\n").unwrap_err().contains("not defined"));
    assert!(check("[[auto_profile]]\nhost=\"[a\"\nprofile=\"p\"\n").unwrap_err().contains("unclosed"));
    assert!(check("[[auto_profile]]\nhost=\"{a\"\nprofile=\"p\"\n").is_err());
    assert!(check("[[auto_profile]]\nhost=\"a\"\n[auto_profile.override]\nnope=1\n").unwrap_err().contains("override"));
    assert!(check("[[auto_profile]]\nhost=\"a\"\n[auto_profile.override]\nopacity=7.0\n").unwrap_err().contains("opacity"));
    assert!(check("[[auto_profile]]\nhost=\"a\"\n[auto_profile.override]\nfont_size=\"big\"\n").is_err());
}

#[test]
fn validation_ok() {
    assert!(check("[[auto_profile]]\nhost=\"a\"\nprofile=\"p\"\n").is_ok());
    assert!(check("[[auto_profile]]\ncwd=\"~/x\"\n[auto_profile.override]\nopacity=0.5\n").is_ok());
}

#[test]
fn invalid_rules_make_load_fail() {
    assert!(termira_config::migrate::load_str("[[auto_profile]]\nhost=\"a\"\nprofile=\"missing\"\n").is_err());
}

// --- Deduction from an ssh command line ------------------------------------

#[test]
fn ssh_command_line_parsing() {
    let c = Context::from_command_line("ssh root@prod-1");
    assert_eq!((c.user.as_deref(), c.host.as_deref()), (Some("root"), Some("prod-1")));
    assert_eq!(c.command.as_deref(), Some("ssh root@prod-1"));

    let c = Context::from_command_line("ssh prod-1");
    assert_eq!((c.user, c.host.as_deref()), (None, Some("prod-1")));

    let c = Context::from_command_line("/usr/bin/ssh -p 2222 -i ~/.ssh/k -o StrictHostKeyChecking=no admin@10.0.0.5 uptime");
    assert_eq!((c.user.as_deref(), c.host.as_deref()), (Some("admin"), Some("10.0.0.5")));

    let c = Context::from_command_line("ssh -l bob host.example.com");
    assert_eq!((c.user.as_deref(), c.host.as_deref()), (Some("bob"), Some("host.example.com")));

    let c = Context::from_command_line("ssh -lbob -vv -p22 host");
    assert_eq!((c.user.as_deref(), c.host.as_deref()), (Some("bob"), Some("host")));

    let c = Context::from_command_line("ssh -- weird-host");
    assert_eq!(c.host.as_deref(), Some("weird-host"));

    let c = Context::from_command_line("ssh user@[::1]");
    assert_eq!(c.host.as_deref(), Some("::1"));

    let c = Context::from_command_line("ssh -J jump@j.example.com target");
    assert_eq!(c.host.as_deref(), Some("target"));

    let c = Context::from_command_line("ssh -o 'ProxyCommand ssh j nc %h %p' dest");
    assert_eq!(c.host.as_deref(), Some("dest"));
}

#[test]
fn non_ssh_or_incomplete_lines_have_no_host() {
    for line in ["vim file", "scp a b", "ssh", "ssh -v", "", "sshd -D"] {
        let c = Context::from_command_line(line);
        assert_eq!(c.host, None, "{line:?}");
    }
    assert_eq!(Context::from_command_line("vim file").command.as_deref(), Some("vim file"));
}

/// Parse a TOML document into a table (test helper).
fn parse_table(text: &str) -> termira_toml::Table {
    match termira_toml::parse(text).expect("valid TOML") {
        termira_toml::Value::Table(t) => t,
        other => panic!("table attendue, obtenu {other:?}"),
    }
}

// --- local_host, os, days, hours ------------------------------------------------------------

#[test]
fn days_and_hours_parse_and_match() {
    assert_eq!(parse_days("mon"), Ok(0b1));
    assert_eq!(parse_days("Monday"), Ok(0b1));
    assert_eq!(parse_days("mon-fri"), Ok(0b1_1111));
    assert_eq!(parse_days("fri-mon"), Ok(0b111_0001), "a range can wrap over the week-end");
    assert!(parse_days("funday").is_err() && parse_days("mon-").is_err());
    assert_eq!(parse_hours("08:00-18:00"), Ok((480, 1080)));
    assert_eq!(parse_hours("22:00-06:00"), Ok((1320, 360)));
    assert_eq!(parse_hours("00:00-24:00"), Ok((0, 1440)));
    for bad in ["8-18", "25:00-26:00", "08:60-09:00", "08:00", "10:00-10:00", "x"] {
        assert!(parse_hours(bad).is_err(), "{bad}");
    }
    assert!(in_hours(480, (480, 1080)) && in_hours(1079, (480, 1080)) && !in_hours(1080, (480, 1080)));
    assert!(in_hours(1330, (1320, 360)) && in_hours(0, (1320, 360)) && in_hours(359, (1320, 360)) && !in_hours(360, (1320, 360)));
}

#[test]
fn clock_and_machine_criteria_combine_with_the_others() {
    let r = rules(r#"
        [[auto_profile]]
        name = "night"
        hours = ["22:00-06:00"]
        days = "mon-fri"
        profile = "p"
        [[auto_profile]]
        name = "mac"
        os = "macos"
        local_host = "studio-*"
        cwd = "~/work/**"
        profile = "p"
    "#);
    assert!(r[0].uses_clock() && !r[1].uses_clock());
    let at = |day: u8, minute: u16| Context { weekday: Some(day), minute: Some(minute), ..Context::default() };
    assert!(r[0].matches(&at(0, 23 * 60)), "monday 23:00");
    assert!(r[0].matches(&at(4, 5 * 60)), "friday 05:00");
    assert!(!r[0].matches(&at(5, 23 * 60)), "saturday");
    assert!(!r[0].matches(&at(2, 12 * 60)), "noon");
    assert!(!r[0].matches(&Context::default()), "no clock, no match");
    let mut c = ctx(None, None, Some("/home/user/work/a"), None);
    c.os = Some("macos".into());
    c.local_host = Some("Studio-1".into());
    assert!(r[1].matches(&c), "host names ignore case");
    c.os = Some("linux".into());
    assert!(!r[1].matches(&c));
}

#[test]
fn new_criteria_are_validated() {
    let cfg = Config::parse("[profiles.p]\n").unwrap();
    for (rule, want) in [
        ("hours = \"8h-18h\"", "hours"),
        ("days = \"someday\"", "days"),
        ("os = \"[\"", "os"),
    ] {
        let r = rules(&format!("[[auto_profile]]\n{rule}\nprofile = \"p\"\n"));
        let e = validate_rules(&cfg, &r).unwrap_err();
        assert!(e.contains(want), "{e}");
    }
    let r = rules("[[auto_profile]]\nos = \"linux\"\nprofile = \"p\"\n");
    assert!(validate_rules(&cfg, &r).is_ok(), "os alone is enough");
}
