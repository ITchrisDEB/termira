//! Kitty graphics protocol: execution of commands (query, transmission, display,
//! deletion, animations) on the state of [`Core`](crate::graphics::Core).
//!
//! The flow (control order, error messages, `q=` reply rules, chunked
//! loading, abandoning a load on a non-direct transmission) follows Ghostty
//! (src/terminal/kitty/graphics_exec.zig, MIT).

// [termira] File taken from the Ghostty project (https://github.com/ghostty-org/ghostty), rewritten in Rust
// Upstream commit: 19da8d4c75b0f37d3cf53c3718d4538049c3f214
// Original license: MIT (see third_party/ and VENDORED.md)
// Copyright (c) 2024 Mitchell Hashimoto, Ghostty contributors
// Modifications for termira: Zig-to-Rust port, no Zig terminal (GraphicsSink trait), absolute rows.

use crate::graphics::Core;
use crate::kitty_anim;
use crate::kitty_cmd::{Command, Response};
use crate::kitty_delete;
use crate::kitty_load::{self, LoadError};
use crate::placement::{grid_size, ParentError, Placement, PlacementKey};
use crate::sink::GraphicsSink;
use crate::store::StoredImage;

/// Chunked load in progress (only direct transmission can be split).
#[derive(Debug)]
pub struct Loading {
    cmd: Command,
    b64: Vec<u8>,
    quiet: u8,
}

/// State specific to the Kitty protocol.
#[derive(Debug, Default)]
pub struct KittyState {
    pub(crate) loading: Option<Loading>,
}

impl KittyState {
    /// Is a chunked load in progress?
    pub fn is_loading(&self) -> bool {
        self.loading.is_some()
    }
}

fn err(r: &Response, msg: &str) -> Response {
    Response { message: msg.to_string(), ..r.clone() }
}

fn finish(sink: &mut dyn GraphicsSink, resp: Response, quiet: u8) {
    if !resp.addressable() {
        return;
    }
    let drop_it = match quiet {
        0 => false,
        1 => resp.ok(),
        _ => true,
    };
    if !drop_it {
        sink.reply(&resp.encode());
    }
}

/// Runs an APC `G` command; `data` is what follows the `G`. `overflow` means the
/// sequence exceeded the maximum size and was truncated.
pub fn execute(core: &mut Core, sink: &mut dyn GraphicsSink, data: &[u8], overflow: bool) {
    let cmd = match Command::parse(data) {
        Ok(c) => c,
        Err(_) => {
            core.kitty.loading = None;
            return;
        }
    };
    let mut quiet = cmd.quiet();
    let base = Response { id: cmd.image_id(), number: cmd.image_number(), placement: cmd.placement_id(), message: String::new() };
    if overflow {
        core.kitty.loading = None;
        finish(sink, err(&base, "ENOMEM: payload too large"), quiet);
        return;
    }
    if base.id > 0 && base.number > 0 {
        finish(sink, err(&base, "EINVAL: image ID and number are mutually exclusive"), quiet);
        return;
    }
    let action = cmd.action();
    let transmitting = matches!(action, b't' | b'T' | b'f');
    // Only a direct command can continue a load; otherwise it is abandoned.
    if transmitting && core.kitty.loading.is_some() && cmd.chr(b't', b'd') != b'd' {
        core.kitty.loading = None;
    }
    let resp = match action {
        b'q' => query(core, &cmd, &base),
        b't' | b'T' | b'f' => {
            if let Some(l) = core.kitty.loading.as_mut() {
                if cmd.quiet() > 0 {
                    l.quiet = cmd.quiet();
                }
                quiet = l.quiet;
            }
            transmit(core, sink, &cmd, &base)
        }
        b'p' => display(core, sink, &cmd, None),
        b'd' => {
            // An unfinished chunked load is abandoned by any deletion.
            core.kitty.loading = None;
            let g = sink.geometry();
            if kitty_delete::delete(&cmd, &mut core.store, &mut core.table, &g) > 0 || cmd.chr(b'd', b'a').is_ascii_uppercase() {
                sink.changed();
            }
            return;
        }
        b'a' | b'c' => animation(core, sink, &cmd, &base),
        _ => Some(err(&base, "EINVAL: unknown action")),
    };
    if let Some(r) = resp {
        finish(sink, r, quiet);
    }
}

