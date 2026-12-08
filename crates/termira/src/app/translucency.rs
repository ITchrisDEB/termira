//! Window translucency: the profile opacity applied to the window at once (settings slider, opacity actions, reload), the blur
//! request, the text contrast raised while the desktop shows through, and whether the current renderer can show it at all.

use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};

use super::App;

/// Contrast actually enforced between text and background: the profile's `minimum_contrast`, raised while the window lets the
/// desktop show through (WCAG AA 4.5 below 85 % opacity, AAA 7 below 60 % without blur), so text stays readable over a bright page.
pub(crate) fn effective_contrast(user: f32, opacity: f32, blur: bool) -> f32 {
    let floor = if opacity >= 0.85 {
        1.0
    } else if opacity < 0.6 && !blur {
        7.0
    } else {
        4.5
    };
    user.max(floor)
}

/// Opacity after one step of the opacity actions, kept in 0..=1 and rounded to the step (no 0.30000000000000004).
pub(crate) fn opacity_step(now: f32, delta: f32) -> f32 {
    (((now + delta) * 20.0).round() / 20.0).clamp(0.0, 1.0)
}

fn is_x11(w: &winit::window::Window) -> bool {
    w.window_handle().is_ok_and(|h| matches!(h.as_raw(), RawWindowHandle::Xlib(_) | RawWindowHandle::Xcb(_)))
}

/// macOS: a `CAMetalLayer` is opaque by default and wgpu does not change that for a translucent surface, so only the window
/// frame would let the desktop through. Same fix as Rio (sugarloaf) and par-term: `setOpaque:` on the view's layer and its
/// sublayers (wgpu may add its Metal layer as a sublayer).
#[cfg(target_os = "macos")]
fn set_metal_layer_opaque(w: &winit::window::Window, opaque: bool) {
    use objc2::msg_send;
    use objc2::runtime::AnyObject;
    let Ok(h) = w.window_handle() else { return };
    let RawWindowHandle::AppKit(h) = h.as_raw() else { return };
    let view = h.ns_view.as_ptr() as *mut AnyObject;
    // SAFETY: `view` is winit's NSView, alive while the window is; `layer`, `sublayers`, `count`, `objectAtIndex:` and
    // `setOpaque:` are plain AppKit / Core Animation messages, sent on the main thread (the event loop's).
    unsafe {
        let layer: *mut AnyObject = msg_send![view, layer];
        if layer.is_null() {
            return;
        }
        let _: () = msg_send![layer, setOpaque: opaque];
        let subs: *mut AnyObject = msg_send![layer, sublayers];
        if !subs.is_null() {
            let n: usize = msg_send![subs, count];
            for i in 0..n {
                let l: *mut AnyObject = msg_send![subs, objectAtIndex: i];
                let _: () = msg_send![l, setOpaque: opaque];
            }
        }
    }
}

/// macOS: winit gives a transparent window a clear `backgroundColor`, so the system draws the title bar with no background at
/// all (the desktop shows through it fully, whatever the opacity). The theme's background at the window opacity instead: the
/// title bar then looks like the terminal under it.
#[cfg(target_os = "macos")]
fn set_window_background(w: &winit::window::Window, rgb: termira_config::theme::Rgb, alpha: f32) {
    use objc2::msg_send;
    use objc2::runtime::{AnyClass, AnyObject};
    let Ok(h) = w.window_handle() else { return };
    let RawWindowHandle::AppKit(h) = h.as_raw() else { return };
    let view = h.ns_view.as_ptr() as *mut AnyObject;
    let Some(cls) = AnyClass::get(c"NSColor") else { return };
    let c = |v: u8| v as f64 / 255.0;
    // SAFETY: `view` is winit's NSView, alive while the window is; `window`, `colorWithSRGBRed:green:blue:alpha:` (an
    // autoreleased NSColor) and `setBackgroundColor:` are plain AppKit messages, sent on the main thread (the event loop's).
    unsafe {
        let win: *mut AnyObject = msg_send![view, window];
        if win.is_null() {
            return;
        }
        let color: *mut AnyObject = msg_send![cls, colorWithSRGBRed: c(rgb.0), green: c(rgb.1), blue: c(rgb.2), alpha: alpha.clamp(0.0, 1.0) as f64];
        if !color.is_null() {
            let _: () = msg_send![win, setBackgroundColor: color];
        }
    }
}

impl App {
    /// Opacity of the window: `--opacity`, else the profile of the focused pane.
    pub(crate) fn window_opacity(&self) -> f32 {
        let prof = self.focused_id().map(|i| self.profile_of(i)).unwrap_or_else(|| self.cfg.profile(self.cli.profile.as_deref()).clone());
        self.cli.opacity.unwrap_or(prof.opacity).clamp(0.0, 1.0)
    }

