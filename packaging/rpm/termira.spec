# RPM package of termira. Built by packaging/rpm/build.sh (Fedora container, rpmbuild) from a tarball of the working tree
# (top-level directory termira-<version>). Rust is the pinned toolchain from rustup (the distribution's is older than the
# one the CI uses), found in PATH by the build script. Not a Fedora-policy package: no vendored sources, network at build time.
%global debug_package %{nil}
%global _build_id_links none

Name:           termira
Version:        %{?pkgver}%{!?pkgver:1.7.0}
Release:        1%{?dist}
Summary:        Tiling terminal emulator written in Rust
License:        MIT
URL:            https://github.com/ITchrisDEB/termira
Source0:        termira-%{version}.tar.gz

BuildRequires:  gcc
BuildRequires:  ncurses
BuildRequires:  desktop-file-utils
Requires:       hicolor-icon-theme
Recommends:     fontconfig
Recommends:     dejavu-sans-mono-fonts
Recommends:     libxkbcommon
Recommends:     libxkbcommon-x11
Recommends:     libwayland-client
Recommends:     libX11
# GPU renderer (loaded at run time; the CPU renderer takes over without them).
Recommends:     vulkan-loader
Recommends:     libglvnd-egl
Recommends:     mesa-vulkan-drivers

%description
termira is a GPU-accelerated terminal emulator with tabs, splits, a multiplexer
daemon, shell integration and a command-line control interface.

%prep
%autosetup -n termira-%{version}

%build
# Build paths (home, cargo registry, sources) are replaced by neutral ones in the binary (no local path is shipped).
export RUSTFLAGS="${RUSTFLAGS:-} --remap-path-prefix=$HOME=/build --remap-path-prefix=${CARGO_HOME:-$HOME/.cargo}=/cargo --remap-path-prefix=$PWD=/termira"
cargo build --release --locked -p termira

%install
install -Dm755 "${CARGO_TARGET_DIR:-target}/release/termira" %{buildroot}%{_bindir}/termira
strip %{buildroot}%{_bindir}/termira || :
install -Dm644 data/termira.desktop %{buildroot}%{_datadir}/applications/termira.desktop
for f in data/icons/termira-*.png; do
  n=${f##*/termira-}; n=${n%.png}
  install -Dm644 "$f" %{buildroot}%{_datadir}/icons/hicolor/${n}x${n}/apps/termira.png
done
install -Dm644 data/icons/termira.svg %{buildroot}%{_datadir}/icons/hicolor/scalable/apps/termira.svg
for f in man/*.1; do install -Dm644 "$f" %{buildroot}%{_mandir}/man1/${f##*/}; done
for f in man/*.5; do install -Dm644 "$f" %{buildroot}%{_mandir}/man5/${f##*/}; done
install -Dm644 completions/termira.bash %{buildroot}%{_datadir}/bash-completion/completions/termira
install -Dm644 completions/termira.zsh %{buildroot}%{_datadir}/zsh/site-functions/_termira
install -Dm644 completions/termira.fish %{buildroot}%{_datadir}/fish/vendor_completions.d/termira.fish
install -d %{buildroot}%{_datadir}/terminfo
tic -x -o %{buildroot}%{_datadir}/terminfo crates/termira-shell/scripts/termira.ti

%check
desktop-file-validate %{buildroot}%{_datadir}/applications/termira.desktop

%files
%license LICENSE NOTICE THIRD_PARTY_LICENSES
%{_bindir}/termira
%{_datadir}/applications/termira.desktop
%{_datadir}/icons/hicolor/*/apps/termira.*
%{_mandir}/man1/termira*.1*
%{_mandir}/man5/termira*.5*
%{_datadir}/bash-completion/completions/termira
%{_datadir}/zsh/site-functions/_termira
%{_datadir}/fish/vendor_completions.d/termira.fish
%{_datadir}/terminfo/t/termira*
%dir %{_datadir}/terminfo
%changelog
* Fri Dec 25 2026 termira contributors <noreply@example.invalid> - 1.7.0-1
- 1.7.0: script events and attached plugins, new script effects, auto_profile by machine/OS/day/hour,
  status bar colours and clickable zones, plugin run/api, plugin tools in a split, tab or floating pane.

* Thu Dec 24 2026 termira contributors <noreply@example.invalid> - 1.6.5-1
- 1.6.5: FreeBSD support and package; file transfers refuse symbolic links on every system (O_NOFOLLOW per system).

* Thu Dec 24 2026 termira contributors <noreply@example.invalid> - 1.6.4-1
- 1.6.4: tab title template, optional status bar, more title variables ({git_branch}, {exit}, {host}, {time}...).

* Thu Dec 10 2026 termira contributors <noreply@example.invalid> - 1.6.3-1
- 1.6.3: a session restore no longer shows a frozen copy of the program that was running when termira closed.

* Thu Dec 10 2026 termira contributors <noreply@example.invalid> - 1.6.2-1
- 1.6.2: "Plugins" submenu in the right-click menu (every [[plugins]] entry, with the context of the clicked pane).

* Thu Dec 10 2026 termira contributors <noreply@example.invalid> - 1.6.1-1
- 1.6.1: files dragged from a file manager can be dropped on the window under Wayland (path quoted and pasted into the
  pane under the pointer); dropped files are pasted (bracketed paste) on every platform.

* Wed Dec 09 2026 termira contributors <noreply@example.invalid> - 1.6.0-1
- 1.6.0: settings window fixes (values follow a reload, real text fields with cursor and paste, leader delay, theme lists
  by brightness, selection kept on screen and on its page), background image drawn by the GPU renderer, line times never
  over the text, aligned comments kept aligned.

* Tue Dec 08 2026 termira contributors <noreply@example.invalid> - 1.5.0-1
- 1.5.0: every setting seen in a pane belongs to the profile, [appearance] becomes [window] (old files migrated with a
  backup), clearer settings window, agent menu lists only the agents found (login shell PATH), Kiro and 7 more agents.

* Mon Dec 07 2026 termira contributors <noreply@example.invalid> - 1.4.0-1
- 1.4.0: Agent menu (launch Claude Code, Codex, Gemini, OpenCode, Aider and others), translucent CPU renderer on Wayland,
  macOS title bar follows the terminal opacity, clear error when libxkbcommon-x11 is missing.

* Sun Dec 06 2026 termira contributors <noreply@example.invalid> - 1.3.1-1
- 1.3.1: GPU renderer by default on the GPU that drives the screen, window opacity slider, blur, automatic contrast, termira gpu.

* Fri Dec 04 2026 termira contributors <noreply@example.invalid> - 1.3.0-1
- 1.3.0: WezTerm configuration import (command and settings window), Aider agent tracking, settings search field fix.

* Thu Dec 03 2026 termira contributors <noreply@example.invalid> - 1.2.0-1
- 1.2.0: settings window, broadcast groups picked from a list, drag and drop of panes and tabs, idle CPU fix with ibus.

* Wed Dec 02 2026 termira contributors <noreply@example.invalid> - 1.1.0-1
- 1.1.0: macOS port (CoreText text, Metal GPU), split-right/split-down actions, font fixes.

* Tue Dec 01 2026 termira contributors <noreply@example.invalid> - 1.0.0-1
- First release: 1.0.0.

* Mon Nov 30 2026 termira contributors <noreply@example.invalid> - 0.1.0-1
- Initial package