fn query(core: &mut Core, cmd: &Command, base: &Response) -> Option<Response> {
    if base.id == 0 {
        return None;
    }
    let mut r = base.clone();
    r.message = match kitty_load::load(cmd, &cmd.payload, &core.store.limits) {
        Ok(_) => "OK".into(),
        Err(e) => e.message().into(),
    };
    Some(r)
}

/// Transmission (`t`, `T`, `f`), possibly in chunks. `None`: no reply (more expected).
fn transmit(core: &mut Core, sink: &mut dyn GraphicsSink, cmd: &Command, base: &Response) -> Option<Response> {
    let max = core.store.limits.max_payload_bytes;
    let (start, b64) = match core.kitty.loading.take() {
        Some(mut l) => {
            if l.b64.len() + cmd.payload.len() > max {
                return Some(err(&Response { message: String::new(), ..response_of(&l.cmd) }, "ENOMEM: payload too large"));
            }
            l.b64.extend_from_slice(&cmd.payload);
            if cmd.more() {
                core.kitty.loading = Some(l);
                return None;
            }
            (l.cmd, l.b64)
        }
        None => {
            if cmd.more() && cmd.chr(b't', b'd') == b'd' {
                core.kitty.loading = Some(Loading { cmd: cmd.clone(), b64: cmd.payload.clone(), quiet: cmd.quiet() });
                return None;
            }
            (cmd.clone(), cmd.payload.clone())
        }
    };
    let _ = base;
    let base = response_of(&start);
    if start.action() == b'f' {
        return Some(frame(core, &start, &b64, &base));
    }
    let img = match kitty_load::load(&start, &b64, &core.store.limits) {
        Ok(i) => i,
        Err(e) => return Some(err(&base, e.message())),
    };
    let (mut id, number) = (start.image_id(), start.image_number());
    let implicit = id == 0 && number == 0;
    if id == 0 {
        id = core.store.alloc_id();
    }
    // Replacing an image deletes its previous placements.
    core.table.remove_image(id);
    let mut stored = StoredImage::new(id, number, img);
    stored.implicit_id = implicit;
    let in_use = |i: u32| core.table.image_in_use(i);
    match core.store.insert(stored, &in_use) {
        Ok(evicted) => evicted.iter().for_each(|&e| {
            core.table.remove_image(e);
        }),
        Err(_) => return Some(err(&base, "ENOSPC: image storage quota exceeded")),
    }
    let mut r = Response { id, number, placement: start.placement_id(), message: "OK".into() };
    if start.action() == b'T' {
        if let Some(d) = display(core, sink, &start, Some(id)) {
            if !d.ok() {
                r.message = d.message;
            }
        }
    }
    sink.changed();
    if implicit {
        return None;
    }
    Some(r)
}

fn response_of(c: &Command) -> Response {
    Response { id: c.image_id(), number: c.image_number(), placement: c.placement_id(), message: String::new() }
}

/// `a=f`: animation frame.
fn frame(core: &mut Core, cmd: &Command, b64: &[u8], base: &Response) -> Response {
    let found = if cmd.image_id() != 0 { core.store.get(cmd.image_id()) } else { core.store.by_number(cmd.image_number()) };
    let Some(img) = found else { return err(base, "ENOENT: image not found") };
    let id = img.id;
    let mut r = base.clone();
    r.id = id;
    let data = match kitty_load::load(cmd, b64, &core.store.limits) {
        Ok(d) => d,
        Err(LoadError::DimensionsRequired) => return err(&r, "EINVAL: dimensions required"),
        Err(e) => return err(&r, e.message()),
    };
    let cost = kitty_anim::frame_cost(core.store.get(id).expect("image present"), cmd);
    let table = &core.table;
    match core.store.make_room(cost, &|i| table.image_in_use(i), id) {
        Ok(ev) => ev.iter().for_each(|&e| {
            core.table.remove_image(e);
        }),
        Err(_) => return err(&r, "ENOSPC: animation frame storage full"),
    }
    let max_frames = core.store.limits.max_frames;
    let res = kitty_anim::add_frame(core.store.get_mut(id).expect("image present"), cmd, &data, max_frames);
    core.store.recount();
    match res {
        Ok(()) => Response { message: "OK".into(), ..r },
        Err(m) => err(&r, m),
    }
}

