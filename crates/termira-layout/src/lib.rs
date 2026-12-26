//! Pure layout model for termira: tabs of recursive splits whose leaves
//! are terminal panes. UI-agnostic, serialisable, and fully unit-tested.
//!
//! Orientation convention (same as Terminator's menu entries):
//! * [`Orientation::Horizontal`] - "split horizontally": the divider is a
//!   horizontal line, panes are stacked top / bottom.
//! * [`Orientation::Vertical`] - "split vertically": the divider is a vertical
//!   line, panes are side by side, left / right.

mod toml_impl;

use serde::{Deserialize, Serialize};

pub type PaneId = u64;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Orientation {
    Horizontal,
    Vertical,
}

impl Orientation {
    pub fn flipped(self) -> Self {
        match self {
            Orientation::Horizontal => Orientation::Vertical,
            Orientation::Vertical => Orientation::Horizontal,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Direction {
    Up,
    Down,
    Left,
    Right,
}

#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }
    pub fn contains(&self, px: f32, py: f32) -> bool {
        px >= self.x && px < self.x + self.w && py >= self.y && py < self.y + self.h
    }
    pub fn center(&self) -> (f32, f32) {
        (self.x + self.w / 2.0, self.y + self.h / 2.0)
    }
}

/// A path from the root to a split node: `false` = first child, `true` = second.
pub type Path = Vec<bool>;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Node {
    Pane {
        id: PaneId,
    },
    Split {
        orientation: Orientation,
        ratio: f32,
        a: Box<Node>,
        b: Box<Node>,
    },
}

/// A draggable divider between two children of a split.
#[derive(Debug, Clone, PartialEq)]
pub struct Separator {
    pub path: Path,
    pub orientation: Orientation,
    /// Hit rectangle of the divider.
    pub rect: Rect,
    /// Rectangle of the whole split (to turn a pointer position into a ratio).
    pub parent: Rect,
}

pub const MIN_RATIO: f32 = 0.05;

impl Node {
    pub fn pane(id: PaneId) -> Node {
        Node::Pane { id }
    }

    pub fn panes(&self) -> Vec<PaneId> {
        let mut out = Vec::new();
        self.collect(&mut out);
        out
    }

    fn collect(&self, out: &mut Vec<PaneId>) {
        match self {
            Node::Pane { id } => out.push(*id),
            Node::Split { a, b, .. } => {
                a.collect(out);
                b.collect(out);
            }
        }
    }

    pub fn contains(&self, target: PaneId) -> bool {
        match self {
            Node::Pane { id } => *id == target,
            Node::Split { a, b, .. } => a.contains(target) || b.contains(target),
        }
    }

    pub fn count(&self) -> usize {
        match self {
            Node::Pane { .. } => 1,
            Node::Split { a, b, .. } => a.count() + b.count(),
        }
    }

    fn split(self, target: PaneId, o: Orientation, new_id: PaneId, before: bool, ratio: f32) -> (Node, bool) {
        match self {
            Node::Pane { id } if id == target => {
                let old = Node::Pane { id };
                let new = Node::Pane { id: new_id };
                let (a, b) = if before { (new, old) } else { (old, new) };
                (Node::Split { orientation: o, ratio, a: Box::new(a), b: Box::new(b) }, true)
            }
            Node::Split { orientation, ratio: r, a, b } => {
                let (a, d1) = a.split(target, o, new_id, before, ratio);
                let (b, d2) = if d1 { (*b, false) } else { b.split(target, o, new_id, before, ratio) };
                (Node::Split { orientation, ratio: r, a: Box::new(a), b: Box::new(b) }, d1 || d2)
            }
            other => (other, false),
        }
    }

    /// Remove `target`; its sibling takes the space. `None` when the node was `target` itself.
    fn remove(self, target: PaneId) -> (Option<Node>, bool) {
        match self {
            Node::Pane { id } if id == target => (None, true),
            Node::Split { orientation, ratio, a, b } => {
                if !a.contains(target) && !b.contains(target) {
                    return (Some(Node::Split { orientation, ratio, a, b }), false);
                }
                if a.contains(target) {
                    let (a2, _) = a.remove(target);
                    match a2 {
                        None => (Some(*b), true),
                        Some(a2) => (Some(Node::Split { orientation, ratio, a: Box::new(a2), b }), true),
                    }
                } else {
                    let (b2, _) = b.remove(target);
                    match b2 {
                        None => (Some(*a), true),
                        Some(b2) => (Some(Node::Split { orientation, ratio, a, b: Box::new(b2) }), true),
                    }
                }
            }
            other => (Some(other), false),
        }
    }

    fn layout(&self, area: Rect, sep: f32, out: &mut Vec<(PaneId, Rect)>) {
        match self {
            Node::Pane { id } => out.push((*id, area)),
            Node::Split { orientation, ratio, a, b } => {
                let (ra, rb, _) = split_rect(area, *orientation, *ratio, sep);
                a.layout(ra, sep, out);
                b.layout(rb, sep, out);
            }
        }
    }

    fn separators(&self, area: Rect, sep: f32, path: &mut Path, out: &mut Vec<Separator>) {
        if let Node::Split { orientation, ratio, a, b } = self {
            let (ra, rb, rs) = split_rect(area, *orientation, *ratio, sep);
            out.push(Separator { path: path.clone(), orientation: *orientation, rect: rs, parent: area });
            path.push(false);
            a.separators(ra, sep, path, out);
            path.pop();
            path.push(true);
            b.separators(rb, sep, path, out);
            path.pop();
        }
    }

    fn at_mut(&mut self, path: &[bool]) -> Option<&mut Node> {
        match path.split_first() {
            None => Some(self),
            Some((first, rest)) => match self {
                Node::Split { a, b, .. } => {
                    if *first {
                        b.at_mut(rest)
                    } else {
                        a.at_mut(rest)
                    }
                }
                _ => None,
            },
        }
    }

    fn swap_ids(&mut self, x: PaneId, y: PaneId) {
        match self {
            Node::Pane { id } => {
                if *id == x {
                    *id = y;
                } else if *id == y {
                    *id = x;
                }
            }
            Node::Split { a, b, .. } => {
                a.swap_ids(x, y);
                b.swap_ids(x, y);
            }
        }
    }

    /// Ancestor splits of `target`, innermost first.
    fn ancestors(&self, target: PaneId, path: &mut Path, out: &mut Vec<(Path, Orientation)>) -> bool {
        match self {
            Node::Pane { id } => *id == target,
            Node::Split { orientation, a, b, .. } => {
                path.push(false);
                let in_a = a.ancestors(target, path, out);
                path.pop();
                if in_a {
                    out.push((path.clone(), *orientation));
                    return true;
                }
                path.push(true);
                let in_b = b.ancestors(target, path, out);
                path.pop();
                if in_b {
                    out.push((path.clone(), *orientation));
                    return true;
                }
                false
            }
        }
    }
}

/// Returns (first, second, separator) rectangles of a split.
pub fn split_rect(area: Rect, o: Orientation, ratio: f32, sep: f32) -> (Rect, Rect, Rect) {
    match o {
        Orientation::Vertical => {
            let avail = (area.w - sep).max(0.0);
            let wa = (avail * ratio).round();
            let wb = avail - wa;
            (
                Rect::new(area.x, area.y, wa, area.h),
                Rect::new(area.x + wa + sep, area.y, wb, area.h),
                Rect::new(area.x + wa, area.y, sep, area.h),
            )
        }
        Orientation::Horizontal => {
            let avail = (area.h - sep).max(0.0);
            let ha = (avail * ratio).round();
            let hb = avail - ha;
            (
                Rect::new(area.x, area.y, area.w, ha),
                Rect::new(area.x, area.y + ha + sep, area.w, hb),
                Rect::new(area.x, area.y + ha, area.w, sep),
            )
        }
    }
}

/// One tab: a split tree, the focused pane and an optional zoomed pane.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Tab {
    pub root: Node,
    pub focus: PaneId,
    #[serde(default)]
    pub zoomed: Option<PaneId>,
    #[serde(default)]
    pub title: Option<String>,
    /// Floating pane drawn over the tiled ones (a tool started by a `[[plugins]] terminal = "float"` entry). Not saved: it
    /// ends with its program.
    #[serde(skip)]
    pub floating: Option<PaneId>,
    /// Tile focused when the floating pane opened: it gets the focus back when the floating pane closes, and is the one split
    /// while the floating pane has the focus.
    #[serde(skip)]
    pub floating_from: Option<PaneId>,
}

/// Share of the tab area a floating pane takes, in width and in height (centred, like zellij's floating panes).
pub const FLOAT_SIZE: (f32, f32) = (0.8, 0.7);

impl Tab {
    pub fn new(id: PaneId) -> Self {
        Tab { root: Node::pane(id), focus: id, zoomed: None, title: None, floating: None, floating_from: None }
    }

