//! Drawing one frame: tab bar, panes, title and search bars, and overlays.

use std::time::Instant;

use termira_config::theme::Rgb;
use termira_term::term::TermMode;

use crate::app::App;
use crate::render::{self, Frame, PaneStyle, Px};
use crate::ui::{self, Overlay, TabInfo, TitleInfo};

impl App {
    pub fn draw(&mut self) {
        let Some(window) = self.window.clone() else { return };
        let size = window.inner_size();
        let (w, h) = (size.width.max(1) as usize, size.height.max(1) as usize);
        if self.frame.w != w || self.frame.h != h {
            self.frame.resize(w, h);
            self.layout();
        }
        // Wayland blur region follows the window size (nothing is sent when it did not change).
        #[cfg(all(unix, not(target_os = "macos")))]
        if matches!(self.blur, Some(Some(_))) {
            let on = self.wants_blur();
            self.sync_background_effect(on);
        }
        // Pull the big pieces out of self so drawing can borrow the rest freely.
        let Some(mut painter) = self.painter.take() else { return };
        let mut frame = std::mem::replace(&mut self.frame, Frame::new(0, 0));
        self.hits.clear();
        self.row_caches.retain(|id, _| self.panes.contains_key(id));
        #[cfg(feature = "gpu")]
        let gpu_on = self.gpu.is_some();
        #[cfg(not(feature = "gpu"))]
        let gpu_on = false;
        frame.recording = gpu_on;
        frame.cmds.clear();
        frame.generation = painter.cache.generation;
        if !gpu_on {
            frame.pix.fill(0);
        }

        let theme = self.current_theme();
        let chrome = self.chrome;
        let prof_focus = self.focused_id().map(|i| self.profile_of(i)).unwrap_or_else(|| self.cfg.profile(None).clone());
        let opacity = (self.cli.opacity.unwrap_or(prof_focus.opacity) * 255.0).round() as u8;
        let whole = Px::new(0, 0, w as i32, h as i32);
        if opacity == 255 {
            frame.fill(whole, theme.background, opacity);
        } else {
            let holes: Vec<Px> = self.ws.tabs.get(self.ws.active).map(|t| t.panes()).unwrap_or_default().iter().filter_map(|id| self.pane_boxes.get(id).map(|b| b.1)).collect();
            for r in whole.minus(&holes) {
                frame.fill(r, theme.background, opacity);
            }
        }

        // Tab bar
        if self.tab_bar_visible() && self.tab_area.h > 0 {
            let tabs: Vec<TabInfo> = self
                .ws
                .tabs
                .iter()
                .map(|t| TabInfo {
                    label: self.tab_label(t),
                    numbered: self.cfg.window.tab_title_template.is_empty(),
                    activity: t.panes().iter().any(|i| self.panes.get(i).is_some_and(|p| p.noticed)),
                })
                .collect();
            let b = match self.broadcast {
                termira_ipc::BroadcastMode::Off => self.share_summary(),
                termira_ipc::BroadcastMode::All => Some("BROADCAST ALL".to_string()),
                termira_ipc::BroadcastMode::Tab => Some("BROADCAST TAB".to_string()),
                termira_ipc::BroadcastMode::Group => Some("BROADCAST GROUP".to_string()),
            };
            ui::draw_tab_bar(&mut frame, &mut painter, &chrome, self.tab_area, &tabs, self.ws.active, b.as_deref(), &mut self.hits);
        }

        // Status bar
        if self.status_area.h > 0 {
            let ((l, ls), (r, rs)) = self.status_line();
            let (fg, bg) = self.status_colors(&theme);
            let on_click = &self.cfg.window.status_bar.on_click;
            let clickable = |n: &str| on_click.contains_key(n);
            let view = ui::StatusView {
                left: &l,
                right: &r,
                left_spans: &ls,
                right_spans: &rs,
                fg,
                bg,
                clickable: &clickable,
                top: self.cfg.window.status_bar.position == termira_config::StatusBarPosition::Top,
            };
            ui::draw_status_bar(&mut frame, &mut painter, &chrome, self.status_area, &view, &mut self.hits);
            // Kept for screen readers (published with the next accessibility snapshot).
            self.status_shown = (l, r);
        }

        // Panes of the active tab.
        let ids: Vec<u64> = self.ws.tabs.get(self.ws.active).map(|t| t.panes()).unwrap_or_default();
        let zoomed = self.ws.tabs.get(self.ws.active).and_then(|t| t.zoomed);
        let focus = self.focused_id();
        let ctrl_hover = self.mods.control_key();
        let blink_on = self.blink_on;
        let now = Instant::now();
        let bc_targets: Vec<u64> = focus.map(|f| self.broadcast_targets(f)).unwrap_or_default();
        let bc_active = self.broadcast != termira_ipc::BroadcastMode::Off;
        // A pane whose VT320 status line appeared or went away needs its rows recomputed; the no-wrap view follows the cursor.
        let status_changed = ids.iter().any(|id| self.tmux_pane_of(*id).is_none() && self.panes.get(id).is_some_and(|p| u16::from(p.session.term().status_kind() == 2 && p.rows + p.status_rows > 1) != p.status_rows));
        for id in &ids {
            let pad = self.pane_padding(*id);
            let vis = self.pane_boxes.get(id).map_or(0, |(_, c)| ((c.w - pad * 2) / (painter.cw as i32).max(1)).max(1) as usize);
            if let Some(p) = self.panes.get_mut(id)
                && p.hscroll
            {
                let cur = p.session.term().grid().cursor.point.column.0;
                if cur != p.hcur as usize {
                    p.hcur = cur as u16;
                    p.hoff = crate::render::follow_cursor(p.hoff as usize, cur, vis) as u16;
                }
            }
        }
        // Separators first: a floating pane covers them.
        let sep = termira_config::Rgb::parse(&self.cfg.window.separator_color).unwrap_or(chrome.border);
        for (_, r) in &self.separators {
            frame.fill(*r, sep, 255);
        }
        let floating = self.ws.tabs.get(self.ws.active).and_then(|t| t.floating);
        // Area of the floating pane with its frame: what the tiles draw on top of their content must stay under it.
        let float_area = floating.and_then(|f| self.pane_boxes.get(&f)).map(|(t, c)| Px::new(t.x - 1, t.y - 1, c.x + c.w - t.x + 2, c.y + c.h - t.y + 2));
        let under_float = |r: Px| float_area.is_some_and(|f| r.x < f.x + f.w && f.x < r.x + r.w && r.y < f.y + f.h && f.y < r.y + r.h);
        for id in ids {
            let Some((title_box, content)) = self.pane_boxes.get(&id).copied() else { continue };
            let Some(pane) = self.panes.get(&id) else { continue };
            if floating == Some(id) {
                // Opaque under the floating pane (the panes below must not show through) and a frame around it.
                let outer = Px::new(title_box.x, title_box.y, content.x + content.w - title_box.x, content.y + content.h - title_box.y);
                let fb = self.gutter_boxes.get(&id).map_or(outer, |g| Px::new(g.x.min(outer.x), outer.y, outer.w + (outer.x - g.x.min(outer.x)), outer.h));
                frame.fill(fb, theme.background, 255);
                let b = Px::new(fb.x - 1, fb.y - 1, fb.w + 2, fb.h + 2);
                for edge in [Px::new(b.x, b.y, b.w, 1), Px::new(b.x, b.y + b.h - 1, b.w, 1), Px::new(b.x, b.y, 1, b.h), Px::new(b.x + b.w - 1, b.y, 1, b.h)] {
                    frame.fill(edge, chrome.accent, 255);
                }
            }
            pane.session.take_dirty();
            let prof = self.profile_of(id);
            let pth = self.theme_for(&prof);
            let is_focus = focus == Some(id);
            let (link_text, shared_text) = (self.link_badge(id), self.pane_share_badge(id));
            if title_box.h > 0 {
                let title = self.display_title(id);
                let info = TitleInfo {
                    title: &title,
                    group: pane.group.as_deref(),
                    readonly: pane.readonly,
                    broadcasting: bc_active && bc_targets.contains(&id),
                    exited: pane.exited,
                    focused: is_focus,
                    zoomed: zoomed == Some(id),
                    agent: self.agent_state(id),
                    link: link_text.as_ref().map(|(t, ok)| (t.as_str(), *ok)),
                    shared: shared_text.as_deref(),
                };
                ui::draw_pane_title(&mut frame, &mut painter, &chrome, title_box, id, &info, &mut self.hits);
            }
            let (matches, current): (&[termira_term::search::Match], Option<usize>) = match &pane.search {
                Some(s) => (&s.matches, Some(s.current)),
                None => (&[], None),
            };
            let show_hints = ctrl_hover && is_focus || matches!(self.overlay, Overlay::Hints { .. }) && is_focus;
            let hov = self.mouse.hover_hint.filter(|(p, _)| *p == id).map(|(_, i)| i);
            let empty: Vec<termira_term::hints::Hint> = vec![];
            let hints: &[termira_term::hints::Hint] = if show_hints { &pane.hints } else { &empty };
            let cursor_shape = match prof.cursor_shape {
                termira_config::CursorShape::Block => termira_term::vte::ansi::CursorShape::Block,
                termira_config::CursorShape::Beam => termira_term::vte::ansi::CursorShape::Beam,
                termira_config::CursorShape::Underline => termira_term::vte::ansi::CursorShape::Underline,
            };
            let trig_marks = self.trigger_marks(id);
            // Both renderers draw it: the GPU one records it as a textured quad (`Frame::blit_layer`).
            let bg_layer = self.cfg.background(&prof, &pth).and_then(|b| self.bg_cache.layer(&b, pth.background, w, h));
            let st = PaneStyle {
                marks: &trig_marks,
                bg: bg_layer.as_deref(),
                theme: &pth,
                opacity: (self.cli.opacity.unwrap_or(prof.opacity) * 255.0).round() as u8,
                opacity_cells: prof.opacity_cells,
                min_contrast: crate::app::effective_contrast(prof.minimum_contrast, self.cli.opacity.unwrap_or(prof.opacity), self.cfg.window.blur),
                bold_is_bright: prof.bold_is_bright,
                focused: is_focus && self.focused,
                cursor_on: !prof.cursor_blink || blink_on || !is_focus,
                cursor_shape: Some(cursor_shape),
                dim: prof.unfocused_dim,
                padding: prof.padding.round() as i32,
                matches,
                current_match: current,
                hints,
                hovered_hint: hov,
                flash: pane.bell_until.is_some_and(|t| t > now),
                hoff: pane.hoff as usize,
                scrollbar: match self.scrollbar_forced.unwrap_or(prof.scrollbar) {
                    termira_config::ScrollbarMode::Always => true,
                    termira_config::ScrollbarMode::Never => false,
                    termira_config::ScrollbarMode::Auto => pane.session.term().grid().display_offset() > 0 || self.mouse_over(&content),
                },
            };
            {
                let mut term = pane.session.term();
                render::draw_term_cached(&mut frame, &mut painter, &*term, content, &st, self.row_caches.entry(id).or_default());
                // Speculative echo of a remote pane: typed characters, underlined, until the server confirms them.
                #[cfg(unix)]
                if let Some(link) = &pane.remote {
                    let mut pr = link.predictor.lock().unwrap();
                    pr.on_output(&*term, now);
                    let ov = pr.overlay();
                    if !ov.is_empty() && term.grid().display_offset() == 0 {
                        render::draw_predictions(&mut frame, &mut painter, content, st.padding, &ov, &pth);
                    }
                }
                let pad = prof.padding.round() as i32;
                let times_on = self.times_forced.unwrap_or(prof.block_timestamps);
                if self.line_times_forced.unwrap_or(prof.line_timestamps) {
                    render::draw_line_times(&mut frame, &mut painter, &*term, content, pad, &pth);
                }
                if pane.status_rows > 0
                    && let Some(text) = term.status_line()
                {
                    render::draw_status_line(&mut frame, &mut painter, &text, content, pad, pane.rows as i32, &pth);
                }
                if let Some(strip) = self.gutter_boxes.get(&id) {
                    let dim = pth.foreground.mix(pth.background, 0.5);
                    render::draw_block_gutter(&mut frame, &mut painter, &*term, &pane.block_book, pane.block_sel, *strip, content, pad, times_on, dim);
                } else if times_on {
                    let dim = pth.foreground.mix(pth.background, 0.5);
                    render::draw_block_gutter(&mut frame, &mut painter, &*term, &pane.block_book, pane.block_sel, Px::new(content.x, content.y, 0, content.h), content, pad, true, dim);
                }
                // Vertical ruler (`ruler_column` of the profile): a thin line at the chosen column.
                let rc = prof.ruler_column as i32;
                if rc > 0 {
                    let x = content.x + pad + rc * painter.cw as i32;
                    if x < content.x + content.w {
                        frame.fill(Px::new(x, content.y, 1, content.h), pth.foreground.mix(pth.background, 0.8), 255);
                    }
                }
                // Folded output: hidden lines leave the image, and the following lines move up.
                if let Some(rows) = render::fold_rows(&*term, &pane.block_book) {
                    let x0 = self.gutter_boxes.get(&id).map_or(content.x, |g| g.x);
                    let region = Px::new(x0, content.y, content.x + content.w - x0, content.h);
                    let dim = pth.foreground.mix(pth.background, 0.5);
                    let strip_w = self.gutter_boxes.get(&id).map_or(0, |g| g.w);
                    render::compact_folds(&mut frame, &mut painter, &rows, region, strip_w, content.y + pad, pth.background, st.opacity, dim);
                }
                // Images (Kitty, Sixel, iTerm2) on top of the text.
                term.set_cell_pixel_size(painter.cw, painter.ch);
                let items = term.graphics_items();
                if !items.is_empty() {
                    let inner = Px::new(content.x + pad, content.y + pad, content.w - pad * 2, content.h - pad * 2);
                    render::draw_images(&mut frame, inner, painter.cw as i32, painter.ch as i32, &items, term.view_top_row());
                }
            }
            if let Some(s) = &pane.search {
                ui::draw_search_bar(&mut frame, &mut painter, &chrome, content, id, &s.query, s.current, s.matches.len(), s.opts.case_sensitive, s.opts.regex, s.error.as_deref(), &mut self.hits);
            }
            if is_focus && self.ws.tab().root.count() > 1 && zoomed.is_none() {
                frame.outline(focus_outline(title_box, content), chrome.accent, 255);
            }
            if let Some(code) = pane.exited {
                let _ = code;
            }
            if pane.session.term().mode().contains(TermMode::VI) {
                painter.text(&mut frame, content.x + 6, content.y + content.h - painter.ui_ch as i32 - 4, " KEYBOARD SELECT: hjkl/arrows move · v/V select · y copy · / find · Esc exit ", chrome.fg, content);
            }
        }
        // Hint labels
        if let (Overlay::Hints { hints, typed }, Some(fid)) = (&self.overlay, focus)
            && let (Some((_, content)), Some(p)) = (self.pane_boxes.get(&fid), self.panes.get(&fid)) {
                let off = p.session.term().grid().display_offset() as i32;
                let pad = self.pane_padding(fid);
                for (label, h) in hints {
                    if !label.starts_with(typed.as_str()) {
                        continue;
                    }
                    let row = h.start.line.0 + off;
                    let x = content.x + pad + h.start.column.0 as i32 * painter.cw as i32;
                    let y = content.y + pad + row * painter.ch as i32;
                    let r = Px::new(x, y, painter.text_width(label) + 6, painter.ui_ch as i32 + 2);
                    frame.fill(r, Rgb(0xff, 0xd5, 0x4a), 255);
                    painter.text(&mut frame, r.x + 3, r.y + 1, label, Rgb(0, 0, 0), r);
                }
            }
        if let Overlay::PaneSelect { labels, typed, .. } = &self.overlay {
            for (label, id) in labels {
                if !label.starts_with(typed.as_str()) {
                    continue;
                }
                if let Some((_, c)) = self.pane_boxes.get(id) {
                    let w = painter.text_width(label) + 24;
                    let r = Px::new(c.x + c.w / 2 - w / 2, c.y + c.h / 2 - painter.ui_ch as i32, w, painter.ui_ch as i32 * 2);
                    frame.fill(r, Rgb(0xff, 0xd5, 0x4a), 255);
                    painter.text(&mut frame, r.x + 12, r.y + painter.ui_ch as i32 / 2, label, Rgb(0, 0, 0), r);
                }
            }
        }
        // Badges: a discreet label in the top-right corner of panes whose profile defines one.
        for (id, (_, content)) in self.pane_boxes.iter() {
            let prof = self.profile_of(*id);
            let scripted = self.panes.get(id).and_then(|p| p.plugin_badge.clone());
            if (prof.badge.is_empty() && scripted.is_none()) || content.w < 120 {
                continue;
            }
            // Same variables as the titles; `{title}` stays the shown pane title (template applied), as before.
            let shown_title = self.display_title(*id);
            let source = scripted.unwrap_or_else(|| prof.badge.clone());
            let text = termira_config::template::expand(&source, |n| match n {
                "title" => Some(shown_title.clone()),
                _ => self.template_value(*id, n, crate::app::CwdForm::Full),
            });
            let text: String = text.chars().take(60).collect();
            if prof.badge_style == termira_config::BadgeStyle::Watermark {
                let th = self.theme_for(&prof);
                render::draw_watermark(&mut frame, &mut painter, &text, *content, th.foreground.mix(th.background, 0.88));
                continue;
            }
            let shown = painter.fit(&text, (content.w / 2).max(60));
            let w = painter.text_width(&shown) + 16;
            let r = Px::new(content.x + content.w - w - 12, content.y + 8, w, painter.ui_ch as i32 + 8);
            if floating != Some(*id) && under_float(r) {
                continue;
            }
            frame.fill(r, chrome.bar_active, 190);
            painter.text(&mut frame, r.x + 8, r.y + 4, &shown, chrome.muted, r);
        }
        // Passthrough mode: a visible reminder, because no shortcut works in this mode.
        if self.passthrough {
            let t = " PASSTHROUGH ";
            let r = Px::new(4, h as i32 - painter.ui_ch as i32 * 2 - 14, painter.text_width(t), painter.ui_ch as i32 + 4);
            frame.fill(r, chrome.warn, 255);
            painter.text(&mut frame, r.x, r.y + 2, t, Rgb(0, 0, 0), r);
        }
        // Leader / key table indicator.
        if self.leader_until.is_some() || !self.table_stack.is_empty() {
            let t = match self.table_stack.last() {
                Some(n) => match n.strip_prefix(termira_config::keys::CHAIN_PREFIX) {
                    Some(chain) => format!(" {chain}> "),
                    None => format!(" TABLE: {n} "),
                },
                None => " LEADER ".to_string(),
            };
            let r = Px::new(4, h as i32 - painter.ui_ch as i32 - 8, painter.text_width(&t), painter.ui_ch as i32 + 4);
            frame.fill(r, chrome.accent, 255);
            painter.text(&mut frame, r.x, r.y + 2, &t, Rgb(255, 255, 255), r);
        }
        // Input method: preedit text at the cursor of the focused pane, and the candidate window anchor.
        if matches!(self.overlay, Overlay::None)
            && let Some(fid) = focus
            && let (Some((_, content)), Some(p)) = (self.pane_boxes.get(&fid), self.panes.get(&fid))
        {
            let pad = self.pane_padding(fid);
            let (col, row, cols) = {
                let t = p.session.term();
                let c = t.grid().cursor.point;
                (c.column.0.saturating_sub(p.hoff as usize), (c.line.0 + t.grid().display_offset() as i32).max(0) as usize, termira_term::grid::Dimensions::columns(&*t))
            };
            let g = crate::ime::GridBox { x: content.x + pad, y: content.y + pad, cell_w: painter.cw as i32, cell_h: painter.ch as i32, columns: cols };
            if let Some(pre) = &self.preedit {
                let (x, y, bw, bh) = crate::ime::cursor_area(g, col, row, Some(pre));
                let theme = self.theme_for(&self.profile_of(fid));
                let r = Px::new(x, y, bw, bh);
                frame.fill(r, theme.background, 255);
                painter.text(&mut frame, x, y, &pre.text, theme.foreground, r);
                frame.fill(Px::new(x, y + bh - 1, bw, 1), theme.foreground, 255);
                let cx = x + pre.cursor_cell() as i32 * g.cell_w;
                frame.fill(Px::new(cx.min(x + bw - 1), y, 1, bh), theme.foreground, 255);
            }
            let (x, y, bw, bh) = crate::ime::cursor_area(g, col, row, self.preedit.as_ref());
            // Only when it moved: ibus answers every update with an empty preedit, and a redraw per preedit made a loop
            // that kept a CPU core busy while idle.
            if self.ime_area != Some((x, y, bw, bh)) {
                self.ime_area = Some((x, y, bw, bh));
                window.set_ime_cursor_area(winit::dpi::PhysicalPosition::new(x, y), winit::dpi::PhysicalSize::new(bw.max(1) as u32, bh.max(1) as u32));
            }
        }
        // Drag and drop of a pane or tab: where it will land.
        if let Some(t) = self.drop_target
            && !matches!(self.mouse.drag, crate::app::DragKind::None)
        {
            self.draw_drop_target(&mut frame, &mut painter, &chrome, t, w as i32);
        }
        // Overlay on top.
        let overlay_start = self.hits.len();
        if self.sidebar_area.w > 0 {
            let rows = self.agent_rows();
            ui::draw_sidebar(&mut frame, &mut painter, &chrome, self.sidebar_area, &rows, self.focused_id(), &mut self.hits);
        }
        ui::draw_overlay(&mut frame, &mut painter, &chrome, Px::new(0, 0, w as i32, h as i32), &self.overlay, &mut self.hits);
        self.overlay_hits_from = overlay_start;

        // Present
        #[cfg(feature = "gpu")]
        if let Some(g) = &mut self.gpu {
            g.resize(w as u32, h as u32);
            g.render(&mut frame, [0.0, 0.0, 0.0, 0.0]);
        }
        // Every shared-memory buffer still held by the compositor: this frame is dropped, drawn again on the next turn.
        #[cfg(target_os = "linux")]
        let dropped = self.shm.as_mut().is_some_and(|shm| !shm.present(&frame.pix, w as u32, h as u32, opacity == 255));
        #[cfg(not(target_os = "linux"))]
        let dropped = false;
        if let Some(surface) = &mut self.surface
            && let (Some(nw), Some(nh)) = (std::num::NonZeroU32::new(w as u32), std::num::NonZeroU32::new(h as u32))
                && surface.resize(nw, nh).is_ok()
                    && let Ok(mut buf) = surface.buffer_mut() {
                        let translucent = opacity < 255;
                        for (d, s) in buf.iter_mut().zip(frame.pix.iter()) {
                            *d = if translucent { *s } else { *s | 0xff00_0000 };
                        }
                        let _ = buf.present();
                    }
        self.frame = frame;
        self.painter = Some(painter);
        self.redraw = false;
        if dropped {
            self.request_redraw();
        }
        if status_changed {
            self.layout();
        }
    }

