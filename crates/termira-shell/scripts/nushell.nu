# termira integration for nushell. Loaded via XDG_DATA_DIRS/nushell/vendor/autoload. Original project script (MIT).
# Verified with nushell 0.117 (`pty_multi.rs` tests, Debian 13 container).
#
# Before 0.96: simply enable `shell_integration` (boolean).
# Since 0.100: nushell emits OSC 133 itself, but without the command line in the C mark. We therefore turn off its OSC 133 marks
# (and OSC 633, specific to VS Code) and emit ours from the hooks: A before the prompt, C with `cmdline_url=` before
# execution, D with the exit code at the next prompt. OSC 7 stays nushell's. B (start of input) is not emitted.
if (($env.config.shell_integration | describe) == "bool") {
    $env.config = ($env.config | upsert shell_integration true)
} else {
    $env.config = ($env.config | upsert shell_integration.osc133 false | upsert shell_integration.osc633 false)
    $env.__termira_ran = false
    let pre_prompt = {||
        let esc = (char --integer 27)
        let bel = (char --integer 7)
        let d = if $env.__termira_ran { $"($esc)]133;D;($env.LAST_EXIT_CODE)($bel)" } else { "" }
        $env.__termira_ran = false
        print --no-newline $"($d)($esc)]133;A($bel)"
    }
    let pre_execution = {||
        let esc = (char --integer 27)
        let bel = (char --integer 7)
        $env.__termira_ran = true
        print --no-newline $"($esc)]133;C;cmdline_url=((commandline) | url encode --all)($bel)"
    }
    $env.config = ($env.config
        | upsert hooks.pre_prompt (($env.config.hooks?.pre_prompt? | default []) | append $pre_prompt)
        | upsert hooks.pre_execution (($env.config.hooks?.pre_execution? | default []) | append $pre_execution))
}
