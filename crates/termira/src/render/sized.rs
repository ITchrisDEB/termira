//! Drawing of enlarged text blocks (OSC 66): the text is drawn at size `s × n/d` in the block rectangle,
//! aligned according to `v` and `h`, and scaled down if it does not fit in the requested number of cells.

use termira_config::theme::Rgb as TRgb;
use termira_config::Theme;
use termira_term::event::EventListener;
use termira_term::term::Term;

use super::{Frame, Painter, Px};
use crate::font::Style;

fn clip_to(r: Px, c: Px) -> Px {
    let x0 = r.x.max(c.x);
    let y0 = r.y.max(c.y);
    let x1 = (r.x + r.w).min(c.x + c.w);
    let y1 = (r.y + r.h).min(c.y + c.h);
    Px::new(x0, y0, (x1 - x0).max(0), (y1 - y0).max(0))
}

/// Draws every visible block of `term` into `inner` (grid area, padding removed), limited to the rectangle `limit` when there is one
/// (the damage-tracked renderer repaints a band of rows): every pixel inside it gets exactly the operations of the full drawing, in the
/// same order.
#[allow(clippy::too_many_arguments)]
pub(super) fn draw_sized_in<T: EventListener>(f: &mut Frame, p: &mut Painter, term: &Term<T>, inner: Px, th: &Theme, opacity: u8, fg: TRgb, limit: Option<Px>) {
    if f.recording {
        return;
    }
    let (cw, ch) = (p.cw as i32, p.ch as i32);
    for vb in term.sized_visible() {
        let b = &vb.block;
        let rect = Px::new(inner.x + b.col as i32 * cw, inner.y + vb.line * ch, b.cols as i32 * cw, b.rows as i32 * ch);
        let mut clip = clip_to(rect, inner);
        if let Some(l) = limit {
            clip = clip_to(clip, l);
        }
        if clip.w == 0 || clip.h == 0 {
            continue;
        }
        // The block replaces what is underneath, including the letter placed in its top cell.
        f.fill(clip, th.background, opacity);

        let frac = if b.d != 0 { b.n as f32 / b.d as f32 } else { 1.0 };
        let mut px = p.px * b.scale as f32 * frac;
        // Fractional render area: the fraction reduces the height (aligned by `v`); the width stays that of the block, because two
        // half-size characters fit in one cell (specification example: superscripts in pairs). `h` aligns the text in that width.
        let (sub_w, sub_h) = (rect.w, (rect.h as f32 * frac).round() as i32);
        let chars: Vec<char> = b.text.chars().filter(|c| termira_term::width::width_opt(*c) != Some(0)).collect();
        if chars.is_empty() {
            continue;
        }
        let cells_of = |c: char| termira_term::width::width_opt(c).unwrap_or(1).max(1) as i32;
        let total_cells: i32 = chars.iter().map(|c| cells_of(*c)).sum();
        let (mut cw_e, mut ch_e, mut asc_e) = p.fonts.cell_metrics(px, p.line_height);
        // Too wide for the area: scale the text down.
        let need = total_cells * cw_e as i32;
        if need > sub_w && sub_w > 0 {
            px *= sub_w as f32 / need as f32;
            (cw_e, ch_e, asc_e) = p.fonts.cell_metrics(px, p.line_height);
        }
        let used_w = (total_cells * cw_e as i32).min(sub_w.max(1));
        let sub_x = rect.x;
        let sub_y = match b.v {
            1 => rect.y + rect.h - sub_h,
            2 => rect.y + (rect.h - sub_h) / 2,
            _ => rect.y,
        };
        // Horizontal alignment of the text within the block width.
        let mut x = match b.h {
            1 => sub_x + sub_w - used_w,
            2 => sub_x + (sub_w - used_w) / 2,
            _ => sub_x,
        };
        let baseline = sub_y + (sub_h - ch_e as i32).max(0) / 2 + asc_e;
        for c in chars {
            let cells = cells_of(c);
            if let Some(g) = p.cache.get(&mut p.fonts, c, Style::new(false, false), px, cw_e, ch_e, cells as u8) {
                let (gx, gy) = if g.cell_aligned { (x, baseline - asc_e) } else { (x + g.left, baseline - g.bottom - g.h as i32) };
                f.blit(gx, gy, g.w, g.h, &g.data, fg, clip);
            }
            x += cells * cw_e as i32;
        }
    }
}

/// Discreet large text in the top-right corner of `area` (watermark badge). `color` is already blended toward the background by the caller.
pub fn draw_watermark(f: &mut Frame, p: &mut Painter, text: &str, area: Px, color: TRgb) {
    if f.recording || text.is_empty() || area.w < 80 || area.h < 60 {
        return;
    }
    // Height: at most a third of the pane, at most 96 px; reduced if the text is too wide.
    let mut px = ((area.h as f32) / 3.0).clamp(14.0, 96.0);
    let chars: Vec<char> = text.chars().filter(|c| !c.is_control()).collect();
    let (mut cw, mut ch, mut asc) = p.fonts.cell_metrics(px, 1.0);
    let max_w = (area.w - 24).max(40);
    let need = chars.len() as i32 * cw as i32;
    if need > max_w {
        px *= max_w as f32 / need as f32;
        (cw, ch, asc) = p.fonts.cell_metrics(px, 1.0);
    }
    let total = chars.len() as i32 * cw as i32;
    let (mut x, y) = (area.x + area.w - total - 16, area.y + 10);
    let clip = clip_to(Px::new(x.min(area.x + area.w), y, total + 2, ch as i32), area);
    for c in chars {
        if let Some(g) = p.cache.get(&mut p.fonts, c, Style::new(true, false), px, cw, ch, 1) {
            let (gx, gy) = (x + g.left, y + asc - g.bottom - g.h as i32);
            f.blit(gx, gy, g.w, g.h, &g.data, color, clip);
        }
        x += cw as i32;
    }
}