    pub fn from_node(root: Node) -> Self {
        let focus = root.panes()[0];
        Tab { root, focus, zoomed: None, title: None, floating: None, floating_from: None }
    }

    /// The panes of the tab: the tiled ones, then the floating one.
    pub fn panes(&self) -> Vec<PaneId> {
        let mut v = self.root.panes();
        v.extend(self.floating);
        v
    }

    /// Whether `id` is a pane of this tab (tiled or floating).
    pub fn contains(&self, id: PaneId) -> bool {
        self.root.contains(id) || self.floating == Some(id)
    }

    /// Rectangle of the floating pane in `area`: centred, [`FLOAT_SIZE`] of it.
    pub fn float_rect(area: Rect) -> Rect {
        let (w, h) = (area.w * FLOAT_SIZE.0, area.h * FLOAT_SIZE.1);
        Rect::new((area.x + (area.w - w) / 2.0).round(), (area.y + (area.h - h) / 2.0).round(), w.round(), h.round())
    }

    /// Puts `id` as the floating pane of the tab and focuses it; false when the tab already has one.
    pub fn set_floating(&mut self, id: PaneId) -> bool {
        if self.floating.is_some() || self.root.contains(id) {
            return false;
        }
        self.floating = Some(id);
        self.floating_from = Some(self.focus);
        self.focus = id;
        true
    }