    pub(super) fn mouse_over(&self, r: &Px) -> bool {
        r.contains(self.mouse.pos.0, self.mouse.pos.1)
    }

    // ---- keyboard ----------------------------------------------------------------------
}

/// Rectangle of the focus frame: the whole pane, title bar and block gutter included. `content` may be narrower than the pane (the
/// gutter is taken from its left), so its width must not be used: the frame then stopped short of the right separator.
fn focus_outline(title_box: Px, content: Px) -> Px {
    let x1 = (content.x + content.w).max(title_box.x + title_box.w);
    Px::new(title_box.x, title_box.y, x1 - title_box.x, content.y + content.h - title_box.y)
}

#[cfg(test)]
mod focus_tests {
    use super::*;

    #[test]
    fn the_focus_frame_covers_the_whole_pane_even_with_a_gutter() {
        // Pane 0..400 wide, title 20 high, gutter 12 px taken from the left of the content.
        let title = Px::new(0, 30, 400, 20);
        let content = Px::new(12, 50, 388, 300);
        assert_eq!(focus_outline(title, content), Px::new(0, 30, 400, 320));
        // No title bar (height 0), no gutter.
        assert_eq!(focus_outline(Px::new(500, 30, 300, 0), Px::new(500, 30, 300, 200)), Px::new(500, 30, 300, 200));
    }
}