/// `a=a` (control) and `a=c` (composition).
fn animation(core: &mut Core, sink: &mut dyn GraphicsSink, cmd: &Command, base: &Response) -> Option<Response> {
    let found = if cmd.image_id() != 0 { core.store.get(cmd.image_id()) } else { core.store.by_number(cmd.image_number()) };
    if cmd.image_id() == 0 && cmd.image_number() == 0 {
        return Some(err(base, "EINVAL: image ID or number required"));
    }
    let Some(found) = found else { return Some(err(base, "ENOENT: image not found")) };
    let id = found.id;
    let mut r = base.clone();
    r.id = id;
    let now = core.clock_ms;
    let img = core.store.get_mut(id).expect("image present");
    let res = if cmd.action() == b'a' { kitty_anim::control(img, cmd, now) } else { kitty_anim::compose(img, cmd) };
    sink.changed();
    Some(match res {
        Ok(()) => Response { message: "OK".into(), ..r },
        Err(m) => err(&r, m),
    })
}

fn parent_message(e: ParentError) -> &'static str {
    match e {
        ParentError::ImageNotFound => "ENOPARENT: parent image not found",
        ParentError::PlacementNotFound => "ENOPARENT: parent placement not found",
        ParentError::SelfParent => "EINVAL: placement cannot be its own parent",
        ParentError::Cycle => "ECYCLE: parent chain creates a cycle",
        ParentError::TooDeep => "ETOODEEP: parent chain too deep",
    }
}

/// Display (`a=p`, or the display part of `a=T`). `forced`: id of the image that was just
/// transmitted.
pub fn display(core: &mut Core, sink: &mut dyn GraphicsSink, cmd: &Command, forced: Option<u32>) -> Option<Response> {
    let (id_in, number) = (cmd.image_id(), cmd.image_number());
    let mut r = Response { id: id_in, number, placement: cmd.placement_id(), message: String::new() };
    if forced.is_none() && id_in == 0 && number == 0 {
        return Some(err(&r, "EINVAL: image ID or number required"));
    }
    let (parent_img, parent_pl) = (cmd.u32(b'P'), cmd.u32(b'Q'));
    let virtual_ = cmd.u32(b'U') == 1;
    if virtual_ && parent_img > 0 {
        return Some(err(&r, "EINVAL: virtual placement cannot refer to a parent"));
    }
    let img = match forced {
        Some(id) => core.store.get(id),
        None if id_in != 0 => core.store.get(id_in),
        None => core.store.by_number(number),
    };
    let Some(img) = img else { return Some(err(&r, "ENOENT: image not found")) };
    let (img_id, iw, ih) = (img.id, img.width, img.height);
    r.id = img_id;

    let g = sink.geometry();
    let key = if cmd.placement_id() != 0 {
        PlacementKey { image: img_id, auto: false, id: cmd.placement_id() }
    } else {
        core.table.alloc_auto(img_id)
    };
    let parent = if parent_img > 0 {
        let exists = core.store.get(parent_img).is_some();
        let child = (!key.auto).then_some(key);
        match core.table.resolve_parent(child, parent_img, parent_pl, exists) {
            Ok(k) => Some(k),
            Err(e) => return Some(err(&r, parent_message(e))),
        }
    } else {
        None
    };
    let (cw, ch) = g.cell();
    let mut p = Placement::new(key, g.cursor_row, g.cursor_col);
    p.x_off = cmd.u32(b'X').min(cw.saturating_sub(1));
    p.y_off = cmd.u32(b'Y').min(ch.saturating_sub(1));
    (p.src_x, p.src_y, p.src_w, p.src_h) = (cmd.u32(b'x'), cmd.u32(b'y'), cmd.u32(b'w'), cmd.u32(b'h'));
    p.z = cmd.i32(b'z');
    p.virtual_ = virtual_;
    p.parent = parent;
    (p.dh, p.dv) = (cmd.i32(b'H'), cmd.i32(b'V'));
    (p.cols, p.rows) = grid_size(iw, ih, (p.src_x, p.src_y, p.src_w, p.src_h), (p.x_off, p.y_off), (cmd.u32(b'c'), cmd.u32(b'r')), &g);
    let (cols, rows) = (p.cols, p.rows);
    core.table.add(p);
    core.store.touch(img_id);
    sink.changed();
    // The cursor moves only for a placement anchored to the cursor (neither virtual nor relative).
    if !virtual_ && parent.is_none() && cmd.u32(b'C') != 1 {
        sink.advance_cursor(cols, rows, false);
    }
    r.message = "OK".into();
    Some(r)
}
