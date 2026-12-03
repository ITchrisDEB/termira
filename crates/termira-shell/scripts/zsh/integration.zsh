# termira integration for zsh: OSC 133 (A, B, C, D;code), OSC 7, title.
# Original project script (MIT). Compatible with starship, powerlevel10k, pure: we run first
# in precmd (capture of $?) and last (PROMPT wrapping), without stacking the marks.
[[ -o interactive ]] || return 0
[[ -n ${__termira_loaded-} ]] && return 0
typeset -g __termira_loaded=1 __termira_ran= __termira_cwd=

__termira_feature() { [[ ,${TERMIRA_FEATURES-}, == *,"$1",* ]] }

__termira_urlenc() {
  local LC_ALL=C s=$1 c i
  REPLY=
  for ((i = 1; i <= ${#s}; i++)); do
    c=$s[i]
    case $c in
      [a-zA-Z0-9/._~:@-]) REPLY+=$c ;;
      *) REPLY+=$(printf '%%%02X' "'$c") ;;
    esac
  done
}

# powerlevel10k with TERM_SHELL_INTEGRATION emits A, B, C and D itself (our zshrc enables it): we then only
# provide OSC 7 and the title, otherwise every mark would be doubled.
__termira_p10k_marks() { (( $+functions[p10k] )) && [[ ${POWERLEVEL9K_TERM_SHELL_INTEGRATION-} == (true|1|yes|on) ]] }

__termira_precmd_first() {
  local ret=$?
  if [[ -n $__termira_ran ]] && ! __termira_p10k_marks; then
    builtin print -rn -- $'\e]133;D;'$ret$'\a'
    __termira_ran=
  fi
  return $ret
}

__termira_precmd_last() {
  local ret=$?
  # If the theme already marks the prompt (p10k with TERM_SHELL_INTEGRATION), do not duplicate.
  # With p10k, the marks come from its own prompt (POWERLEVEL9K_TERM_SHELL_INTEGRATION, set by our zshrc):
  # it rebuilds PROMPT after us on every precmd, and our wrapping would be doubled on the first prompt.
  __termira_p10k_marks || [[ $PROMPT == *'133;A'* ]] || PROMPT=$'%{\e]133;A\a%}'$PROMPT$'%{\e]133;B\a%}'
  if __termira_feature cwd && [[ $__termira_cwd != $PWD ]]; then
    __termira_cwd=$PWD
    __termira_urlenc $PWD
    builtin print -rn -- $'\e]7;file://'${HOST//[[:cntrl:]]/}$REPLY$'\a'
  fi
  __termira_feature title && builtin print -rn -- $'\e]2;'${(%):-%~}$'\a'
  return $ret
}

__termira_preexec() {
  __termira_feature title && builtin print -rn -- $'\e]2;'${1//[[:cntrl:]]/}$'\a'
  __termira_p10k_marks && { __termira_ran=1; return 0 }
  # The command line accompanies the C mark: read here, it is exact, even if the theme redraws the prompt.
  __termira_urlenc ${1//[[:cntrl:]]/ }
  builtin print -rn -- $'\e]133;C;cmdline_url='${REPLY[1,12000]}$'\a'
  __termira_ran=1
}

# Marks already set by a system integration (e.g. /etc/profile.d/vte.sh): do not duplicate them,
# provide only OSC 7 and the title.
if [[ $PROMPT == *']133;'* ]] || (( $+functions[__wezterm_semantic_precmd] + $+functions[__vte_precmd] )); then
  __termira_precmd_last() {
    if __termira_feature cwd && [[ $__termira_cwd != $PWD ]]; then
      __termira_cwd=$PWD
      __termira_urlenc $PWD
      builtin print -rn -- $'\e]7;file://'${HOST//[[:cntrl:]]/}$REPLY$'\a'
    fi
    __termira_feature title && builtin print -rn -- $'\e]2;'${(%):-%~}$'\a'
  }
  precmd_functions+=(__termira_precmd_last)
else
  preexec_functions+=(__termira_preexec)
  precmd_functions=(__termira_precmd_first $precmd_functions __termira_precmd_last)
fi
