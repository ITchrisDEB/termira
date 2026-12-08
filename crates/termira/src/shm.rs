//! CPU renderer on Wayland with alpha: softbuffer (0.4.8) presents `XRGB8888` there, so a translucent window would be drawn
//! opaque. This presents the frame ourselves in `ARGB8888` shared-memory buffers attached to winit's surface, on winit's own
//! Wayland connection (same approach as `blur.rs`). The frame is already premultiplied `0xAARRGGBB`, which is what
//! `ARGB8888` means for Wayland. Used instead of softbuffer, never alongside it on the same surface.

use std::os::fd::{AsFd, FromRawFd, OwnedFd};

use wayland_client::backend::{Backend, ObjectId};
use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::wl_buffer::{self, WlBuffer};
use wayland_client::protocol::wl_shm::{self, WlShm};
use wayland_client::protocol::wl_shm_pool::WlShmPool;
use wayland_client::protocol::{wl_registry, wl_surface::WlSurface};
use wayland_client::{Connection, Dispatch, EventQueue, Proxy, QueueHandle};
use winit::raw_window_handle::{HasDisplayHandle, HasWindowHandle, RawDisplayHandle, RawWindowHandle};

/// Buffers kept at most: two in the usual case (one shown, one being drawn), more only while the compositor holds on to them.
const MAX_SLOTS: usize = 4;

/// Which slots the compositor has released, indexed like `ShmPresenter::slots`.
#[derive(Default)]
struct State {
    released: Vec<usize>,
}

/// One buffer: its own memory file, mapping, pool and `wl_buffer`.
struct Slot {
    _fd: OwnedFd,
    map: *mut u32,
    len: usize,
    pool: WlShmPool,
    buffer: WlBuffer,
    w: i32,
    h: i32,
    busy: bool,
}

impl Slot {
    fn new(shm: &WlShm, qh: &QueueHandle<State>, index: usize, w: i32, h: i32) -> Option<Slot> {
        let len = w as usize * h as usize * 4;
        // SAFETY: plain system calls; every result is checked before use and the descriptor is owned right away.
        let fd = unsafe {
            let raw = libc::memfd_create(c"termira-shm".as_ptr(), libc::MFD_CLOEXEC);
            if raw < 0 {
                return None;
            }
            OwnedFd::from_raw_fd(raw)
        };
        use std::os::fd::AsRawFd;
        // SAFETY: `fd` is a fresh memory file we own; the mapping covers exactly `len` bytes and is unmapped in `Drop`.
        let map = unsafe {
            if libc::ftruncate(fd.as_raw_fd(), len as libc::off_t) != 0 {
                return None;
            }
            let p = libc::mmap(std::ptr::null_mut(), len, libc::PROT_READ | libc::PROT_WRITE, libc::MAP_SHARED, fd.as_raw_fd(), 0);
            if p == libc::MAP_FAILED {
                return None;
            }
            p as *mut u32
        };
        let pool = shm.create_pool(fd.as_fd(), len as i32, qh, ());
        let buffer = pool.create_buffer(0, w, h, w * 4, wl_shm::Format::Argb8888, qh, index);
        Some(Slot { _fd: fd, map, len, pool, buffer, w, h, busy: false })
    }

    fn pixels(&mut self) -> &mut [u32] {
        // SAFETY: `map` points to `len` bytes mapped read-write for the slot's lifetime, `len` is a multiple of 4, and the
        // compositor does not read the buffer while `busy` is false (it was released or never attached).
        unsafe { std::slice::from_raw_parts_mut(self.map, self.len / 4) }
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        self.buffer.destroy();
        self.pool.destroy();
        // SAFETY: the mapping was created in `Slot::new` with this address and length and is not used after this.
        unsafe { libc::munmap(self.map.cast(), self.len) };
    }
}

pub struct ShmPresenter {
    queue: EventQueue<State>,
    state: State,
    shm: WlShm,
    surface: WlSurface,
    slots: Vec<Option<Slot>>,
}

