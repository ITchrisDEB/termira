//! Embedded integration scripts (`scripts/` directory), versioned with the crate.

/// Script-set version: increment it on every behavior change.
pub const SCRIPTS_VERSION: u32 = 1;

pub const BASH: &str = include_str!("../scripts/bash.bash");
pub const ZSH_ZSHENV: &str = include_str!("../scripts/zsh/zshenv");
pub const ZSH_ZPROFILE: &str = include_str!("../scripts/zsh/zprofile");
pub const ZSH_ZSHRC: &str = include_str!("../scripts/zsh/zshrc");
pub const ZSH_INTEGRATION: &str = include_str!("../scripts/zsh/integration.zsh");
pub const FISH: &str = include_str!("../scripts/fish.fish");
pub const NUSHELL: &str = include_str!("../scripts/nushell.nu");
pub const ELVISH: &str = include_str!("../scripts/elvish.elv");
pub const XONSH: &str = include_str!("../scripts/xonsh.xsh");
pub const TERMINFO_SOURCE: &str = include_str!("../scripts/termira.ti");

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scripts_non_vides_et_sans_gpl() {
        for s in [BASH, ZSH_ZSHENV, ZSH_ZPROFILE, ZSH_ZSHRC, ZSH_INTEGRATION, FISH, NUSHELL, ELVISH, XONSH, TERMINFO_SOURCE] {
            assert!(s.len() > 50);
            assert!(!s.contains("GNU General Public License"));
        }
    }
}
