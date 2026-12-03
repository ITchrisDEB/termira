# termira integration for bash: OSC 133 (A, B, C, D;code), OSC 7 (directory), title.
# Original project script (MIT), written from the public sequence specifications alone.
# Compatible with starship, oh-my-posh, pure: we insert BEFORE (capture of $?) and AFTER (prompt marks)
# the user's PROMPT_COMMAND entries, and we rewrite PS1 on every prompt without stacking it.
[[ $- == *i* ]] || return 0
[[ -n ${__termira_loaded-} ]] && return 0
__termira_loaded=1

# An integration already present (e.g. /etc/profile.d/vte.sh in a login shell) puts C in PS0:
# we then duplicate neither A/B/C nor D, and provide only OSC 7 and the title.
[[ ${PS0-} == *'133;C'* ]] && __termira_native=1
for __termira_f in __wezterm_semantic_precmd __vte_prompt_command; do # WezTerm and VTE system integrations
  declare -F "$__termira_f" >/dev/null 2>&1 && __termira_native=1
done
unset __termira_f

__termira_feature() { [[ ,${TERMIRA_FEATURES-}, == *,"$1",* ]]; }

# Percent-encoding of a path (bytes outside [A-Za-z0-9/._~:@-]).
__termira_urlenc() {
  local LC_ALL=C s=$1 out='' c i
  for ((i = 0; i < ${#s}; i++)); do
    c=${s:i:1}
    case $c in
      [a-zA-Z0-9/._~:@-]) out+=$c ;;
      *) printf -v c '%%%02X' "'$c"; out+=$c ;;
    esac
  done
  REPLY=$out
}

# First link: status of the last command (D) and removal of our PS1 wrapping.
__termira_first() {
  local ret=$?
  [[ -n ${__termira_native-} ]] && return "$ret"
  if [[ $PS1 == "${__termira_wrapped-}" ]]; then PS1=$__termira_orig_ps1; fi
  if [[ -n ${__termira_ran+x} ]]; then # not `-v`: bash 3.2 (macOS) lacks it
    printf '\e]133;D;%s\a' "$ret"
    unset __termira_ran
  fi
  return "$ret"
}

# Last link: A at the start of the prompt, B at the end (start of input), OSC 7, title.
__termira_last() {
  local ret=$?
  __termira_prompt_hist=$HISTCMD
  if [[ -z ${__termira_native-} ]]; then
    __termira_orig_ps1=$PS1
    if [[ $PS1 != *'133;A'* ]]; then # the prompt already marks itself: do not duplicate
      PS1='\[\e]133;A\a\]'$PS1'\[\e]133;B\a\]'
    fi
    __termira_wrapped=$PS1
  fi
  if __termira_feature cwd && [[ ${__termira_cwd-} != "$PWD" ]]; then
    __termira_cwd=$PWD
    __termira_urlenc "$PWD"
    printf '\e]7;file://%s%s\a' "${HOSTNAME//[[:cntrl:]]/}" "$REPLY"
  fi
  if __termira_feature title; then printf '\e]2;%s\a' "${PWD/#"$HOME"/\~}"; fi
  return "$ret"
}

# Command line of the command in progress (joined to the C mark; see docs/BLOCKS.md). Read from history; it is supplied
# only if its number is the one a new entry would have had when the prompt was displayed (`__termira_prompt_hist`): an unrecorded command
# (`HISTCONTROL=ignorespace`, `ignoreboth`) would leave the previous, wrong one: we then send nothing.
__termira_cmdline() {
  local h num
  h=$(HISTTIMEFORMAT= builtin history 1 2>/dev/null) || return 0
  h=${h#"${h%%[![:space:]]*}"}
  num=${h%%[[:space:]]*}
  [[ $num == "${__termira_prompt_hist-}" ]] || return 0
  h=${h#*[[:space:]]}
  h=${h#"${h%%[![:space:]]*}"}
  __termira_urlenc "$h"
  printf '%s' "${REPLY:0:12000}"
}

# C (start of output) in PS0; the expansion also sets __termira_ran so we know a command ran.
[[ -n ${__termira_native-} ]] || PS0=${PS0-}$'\e]133;C;cmdline_url=''$(__termira_cmdline)'$'\a''${__termira_ran:=}'

if [[ -n ${__termira_native-} && $(declare -p precmd_functions 2>/dev/null) == 'declare -a'* ]]; then
  # bash-preexec (WezTerm...): do not touch PROMPT_COMMAND, which must stay in the order it expects.
  precmd_functions+=(__termira_last)
elif [[ $(declare -p PROMPT_COMMAND 2>/dev/null) == 'declare -a'* ]]; then
  PROMPT_COMMAND=(__termira_first "${PROMPT_COMMAND[@]}" __termira_last)
else
  # Newlines, not `;`: a value that already ends with `;` (`history -a; `) or `&` would otherwise give a syntax error.
  PROMPT_COMMAND="__termira_first"$'\n'"${PROMPT_COMMAND:+$PROMPT_COMMAND$'\n'}__termira_last"
fi
