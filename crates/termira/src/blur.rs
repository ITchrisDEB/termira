//! Background blur through the standard Wayland protocol `ext-background-effect-v1` (KDE Plasma 6.7+, GNOME 51+, niri), on the
//! Wayland connection winit already has (no second connection). Same approach as Ghostty (`apprt/gtk/winproto/wayland.zig`): one
//! effect object per surface, the region sent again only when it changes. KDE's older protocol stays with winit (`set_blur`).

use wayland_client::backend::{Backend, ObjectId};
use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::{wl_compositor::WlCompositor, wl_region::WlRegion, wl_registry, wl_surface::WlSurface};
use wayland_client::{Connection, Dispatch, EventQueue, Proxy, QueueHandle};
use wayland_protocols::ext::background_effect::v1::client::ext_background_effect_manager_v1::{self, ExtBackgroundEffectManagerV1};
use wayland_protocols::ext::background_effect::v1::client::ext_background_effect_surface_v1::{self, ExtBackgroundEffectSurfaceV1};
use winit::raw_window_handle::{HasDisplayHandle, HasWindowHandle, RawDisplayHandle, RawWindowHandle};

#[derive(Default)]
struct State {
    /// The compositor announced it can blur (`capabilities` event).
    can_blur: bool,
}

pub struct Blur {
    queue: EventQueue<State>,
    state: State,
    compositor: WlCompositor,
    effect: ExtBackgroundEffectSurfaceV1,
    _manager: ExtBackgroundEffectManagerV1,
    /// Region last sent (`None`: no blur).
    last: Option<(i32, i32)>,
}

impl Blur {
    /// `None` outside Wayland or when the compositor does not offer the protocol.
    pub fn new(window: &winit::window::Window) -> Option<Blur> {
        let (RawDisplayHandle::Wayland(d), RawWindowHandle::Wayland(w)) = (window.display_handle().ok()?.as_raw(), window.window_handle().ok()?.as_raw()) else {
            return None;
        };
        // SAFETY: the display pointer comes from winit and lives as long as the event loop, which outlives this window.
        let backend = unsafe { Backend::from_foreign_display(d.display.as_ptr().cast()) };
        let conn = Connection::from_backend(backend);
        let (globals, mut queue) = registry_queue_init::<State>(&conn).ok()?;
        let qh = queue.handle();
        let manager: ExtBackgroundEffectManagerV1 = globals.bind(&qh, 1..=1, ()).ok()?;
        let compositor: WlCompositor = globals.bind(&qh, 1..=4, ()).ok()?;
        // SAFETY: the surface pointer comes from winit's window handle, valid while the window exists (`Blur` lives in the App
        // next to the window and is dropped with it).
        let id = unsafe { ObjectId::from_ptr(WlSurface::interface(), w.surface.as_ptr().cast()) }.ok()?;
        let surface = WlSurface::from_id(&conn, id).ok()?;
        let effect = manager.get_background_effect(&surface, &qh, ());
        let mut state = State::default();
        // The capabilities event follows the bind.
        queue.roundtrip(&mut state).ok()?;
        Some(Blur { queue, state, compositor, effect, _manager: manager, last: None })
    }

    /// The compositor can blur behind the window.
    pub fn available(&self) -> bool {
        self.state.can_blur
    }

    /// Blur behind the whole window (`on`), `w` x `h` in surface coordinates, or none. Applied with the next frame (the region is
    /// double-buffered state of the surface, committed when the frame is presented).
    pub fn sync(&mut self, on: bool, w: i32, h: i32) {
        let _ = self.queue.dispatch_pending(&mut self.state);
        let want = (on && self.state.can_blur && w > 0 && h > 0).then_some((w, h));
        if want == self.last {
            return;
        }
        let qh = self.queue.handle();
        match want {
            Some((w, h)) => {
                let region = self.compositor.create_region(&qh, ());
                region.add(0, 0, w, h);
                self.effect.set_blur_region(Some(&region));
                region.destroy();
            }
            None => self.effect.set_blur_region(None),
        }
        let _ = self.queue.flush();
        self.last = want;
    }
}

impl Drop for Blur {
    fn drop(&mut self) {
        self.effect.destroy();
        let _ = self.queue.flush();
    }
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for State {
    fn event(_: &mut Self, _: &wl_registry::WlRegistry, _: wl_registry::Event, _: &GlobalListContents, _: &Connection, _: &QueueHandle<Self>) {}
}

impl Dispatch<WlCompositor, ()> for State {
    fn event(_: &mut Self, _: &WlCompositor, _: <WlCompositor as Proxy>::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
}

impl Dispatch<WlRegion, ()> for State {
    fn event(_: &mut Self, _: &WlRegion, _: <WlRegion as Proxy>::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
}

impl Dispatch<WlSurface, ()> for State {
    fn event(_: &mut Self, _: &WlSurface, _: <WlSurface as Proxy>::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
}

impl Dispatch<ExtBackgroundEffectManagerV1, ()> for State {
    fn event(state: &mut Self, _: &ExtBackgroundEffectManagerV1, event: ext_background_effect_manager_v1::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let ext_background_effect_manager_v1::Event::Capabilities { flags } = event {
            state.can_blur = flags.into_result().is_ok_and(|f| f.contains(ext_background_effect_manager_v1::Capability::Blur));
        }
    }
}

impl Dispatch<ExtBackgroundEffectSurfaceV1, ()> for State {
    fn event(_: &mut Self, _: &ExtBackgroundEffectSurfaceV1, _: ext_background_effect_surface_v1::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
}
