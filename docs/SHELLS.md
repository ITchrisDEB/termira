# Shell integration (crate `termira-shell`)

termira automatically injects, when the shell starts, scripts that emit:

- OSC 133: `A` start of prompt, `B` start of input, `C` start of output, `D;code` end of command;
- OSC 7: current directory (`file://host/path`, percent-encoded);
- the title (directory at the prompt, command in progress for zsh/xonsh), and `C`..`D` serve as a "command in progress" marker.

Never a modification of `~/.bashrc`, `~/.zshrc` or `config.fish`: everything goes through temporary files
(directory `0700` under `$XDG_RUNTIME_DIR`, removed when the `SpawnPlan` is dropped or after `cleanup()`).

## API

`termira_shell::prepare(shell, args, env) -> SpawnPlan { argv, env, cleanup, shell, injection }`; `prepare_with(&config, ...)`.
The returned environment contains `TERM` (`termira` if the terminfo is installed, otherwise `xterm-256color`), `COLORTERM=truecolor`,
`TERM_PROGRAM=termira`, `TERM_PROGRAM_VERSION`. `plan.notice()` gives the message to display (fallback, partial injection, failure).

## Mechanisms

| Shell | Mechanism (nothing of the user's is modified) |
|---|---|
| bash | temporary `--rcfile`: source the user's rc (provided `--rcfile`, otherwise `~/.bashrc`) then our script. Login shell (`-l`): bash ignores `--rcfile`, an interactive shell is launched and the file replays `/etc/profile` then `~/.bash_profile`/`~/.bash_login`/`~/.profile`. |
| zsh | temporary `ZDOTDIR` whose `.zshenv`, `.zprofile`, `.zshrc` chain the real files (respecting a user's `ZDOTDIR`); original `ZDOTDIR` restored before the user's `.zshrc`. |
| fish | `XDG_DATA_DIRS` prefixed: `fish/vendor_conf.d/termira.fish` (loaded before `config.fish`), variable restored immediately; set up at the first prompt, so after starship/tide. |
| nushell | `vendor/autoload` via `XDG_DATA_DIRS`. Since 0.96 the script replaces the native OSC 133 marks (with no command line) with ours. Unknown version: we abstain. |
| elvish | module `elvish/lib/termira.elv` via `XDG_DATA_DIRS`: **partial** injection, `use termira` still has to be put in `rc.elv`. |
| xonsh | `--rc <file>` which sources `/etc/xonshrc`, `~/.xonshrc`, `~/.config/xonsh/rc.xsh` then our script. |
| dash, sh, ksh, tcsh, cmd, unknown | no injection, explicit message (`SpawnPlan::notice`). |

No injection either for `-c`, `--version`, or running a script (the shell is not interactive).

## Do not double what already exists

- fish >= 4.0 already emits OSC 133: only the missing marks are added (OSC 7). nushell >= 0.96 too, but without the command line: its marks are replaced.
  `force_marks = true` forces reinjection (diagnostic, duplicates). Thresholds: fish 4.9.3 verified; the 4.0 threshold comes from fish's changelog, not rechecked.
- System integrations already active (e.g. `/etc/profile.d/wezterm.sh` or `vte.sh` on some distributions, which set marks in login shells):
  detected at load (functions `__wezterm_semantic_precmd`, `__vte_prompt_command`, `133;C` in `PS0`, `133;` in `PROMPT`);
  we then provide only OSC 7 and the title, without touching `PROMPT_COMMAND` (bash-preexec compatibility).
  Observed: a packaged `wezterm.sh` does not emit `C` in bash, so the cycle is incomplete there when it is active; `WEZTERM_SHELL_SKIP_ALL=1` neutralizes it.
- Themes: the bash/zsh script places itself before (capture of `$?`) and after (wrapping of `PS1`/`PROMPT`) the user's hooks, does not double a prompt that already contains `133;A`
  (powerlevel10k with `POWERLEVEL9K_TERM_SHELL_INTEGRATION`), and rewrites `PS1` at every prompt without stacking it (starship, pure, oh-my-posh).

## Configuration

Section `[shell_integration]` (`ShellIntegrationConfig::to_toml()` gives the template): `enabled`, `disabled_shells`, `cwd`, `title`,
`force_marks`, `set_env`, `term`. Environment variable `TERMIRA_SHELL_INTEGRATION=0` to disable everything without touching the configuration.

## terminfo and SSH

`crates/termira-shell/scripts/termira.ti` (inherits from `xterm-256color`, adds `RGB`/`Tc` and the extended capabilities `Smulx`, `Setulc`, `Sync` so tmux passes styled underlines, underline colour and synchronized output through); `termira_shell::install_terminfo()` calls `tic -x` into `~/.terminfo`
(explicit error if `tic` is absent: `TERM=xterm-256color` is then used). `termira_shell::persistent_session_command()` provides a command
a command to pass to `ssh -t host`: it runs `termira terminfo install` (Rust subcommand, no dependency on a shell script; `tic` must exist on the host) then attaches the persistent session. It assumes `termira` is installed on the host.

**Without `termira` on the host** (launcher entry "ssh: <host> (install the terminfo into the host's `~/.terminfo`, without termira there)"): choosing the entry
counts as confirmation. `termira_shell::ssh::terminfo_via_tic_then(after)` builds one string for `ssh -t <host>`: if `tic` exists on the host, the
`.ti` source (embedded in a quoted here-document) is compiled with `tic -x` into `~/.terminfo`; if not, a message names the package to install
(`ncurses-bin` / `ncurses`), nothing is written and `TERM=xterm-256color` stays in use. `after` (here `exec "${SHELL:-sh}" -l`) runs in both cases, so the
login is never blocked. No `tic` is needed on the local machine. Tests: `ssh::tests` (real install into a throwaway `HOME`, missing `tic`, `sh -n` parsing under
sh/bash/dash/zsh/ksh) and `tests/ssh_reel.rs` (real `sshd`, ignored by default).

## CI matrix

The CI: a first job (Debian 13: vendored check, clippy, tests, GPU build, man pages, licences) is followed by the `distros` job,
which runs `cargo test --workspace` on Debian 12, Ubuntu 24.04 and Fedora 43 containers, one at a time (`max-parallel: 1`, `cancel-in-progress: false` kept).
Each distribution ships other versions of the shells (for example fish 3.6 / 3.7 / 4.2, elvish 0.19 / 0.20 / 0.21, xonsh 0.13 / 0.14 / 0.24); the log prints them.
nushell stays at a single pinned version (official archives with published digests). Reproduced locally with podman.

## Support and test matrix (2026-11-27)

| Shell | Version tested | Status | Detail |
|---|---|---|---|
| bash | 5.3.20 | **tested** (real PTY) | A,B,C,D;1,A,B in order, OSC 7, `~/.bashrc` loaded; login shell tested |
| zsh | 5.9.2 | **tested** (real PTY) | same; login shell tested with system integration already active; user `ZDOTDIR` chained |
| fish | 4.9.3 | **tested** (real PTY) | native marks + injected OSC 7, `config.fish` loaded; script ported from Ghostty tested in `force_marks` mode |
| nushell | 0.117.0 | **tested** (real PTY, container) | its native OSC 133 marks have no command line: the script cuts them (`osc133`, `osc633`) and emits A, C+line, D from the hooks; native OSC 7 kept. Before 0.96: old boolean setting, **not tested** (no binary from that era) |
| elvish | 0.21.0 | **tested** (real PTY, container) | partial injection (`use termira` in `rc.elv`), A, C+line, D, OSC 7; no B |
| xonsh | 0.19.4 | **tested** (real PTY, container) | **bug fixed**: the marks went through the prompt text, from which prompt_toolkit strips `ESC ]` sequences; they now go through the events (`on_pre_prompt`, `on_precommand`, `on_postcommand`). No B |
| starship | 1.22.1 | **tested** (container, with bash and zsh) | `starship_respecte_si_installe` |
| powerlevel10k | - | tested locally (`tests/pty.rs::zsh_powerlevel10k_marques`, `tests/resize_p10k.rs`; Arch package) | not in CI: no Debian 13 package (`zsh-theme-powerlevel10k` absent) |
| oh-my-posh | bash, zsh | `pty.rs::oh_my_posh_respecte_si_installe` (v33.4.1 official binary, marks `ABCDAB`) | tested; CI installs the binary with a pinned SHA-256 |
| pure | - | not tested | handled by design (see above); it is a zsh plugin cloned from git, with no release binary or published digest, so CI does not install it |

`cargo test -p termira-shell` runs the tests (absent shells are reported "not tested: shell absent" on stderr, visible with `-- --nocapture`).

## Provenance

See `VENDORED.md`: only the fish script is a port (Ghostty, MIT). Ghostty's bash, zsh and elvish scripts derive from kitty (GPLv3) and were **not** taken.

## Command line in the C mark

zsh and fish send the typed command with `OSC 133;C;cmdline_url=…` (see BLOCKS.md). **bash too** since 2026-11-28 (read from the history by `PS0`; if the command is not recorded, `HISTCONTROL=ignorespace`, nothing is sent rather than a wrong line; a small subprocess per command). nushell, elvish and xonsh do it since 2026-11-28, verified for real (`crates/termira-shell/tests/pty_multi.rs`, 7 shells).
reading the screen.

## How the absent shells are tested

`tests/pty_multi.rs` launches each shell found in `PATH` in a real PTY, types `cd /usr` then `echo bonjour`, and checks the mark cycle, OSC 7, the output and the command line of the C mark. An absent shell is reported "ignored" and the test passes. The CI installs elvish, xonsh, ksh, tcsh via apt, nushell from its official archive with a pinned SHA-256 digest. Locally: a Debian 13 container with the same packages is enough. oh-my-posh v33.4.1 is installed the same way (single binary, pinned SHA-256 from the release's `checksums.txt`). Not tested: ksh and tcsh (installed, no integration written), pure (a git-distributed zsh plugin: no release binary to pin); powerlevel10k only locally.
