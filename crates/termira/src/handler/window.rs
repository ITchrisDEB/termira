//! Window creation, startup (surface, rendering, IME) and command-line options, end of the loop.

use std::sync::Arc;

use winit::event_loop::ActiveEventLoop;
use winit::window::{Fullscreen, Window, WindowAttributes, WindowLevel};

use crate::app::{App, SpawnReq};
use crate::render::Painter;

impl App {
    pub(super) fn make_window(&mut self, el: &ActiveEventLoop) -> Result<Arc<Window>, String> {
        let a = &self.cfg.window;
        let (mut w, mut h) = (a.width, a.height);
        if let Some(g) = &self.cli.geometry {
            w = g.width;
            h = g.height;
        }
        // Always able to be translucent (as Alacritty does), so the opacity can change while the window is open, X11 included
        // (there the visual is chosen at creation). Whether it really is translucent is a hint given later (`apply_translucency`):
        // an opaque window still lets the compositor skip blending.
        let mut attrs = WindowAttributes::default()
            .with_title(self.cli.title.clone().unwrap_or_else(|| "termira".into()))
            .with_inner_size(winit::dpi::LogicalSize::new(w, h))
            .with_transparent(true)
            .with_decorations(!(self.cli.borderless || a.borderless || self.cli.quake))
            .with_maximized(self.cli.maximise)
            .with_visible(!self.cli.hidden);
        if self.cli.fullscreen {
            attrs = attrs.with_fullscreen(Some(Fullscreen::Borderless(None)));
            self.fullscreen = true;
        }
        if self.cli.always_on_top || self.cli.quake {
            attrs = attrs.with_window_level(WindowLevel::AlwaysOnTop);
        }
        if let Some(g) = &self.cli.geometry
            && let (Some(x), Some(y)) = (g.x, g.y) {
                attrs = attrs.with_position(winit::dpi::PhysicalPosition::new(x, y));
            }
        // Application name for the Wayland app_id / X11 class; macOS has neither (the name comes from Info.plist).
        #[cfg(all(unix, not(target_os = "macos")))]
        {
            use winit::platform::wayland::WindowAttributesExtWayland;
            use winit::platform::x11::WindowAttributesExtX11;
            let class = self.cli.classname.clone().unwrap_or_else(|| "termira".into());
            attrs = WindowAttributesExtWayland::with_name(attrs, class.clone(), "termira");
            attrs = WindowAttributesExtX11::with_name(attrs, class, "termira");
        }
        // macOS: Option acts as Alt (alt+1 tab shortcuts, Meta in shells) instead of composing characters. Not run on a Mac.
        #[cfg(target_os = "macos")]
        {
            use winit::platform::macos::{OptionAsAlt, WindowAttributesExtMacOS};
            attrs = attrs.with_option_as_alt(OptionAsAlt::Both);
        }
        // Window icon (X11; under Wayland the desktop takes it from the .desktop file and the icon theme, see data/).
        if let Ok(img) = termira_gfx::png::decode(include_bytes!("../../../../data/icons/termira-64.png"), &termira_gfx::png::PngLimits::default())
            && let Ok(icon) = winit::window::Icon::from_rgba(img.rgba, img.width, img.height)
        {
            attrs = attrs.with_window_icon(Some(icon));
        }
        let win = el.create_window(attrs).map_err(|e| format!("cannot create the window: {e}"))?;
        Ok(Arc::new(win))
    }

