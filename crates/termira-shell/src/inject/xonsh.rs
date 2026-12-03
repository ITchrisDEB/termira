//! xonsh: `--rc <generated file>`; that file first sources the user's usual rc files
//! (/etc/xonshrc, ~/.xonshrc, ~/.config/xonsh/rc.xsh), then our script.

use super::{Ctx, Injection};
use crate::scripts;
use std::io;

pub(super) fn inject(ctx: &mut Ctx) -> io::Result<Injection> {
    if let Some(why) = ctx.non_interactive_hint(&["--command", "--version", "--help"]) {
        return Ok(Injection::Skipped(why));
    }
    if ctx.args.iter().any(|a| matches!(a.to_string_lossy().as_ref(), "--rc" | "--no-rc")) {
        return Ok(Injection::Skipped("--rc / --no-rc already supplied by the user".into()));
    }
    let rc = format!(
        "import os as __termira_o\n\
         for __termira_f in ['/etc/xonshrc', __termira_o.path.expanduser('~/.xonshrc'), __termira_o.path.expanduser('~/.config/xonsh/rc.xsh')]:\n\
         \x20   if __termira_o.path.isfile(__termira_f):\n\
         \x20       source @(__termira_f)\n\
         {}",
        scripts::XONSH
    );
    let path = ctx.write("integration.xsh", &rc)?;
    ctx.args.insert(0, path.into());
    ctx.args.insert(0, "--rc".into());
    ctx.features();
    Ok(Injection::Active)
}