    /// `Ok` when the renderer in use can show a translucent window, else the reason (shown by the settings window).
    pub(crate) fn can_be_translucent(&self) -> Result<(), String> {
        #[cfg(feature = "gpu")]
        if let Some(g) = &self.gpu {
            return if g.info.translucent {
                Ok(())
            } else {
                Err(format!("the {} driver ({}) offers only opaque windows here", g.info.name, g.info.backend))
            };
        }
        // CPU renderer: softbuffer shows alpha only through a 32-bit X11 visual; on Wayland our own presentation (`shm.rs`) does.
        #[cfg(target_os = "linux")]
        if self.shm.is_some() {
            return Ok(());
        }
        if self.window.as_deref().is_some_and(is_x11) {
            Ok(())
        } else {
            Err("the CPU renderer (no usable GPU) draws opaque windows on this system".into())
        }
    }

    /// Tells the window system whether the window is translucent (an opaque window lets the compositor skip blending) and asks
    /// for the blur behind it. Called at start-up, on reload and when the opacity changes.
    pub(crate) fn apply_translucency(&mut self) {
        let Some(w) = self.window.clone() else { return };
        let translucent = self.window_opacity() < 1.0 && self.can_be_translucent().is_ok();
        w.set_transparent(translucent);
        #[cfg(target_os = "macos")]
        {
            set_metal_layer_opaque(&w, !translucent);
            let alpha = if translucent { self.window_opacity() } else { 1.0 };
            set_window_background(&w, self.current_theme().background, alpha);
        }
        let blur = self.cfg.appearance.blur && translucent;
        // The standard protocol when the compositor has it; otherwise winit (KDE's protocol on Wayland, the system call on macOS).
        let standard = self.sync_background_effect(blur);
        w.set_blur(blur && !standard);
        self.request_redraw();
    }

    /// Asks the Wayland compositor for the blur through `ext-background-effect-v1`; `true` when the protocol is available (then
    /// it handles the blur, on or off). Called again on every frame: nothing is sent unless the window size or the wish changed.
    pub(crate) fn sync_background_effect(&mut self, on: bool) -> bool {
        #[cfg(all(unix, not(target_os = "macos")))]
        {
            let Some(w) = self.window.clone() else { return false };
            if self.blur.is_none() {
                // Created only once somebody wants blur: nothing is bound on a desktop where it is never used.
                if !on {
                    return false;
                }
                self.blur = Some(crate::blur::Blur::new(&w).filter(|b| b.available()));
            }
            let Some(Some(b)) = &mut self.blur else { return false };
            let size = w.inner_size().to_logical::<f64>(w.scale_factor());
            b.sync(on, size.width.ceil() as i32, size.height.ceil() as i32);
            true
        }
        #[cfg(not(all(unix, not(target_os = "macos"))))]
        {
            let _ = on;
            false
        }
    }

    /// Blur wish of the window as it is now (for the per-frame size check).
    #[cfg(all(unix, not(target_os = "macos")))]
    pub(crate) fn wants_blur(&self) -> bool {
        self.cfg.appearance.blur && self.window_opacity() < 1.0 && self.can_be_translucent().is_ok()
    }

    /// `increase-opacity` / `decrease-opacity` (`Some(step)`) and `reset-opacity` (`None`): writes the opacity of the focused
    /// pane's profile to the file (the same key as the settings window), then reloads.
    pub(crate) fn step_opacity(&mut self, delta: Option<f32>) {
        let name = self.focused_pane().map(|p| p.profile.clone()).or_else(|| self.cli.profile.clone()).unwrap_or_else(|| self.cfg.default_profile.clone());
        let key = format!("profiles.{name}.opacity");
        let now = self.window_opacity();
        // An `--opacity` on the command line would hide the change.
        self.cli.opacity = None;
        let r = match delta {
            Some(d) => {
                let v = opacity_step(now, d);
                termira_config::edit_file::set_key(&self.cfg_path, &key, &format!("{v:.2}")).map(|_| v)
            }
            None => termira_config::edit_file::reset_key(&self.cfg_path, &key).map(|_| 1.0),
        };
        match r {
            Ok(v) => {
                self.reload_config(false);
                let why = self.can_be_translucent().err().filter(|_| v < 1.0).map(|e| format!(" — {e}")).unwrap_or_default();
                self.toast(format!("Opacity {:.0} %{why}", v * 100.0));
            }
            Err(e) => self.toast(format!("{key}: {}", e.lines().next().unwrap_or("not written"))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn contrast_rises_as_the_window_gets_transparent() {
        assert_eq!(effective_contrast(1.0, 1.0, false), 1.0);
        assert_eq!(effective_contrast(1.0, 0.85, false), 1.0);
        assert_eq!(effective_contrast(1.0, 0.8, false), 4.5);
        assert_eq!(effective_contrast(1.0, 0.5, true), 4.5, "blur keeps the background calm");
        assert_eq!(effective_contrast(1.0, 0.5, false), 7.0);
        assert_eq!(effective_contrast(12.0, 0.5, false), 12.0, "a higher profile value wins");
    }

    #[test]
    fn opacity_steps_stay_in_bounds_and_round() {
        assert_eq!(opacity_step(0.85, 0.05), 0.9);
        assert_eq!(opacity_step(1.0, 0.05), 1.0);
        assert_eq!(opacity_step(0.02, -0.05), 0.0);
        assert_eq!(opacity_step(0.333, -0.05), 0.3);
    }
}
