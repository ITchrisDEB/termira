//! `termira gpu`: the GPUs wgpu sees, the graphics API of each, whether the window can be translucent with it, and the one
//! `appearance.gpu` picks. A hidden window is opened because the answer depends on the window system (Wayland, X11, macOS).

use std::process::ExitCode;

#[cfg(feature = "gpu")]
pub fn run(cli: &termira_cli::Cli) -> ExitCode {
    use std::sync::Arc;

    use winit::application::ApplicationHandler;
    use winit::event::WindowEvent;
    use winit::event_loop::{ActiveEventLoop, EventLoop};
    use winit::window::{WindowAttributes, WindowId};

    struct Probe {
        pick: crate::gpu::GpuPick,
        out: Option<String>,
    }

    impl ApplicationHandler for Probe {
        fn resumed(&mut self, el: &ActiveEventLoop) {
            if self.out.is_some() {
                return;
            }
            let attrs = WindowAttributes::default().with_title("termira gpu").with_visible(false).with_transparent(true);
            let mut s = String::new();
            match el.create_window(attrs) {
                Ok(w) => {
                    let w = Arc::new(w);
                    let system = match winit::raw_window_handle::HasWindowHandle::window_handle(&*w).map(|h| h.as_raw()) {
                        Ok(winit::raw_window_handle::RawWindowHandle::Wayland(_)) => "Wayland",
                        Ok(winit::raw_window_handle::RawWindowHandle::Xlib(_) | winit::raw_window_handle::RawWindowHandle::Xcb(_)) => "X11",
                        Ok(winit::raw_window_handle::RawWindowHandle::AppKit(_)) => "macOS",
                        _ => "other",
                    };
                    s.push_str(&format!("Window system: {system}\n\n"));
                    let list = crate::gpu::Gpu::probe(w.clone());
                    if list.is_empty() {
                        s.push_str("No GPU adapter found: the CPU renderer is used.\n");
                    }
                    for (i, modes) in &list {
                        s.push_str(&format!(
                            "{}\n  API {}, type {}{}\n  window composition: {} (offered: {}), format {}\n  translucent window: {}\n",
                            i.name,
                            i.backend,
                            i.kind,
                            if i.on_display { ", drives the screen" } else { "" },
                            i.alpha,
                            if modes.is_empty() { "-".to_string() } else { modes.join(", ") },
                            if i.format.is_empty() { "-" } else { &i.format },
                            if i.kind == "cpu" { "not used (software rasteriser: termira's CPU renderer is lighter)" } else if i.translucent { "yes" } else { "no" }
                        ));
                    }
                    match crate::gpu::Gpu::new(w.clone(), true, &self.pick) {
                        Ok(g) => s.push_str(&format!("\nChosen ({:?}): {} — {}, translucent window: {}\n", self.pick, g.info.name, g.info.backend, if g.info.translucent { "yes" } else { "no" })),
                        Err(e) => s.push_str(&format!("\nNo usable GPU ({e}): the CPU renderer is used.\n")),
                    }
                }
                Err(e) => s.push_str(&format!("cannot open a window: {e}\n")),
            }
            self.out = Some(s);
            el.exit();
        }

        fn window_event(&mut self, _: &ActiveEventLoop, _: WindowId, _: WindowEvent) {}
    }

    let cfg = crate::load_config(cli).unwrap_or_default();
    let mut probe = Probe { pick: crate::gpu::GpuPick::parse(&cfg.appearance.gpu), out: None };
    #[cfg(all(unix, not(target_os = "macos")))]
    if let Some(m) = crate::display_libs::missing() {
        eprintln!("termira: {m}");
        return ExitCode::from(1);
    }
    let Ok(el) = EventLoop::new() else {
        eprintln!("termira: no window system (DISPLAY / WAYLAND_DISPLAY unset?)");
        return ExitCode::from(1);
    };
    if let Err(e) = el.run_app(&mut probe) {
        eprintln!("termira: {e}");
        return ExitCode::from(1);
    }
    print!("{}", probe.out.unwrap_or_default());
    ExitCode::SUCCESS
}

#[cfg(not(feature = "gpu"))]
pub fn run(_cli: &termira_cli::Cli) -> ExitCode {
    println!("This build has no GPU renderer (built without the `gpu` feature): the CPU renderer is used.");
    ExitCode::SUCCESS
}