    /// Visible pane rectangles (only the zoomed pane when zoomed); the floating pane comes last, over the others.
    pub fn rects(&self, area: Rect, sep: f32) -> Vec<(PaneId, Rect)> {
        let mut out = Vec::new();
        match self.zoomed.filter(|z| self.root.contains(*z)) {
            Some(z) => out.push((z, area)),
            None => self.root.layout(area, sep, &mut out),
        }
        if let Some(f) = self.floating {
            out.push((f, Tab::float_rect(area)));
        }
        out
    }

    pub fn separators(&self, area: Rect, sep: f32) -> Vec<Separator> {
        let mut out = Vec::new();
        if self.zoomed.is_none() {
            self.root.separators(area, sep, &mut Vec::new(), &mut out);
        }
        out
    }

    pub fn split(&mut self, target: PaneId, o: Orientation, new_id: PaneId, before: bool) -> bool {
        self.split_ratio(target, o, new_id, before, 0.5)
    }

    /// The tile to use for `id`: itself, or for the floating pane the tile it was opened from.
    pub fn tile_of(&self, id: PaneId) -> PaneId {
        match self.floating_from {
            Some(from) if self.floating == Some(id) && self.root.contains(from) => from,
            _ => id,
        }
    }

    pub fn split_ratio(&mut self, target: PaneId, o: Orientation, new_id: PaneId, before: bool, ratio: f32) -> bool {
        let target = self.tile_of(target);
        if !self.root.contains(target) {
            return false;
        }
        let root = std::mem::replace(&mut self.root, Node::pane(0));
        let (root, done) = root.split(target, o, new_id, before, ratio.clamp(MIN_RATIO, 1.0 - MIN_RATIO));
        self.root = root;
        if done {
            self.zoomed = None;
            self.focus = new_id;
        }
        done
    }