    pub fn start(&mut self, el: &ActiveEventLoop) {
        let win = match self.make_window(el) {
            Ok(w) => w,
            Err(e) => {
                eprintln!("termira: {e}");
                self.quit = true;
                return;
            }
        };
        self.scale = win.scale_factor() as f32;
        self.prefers_dark = crate::app::prefers_dark_from(&win);
        crate::font::set_text_engine(match self.cfg.window.text_engine {
            termira_config::TextEngine::Fontdue => crate::font::TextEngine::Fontdue,
            termira_config::TextEngine::Cosmic => crate::font::TextEngine::Cosmic,
        });
        let want_gpu = self.cfg.window.renderer != termira_config::Renderer::Software && !self.cli.software_rendering;
        #[cfg(feature = "gpu")]
        if want_gpu {
            let transparent = self.cfg.profile(self.cli.profile.as_deref()).opacity < 1.0 || self.cli.opacity.is_some_and(|o| o < 1.0);
            match crate::gpu::Gpu::new(win.clone(), transparent, &crate::gpu::GpuPick::parse(&self.cfg.window.gpu)) {
                Ok(g) => {
                    if self.cli.debug > 0 {
                        let i = &g.info;
                        eprintln!(
                            "termira: GPU renderer on {} ({}, {}{}), window composition {}, format {}",
                            i.name,
                            i.backend,
                            i.kind,
                            if i.on_display { ", drives the screen" } else { "" },
                            i.alpha,
                            i.format
                        );
                    }
                    let mut g = g;
                    crate::gpu::apply_shader(&mut g, &self.cfg.window.shader);
                    self.gpu = Some(g);
                }
                Err(e) => eprintln!("termira: GPU renderer unavailable ({e}); using the software renderer"),
            }
        }
        #[cfg(not(feature = "gpu"))]
        if want_gpu && self.cfg.window.renderer == termira_config::Renderer::Gpu {
            eprintln!("termira: this build has no GPU renderer (rebuild with --features gpu); using the software renderer");
        }
        #[cfg(feature = "gpu")]
        let use_cpu_surface = self.gpu.is_none();
        #[cfg(not(feature = "gpu"))]
        let use_cpu_surface = true;
        // Wayland: our own presentation, which keeps the alpha (softbuffer would draw a translucent window opaque).
        #[cfg(target_os = "linux")]
        if use_cpu_surface {
            self.shm = crate::shm::ShmPresenter::new(&win);
        }
        #[cfg(target_os = "linux")]
        let use_cpu_surface = use_cpu_surface && self.shm.is_none();
        if use_cpu_surface {
            let ctx = match softbuffer::Context::new(win.clone()) {
                Ok(c) => c,
                Err(e) => {
                    eprintln!("termira: cannot initialise the display: {e}");
                    self.quit = true;
                    return;
                }
            };
            match softbuffer::Surface::new(&ctx, win.clone()) {
                Ok(s) => self.surface = Some(s),
                Err(e) => {
                    eprintln!("termira: cannot create the drawing surface: {e}");
                    self.quit = true;
                    return;
                }
            }
        }
        win.set_ime_allowed(true);
        let prof = self.cfg.profile(self.cli.profile.as_deref()).clone();
        let fam = self.cli.font.clone().unwrap_or(prof.font_family.clone());
        let pt = self.cli.font_size.unwrap_or(prof.font_size);
        match Painter::new(&fam, pt, self.cfg.window.ui_font_size, self.scale, prof.line_height) {
            Ok(p) => self.painter = Some(p),
            Err(e) => {
                eprintln!("termira: {e}");
                self.quit = true;
                return;
            }
        }
        if let Some(fs) = self.cli.font_size {
            self.font_delta = fs - prof.font_size;
        }
        if self.cli.theme.is_some() || self.cli.color_mode.is_some() || self.cli.opacity.is_some() {
            self.apply_cli_overrides();
        }
        let size = win.inner_size();
        self.frame.resize(size.width.max(1) as usize, size.height.max(1) as usize);
        self.window = Some(win.clone());
        #[cfg(all(unix, not(target_os = "macos")))]
        {
            // Wayland drop target (winit has none there): files dropped from a file manager land in the pane under the pointer.
            crate::dnd::start(&win, self.proxy.clone());
            self.wl_surface = crate::dnd::surface_id(&win);
        }
        self.apply_translucency();

        // Initial content.
        // Only the first window restores the session and saves it.
        let want_restore = self.window_index == 0 && (self.cfg.session.restore || self.cli.restore) && !self.cli.no_restore && self.cli.layout.is_none() && self.cli.program().is_none();
        let mut done = false;
        if want_restore {
            done = self.restore_session();
        }
        // Tab detached from another window: adopt it, without opening a new shell.
        if let Some((tab, panes)) = self.adopt.take() {
            self.ws = termira_layout::Workspace::with_id_base(self.window_index * crate::app::ID_SLICE);
            self.ws.tabs = vec![tab];
            self.ws.active = 0;
            self.panes = panes;
            done = true;
        }
        if !done {
            let first = self.window_index * crate::app::ID_SLICE + 1;
            self.ws = termira_layout::Workspace::with_id_base(self.window_index * crate::app::ID_SLICE);
            self.layout();
            let req = SpawnReq {
                profile: self.cli.profile.clone(),
                cwd: self.cli.working_directory.clone(),
                argv: self.cli.program(),
                title: None,
                group: self.cli.group.clone(),
                domain: self.cli.domain.clone(),
                ..Default::default()
            };
            if let Err(e) = self.spawn_pane(first, req) {
                eprintln!("termira: {e}");
                self.quit = true;
                return;
            }
            if let Some(name) = self.cli.layout.clone() {
                // The layout replaces the default pane unless it was requested with a command.
                if self.cli.program().is_none() {
                    self.panes.remove(&first);
                    // Do not reuse identifier 1: the exit event of the removed pane
                    // would otherwise close the first pane of the layout. Only the tab is removed.
                    self.ws.close_tab(0);
                }
                if let Err(e) = self.open_layout(&name) {
                    eprintln!("termira: {e}");
                    if self.ws.tabs.is_empty() {
                        self.quit = true;
                        return;
                    }
                }
            }
        }
        if let Some(b) = self.cli.broadcast {
            self.broadcast = b.into();
        }
        if self.cli.select_layout {
            self.open_layout_launcher();
        }
        self.started = true;
        self.scripting_init();
        // The agent menu searches the login shell's PATH too: read it now, off the event loop.
        termira_agent::launch::start_login_env();
        self.refresh_theme();
        self.layout();
        self.after_structure_change();
        win.request_redraw();
    }

    pub(super) fn apply_cli_overrides(&mut self) {
        if let Some(t) = &self.cli.theme {
            for p in self.cfg.profiles.values_mut() {
                p.set_theme(t);
            }
        }
        if let Some(m) = self.cli.color_mode {
            let mode = match m {
                termira_cli::ColorModeArg::Auto => termira_config::ColorMode::Auto,
                termira_cli::ColorModeArg::Dark => termira_config::ColorMode::Dark,
                termira_cli::ColorModeArg::Light => termira_config::ColorMode::Light,
            };
            for p in self.cfg.profiles.values_mut() {
                p.color_mode = mode;
            }
        }
        if let Some(o) = self.cli.opacity {
            for p in self.cfg.profiles.values_mut() {
                p.opacity = o;
            }
        }
    }

    // ---- drawing -----------------------------------------------------------------------
}

impl App {
    /// The window asks to close: the main loop (`Multi`) removes it and exits when none remain.
    pub(super) fn finish(&mut self, _el: &ActiveEventLoop) {}
}
