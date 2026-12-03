//! fish: XDG_DATA_DIRS prefixed with a temporary directory containing `fish/vendor_conf.d/` (loaded before
//! config.fish, without modifying it). The script restores XDG_DATA_DIRS, then waits for the first prompt.

use super::{Ctx, Injection};
use crate::scripts;
use std::io;

pub(super) fn inject(ctx: &mut Ctx) -> io::Result<Injection> {
    if let Some(why) = ctx.non_interactive_hint(&["--command", "--version", "--help"]) {
        return Ok(Injection::Skipped(why));
    }
    let native = ctx.native.osc133;
    if native && !ctx.cfg.cwd {
        return Ok(Injection::Native("fish emits OSC 133 itself (version >= 4.0)".into()));
    }
    let dir = ctx.write("fish/vendor_conf.d/termira.fish", scripts::FISH)?;
    let root = dir.ancestors().nth(3).map(|p| p.to_owned()).unwrap_or_default();
    ctx.prepend_xdg(&root);
    if native {
        ctx.set("TERMIRA_NATIVE_OSC133", "1");
    }
    ctx.features();
    Ok(Injection::Active)
}
