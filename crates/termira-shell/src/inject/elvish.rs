//! elvish: the module is placed in `XDG_DATA_DIRS/elvish/lib`, but elvish has no automatic
//! loading mechanism: `use termira` must appear in rc.elv (partial injection).

use super::{Ctx, Injection};
use crate::scripts;
use std::io;

pub(super) fn inject(ctx: &mut Ctx) -> io::Result<Injection> {
    if let Some(why) = ctx.non_interactive_hint(&["--version", "--help"]) {
        return Ok(Injection::Skipped(why));
    }
    let file = ctx.write("elvish/lib/termira.elv", scripts::ELVISH)?;
    let root = file.ancestors().nth(3).map(|p| p.to_owned()).unwrap_or_default();
    ctx.prepend_xdg(&root);
    ctx.features();
    Ok(Injection::Partial(
        "elvish module available: add `if (eq $E:TERM_PROGRAM termira) { use termira }` to rc.elv".into(),
    ))
}
