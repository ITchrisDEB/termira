//! Title, tab title, status bar and badge templates: `{name}` is replaced by the value of variable `name`.
//!
//! One function for every template, so the variables mean the same everywhere. The values come from the application (the
//! focused pane, the tab, the clock); many of them are written by programs (window title, directory, command, git branch)
//! and are therefore cleaned: control, invisible and direction-changing characters are removed (`termira_unicode::is_hostile`).

/// Every variable a template may use, in the order of the documentation.
pub const VARIABLES: &[(&str, &str)] = &[
    ("title", "title set by the program (OSC 0/2), else `command — directory` or the directory"),
    ("cwd", "current directory (its last component in titles, the full path in badges and the status bar)"),
    ("command", "program running in the foreground"),
    ("id", "pane identifier"),
    ("host", "remote host of the foreground `ssh` command, empty otherwise"),
    ("user", "remote user of the foreground `ssh` command, else the local user"),
    ("git_branch", "git branch of the current directory (detached HEAD: the first 8 characters of the commit), empty outside a repository"),
    ("exit", "exit code of the last command (shell integration, OSC 133), empty when unknown"),
    ("profile", "profile of the pane"),
    ("index", "number of the tab (1 for the first)"),
    ("panes", "number of panes in the tab"),
    ("time", "local time, HH:MM"),
    ("date", "local date, YYYY-MM-DD"),
];

/// Longest result of one template, in characters.
pub const MAX_CHARS: usize = 512;

/// Whether `name` is a template variable.
pub fn is_variable(name: &str) -> bool {
    VARIABLES.iter().any(|(n, _)| *n == name)
}

/// Text without the characters that make it show something other than what it is.
pub fn clean(s: &str) -> String {
    s.chars().filter(|c| !termira_unicode::is_hostile(*c)).collect()
}

/// Whether `template` uses variable `name` (to compute costly values, such as the git branch, only when shown).
pub fn uses(template: &str, name: &str) -> bool {
    let mut rest = template;
    while let Some(i) = rest.find('{') {
        rest = &rest[i + 1..];
        if rest.find('}').is_some_and(|j| &rest[..j] == name) {
            return true;
        }
    }
    false
}

/// Replaces each `{name}` of `template` by `lookup(name)`. A name that is not a variable, or for which `lookup` gives `None`,
/// is kept as written (so a typo shows up instead of vanishing); `{` without a matching `}` is kept too. Values and the
/// template are cleaned (`clean`) and the result is cut at [`MAX_CHARS`] characters.
pub fn expand(template: &str, lookup: impl Fn(&str) -> Option<String>) -> String {
    expand_spans(template, lookup).0
}

/// Where the value of a variable is in an expanded text: character positions, end excluded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Span {
    pub name: &'static str,
    pub start: usize,
    pub end: usize,
}

