//! Snippets to source in the shell: OSC 133 prompt marks and the OSC 7 working directory.

use crate::enums::ShellArg;

pub const BASH_INTEGRATION: &str = r#"# termira shell integration (bash)
if [ -n "$TERMIRA_PANE" ] && [ -z "$__termira_integrated" ]; then
  __termira_integrated=1
  __termira_precmd() {
    local s=$?
    printf '\033]133;D;%s\007' "$s"
    printf '\033]7;file://%s%s\007' "${HOSTNAME}" "$(printf '%s' "$PWD" | sed 's/%/%25/g; s/ /%20/g')"
    printf '\033]133;A\007'
    return $s
  }
  PS1="${PS1}\[\033]133;B\007\]"
  PS0='\033]133;C\007'
  PROMPT_COMMAND="__termira_precmd${PROMPT_COMMAND:+;$PROMPT_COMMAND}"
fi
"#;

pub const ZSH_INTEGRATION: &str = r#"# termira shell integration (zsh)
if [[ -n $TERMIRA_PANE && -z $__termira_integrated ]]; then
  __termira_integrated=1
  __termira_precmd() { local s=$?; print -n "\e]133;D;${s}\a\e]7;file://${HOST}${PWD// /%20}\a\e]133;A\a" }
  __termira_preexec() { print -n "\e]133;C\a" }
  autoload -Uz add-zsh-hook
  add-zsh-hook precmd __termira_precmd
  add-zsh-hook preexec __termira_preexec
  PS1="${PS1}%{\e]133;B\a%}"
fi
"#;

pub const FISH_INTEGRATION: &str = r#"# termira shell integration (fish)
if set -q TERMIRA_PANE; and not set -q __termira_integrated
  set -g __termira_integrated 1
  function __termira_prompt --on-event fish_prompt
    set -l s $status
    printf '\033]133;D;%s\007\033]7;file://%s%s\007\033]133;A\007' $s (hostname) (string escape --style=url -- $PWD)
  end
  function __termira_preexec --on-event fish_preexec
    printf '\033]133;C\007'
  end
end
"#;

pub fn shell_integration(s: ShellArg) -> &'static str {
    match s {
        ShellArg::Bash => BASH_INTEGRATION,
        ShellArg::Zsh => ZSH_INTEGRATION,
        ShellArg::Fish => FISH_INTEGRATION,
    }
}
