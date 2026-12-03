//! Vi-mode keyboard (navigation and selection in the scrollback).


use termira_term::index::Side;
use termira_term::selection::{Selection, SelectionType};
use termira_term::vi_mode::ViMotion;
use winit::event::KeyEvent;
use winit::keyboard::{Key, NamedKey};
use winit::platform::modifier_supplement::KeyEventExtModifierSupplement;

use crate::app::App;

impl App {
    pub(super) fn vi_key(&mut self, id: u64, ev: &KeyEvent) -> bool {
        let Some(p) = self.panes.get(&id) else { return false };
        let ctrl = self.mods.control_key();
        let named = match &ev.logical_key {
            Key::Named(n) => Some(*n),
            _ => None,
        };
        let ch = match ev.key_without_modifiers() {
            Key::Character(c) => c.chars().next(),
            _ => None,
        };
        let shifted = match &ev.logical_key {
            Key::Character(c) => c.chars().next(),
            _ => None,
        };
        let mut want_search = false;
        let mut copy = false;
        {
            let mut t = p.session.term();
            let motion = |t: &mut termira_term::term::Term<_>, m: ViMotion| t.vi_motion(m);
            let sel_toggle = |t: &mut termira_term::term::Term<_>, ty: SelectionType| {
                let pt = t.vi_mode_cursor.point;
                if t.selection.as_ref().is_some_and(|s| s.ty == ty) {
                    t.selection = None;
                } else {
                    t.selection = Some(Selection::new(ty, pt, Side::Left));
                }
            };
            match (named, ch, shifted) {
                (Some(NamedKey::Escape), _, _) | (_, Some('q'), _) => {
                    t.selection = None;
                    t.toggle_vi_mode();
                }
                (Some(NamedKey::ArrowLeft), _, _) | (_, Some('h'), _) => motion(&mut t, ViMotion::Left),
                (Some(NamedKey::ArrowRight), _, _) | (_, Some('l'), _) => motion(&mut t, ViMotion::Right),
                (Some(NamedKey::ArrowUp), _, _) | (_, Some('k'), _) => motion(&mut t, ViMotion::Up),
                (Some(NamedKey::ArrowDown), _, _) | (_, Some('j'), _) => motion(&mut t, ViMotion::Down),
                (_, Some('0'), _) | (Some(NamedKey::Home), _, _) => motion(&mut t, ViMotion::First),
                (_, _, Some('$')) | (Some(NamedKey::End), _, _) => motion(&mut t, ViMotion::Last),
                (_, _, Some('^')) => motion(&mut t, ViMotion::FirstOccupied),
                (_, _, Some('W')) => motion(&mut t, ViMotion::WordRight),
                (_, _, Some('B')) => motion(&mut t, ViMotion::WordLeft),
                (_, _, Some('E')) => motion(&mut t, ViMotion::WordRightEnd),
                (_, Some('w'), _) => motion(&mut t, ViMotion::SemanticRight),
                (_, Some('b'), _) if !ctrl => motion(&mut t, ViMotion::SemanticLeft),
                (_, Some('e'), _) => motion(&mut t, ViMotion::SemanticRightEnd),
                (_, _, Some('H')) => motion(&mut t, ViMotion::High),
                (_, _, Some('M')) => motion(&mut t, ViMotion::Middle),
                (_, _, Some('L')) => motion(&mut t, ViMotion::Low),
                (_, _, Some('%')) => motion(&mut t, ViMotion::Bracket),
                (_, _, Some('G')) => {
                    let pt = termira_term::index::Point::new(termira_term::grid::Dimensions::bottommost_line(&*t), termira_term::index::Column(0));
                    t.vi_goto_point(pt);
                }
                (_, Some('g'), _) => {
                    let pt = termira_term::index::Point::new(termira_term::grid::Dimensions::topmost_line(&*t), termira_term::index::Column(0));
                    t.vi_goto_point(pt);
                }
                (Some(NamedKey::PageUp), _, _) => t.scroll_display(termira_term::grid::Scroll::PageUp),
                (Some(NamedKey::PageDown), _, _) => t.scroll_display(termira_term::grid::Scroll::PageDown),
                (_, Some('u'), _) if ctrl => t.scroll_display(termira_term::grid::Scroll::Delta(12)),
                (_, Some('d'), _) if ctrl => t.scroll_display(termira_term::grid::Scroll::Delta(-12)),
                (_, Some('v'), _) if ctrl => sel_toggle(&mut t, SelectionType::Block),
                (_, _, Some('V')) => sel_toggle(&mut t, SelectionType::Lines),
                (_, Some('v'), _) => sel_toggle(&mut t, SelectionType::Simple),
                (_, Some('y'), _) | (Some(NamedKey::Enter), _, _) => {
                    copy = true;
                }
                (_, Some('/'), _) => want_search = true,
                (_, Some('n'), _) | (_, _, Some('N')) => {}
                _ => {}
            }
        }
        if copy {
            self.copy_selection();
            if let Some(p) = self.panes.get(&id) {
                let mut t = p.session.term();
                t.selection = None;
                t.toggle_vi_mode();
            }
            self.toast("Copied");
        }
        if want_search {
            self.search_open();
        }
        if let (Some(c), true) = (ch, !ctrl)
            && (c == 'n' || shifted == Some('N')) {
                self.search_step(id, c == 'n');
            }
        true
    }

    // ---- mouse -------------------------------------------------------------------------
}