/// [`expand`], with the place of each replaced variable in the result (for clickable parts of the status bar). Empty values
/// and values cut away by [`MAX_CHARS`] have no span.
pub fn expand_spans(template: &str, lookup: impl Fn(&str) -> Option<String>) -> (String, Vec<Span>) {
    let mut out = String::with_capacity(template.len());
    let mut chars = 0usize;
    let mut spans = Vec::new();
    let push = |out: &mut String, chars: &mut usize, s: &str| {
        let c = clean(s);
        *chars += c.chars().count();
        out.push_str(&c);
    };
    let mut rest = template;
    while let Some(i) = rest.find('{') {
        push(&mut out, &mut chars, &rest[..i]);
        let after = &rest[i + 1..];
        match after.find(['}', '{']) {
            Some(j) if after.as_bytes()[j] == b'}' => {
                let name = &after[..j];
                let var = VARIABLES.iter().find(|(n, _)| *n == name).map(|(n, _)| *n);
                match var.and_then(|n| lookup(n).map(|v| (n, v))) {
                    Some((n, v)) => {
                        let start = chars;
                        push(&mut out, &mut chars, &v);
                        if chars > start {
                            spans.push(Span { name: n, start, end: chars });
                        }
                    }
                    None => push(&mut out, &mut chars, &format!("{{{name}}}")),
                }
                rest = &after[j + 1..];
            }
            _ => {
                push(&mut out, &mut chars, "{");
                rest = after;
            }
        }
        if out.len() > MAX_CHARS * 4 {
            break;
        }
    }
    push(&mut out, &mut chars, rest);
    let out: String = out.chars().take(MAX_CHARS).collect();
    let spans = spans.into_iter().filter(|s| s.start < MAX_CHARS).map(|s| Span { end: s.end.min(MAX_CHARS), ..s }).collect();
    (out, spans)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vars(name: &str) -> Option<String> {
        Some(match name {
            "title" => "vim".into(),
            "cwd" => "src".into(),
            "git_branch" => "main".into(),
            "exit" => String::new(),
            "index" => "2".into(),
            _ => return None,
        })
    }

    #[test]
    fn replaces_known_variables() {
        assert_eq!(expand("{index}: {title} — {cwd} ({git_branch})", vars), "2: vim — src (main)");
        assert_eq!(expand("plain", vars), "plain");
        assert_eq!(expand("", vars), "");
    }

    #[test]
    fn unknown_or_missing_variables_stay_as_written() {
        assert_eq!(expand("{nope} {title}", vars), "{nope} vim");
        assert_eq!(expand("{host}", vars), "{host}", "a variable without a value stays visible");
        assert_eq!(expand("[{exit}]", vars), "[]", "an empty value is empty");
    }

    #[test]
    fn braces_that_are_not_variables() {
        assert_eq!(expand("{", vars), "{");
        assert_eq!(expand("a { b", vars), "a { b");
        assert_eq!(expand("{{title}}", vars), "{vim}");
        assert_eq!(expand("{title", vars), "{title");
        assert_eq!(expand("}{}", vars), "}{}");
        assert_eq!(expand("{ti{title}", vars), "{tivim");
    }

    #[test]
    fn hostile_characters_are_removed_from_values_and_template() {
        let hostile = |n: &str| (n == "title").then(|| "a\x1b]0;x\x07b\u{202E}c\u{200B}d\ne".to_string());
        assert_eq!(expand("{title}", hostile), "a]0;xbcde");
        assert_eq!(expand("x\ty\u{2066}z", vars), "xyz");
        assert_eq!(clean("ok é 漢 🎉"), "ok é 漢 🎉");
    }

    #[test]
    fn result_is_bounded() {
        let long = |_: &str| Some("x".repeat(10_000));
        assert_eq!(expand("{title}{title}", long).chars().count(), MAX_CHARS);
        assert_eq!(expand(&"{title}".repeat(5000), |_| Some("ab".into())).chars().count(), MAX_CHARS);
    }

    #[test]
    fn wide_text_is_kept_whole() {
        let wide = |_: &str| Some("漢字🎉".to_string());
        assert_eq!(expand("<{title}>", wide), "<漢字🎉>");
    }

    #[test]
    fn uses_finds_only_whole_variables() {
        assert!(uses("{index} {git_branch}", "git_branch"));
        assert!(!uses("{git_branch_x}", "git_branch"));
        assert!(!uses("git_branch", "git_branch"));
        assert!(uses("{time}", "time"));
    }

    #[test]
    fn every_variable_is_documented_once() {
        let mut names: Vec<_> = VARIABLES.iter().map(|(n, _)| *n).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), VARIABLES.len());
        assert!(VARIABLES.iter().all(|(_, d)| !d.is_empty()));
    }

    #[test]
    fn spans_give_the_place_of_each_value() {
        let (t, s) = expand_spans("{index}: {title} — {cwd} ({git_branch}){exit}", vars);
        assert_eq!(t, "2: vim — src (main)");
        let words: Vec<(&str, String)> = s.iter().map(|s| (s.name, t.chars().skip(s.start).take(s.end - s.start).collect())).collect();
        assert_eq!(words, vec![("index", "2".to_string()), ("title", "vim".into()), ("cwd", "src".into()), ("git_branch", "main".into())], "an empty value has no span");
        let wide = |_: &str| Some("漢字\u{202E}🎉".to_string());
        let (t, s) = expand_spans("a{title}b", wide);
        assert_eq!(t, "a漢字🎉b");
        assert_eq!((s[0].start, s[0].end), (1, 4), "cleaned value, counted in characters");
        let (t, s) = expand_spans("{nope}{title}", vars);
        assert_eq!((t.as_str(), s[0].start), ("{nope}vim", 6));
        let long = |_: &str| Some("x".repeat(600));
        let (_, s) = expand_spans("{title}{cwd}", long);
        assert_eq!(s.len(), 1, "a value cut away entirely has no span");
        assert_eq!(s[0].end, MAX_CHARS);
    }
}
