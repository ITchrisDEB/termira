//! Speculative local echo: characters typed on a remote pane and not yet confirmed by the server are drawn underlined
//! over the screen (the policy is in `termira_mux::predict`).

use termira_config::Theme;
use termira_mux::predict::Overlay;

use super::{Frame, Painter, Px};
use crate::font::Style;

/// Draws `overlays` (row, column, character) over the pane drawn in `area`.
pub fn draw_predictions(f: &mut Frame, p: &mut Painter, area: Px, padding: i32, overlays: &[Overlay], th: &Theme) {
    let (cw, ch, asc) = (p.cw as i32, p.ch as i32, p.ascent);
    let inner = Px::new(area.x + padding, area.y + padding, area.w - padding * 2, area.h - padding * 2);
    for o in overlays {
        let (x, y) = (inner.x + o.col as i32 * cw, inner.y + o.row as i32 * ch);
        if x + cw > inner.x + inner.w || y + ch > inner.y + inner.h {
            continue;
        }
        f.fill(Px::new(x, y, cw, ch), th.background, 255);
        if o.ch != ' '
            && let Some(g) = p.cache.get(&mut p.fonts, o.ch, Style::new(false, false), p.px, p.cw, p.ch, 1)
        {
            let (gx, gy) = if g.cell_aligned { (x, y) } else { (x + g.left, y + asc - g.bottom - g.h as i32) };
            f.blit(gx, gy, g.w, g.h, &g.data, th.foreground, inner);
        }
        let thick = (ch / 16).max(1);
        let uy = (y + asc + 1 + thick).min(y + ch - thick);
        f.fill(Px::new(x, uy, cw, thick), th.foreground, 255);
    }
}