impl ShmPresenter {
    /// `None` outside Wayland, or when the compositor offers no `ARGB8888` shared memory (it must, by the protocol).
    pub fn new(window: &winit::window::Window) -> Option<ShmPresenter> {
        let (RawDisplayHandle::Wayland(d), RawWindowHandle::Wayland(w)) = (window.display_handle().ok()?.as_raw(), window.window_handle().ok()?.as_raw()) else {
            return None;
        };
        // SAFETY: the display pointer comes from winit and lives as long as the event loop, which outlives this window.
        let backend = unsafe { Backend::from_foreign_display(d.display.as_ptr().cast()) };
        let conn = Connection::from_backend(backend);
        let (globals, queue) = registry_queue_init::<State>(&conn).ok()?;
        let qh = queue.handle();
        let shm: WlShm = globals.bind(&qh, 1..=1, ()).ok()?;
        // SAFETY: the surface pointer comes from winit's window handle, valid while the window exists (the presenter lives in
        // the App next to the window and is dropped with it).
        let id = unsafe { ObjectId::from_ptr(WlSurface::interface(), w.surface.as_ptr().cast()) }.ok()?;
        let surface = WlSurface::from_id(&conn, id).ok()?;
        Some(ShmPresenter { queue, state: State::default(), shm, surface, slots: Vec::new() })
    }

    /// Shows `pix` (premultiplied `0xAARRGGBB`, `w` x `h` physical pixels). `opaque`: alpha forced to 255 (the compositor can
    /// skip blending). Returns `false` when no buffer was free (every one still held by the compositor): the frame is dropped
    /// and the caller should draw again soon.
    pub fn present(&mut self, pix: &[u32], w: u32, h: u32, opaque: bool) -> bool {
        let (w, h) = (w as i32, h as i32);
        if w <= 0 || h <= 0 || pix.len() < w as usize * h as usize {
            return true;
        }
        let _ = self.queue.dispatch_pending(&mut self.state);
        for i in self.state.released.drain(..) {
            if let Some(Some(s)) = self.slots.get_mut(i) {
                s.busy = false;
            }
        }
        // Buffers of another size are useless now: drop the free ones, the busy ones go once released.
        for s in self.slots.iter_mut() {
            if s.as_ref().is_some_and(|s| !s.busy && (s.w, s.h) != (w, h)) {
                *s = None;
            }
        }
        let qh = self.queue.handle();
        let free = self.slots.iter().position(|s| s.as_ref().is_some_and(|s| !s.busy));
        let i = match free.or_else(|| self.slots.iter().position(Option::is_none)) {
            Some(i) => i,
            None if self.slots.len() < MAX_SLOTS => {
                self.slots.push(None);
                self.slots.len() - 1
            }
            None => return false,
        };
        if self.slots[i].is_none() {
            match Slot::new(&self.shm, &qh, i, w, h) {
                Some(s) => self.slots[i] = Some(s),
                None => return false,
            }
        }
        let Some(slot) = self.slots[i].as_mut() else { return false };
        let dst = slot.pixels();
        if opaque {
            for (d, s) in dst.iter_mut().zip(pix) {
                *d = *s | 0xff00_0000;
            }
        } else {
            dst.copy_from_slice(&pix[..dst.len()]);
        }
        self.surface.attach(Some(&slot.buffer), 0, 0);
        if self.surface.version() >= 4 {
            self.surface.damage_buffer(0, 0, w, h);
        } else {
            self.surface.damage(0, 0, i32::MAX, i32::MAX);
        }
        self.surface.commit();
        slot.busy = true;
        let _ = self.queue.flush();
        true
    }
}

impl Drop for ShmPresenter {
    fn drop(&mut self) {
        self.slots.clear();
        let _ = self.queue.flush();
    }
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for State {
    fn event(_: &mut Self, _: &wl_registry::WlRegistry, _: wl_registry::Event, _: &GlobalListContents, _: &Connection, _: &QueueHandle<Self>) {}
}

impl Dispatch<WlShm, ()> for State {
    fn event(_: &mut Self, _: &WlShm, _: wl_shm::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
}

impl Dispatch<WlShmPool, ()> for State {
    fn event(_: &mut Self, _: &WlShmPool, _: <WlShmPool as Proxy>::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
}

impl Dispatch<WlBuffer, usize> for State {
    fn event(state: &mut Self, _: &WlBuffer, event: wl_buffer::Event, index: &usize, _: &Connection, _: &QueueHandle<Self>) {
        if let wl_buffer::Event::Release = event {
            state.released.push(*index);
        }
    }
}

impl Dispatch<WlSurface, ()> for State {
    fn event(_: &mut Self, _: &WlSurface, _: <WlSurface as Proxy>::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
}