    /// Close a pane. Returns `false` if it is the last pane (close the tab instead).
    pub fn close(&mut self, target: PaneId) -> bool {
        if self.floating == Some(target) {
            let from = self.floating_from.take().filter(|f| self.root.contains(*f));
            self.floating = None;
            if self.focus == target {
                self.focus = from.unwrap_or_else(|| self.root.panes()[0]);
            }
            return true;
        }
        if self.root.count() <= 1 || !self.root.contains(target) {
            return false;
        }
        let order = self.panes();
        let idx = order.iter().position(|p| *p == target).unwrap_or(0);
        let root = std::mem::replace(&mut self.root, Node::pane(0));
        let (root, _) = root.remove(target);
        self.root = root.expect("tree keeps at least one pane");
        if self.zoomed == Some(target) {
            self.zoomed = None;
        }
        if self.focus == target {
            let order = self.panes();
            self.focus = order[idx.saturating_sub(1).min(order.len() - 1)];
        }
        true
    }

    pub fn focus_cycle(&mut self, forward: bool) {
        let order = self.panes();
        let i = order.iter().position(|p| *p == self.focus).unwrap_or(0);
        let n = order.len();
        self.focus = order[if forward { (i + 1) % n } else { (i + n - 1) % n }];
        if self.zoomed.is_some() && self.root.contains(self.focus) {
            self.zoomed = Some(self.focus);
        }
    }

    /// Spatial navigation: nearest pane in `dir` from `from`.
    pub fn neighbor(&self, from: PaneId, dir: Direction, area: Rect, sep: f32) -> Option<PaneId> {
        let mut all = Vec::new();
        self.root.layout(area, sep, &mut all);
        let cur = all.iter().find(|(id, _)| *id == from)?.1;
        let (cx, cy) = cur.center();
        let mut best: Option<(f32, PaneId)> = None;
        for (id, r) in &all {
            if *id == from {
                continue;
            }
            let (x, y) = r.center();
            let (primary, overlap) = match dir {
                Direction::Left => (cx - x, overlaps(cur.y, cur.h, r.y, r.h)),
                Direction::Right => (x - cx, overlaps(cur.y, cur.h, r.y, r.h)),
                Direction::Up => (cy - y, overlaps(cur.x, cur.w, r.x, r.w)),
                Direction::Down => (y - cy, overlaps(cur.x, cur.w, r.x, r.w)),
            };
            if primary <= 0.0 || !overlap {
                continue;
            }
            let secondary = match dir {
                Direction::Left | Direction::Right => (cy - y).abs(),
                _ => (cx - x).abs(),
            };
            let score = primary + secondary * 2.0;
            if best.is_none_or(|(s, _)| score < s) {
                best = Some((score, *id));
            }
        }
        best.map(|(_, id)| id)
    }

    pub fn focus_dir(&mut self, dir: Direction, area: Rect, sep: f32) -> bool {
        if let Some(n) = self.neighbor(self.focus, dir, area, sep) {
            self.focus = n;
            if self.zoomed.is_some() {
                self.zoomed = Some(n);
            }
            true
        } else {
            false
        }
    }

    pub fn set_ratio(&mut self, path: &[bool], ratio: f32) -> bool {
        if let Some(Node::Split { ratio: r, .. }) = self.root.at_mut(path) {
            *r = ratio.clamp(MIN_RATIO, 1.0 - MIN_RATIO);
            true
        } else {
            false
        }
    }

    /// Move the nearest matching divider around `target` towards `dir` by `delta` (fraction).
    pub fn resize(&mut self, target: PaneId, dir: Direction, delta: f32) -> bool {
        let want = match dir {
            Direction::Left | Direction::Right => Orientation::Vertical,
            _ => Orientation::Horizontal,
        };
        let mut chain = Vec::new();
        self.root.ancestors(target, &mut Vec::new(), &mut chain);
        for (path, o) in chain {
            if o != want {
                continue;
            }
            let sign = if matches!(dir, Direction::Right | Direction::Down) { 1.0 } else { -1.0 };
            if let Some(Node::Split { ratio, .. }) = self.root.at_mut(&path) {
                *ratio = (*ratio + sign * delta).clamp(MIN_RATIO, 1.0 - MIN_RATIO);
                return true;
            }
        }
        false
    }

