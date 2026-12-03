//! zsh: a temporary ZDOTDIR whose files chain to the real ones (see `scripts/zsh/`). The original ZDOTDIR
//! (or its absence) is restored before the user's .zshrc is loaded.

use super::{Ctx, Injection};
use crate::scripts;
use std::io;

pub(super) fn inject(ctx: &mut Ctx) -> io::Result<Injection> {
    if let Some(why) = ctx.non_interactive_hint(&["--version", "--help"]) {
        return Ok(Injection::Skipped(why));
    }
    let orig = ctx.get("ZDOTDIR");
    ctx.write(".zshenv", scripts::ZSH_ZSHENV)?;
    ctx.write(".zprofile", scripts::ZSH_ZPROFILE)?;
    ctx.write(".zshrc", scripts::ZSH_ZSHRC)?;
    let dir = ctx.write("integration.zsh", scripts::ZSH_INTEGRATION)?.parent().map(|p| p.to_owned()).unwrap_or_default();
    ctx.set("ZDOTDIR", dir.clone());
    ctx.set("TERMIRA_ZDOTDIR_TMP", dir);
    if let Some(o) = orig {
        ctx.set("TERMIRA_ZDOTDIR_ORIG", o);
    }
    ctx.features();
    Ok(Injection::Active)
}
