# termira integration for fish (OSC 133, OSC 7).
#
# Port of src/shell-integration/fish/vendor_conf.d/ghostty-shell-integration.fish
# Original project: Ghostty, commit 19da8d4c75b0f37d3cf53c3718d4538049c3f214
# Copyright (c) 2024 Mitchell Hashimoto, Ghostty contributors -- licence MIT (voir VENDORED.md).
# Changes: termira names and environment variables, removal of Ghostty-specific functions
# (cursor, sudo, ssh, PATH), no OSC 133 marks if fish already emits them (TERMIRA_NATIVE_OSC133=1),
# OSC 7 gated by the "cwd" feature.

function __termira_restore_xdg_data_dir -d "restore the original XDG_DATA_DIRS"
    if not set -q TERMIRA_XDG_DIR
        return
    end
    if not set -q XDG_DATA_DIRS
        return
    end
    set --function --path xdg_data_dirs "$XDG_DATA_DIRS"
    if set --function index (contains --index "$TERMIRA_XDG_DIR" $xdg_data_dirs)
        set --erase --function xdg_data_dirs[$index]
    end
    if set -q xdg_data_dirs[1]
        set --global --export --unpath XDG_DATA_DIRS "$xdg_data_dirs"
    else
        set --erase --global XDG_DATA_DIRS
    end
    set --erase TERMIRA_XDG_DIR
end

function __termira_exit -d "end of setup"
    functions -e __termira_restore_xdg_data_dir
    functions -e __termira_exit
    exit 0
end

__termira_restore_xdg_data_dir

# No integration outside an interactive session.
status --is-interactive || __termira_exit

# Setup runs at the first prompt, so it comes AFTER the other integrations (starship, tide...).
function __termira_setup --on-event fish_prompt -d "Set up termira integration"
    functions -e __termira_setup

    set --local features (string split , $TERMIRA_FEATURES)

    if test "$TERMIRA_NATIVE_OSC133" != 1
        function __termira_mark_prompt_start --on-event fish_prompt --on-event fish_posterror
            if test "$__termira_prompt_state" != prompt-start
                echo -en "\e]133;D\a"
            end
            set --global __termira_prompt_state prompt-start
            echo -en "\e]133;A\a"
        end

        function __termira_mark_output_start --on-event fish_preexec
            set --global __termira_prompt_state pre-exec
            echo -en "\e]133;C;cmdline_url="(string escape --style=url -- "$argv[1]" | string sub --length 12000)"\a"
        end

        function __termira_mark_output_end --on-event fish_postexec
            set --global __termira_prompt_state post-exec
            echo -en "\e]133;D;$status\a"
        end
        __termira_mark_prompt_start
    end

    # OSC 7: fish emits it only for an allowlist of terminals, which does not include us.
    if contains cwd $features
        function __termira_update_cwd_osc --on-variable PWD -d 'Report $PWD to the terminal'
            if status --is-command-substitution || set -q INSIDE_EMACS
                return
            end
            printf \e\]7\;file://%s%s\a $hostname (string escape --style=url $PWD)
        end
        __termira_update_cwd_osc
    end
end

__termira_exit
