//! nushell: a `vendor/autoload` file (via XDG_DATA_DIRS). Before 0.96 it enables `shell_integration`; since then, nushell already emits
//! OSC 133 but without the command line in the C mark: the script replaces its marks with ours (see scripts/nushell.nu).
//! Unknown version: we skip injection, because the format of this setting has changed.

use super::{Ctx, Injection};
use crate::scripts;
use std::io;

pub(super) fn inject(ctx: &mut Ctx) -> io::Result<Injection> {
    if let Some(why) = ctx.non_interactive_hint(&["--commands", "--version", "--help"]) {
        return Ok(Injection::Skipped(why));
    }
    if ctx.info.version.is_none() {
        return Ok(Injection::Skipped("unknown nushell version: injection skipped".into()));
    }
    let file = ctx.write("nushell/vendor/autoload/termira.nu", scripts::NUSHELL)?;
    let root = file.ancestors().nth(4).map(|p| p.to_owned()).unwrap_or_default();
    ctx.prepend_xdg(&root);
    ctx.features();
    Ok(Injection::Active)
}