    pub fn equalize(&mut self) {
        fn eq(n: &mut Node) {
            if let Node::Split { ratio, a, b, .. } = n {
                let (ca, cb) = (a.count() as f32, b.count() as f32);
                *ratio = (ca / (ca + cb)).clamp(MIN_RATIO, 1.0 - MIN_RATIO);
                eq(a);
                eq(b);
            }
        }
        eq(&mut self.root);
    }

    pub fn swap(&mut self, a: PaneId, b: PaneId) {
        if self.root.contains(a) && self.root.contains(b) {
            self.root.swap_ids(a, b);
        }
    }

    /// Flip the orientation of the split directly containing `target`.
    pub fn rotate(&mut self, target: PaneId) -> bool {
        let mut chain = Vec::new();
        self.root.ancestors(target, &mut Vec::new(), &mut chain);
        if let Some((path, _)) = chain.first() {
            if let Some(Node::Split { orientation, .. }) = self.root.at_mut(path) {
                *orientation = orientation.flipped();
                return true;
            }
        }
        false
    }

    pub fn toggle_zoom(&mut self) {
        self.zoomed = if self.zoomed.is_some() || self.root.count() == 1 { None } else { Some(self.focus) };
    }
}

fn overlaps(a: f32, al: f32, b: f32, bl: f32) -> bool {
    a < b + bl && b < a + al
}

/// A window: ordered tabs plus a pane-id allocator.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Workspace {
    pub tabs: Vec<Tab>,
    pub active: usize,
    next_id: PaneId,
}

impl Default for Workspace {
    fn default() -> Self {
        Self::new()
    }
}

impl Workspace {
    pub fn new() -> Self {
        Workspace { tabs: vec![Tab::new(1)], active: 0, next_id: 2 }
    }

    pub fn empty() -> Self {
        Workspace { tabs: vec![], active: 0, next_id: 1 }
    }

    /// Workspace whose pane ids start after `base`: several windows in the same process
    /// receive distinct ranges, so a pane event can be routed to the right window without a search.
    pub fn with_id_base(base: PaneId) -> Self {
        Workspace { tabs: vec![Tab::new(base + 1)], active: 0, next_id: base + 2 }
    }

    pub fn alloc(&mut self) -> PaneId {
        let id = self.next_id;
        self.next_id += 1;
        id
    }

    pub fn tab(&self) -> &Tab {
        &self.tabs[self.active]
    }
    pub fn tab_mut(&mut self) -> &mut Tab {
        &mut self.tabs[self.active]
    }

    pub fn new_tab(&mut self) -> PaneId {
        let id = self.alloc();
        let at = (self.active + 1).min(self.tabs.len());
        self.tabs.insert(at, Tab::new(id));
        self.active = at;
        id
    }

    /// Append a pre-built tab (pane ids must come from [`Workspace::alloc`]) and activate it.
    pub fn push_tab(&mut self, tab: Tab) {
        self.tabs.push(tab);
        self.active = self.tabs.len() - 1;
    }

    pub fn close_tab(&mut self, idx: usize) -> bool {
        if idx >= self.tabs.len() {
            return false;
        }
        self.tabs.remove(idx);
        if self.active >= self.tabs.len() && !self.tabs.is_empty() {
            self.active = self.tabs.len() - 1;
        } else if idx < self.active {
            self.active -= 1;
        }
        true
    }

    pub fn switch(&mut self, forward: bool) {
        let n = self.tabs.len();
        if n > 0 {
            self.active = if forward { (self.active + 1) % n } else { (self.active + n - 1) % n };
        }
    }

    pub fn move_tab(&mut self, forward: bool) {
        let n = self.tabs.len();
        if n < 2 {
            return;
        }
        let to = if forward { (self.active + 1) % n } else { (self.active + n - 1) % n };
        self.tabs.swap(self.active, to);
        self.active = to;
    }

