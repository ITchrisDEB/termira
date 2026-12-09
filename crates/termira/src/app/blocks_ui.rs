//! Actions on command blocks (OSC 133): navigation, copy, bookmarks, labels, notes.
//! Block calculation is in `termira-blocks`; here they are only connected to the active pane.
//! Not done yet: folding the text, gutter, list filter (see docs/BLOCKS.md).

use termira_blocks::{BlockId, BlockStatus, Blocks, CopyKind, Dir};
use termira_config::Action;
use termira_term::grid::Dimensions;
use termira_term::index::Line;

use super::App;
use crate::ui::{Cmd, Item, Overlay, PromptKind};

const NO_BLOCKS: &str = "No command block: enable the shell integration (termira shell-integration --help)";

impl App {
    pub(super) fn block_action(&mut self, a: Action) {
        let Some(id) = self.focused_id() else { return };
        match a {
            Action::BlockPrev => self.block_step(id, Dir::Prev, false),
            Action::BlockNext => self.block_step(id, Dir::Next, false),
            Action::BlockPrevFailed => self.block_step(id, Dir::Prev, true),
            Action::BlockNextFailed => self.block_step(id, Dir::Next, true),
            Action::BlockCopyCommand => self.block_copy(id, Some(CopyKind::Command), false),
            Action::BlockCopyOutput => self.block_copy(id, Some(CopyKind::Output), false),
            Action::BlockCopyBoth => self.block_copy(id, Some(CopyKind::Both), false),
            Action::BlockCopyMarkdown => self.block_copy(id, None, true),
            Action::BlockMarker => self.block_marker(id),
            Action::BlockLabel => self.block_prompt(id, "Label of the block (empty = none)", PromptKind::BlockLabel),
            Action::BlockNote => self.block_prompt(id, "Note to add to the block", PromptKind::BlockNote),
            Action::BlockFold => self.block_fold(id, Some(true)),
            Action::BlockUnfold => self.block_fold(id, Some(false)),
            Action::BlockFoldAll => self.block_fold_all(id, true),
            Action::BlockUnfoldAll => self.block_fold_all(id, false),
            Action::BlockFilter => self.block_filter(id),
            Action::BlockToggleGutter => {
                let on = self.gutter_width(id) == 0;
                self.gutter_forced = Some(on);
                self.layout();
                self.toast(if on { "Block gutter on" } else { "Block gutter off" });
            }
            Action::BlockToggleTimes => {
                let on = !self.block_times_shown(id);
                self.times_forced = Some(on);
                self.toast(if on { "Block times on" } else { "Block times off" });
                self.request_redraw();
            }
            Action::ToggleAgentSidebar => self.agents_toggle_list(),
            Action::SendBlockToAgent => self.send_block_to_agent(),
            _ => {}
        }
    }

    /// Selected block if it still exists, otherwise the one at the bottom of the screen.
    fn block_current(&self, id: u64) -> Option<BlockId> {
        let p = self.panes.get(&id)?;
        let t = p.session.term();
        let blocks = Blocks::new(&*t);
        if let Some(s) = p.block_sel.filter(|s| blocks.get(*s).is_some()) {
            return Some(s);
        }
        let base = t.grid().scrolled_total as i64;
        let bottom = base + t.grid().screen_lines() as i64 - 1 - t.grid().display_offset() as i64;
        blocks.at_row(bottom).or_else(|| blocks.last_command()).map(|b| b.id)
    }

    fn block_step(&mut self, id: u64, dir: Dir, failed_only: bool) {
        let Some(cur) = self.block_current(id) else { return self.toast(NO_BLOCKS) };
        let target = {
            let Some(p) = self.panes.get(&id) else { return };
            let t = p.session.term();
            let blocks = Blocks::new(&*t);
            let has_selection = p.block_sel.is_some_and(|s| blocks.get(s).is_some());
            let next = if !has_selection {
                blocks.get(cur).map(|b| b.id)
            } else if failed_only {
                blocks.step_failed(cur, dir).map(|b| b.id)
            } else {
                blocks.step(cur, dir, |b| b.is_command()).map(|b| b.id)
            };
            next.and_then(|n| blocks.get(n)).map(|b| (b.id, b.first.row))
        };
        let Some((bid, row)) = target else { return self.toast("No more blocks in that direction") };
        if let Some(p) = self.panes.get_mut(&id) {
            p.block_sel = Some(bid);
            let base = p.session.term().grid().scrolled_total as i64;
            p.session.scroll_to_line(Line((row - base) as i32 - 1));
        }
        self.request_redraw();
    }

    /// Folds (`Some(true)`), unfolds (`Some(false)`) or toggles (`None`) the output of the current block. Only a
    /// finished command folds: folding a running command would hide what it writes.
    fn block_fold(&mut self, id: u64, to: Option<bool>) {
        let Some(bid) = self.block_current(id) else { return self.toast(NO_BLOCKS) };
        let finished = self.panes.get(&id).is_some_and(|p| {
            let t = p.session.term();
            Blocks::new(&*t).get(bid).is_some_and(|b| b.end.is_some() && b.output_rows().is_some())
        });
        if !finished && to != Some(false) {
            return self.toast("Only a finished command with output can be folded");
        }
        if let Some(p) = self.panes.get_mut(&id) {
            p.block_sel = Some(bid);
            match to {
                Some(v) => p.block_book.set_folded(bid, v),
                None => {
                    p.block_book.toggle_fold(bid);
                }
            }
        }
        self.request_redraw();
    }

    fn block_fold_all(&mut self, id: u64, folded: bool) {
        let Some(p) = self.panes.get_mut(&id) else { return };
        {
            let t = p.session.term();
            let blocks = Blocks::new(&*t);
            p.block_book.fold_all(&blocks, folded);
        }
        self.request_redraw();
    }

    /// Selects block `bid` of pane `id` and scrolls to it.
    pub(crate) fn block_goto(&mut self, id: u64, bid: BlockId) {
        let row = self.panes.get(&id).and_then(|p| {
            let t = p.session.term();
            Blocks::new(&*t).get(bid).map(|b| b.first.row)
        });
        let Some(row) = row else { return self.toast("That block is gone") };
        self.focus_pane(id);
        if let Some(p) = self.panes.get_mut(&id) {
            p.block_sel = Some(bid);
            let base = p.session.term().grid().scrolled_total as i64;
            p.session.scroll_to_line(Line((row - base) as i32 - 1));
        }
        self.request_redraw();
    }

    /// `block-filter` action: list of the pane's commands (newest first), filtered as you type.
    fn block_filter(&mut self, id: u64) {
        let Some(p) = self.panes.get(&id) else { return };
        let items: Vec<Item> = {
            let t = p.session.term();
            let blocks = Blocks::new(&*t);
            let mut v: Vec<Item> = blocks
                .commands()
                .map(|b| {
                    let first = blocks.command_text(b.id).unwrap_or_default();
                    let first = first.lines().next().unwrap_or("").trim().to_string();
                    let mark = match b.status {
                        BlockStatus::Succeeded => "✔",
                        BlockStatus::Failed(_) | BlockStatus::Interrupted => "✘",
                        BlockStatus::Running => "…",
                        _ => "·",
                    };
                    let at = b.prompt.or(b.input).or(b.output).map(|a| termira_blocks::clock::local_hms(a.time_ms)).unwrap_or_default();
                    let exit = match b.status {
                        BlockStatus::Failed(n) => format!(" · exit {n}"),
                        _ => String::new(),
                    };
                    let label = p.block_book.label(b.id).map(|l| format!("{l}: ")).unwrap_or_default();
                    let text = if first.is_empty() { "(command text unknown)".to_string() } else { first };
                    Item::new(format!("{mark} {label}{text}"), format!("{at}{exit}"), Cmd::GotoBlock(id, b.id))
                })
                .collect();
            v.reverse();
            v
        };
        if items.is_empty() {
            return self.toast(NO_BLOCKS);
        }
        let filtered = (0..items.len()).collect();
        self.overlay = Overlay::Palette { title: "Command blocks".into(), query: String::new(), items, filtered, sel: 0 };
        self.request_redraw();
    }

    fn block_copy(&mut self, id: u64, kind: Option<CopyKind>, markdown: bool) {
        let Some(bid) = self.block_current(id) else { return self.toast(NO_BLOCKS) };
        let text = self.panes.get(&id).and_then(|p| {
            let t = p.session.term();
            let blocks = Blocks::new(&*t);
            if markdown {
                let o = termira_blocks::ExportOptions { include_output: true, max_output_lines: Some(200), include_meta: true, include_notes: true };
                blocks.export_markdown(bid, Some(&p.block_book), &o).ok()
            } else {
                blocks.copy(bid, kind?).ok()
            }
        });
        match text {
            Some(t) => {
                self.clip.set(&t, false);
                self.remember_clip(t);
                self.toast("Copied");
            }
            None => self.toast("This block has nothing to copy"),
        }
    }

    fn block_marker(&mut self, id: u64) {
        let Some(bid) = self.block_current(id) else { return self.toast(NO_BLOCKS) };
        if let Some(p) = self.panes.get_mut(&id) {
            let on = p.block_book.toggle_marker(bid);
            p.block_sel = Some(bid);
            self.toast(if on { "Block bookmarked" } else { "Bookmark removed" });
        }
    }

    fn block_prompt(&mut self, id: u64, label: &str, kind: PromptKind) {
        let Some(bid) = self.block_current(id) else { return self.toast(NO_BLOCKS) };
        let cur = match (&kind, self.panes.get(&id)) {
            (PromptKind::BlockLabel, Some(p)) => p.block_book.label(bid).unwrap_or("").to_string(),
            _ => String::new(),
        };
        if let Some(p) = self.panes.get_mut(&id) {
            p.block_sel = Some(bid);
        }
        self.overlay = Overlay::Prompt { label: label.into(), text: cur, kind, back: 0 };
        self.request_redraw();
    }

    /// Answer to the `BlockLabel` and `BlockNote` prompts.
    pub(crate) fn block_prompt_apply(&mut self, id: u64, kind: PromptKind, text: &str) {
        let Some(p) = self.panes.get_mut(&id) else { return };
        let Some(bid) = p.block_sel else { return };
        match kind {
            PromptKind::BlockLabel => p.block_book.set_label(bid, text),
            PromptKind::BlockNote if !text.trim().is_empty() => p.block_book.add_note(bid, text),
            _ => {}
        }
    }
}