    pub fn split(&mut self, o: Orientation) -> Option<PaneId> {
        let id = self.alloc();
        let f = self.tab().focus;
        self.tab_mut().split(f, o, id, false).then_some(id)
    }

    /// Close a pane anywhere; removes its tab when it was the last one.
    /// Returns true if the workspace is now empty.
    pub fn close_pane(&mut self, id: PaneId) -> bool {
        if let Some(i) = self.tabs.iter().position(|t| t.contains(id)) {
            if !self.tabs[i].close(id) {
                self.close_tab(i);
            }
        }
        self.tabs.is_empty()
    }

    pub fn find(&self, id: PaneId) -> Option<usize> {
        self.tabs.iter().position(|t| t.contains(id))
    }

    pub fn all_panes(&self) -> Vec<PaneId> {
        self.tabs.iter().flat_map(|t| t.panes()).collect()
    }

    /// A copy without the floating panes (what a saved session keeps): a tab focused on its floating pane gets its first tile.
    pub fn without_floating(&self) -> Workspace {
        let mut w = self.clone();
        for t in &mut w.tabs {
            if t.floating.take().is_some_and(|f| f == t.focus) {
                t.focus = t.root.panes()[0];
            }
        }
        w
    }

    /// Fix the allocator and active index after loading a saved workspace.
    pub fn repair(&mut self) {
        let max = self.all_panes().into_iter().max().unwrap_or(0);
        if self.next_id <= max {
            self.next_id = max + 1;
        }
        if self.active >= self.tabs.len() {
            self.active = self.tabs.len().saturating_sub(1);
        }
    }
}

// ---------------------------------------------------------------------------
// Declarative layouts (config `[layouts.*]` and `--layout`).
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PaneSpec {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cwd: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// Broadcast group name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    /// Text typed into the shell once started (include `\n` to execute).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub send: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub focus: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Spec {
    Split {
        split: Orientation,
        #[serde(default = "half")]
        ratio: f32,
        children: Vec<Spec>,
    },
    Pane(PaneSpec),
}

fn half() -> f32 {
    0.5
}

impl Spec {
    pub fn pane() -> Spec {
        Spec::Pane(PaneSpec::default())
    }

    /// `rows` x `cols` grid of default panes.
    pub fn grid(rows: usize, cols: usize) -> Spec {
        let row = || {
            if cols <= 1 {
                Spec::pane()
            } else {
                Spec::Split { split: Orientation::Vertical, ratio: 0.5, children: (0..cols).map(|_| Spec::pane()).collect() }
            }
        };
        if rows <= 1 {
            row()
        } else {
            Spec::Split { split: Orientation::Horizontal, ratio: 0.5, children: (0..rows).map(|_| row()).collect() }
        }
    }

    pub fn pane_count(&self) -> usize {
        match self {
            Spec::Pane(_) => 1,
            Spec::Split { children, .. } => children.iter().map(Spec::pane_count).sum::<usize>().max(1),
        }
    }

    /// Spec describing the tree `node` (inverse of [`Spec::build`]); `pane` gives the description of each pane.
    pub fn from_node(node: &Node, pane: &dyn Fn(PaneId) -> PaneSpec) -> Spec {
        match node {
            Node::Pane { id } => Spec::Pane(pane(*id)),
            Node::Split { orientation, ratio, a, b } => Spec::Split {
                split: *orientation,
                ratio: *ratio,
                children: vec![Spec::from_node(a, pane), Spec::from_node(b, pane)],
            },
        }
    }

    /// Instantiate into a tree. N-ary splits become chains with equal shares.
    /// Returns the tree and `(pane id, spec)` pairs in visual order.
    pub fn build(&self, alloc: &mut dyn FnMut() -> PaneId) -> (Node, Vec<(PaneId, PaneSpec)>) {
        let mut panes = Vec::new();
        let node = self.build_inner(alloc, &mut panes);
        (node, panes)
    }

    fn build_inner(&self, alloc: &mut dyn FnMut() -> PaneId, panes: &mut Vec<(PaneId, PaneSpec)>) -> Node {
        match self {
            Spec::Pane(p) => {
                let id = alloc();
                panes.push((id, p.clone()));
                Node::Pane { id }
            }
            Spec::Split { split, ratio, children } => match children.len() {
                0 => {
                    let id = alloc();
                    panes.push((id, PaneSpec::default()));
                    Node::Pane { id }
                }
                1 => children[0].build_inner(alloc, panes),
                n => {
                    let first = children[0].build_inner(alloc, panes);
                    let rest = Spec::Split { split: *split, ratio: 0.5, children: children[1..].to_vec() };
                    let second = rest.build_inner(alloc, panes);
                    let r = if n == 2 { *ratio } else { 1.0 / n as f32 };
                    Node::Split {
                        orientation: *split,
                        ratio: r.clamp(MIN_RATIO, 1.0 - MIN_RATIO),
                        a: Box::new(first),
                        b: Box::new(second),
                    }
                }
            },
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct TabSpec {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    pub root: Option<Spec>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct LayoutSpec {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, rename = "tab")]
    pub tabs: Vec<TabSpec>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn from_node_is_the_inverse_of_build() {
        let spec = Spec::Split {
            split: Orientation::Vertical,
            ratio: 0.6,
            children: vec![
                Spec::Pane(PaneSpec { title: Some("editor".into()), focus: Some(true), ..Default::default() }),
                Spec::Split {
                    split: Orientation::Horizontal,
                    ratio: 0.3,
                    children: vec![Spec::Pane(PaneSpec { cwd: Some("/tmp".into()), ..Default::default() }), Spec::pane()],
                },
            ],
        };
        let mut n = 0;
        let (node, panes) = spec.build(&mut || {
            n += 1;
            n
        });
        let by_id: std::collections::HashMap<PaneId, PaneSpec> = panes.into_iter().collect();
        let back = Spec::from_node(&node, &|id| by_id[&id].clone());
        assert_eq!(back, spec);
        // A layout with a single pane.
        assert_eq!(Spec::from_node(&Node::pane(9), &|_| PaneSpec::default()), Spec::pane());
    }

    const AREA: Rect = Rect { x: 0.0, y: 0.0, w: 1000.0, h: 600.0 };

    fn three() -> Tab {
        let mut t = Tab::new(1);
        assert!(t.split(1, Orientation::Vertical, 2, false));
        assert!(t.split(2, Orientation::Horizontal, 3, false));
        t
    }

    #[test]
    fn split_and_close() {
        let mut t = three();
        assert_eq!(t.panes(), vec![1, 2, 3]);
        assert_eq!(t.focus, 3);
        assert!(t.close(2));
        assert_eq!(t.panes(), vec![1, 3]);
        assert!(t.close(1));
        assert!(!t.close(3));
        assert_eq!(t.focus, 3);
    }

    #[test]
    fn split_before() {
        let mut t = Tab::new(1);
        t.split(1, Orientation::Vertical, 2, true);
        assert_eq!(t.panes(), vec![2, 1]);
    }

    #[test]
    fn rects_cover_area() {
        let t = three();
        let r = t.rects(AREA, 2.0);
        assert_eq!(r.len(), 3);
        let r1 = r.iter().find(|p| p.0 == 1).unwrap().1;
        assert!(r1.x == 0.0 && r1.h == 600.0);
        let r3 = r.iter().find(|p| p.0 == 3).unwrap().1;
        assert!(r3.y > 0.0 && r3.x > r1.w);
    }

    #[test]
    fn spatial_navigation() {
        let t = three();
        assert_eq!(t.neighbor(3, Direction::Up, AREA, 2.0), Some(2));
        assert_eq!(t.neighbor(3, Direction::Left, AREA, 2.0), Some(1));
        assert_eq!(t.neighbor(1, Direction::Left, AREA, 2.0), None);
        assert_eq!(t.neighbor(2, Direction::Down, AREA, 2.0), Some(3));
    }

    #[test]
    fn resize_moves_divider() {
        let mut t = three();
        let before = t.rects(AREA, 0.0).iter().find(|p| p.0 == 1).unwrap().1.w;
        assert!(t.resize(1, Direction::Right, 0.1));
        let after = t.rects(AREA, 0.0).iter().find(|p| p.0 == 1).unwrap().1.w;
        assert!(after > before);
        assert!(!t.resize(1, Direction::Down, 0.1));
    }

    #[test]
    fn zoom_rotate_swap() {
        let mut t = three();
        t.toggle_zoom();
        assert_eq!(t.rects(AREA, 2.0).len(), 1);
        t.toggle_zoom();
        assert!(t.rotate(3));
        t.swap(1, 3);
        assert_eq!(t.panes(), vec![3, 2, 1]);
    }

    #[test]
    fn separators_and_ratio() {
        let mut t = three();
        let seps = t.separators(AREA, 4.0);
        assert_eq!(seps.len(), 2);
        assert!(t.set_ratio(&seps[0].path, 0.25));
        assert!(t.rects(AREA, 0.0).iter().find(|p| p.0 == 1).unwrap().1.w < 300.0);
    }

    #[test]
    fn workspace_tabs() {
        let mut w = Workspace::new();
        w.new_tab();
        w.new_tab();
        assert_eq!(w.tabs.len(), 3);
        assert_eq!(w.active, 2);
        w.move_tab(false);
        assert_eq!(w.active, 1);
        let id = w.split(Orientation::Vertical).unwrap();
        assert!(!w.close_pane(id));
        assert!(w.close_tab(0));
        assert_eq!(w.tabs.len(), 2);
        for p in w.all_panes() {
            w.close_pane(p);
        }
        assert!(w.tabs.is_empty());
    }

    #[test]
    fn spec_grid_builds() {
        let spec = Spec::grid(2, 3);
        assert_eq!(spec.pane_count(), 6);
        let mut n = 0;
        let (node, panes) = spec.build(&mut || {
            n += 1;
            n
        });
        assert_eq!(node.count(), 6);
        assert_eq!(panes.len(), 6);
    }

    #[test]
    fn equalize_balances_chain() {
        let mut t = Tab::new(1);
        t.split(1, Orientation::Vertical, 2, false);
        t.split(2, Orientation::Vertical, 3, false);
        t.equalize();
        let r = t.rects(AREA, 0.0);
        assert!((r[0].1.w - 1000.0 / 3.0).abs() < 1.0);
    }

    #[test]
    fn floating_pane_sits_over_the_tiles_and_closes_alone() {
        let mut ws = Workspace::empty();
        let a = ws.new_tab();
        let f = ws.alloc();
        assert!(ws.tabs[0].set_floating(f));
        let other = ws.alloc();
        assert!(!ws.tabs[0].set_floating(other), "one floating pane per tab");
        assert_eq!(ws.tabs[0].focus, f);
        assert_eq!(ws.tabs[0].panes(), vec![a, f]);
        assert_eq!(ws.find(f), Some(0));
        let r = ws.tabs[0].rects(Rect::new(0.0, 0.0, 1000.0, 600.0), 2.0);
        assert_eq!(r.len(), 2);
        assert_eq!(r[1], (f, Rect::new(100.0, 90.0, 800.0, 420.0)), "centred, last");
        let saved = ws.without_floating();
        assert_eq!((saved.tabs[0].floating, saved.tabs[0].focus), (None, a));
        let b = ws.alloc();
        assert!(ws.tabs[0].split(f, Orientation::Vertical, b, false), "splitting the floating pane splits the tile under it");
        assert_eq!(ws.tabs[0].panes(), vec![a, b, f]);
        ws.tabs[0].focus = f;
        assert!(!ws.close_pane(f), "the tab stays");
        assert_eq!((ws.tabs[0].floating, ws.tabs[0].focus), (None, a), "the focus goes back to the tile it came from");
        assert_eq!(ws.tabs[0].panes(), vec![a, b]);
    }
}
