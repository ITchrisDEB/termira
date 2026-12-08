//! Optional GPU renderer (cargo feature `gpu`, wgpu). It consumes the draw commands recorded by
//! [`crate::render::Frame`]: every rectangle and glyph of the CPU renderer becomes one instance of a
//! textured quad, drawn in order with premultiplied alpha. Glyph bitmaps live in an R8 atlas; colour bitmaps (emoji) in a second RGBA
//! atlas (the two-atlas split glyphon, wezterm and alacritty use); the background image is one RGBA texture drawn as quads.

use std::collections::HashMap;
use std::sync::Arc;

use crate::render::{DrawCmd, Frame, GlyphKey};

const ATLAS: u32 = 2048;
const COLOR_ATLAS: u32 = 2048;
const WHITE: u32 = 4; // a WHITE x WHITE opaque block at the origin colours plain rectangles

const SHADER: &str = r#"
struct Globals { size: vec2<f32>, pad: vec2<f32> };
@group(0) @binding(0) var<uniform> g: Globals;
@group(0) @binding(1) var atlas: texture_2d<f32>;
@group(0) @binding(2) var samp: sampler;

struct VOut {
  @builtin(position) pos: vec4<f32>,
  @location(0) uv: vec2<f32>,
  @location(1) color: vec4<f32>,
};

@vertex
fn vs(@builtin(vertex_index) vi: u32,
      @location(0) rect: vec4<f32>,
      @location(1) uvr: vec4<f32>,
      @location(2) color: vec4<f32>) -> VOut {
  let c = vec2<f32>(f32(vi & 1u), f32((vi >> 1u) & 1u));
  let p = rect.xy + c * rect.zw;
  var o: VOut;
  o.pos = vec4<f32>(p.x / g.size.x * 2.0 - 1.0, 1.0 - p.y / g.size.y * 2.0, 0.0, 1.0);
  o.uv = uvr.xy + c * uvr.zw;
  o.color = color;
  return o;
}

@fragment
fn fs(i: VOut) -> @location(0) vec4<f32> {
  let cov = textureSample(atlas, samp, i.uv).r;
  let a = i.color.a * cov;
  return vec4<f32>(i.color.rgb * a, a);
}

// Colour glyph: the atlas holds straight-alpha RGBA; premultiply here (nearest sampling, so it is exact).
@fragment
fn fs_color(i: VOut) -> @location(0) vec4<f32> {
  let c = textureSample(atlas, samp, i.uv);
  return vec4<f32>(c.rgb * c.a, c.a);
}

// Background image: opaque RGB at the opacity carried in the instance colour.
@fragment
fn fs_image(i: VOut) -> @location(0) vec4<f32> {
  let c = textureSample(atlas, samp, i.uv);
  return vec4<f32>(c.rgb * i.color.a, i.color.a);
}
"#;

#[repr(C)]
#[derive(Clone, Copy)]
struct Instance {
    rect: [f32; 4],
    uv: [f32; 4],
    color: [f32; 4],
}

fn bytes_of(v: &[Instance]) -> &[u8] {
    // SAFETY: Instance is repr(C) with only f32 fields (no padding, no invalid bit patterns).
    unsafe { std::slice::from_raw_parts(v.as_ptr() as *const u8, std::mem::size_of_val(v)) }
}

fn block_on<F: std::future::Future>(fut: F) -> F::Output {
    use std::sync::{Condvar, Mutex};
    use std::task::{Context, Poll, Wake, Waker};
    struct Signal(Mutex<bool>, Condvar);
    impl Wake for Signal {
        fn wake(self: Arc<Self>) {
            *self.0.lock().unwrap() = true;
            self.1.notify_one();
        }
    }
    let sig = Arc::new(Signal(Mutex::new(false), Condvar::new()));
    let waker = Waker::from(sig.clone());
    let mut cx = Context::from_waker(&waker);
    let mut fut = std::pin::pin!(fut);
    loop {
        if let Poll::Ready(v) = fut.as_mut().poll(&mut cx) {
            return v;
        }
        let mut ready = sig.0.lock().unwrap();
        while !*ready {
            ready = sig.1.wait(ready).unwrap();
        }
        *ready = false;
    }
}

#[derive(Clone, Copy)]
struct Shelf {
    x: u32,
    y: u32,
    h: u32,
}

impl Shelf {
    fn new(origin: u32) -> Shelf {
        Shelf { x: origin, y: 0, h: origin }
    }

    /// Reserve `w` x `h` in a square atlas of side `side`; `None` when it is full.
    fn alloc(&mut self, side: u32, w: u32, h: u32) -> Option<(u32, u32)> {
        if w > side || h > side {
            return None;
        }
        if self.x + w > side {
            self.y += self.h;
            self.x = 0;
            self.h = 0;
        }
        if self.y + h > side {
            return None;
        }
        let at = (self.x, self.y);
        self.x += w;
        self.h = self.h.max(h);
        Some(at)
    }
}

/// A run of consecutive instances drawn with the same pipeline and bind group.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Run {
    Mask,
    Colour,
    Image(u64),
}

/// Background layer texture.
struct ImageTex {
    bind: wgpu::BindGroup,
    _tex: wgpu::Texture,
}

struct Slot {
    x: u32,
    y: u32,
    w: u32,
    h: u32,
}

pub struct Gpu {
    surface: Option<wgpu::Surface<'static>>,
    /// Off-screen render target (headless tests); `None` when drawing to a window.
    #[cfg(test)]
    offscreen: Option<wgpu::Texture>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    config: wgpu::SurfaceConfiguration,
    pipeline: wgpu::RenderPipeline,
    pipeline_color: wgpu::RenderPipeline,
    pipeline_image: wgpu::RenderPipeline,
    bind_group: wgpu::BindGroup,
    bind_color: wgpu::BindGroup,
    bgl: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    globals: wgpu::Buffer,
    atlas: wgpu::Texture,
    color_atlas: wgpu::Texture,
    color_slots: HashMap<GlyphKey, Slot>,
    cshelf: Shelf,
    images: HashMap<u64, ImageTex>,
    runs: Vec<(Run, u32, u32)>,
    instances: wgpu::Buffer,
    capacity: usize,
    slots: HashMap<GlyphKey, Slot>,
    shelf: Shelf,
    /// What the renderer runs on (adapter, backend, composition mode).
    pub info: GpuInfo,
    generation: u64,
    /// Number of atlas resets; a reset invalidates the commands of the previous frame.
    atlas_epoch: u64,
    /// Post-processing pass (user shader or plain copy) and the persistent scene it reads.
    post: Option<Post>,
    scene: Option<Scene>,
    /// Draw into the persistent scene and redraw only the damaged rectangle (window surfaces; off by default off-screen).
    incremental: bool,
    user_shader: bool,
    started: std::time::Instant,
    prev: Option<Prev>,
    /// The last `prepare` left glyphs out (atlas slot missing or atlas reset): the next frame must be drawn in full.
    incomplete: bool,
    /// Pixels of the last scene pass redrawn (for tests and the debug output).
    pub last_damage_px: u64,
}

/// Fullscreen pass that reads the scene texture.
struct Post {
    pipeline: wgpu::RenderPipeline,
    bgl: wgpu::BindGroupLayout,
    ubo: wgpu::Buffer,
    sampler: wgpu::Sampler,
}

struct Scene {
    view: wgpu::TextureView,
    bind: wgpu::BindGroup,
    w: u32,
    h: u32,
}

/// What the scene currently shows.
struct Prev {
    cmds: Vec<DrawCmd>,
    clear: [f32; 4],
    epoch: u64,
    size: (u32, u32),
}

/// Part of the window that must be redrawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Damage {
    Full,
    Nothing,
    Rect { x0: u32, y0: u32, x1: u32, y1: u32 },
}

fn cmd_bounds(c: &DrawCmd) -> (i32, i32, i32, i32) {
    match *c {
        DrawCmd::Rect { x, y, w, h, .. } | DrawCmd::Glyph { x, y, w, h, .. } | DrawCmd::ColorGlyph { x, y, w, h, .. } | DrawCmd::Image { x, y, w, h, .. } => (x, y, x + w, y + h),
    }
}

/// Region that differs between two command lists, assuming the new one starts with an opaque window-sized rectangle (so that anything
/// inside the region is repainted from scratch). Commands present in both lists, in any order, do not count: every command that
/// touches the region is replayed, clipped by the scissor, so the result equals a full replay.
fn damage_between(old: &[DrawCmd], new: &[DrawCmd], w: u32, h: u32) -> Damage {
    let opaque_first = matches!(new.first(), Some(DrawCmd::Rect { x: 0, y: 0, w: rw, h: rh, rgba }) if rgba[3] == 255 && *rw >= w as i32 && *rh >= h as i32);
    if !opaque_first {
        return Damage::Full;
    }
    let mut left: HashMap<&DrawCmd, u32> = HashMap::new();
    for c in old {
        *left.entry(c).or_default() += 1;
    }
    let (mut x0, mut y0, mut x1, mut y1) = (i32::MAX, i32::MAX, i32::MIN, i32::MIN);
    let mut grow = |c: &DrawCmd| {
        let b = cmd_bounds(c);
        x0 = x0.min(b.0);
        y0 = y0.min(b.1);
        x1 = x1.max(b.2);
        y1 = y1.max(b.3);
    };
    for c in new {
        match left.get_mut(c) {
            Some(n) if *n > 0 => *n -= 1,
            _ => grow(c),
        }
    }
    for (c, n) in left {
        if n > 0 {
            grow(c);
        }
    }
    if x1 <= x0 || y1 <= y0 {
        return if old == new { Damage::Nothing } else { Damage::Full };
    }
    // The first rectangle is always "unchanged" and hides nothing; clamp to the window (a change entirely outside it leaves nothing to draw).
    let (x0, y0, x1, y1) = (x0.max(0) as u32, y0.max(0) as u32, (x1.max(0) as u32).min(w), (y1.max(0) as u32).min(h));
    if x1 <= x0 || y1 <= y0 {
        return Damage::Full;
    }
    Damage::Rect { x0, y0, x1, y1 }
}

/// What the GPU renderer runs on: shown by `termira debug gpu`, `-d` and the settings window.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct GpuInfo {
    /// Adapter name as the driver reports it.
    pub name: String,
    /// `vulkan`, `metal` or `gl`.
    pub backend: String,
    /// `discrete`, `integrated`, `virtual` or `other`.
    pub kind: String,
    /// Composition mode of the window surface (`premultiplied`, `postmultiplied`, `inherit` or `opaque`).
    pub alpha: String,
    /// The window can be translucent with this adapter.
    pub translucent: bool,
    /// Pixel format of the window surface (`Bgra8Unorm`…).
    pub format: String,
    /// The adapter drives a connected screen (Linux) — the first choice in `auto`.
    pub on_display: bool,
}

/// Which GPU to use (`appearance.gpu`).
#[derive(Clone, Debug, PartialEq)]
pub enum GpuPick {
    /// The GPU that drives the screen, then a discrete one.
    Auto,
    Integrated,
    Discrete,
    /// Adapter whose name contains this text (case ignored).
    Named(String),
}

impl GpuPick {
    pub fn parse(s: &str) -> GpuPick {
        match s.trim().to_ascii_lowercase().as_str() {
            "" | "auto" => GpuPick::Auto,
            "integrated" => GpuPick::Integrated,
            "discrete" => GpuPick::Discrete,
            other => GpuPick::Named(other.to_string()),
        }
    }
}

fn kind_name(t: wgpu::DeviceType) -> &'static str {
    match t {
        wgpu::DeviceType::DiscreteGpu => "discrete",
        wgpu::DeviceType::IntegratedGpu => "integrated",
        wgpu::DeviceType::VirtualGpu => "virtual",
        wgpu::DeviceType::Cpu => "cpu",
        wgpu::DeviceType::Other => "other",
    }
}

fn backend_name(b: wgpu::Backend) -> &'static str {
    match b {
        wgpu::Backend::Vulkan => "vulkan",
        wgpu::Backend::Metal => "metal",
        wgpu::Backend::Gl => "gl",
        wgpu::Backend::Dx12 => "dx12",
        _ => "other",
    }
}

fn alpha_name(m: wgpu::CompositeAlphaMode) -> &'static str {
    match m {
        wgpu::CompositeAlphaMode::PreMultiplied => "premultiplied",
        wgpu::CompositeAlphaMode::PostMultiplied => "postmultiplied",
        wgpu::CompositeAlphaMode::Inherit => "inherit",
        wgpu::CompositeAlphaMode::Opaque => "opaque",
        wgpu::CompositeAlphaMode::Auto => "auto",
    }
}

/// Composition mode that lets the window be translucent, best first; `Opaque` when the surface offers none. Our frames are
/// premultiplied; `PostMultiplied` (the only translucent mode of Metal) is handled by the post pass, which un-premultiplies.
pub(crate) fn pick_alpha(modes: &[wgpu::CompositeAlphaMode]) -> wgpu::CompositeAlphaMode {
    [wgpu::CompositeAlphaMode::PreMultiplied, wgpu::CompositeAlphaMode::Inherit, wgpu::CompositeAlphaMode::PostMultiplied]
        .into_iter()
        .find(|m| modes.contains(m))
        .unwrap_or(wgpu::CompositeAlphaMode::Opaque)
}

/// Window surface format: 8 bits per channel, linear (the colours are already sRGB values). A 10-bit format such as
/// `Rgb10a2Unorm` (often listed first by Mesa and NVIDIA on Wayland) keeps only 2 bits of alpha: 4 levels, so an opacity of 82 %
/// is stored as 100 % and the window looks opaque. Then any linear format, then whatever comes first.
pub(crate) fn pick_format(formats: &[wgpu::TextureFormat]) -> wgpu::TextureFormat {
    use wgpu::TextureFormat as F;
    [F::Bgra8Unorm, F::Rgba8Unorm]
        .into_iter()
        .find(|f| formats.contains(f))
        .or_else(|| formats.iter().copied().find(|f| !f.is_srgb()))
        .or_else(|| formats.first().copied())
        .unwrap_or(F::Bgra8Unorm)
}

/// PCI (vendor, device) of the GPUs that drive a connected screen, from `/sys/class/drm`; GPUs marked `boot_vga` when no connector
/// reports a screen. Empty outside Linux or when sysfs is unreadable.
pub(crate) fn display_gpus() -> Vec<(u32, u32)> {
    #[cfg(target_os = "linux")]
    {
        display_gpus_in(std::path::Path::new("/sys/class/drm"))
    }
    #[cfg(not(target_os = "linux"))]
    {
        Vec::new()
    }
}

#[cfg(any(target_os = "linux", test))]
pub(crate) fn display_gpus_in(drm: &std::path::Path) -> Vec<(u32, u32)> {
    let hex = |p: std::path::PathBuf| std::fs::read_to_string(p).ok().and_then(|s| u32::from_str_radix(s.trim().trim_start_matches("0x"), 16).ok());
    let Ok(dir) = std::fs::read_dir(drm) else { return Vec::new() };
    let mut cards: Vec<_> = dir.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| n.starts_with("card") && !n.contains('-')).collect();
    cards.sort();
    let (mut lit, mut boot) = (Vec::new(), Vec::new());
    for c in &cards {
        let dev = drm.join(c).join("device");
        let (Some(v), Some(d)) = (hex(dev.join("vendor")), hex(dev.join("device"))) else { continue };
        let connected = std::fs::read_dir(drm)
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().starts_with(&format!("{c}-")))
            .any(|e| std::fs::read_to_string(e.path().join("status")).is_ok_and(|s| s.trim() == "connected"));
        if connected {
            lit.push((v, d));
        }
        if std::fs::read_to_string(dev.join("boot_vga")).is_ok_and(|s| s.trim() == "1") {
            boot.push((v, d));
        }
    }
    if lit.is_empty() { boot } else { lit }
}

/// Ordering key of a candidate adapter, larger is better.
pub(crate) fn adapter_rank(info: &wgpu::AdapterInfo, translucent: bool, want_alpha: bool, pick: &GpuPick, display: &[(u32, u32)]) -> (u8, u8, u8, u8, u8) {
    let name = info.name.to_lowercase();
    let picked = match pick {
        GpuPick::Auto => 0,
        GpuPick::Integrated => u8::from(info.device_type == wgpu::DeviceType::IntegratedGpu),
        GpuPick::Discrete => u8::from(info.device_type == wgpu::DeviceType::DiscreteGpu),
        GpuPick::Named(n) => u8::from(name.contains(n.as_str())),
    };
    let on_display = u8::from(display.contains(&(info.vendor, info.device)));
    let alpha = u8::from(translucent || !want_alpha);
    let kind = match info.device_type {
        wgpu::DeviceType::DiscreteGpu => 3,
        wgpu::DeviceType::IntegratedGpu => 2,
        wgpu::DeviceType::VirtualGpu | wgpu::DeviceType::Other => 1,
        wgpu::DeviceType::Cpu => 0,
    };
    let native = u8::from(info.backend != wgpu::Backend::Gl);
    (picked, on_display, alpha, native, kind)
}

impl Gpu {
    /// Opens the GPU renderer on `window`. Order: Vulkan (Linux) or Metal (macOS), then OpenGL / OpenGL ES; software rasterisers
    /// (llvmpipe, lavapipe, SwiftShader) are refused, the caller then uses its own CPU renderer, lighter than those. `want_alpha`:
    /// the profile asks for a translucent window, so an adapter that can show it is preferred. `WGPU_BACKEND` limits the backends.
    pub fn new(window: Arc<winit::window::Window>, want_alpha: bool, pick: &GpuPick) -> Result<Gpu, String> {
        let only = wgpu::Backends::from_env();
        let mut errors = Vec::new();
        for backends in [wgpu::Backends::PRIMARY, wgpu::Backends::GL] {
            let backends = only.map_or(backends, |o| o & backends);
            if backends.is_empty() {
                continue;
            }
            match Self::open(window.clone(), backends, want_alpha, pick) {
                Ok(g) => return Ok(g),
                Err(e) => errors.push(e),
            }
        }
        Err(errors.join("; "))
    }

    fn open(window: Arc<winit::window::Window>, backends: wgpu::Backends, want_alpha: bool, pick: &GpuPick) -> Result<Gpu, String> {
        let size = window.inner_size();
        let mut desc = wgpu::InstanceDescriptor::new_with_display_handle(Box::new(window.clone()));
        desc.backends = backends;
        let instance = wgpu::Instance::new(desc);
        let surface = instance.create_surface(window).map_err(|e| format!("surface: {e}"))?;
        let display = display_gpus();
        let mut cands: Vec<(wgpu::Adapter, wgpu::SurfaceCapabilities)> = block_on(instance.enumerate_adapters(backends))
            .into_iter()
            .filter(|a| a.get_info().device_type != wgpu::DeviceType::Cpu && a.is_surface_supported(&surface))
            .map(|a| {
                let caps = surface.get_capabilities(&a);
                (a, caps)
            })
            .filter(|(_, c)| !c.formats.is_empty())
            .collect();
        if cands.is_empty() {
            return Err(format!("no hardware adapter for {backends:?}"));
        }
        cands.sort_by_key(|(a, c)| std::cmp::Reverse(adapter_rank(&a.get_info(), pick_alpha(&c.alpha_modes) != wgpu::CompositeAlphaMode::Opaque, want_alpha, pick, &display)));
        let mut errors = Vec::new();
        for (adapter, caps) in cands {
            let info = adapter.get_info();
            let limits = wgpu::Limits::downlevel_webgl2_defaults().using_resolution(adapter.limits());
            let desc = wgpu::DeviceDescriptor { label: Some("termira"), required_limits: limits, ..Default::default() };
            let (device, queue) = match block_on(adapter.request_device(&desc)) {
                Ok(dq) => dq,
                Err(e) => {
                    errors.push(format!("{}: {e}", info.name));
                    continue;
                }
            };
            let format = pick_format(&caps.formats);
            let alpha = pick_alpha(&caps.alpha_modes);
            let config = wgpu::SurfaceConfiguration {
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                format,
                width: size.width.max(1),
                height: size.height.max(1),
                present_mode: wgpu::PresentMode::AutoVsync,
                desired_maximum_frame_latency: 2,
                alpha_mode: alpha,
                color_space: wgpu::SurfaceColorSpace::default(),
                view_formats: vec![],
            };
            surface.configure(&device, &config);
            let report = GpuInfo {
                name: info.name.clone(),
                backend: backend_name(info.backend).into(),
                kind: kind_name(info.device_type).into(),
                alpha: alpha_name(alpha).into(),
                translucent: alpha != wgpu::CompositeAlphaMode::Opaque,
                on_display: display.contains(&(info.vendor, info.device)),
                format: format!("{format:?}"),
            };
            let mut g = Self::assemble(device, queue, Some(surface), config, info.name);
            g.info = report;
            return Ok(g);
        }
        Err(errors.join("; "))
    }

    /// Every adapter wgpu sees, with the composition modes a window surface would get: `termira debug gpu`.
    pub fn probe(window: Arc<winit::window::Window>) -> Vec<(GpuInfo, Vec<String>)> {
        let mut out = Vec::new();
        let display = display_gpus();
        for backends in [wgpu::Backends::PRIMARY, wgpu::Backends::GL] {
            let mut desc = wgpu::InstanceDescriptor::new_with_display_handle(Box::new(window.clone()));
            desc.backends = backends;
            let instance = wgpu::Instance::new(desc);
            let Ok(surface) = instance.create_surface(window.clone()) else { continue };
            for a in block_on(instance.enumerate_adapters(backends)) {
                let info = a.get_info();
                let supported = a.is_surface_supported(&surface);
                let caps = if supported { surface.get_capabilities(&a) } else { wgpu::SurfaceCapabilities::default() };
                let alpha = pick_alpha(&caps.alpha_modes);
                out.push((
                    GpuInfo {
                        name: info.name.clone(),
                        backend: backend_name(info.backend).into(),
                        kind: kind_name(info.device_type).into(),
                        alpha: if supported { alpha_name(alpha).into() } else { "no surface".into() },
                        translucent: supported && alpha != wgpu::CompositeAlphaMode::Opaque,
                        on_display: display.contains(&(info.vendor, info.device)),
                        format: if supported { format!("{:?}", pick_format(&caps.formats)) } else { String::new() },
                    },
                    caps.alpha_modes.iter().map(|m| alpha_name(*m).to_string()).collect(),
                ));
            }
        }
        out
    }

    fn assemble(device: wgpu::Device, queue: wgpu::Queue, surface: Option<wgpu::Surface<'static>>, config: wgpu::SurfaceConfiguration, adapter_name: String) -> Gpu {
        let format = config.format;
        let has_surface = surface.is_some();
        let atlas = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("glyph atlas"),
            size: wgpu::Extent3d { width: ATLAS, height: ATLAS, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::R8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let color_atlas = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("colour atlas"),
            size: wgpu::Extent3d { width: COLOR_ATLAS, height: COLOR_ATLAS, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let globals = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("globals"),
            size: 16,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Nearest,
            min_filter: wgpu::FilterMode::Nearest,
            ..Default::default()
        });
        let view = atlas.create_view(&wgpu::TextureViewDescriptor::default());
        let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: None,
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX,
                    ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &bgl,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: globals.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&view) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(&sampler) },
            ],
        });
        let color_view = color_atlas.create_view(&wgpu::TextureViewDescriptor::default());
        let bind_color = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("colour atlas"),
            layout: &bgl,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: globals.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&color_view) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(&sampler) },
            ],
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("terminal"), source: wgpu::ShaderSource::Wgsl(SHADER.into()) });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: None, bind_group_layouts: &[Some(&bgl)], immediate_size: 0 });
        let make = |fs: &str| device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("terminal"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<Instance>() as u64,
                    step_mode: wgpu::VertexStepMode::Instance,
                    attributes: &wgpu::vertex_attr_array![0 => Float32x4, 1 => Float32x4, 2 => Float32x4],
                })],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some(fs),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState { topology: wgpu::PrimitiveTopology::TriangleStrip, ..Default::default() },
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });
        let (pipeline, pipeline_color, pipeline_image) = (make("fs"), make("fs_color"), make("fs_image"));
        let capacity = 1 << 14;
        let instances = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("instances"),
            size: (capacity * std::mem::size_of::<Instance>()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let g = Gpu {
            surface,
            #[cfg(test)]
            offscreen: None,
            device,
            queue,
            config,
            pipeline,
            pipeline_color,
            pipeline_image,
            bind_group,
            bind_color,
            bgl,
            sampler,
            globals,
            atlas,
            color_atlas,
            color_slots: HashMap::new(),
            cshelf: Shelf::new(0),
            images: HashMap::new(),
            runs: Vec::new(),
            instances,
            capacity,
            slots: HashMap::new(),
            shelf: Shelf::new(WHITE),
            info: GpuInfo { name: adapter_name, ..GpuInfo::default() },
            generation: 0,
            atlas_epoch: 0,
            post: None,
            scene: None,
            incremental: has_surface,
            user_shader: false,
            started: std::time::Instant::now(),
            prev: None,
            incomplete: false,
            last_damage_px: 0,
        };
        g.upload(false, 0, 0, WHITE, WHITE, &vec![255u8; (WHITE * WHITE) as usize]);
        g
    }

    pub fn resize(&mut self, w: u32, h: u32) {
        if w > 0 && h > 0 && (w != self.config.width || h != self.config.height) {
            self.config.width = w;
            self.config.height = h;
            if let Some(s) = &self.surface {
                s.configure(&self.device, &self.config);
            }
        }
    }

    /// Copy a bitmap into the R8 atlas, or (`colour`) into the RGBA atlas.
    fn upload(&self, colour: bool, x: u32, y: u32, w: u32, h: u32, data: &[u8]) {
        let (texture, bpp) = if colour { (&self.color_atlas, 4) } else { (&self.atlas, 1) };
        self.queue.write_texture(
            wgpu::TexelCopyTextureInfo { texture, mip_level: 0, origin: wgpu::Origin3d { x, y, z: 0 }, aspect: wgpu::TextureAspect::All },
            data,
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(w * bpp), rows_per_image: Some(h) },
            wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        );
    }

    fn reset_atlas(&mut self) {
        self.atlas_epoch += 1;
        self.slots.clear();
        self.color_slots.clear();
        self.shelf = Shelf::new(WHITE);
        self.cshelf = Shelf::new(0);
    }

    /// Uploads the background layer `id` (from the frame) as an RGBA texture; `false` when it is unavailable or too large.
    fn ensure_image(&mut self, frame: &Frame, id: u64) -> bool {
        if self.images.contains_key(&id) {
            return true;
        }
        let Some((w, h, rgb)) = frame.layer_data(id) else { return false };
        let max = self.device.limits().max_texture_dimension_2d as usize;
        if w == 0 || h == 0 || w > max || h > max || rgb.len() < w * h * 3 {
            return false;
        }
        let mut rgba = Vec::with_capacity(w * h * 4);
        for p in rgb[..w * h * 3].as_chunks::<3>().0 {
            rgba.extend_from_slice(&[p[0], p[1], p[2], 255]);
        }
        let tex = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("background image"),
            size: wgpu::Extent3d { width: w as u32, height: h as u32, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        self.queue.write_texture(
            wgpu::TexelCopyTextureInfo { texture: &tex, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
            &rgba,
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(w as u32 * 4), rows_per_image: Some(h as u32) },
            wgpu::Extent3d { width: w as u32, height: h as u32, depth_or_array_layers: 1 },
        );
        let view = tex.create_view(&wgpu::TextureViewDescriptor::default());
        let bind = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("background image"),
            layout: &self.bgl,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: self.globals.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&view) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(&self.sampler) },
            ],
        });
        self.images.insert(id, ImageTex { bind, _tex: tex });
        true
    }

    /// Draw one frame from the recorded commands.
    pub fn render(&mut self, frame: &mut Frame, clear: [f32; 4]) {
        if self.surface.is_none() {
            return;
        }
        let n = self.prepare(frame);
        let Some(surface) = &self.surface else { return };
        let tex = match surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(t) | wgpu::CurrentSurfaceTexture::Suboptimal(t) => t,
            wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => {
                surface.configure(&self.device, &self.config);
                return;
            }
            _ => return,
        };
        let view = tex.texture.create_view(&wgpu::TextureViewDescriptor::default());
        let mut enc = self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: None });
        self.encode_frame(&mut enc, &view, clear, n, &frame.cmds);
        self.queue.submit(Some(enc.finish()));
        self.queue.present(tex);
    }

    /// Headless device on the adapter selected by the environment (`WGPU_BACKEND`, `WGPU_ADAPTER_NAME`), for tests. `Err` when there is none.
    #[cfg(test)]
    pub fn offscreen(w: u32, h: u32) -> Result<Gpu, String> {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle().with_env());
        let want = std::env::var("WGPU_ADAPTER_NAME").ok().map(|s| s.to_lowercase());
        let adapters = block_on(instance.enumerate_adapters(wgpu::Backends::all()));
        let adapter = adapters
            .into_iter()
            .find(|a| want.as_ref().is_none_or(|w| a.get_info().name.to_lowercase().contains(w.as_str())))
            .ok_or_else(|| "no matching GPU adapter".to_string())?;
        let adapter_name = adapter.get_info().name;
        let (device, queue) = block_on(adapter.request_device(&wgpu::DeviceDescriptor::default())).map_err(|e| format!("device: {e}"))?;
        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format: wgpu::TextureFormat::Rgba8Unorm,
            width: w.max(1),
            height: h.max(1),
            present_mode: wgpu::PresentMode::Fifo,
            desired_maximum_frame_latency: 2,
            alpha_mode: wgpu::CompositeAlphaMode::Auto,
            color_space: wgpu::SurfaceColorSpace::default(),
            view_formats: vec![],
        };
        let mut g = Self::assemble(device, queue, None, config, adapter_name);
        g.offscreen = Some(g.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("offscreen"),
            size: wgpu::Extent3d { width: w.max(1), height: h.max(1), depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        }));
        Ok(g)
    }

    /// Draw one frame off-screen and read it back as tightly packed RGBA8 (`w * h * 4` bytes, not premultiplied).
    #[cfg(test)]
    pub fn render_rgba(&mut self, frame: &mut Frame, clear: [f32; 4]) -> Result<Vec<u8>, String> {
        let n = self.prepare(frame);
        let tex = self.offscreen.clone().ok_or("not an off-screen device")?;
        let (w, h) = (self.config.width, self.config.height);
        let stride = (w * 4).div_ceil(256) * 256;
        let buf = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("readback"),
            size: (stride * h) as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let view = tex.create_view(&wgpu::TextureViewDescriptor::default());
        let mut enc = self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: None });
        self.encode_frame(&mut enc, &view, clear, n, &frame.cmds);
        enc.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo { texture: &tex, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
            wgpu::TexelCopyBufferInfo { buffer: &buf, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(stride), rows_per_image: Some(h) } },
            wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        );
        self.queue.submit(Some(enc.finish()));
        let (tx, rx) = std::sync::mpsc::channel();
        buf.slice(..).map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        self.device
            .poll(wgpu::PollType::Wait { submission_index: None, timeout: Some(std::time::Duration::from_secs(60)) })
            .map_err(|e| format!("poll: {e}"))?;
        rx.recv().map_err(|e| format!("map: {e}"))?.map_err(|e| format!("map: {e}"))?;
        let data = buf.slice(..).get_mapped_range().map_err(|e| format!("map range: {e}"))?;
        let mut out = Vec::with_capacity((w * h * 4) as usize);
        for row in 0..h as usize {
            out.extend_from_slice(&data[row * stride as usize..][..(w * 4) as usize]);
        }
        Ok(out)
    }

    /// Upload new glyphs, build and upload the instances; returns the instance count.
    fn prepare(&mut self, frame: &mut Frame) -> u32 {
        // 1. new glyph bitmaps -> atlas
        if frame.generation != self.generation {
            self.reset_atlas();
            frame.retain_generation(frame.generation);
            self.generation = frame.generation;
        }
        self.incomplete = false;
        let mut new: Vec<(GlyphKey, Vec<u8>, bool)> = frame.take_new_glyphs().into_iter().map(|(k, d)| (k, d, false)).collect();
        new.extend(frame.take_new_colour_glyphs().into_iter().map(|(k, d)| (k, d, true)));
        let mut retried = false;
        let mut i = 0;
        while i < new.len() {
            let (key, data, colour) = (&new[i].0, &new[i].1, new[i].2);
            let (w, h) = (key.2 as u32, key.3 as u32);
            let at = if colour { self.cshelf.alloc(COLOR_ATLAS, w, h) } else { self.shelf.alloc(ATLAS, w, h) };
            match at {
                Some((x, y)) => {
                    self.upload(colour, x, y, w, h, data);
                    if colour {
                        self.color_slots.insert(*key, Slot { x, y, w, h });
                    } else {
                        self.slots.insert(*key, Slot { x, y, w, h });
                    }
                    i += 1;
                }
                None if !retried => {
                    // Atlas full: start over and re-announce everything this frame needs.
                    retried = true;
                    self.incomplete = true;
                    self.reset_atlas();
                    frame.forget_glyphs();
                    // Re-collect: any glyph in cmds needs its bitmap again, but we only keep the
                    // new ones; the remaining glyphs are re-sent on the next frame.
                    i = 0;
                }
                None => {
                    self.incomplete = true;
                    i += 1;
                }
            }
        }
        new.clear();

        // 2. commands -> instances
        let atlas = ATLAS as f32;
        let mut inst: Vec<Instance> = Vec::with_capacity(frame.cmds.len());
        let mut runs: Vec<(Run, u32, u32)> = Vec::new();
        let catlas = COLOR_ATLAS as f32;
        let mut used_images: Vec<u64> = Vec::new();
        let white = (WHITE as f32 / 2.0) / atlas;
        for c in &frame.cmds {
            let before = inst.len();
            let mut kind = Run::Mask;
            match *c {
                DrawCmd::Rect { x, y, w, h, rgba } => inst.push(Instance {
                    rect: [x as f32, y as f32, w as f32, h as f32],
                    uv: [white, white, 0.0, 0.0],
                    color: [rgba[0] as f32 / 255.0, rgba[1] as f32 / 255.0, rgba[2] as f32 / 255.0, rgba[3] as f32 / 255.0],
                }),
                DrawCmd::Glyph { key, x, y, sx, sy, w, h, rgb } => {
                    let Some(s) = self.slots.get(&key) else {
                        self.incomplete = true;
                        continue;
                    };
                    let _ = (s.w, s.h);
                    inst.push(Instance {
                        rect: [x as f32, y as f32, w as f32, h as f32],
                        uv: [(s.x as i32 + sx) as f32 / atlas, (s.y as i32 + sy) as f32 / atlas, w as f32 / atlas, h as f32 / atlas],
                        color: [rgb[0] as f32 / 255.0, rgb[1] as f32 / 255.0, rgb[2] as f32 / 255.0, 1.0],
                    });
                }
                DrawCmd::ColorGlyph { key, x, y, sx, sy, w, h } => {
                    let Some(s) = self.color_slots.get(&key) else {
                        self.incomplete = true;
                        continue;
                    };
                    kind = Run::Colour;
                    inst.push(Instance {
                        rect: [x as f32, y as f32, w as f32, h as f32],
                        uv: [(s.x as i32 + sx) as f32 / catlas, (s.y as i32 + sy) as f32 / catlas, w as f32 / catlas, h as f32 / catlas],
                        color: [1.0, 1.0, 1.0, 1.0],
                    });
                }
                DrawCmd::Image { id, x, y, w, h, alpha } => {
                    if !self.ensure_image(frame, id) {
                        continue;
                    }
                    used_images.push(id);
                    kind = Run::Image(id);
                    let (iw, ih) = frame.layer_data(id).map_or((1.0, 1.0), |l| (l.0 as f32, l.1 as f32));
                    inst.push(Instance {
                        rect: [x as f32, y as f32, w as f32, h as f32],
                        uv: [x as f32 / iw, y as f32 / ih, w as f32 / iw, h as f32 / ih],
                        color: [1.0, 1.0, 1.0, alpha as f32 / 255.0],
                    });
                }
            }
            if inst.len() > before {
                match runs.last_mut() {
                    Some((k, _, n)) if *k == kind && !matches!(kind, Run::Image(_)) => *n += 1,
                    _ => runs.push((kind, before as u32, 1)),
                }
            }
        }
        self.images.retain(|id, _| used_images.contains(id));
        self.runs = runs;
        if inst.len() > self.capacity {
            self.capacity = inst.len().next_power_of_two();
            self.instances = self.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("instances"),
                size: (self.capacity * std::mem::size_of::<Instance>()) as u64,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
        }
        if !inst.is_empty() {
            self.queue.write_buffer(&self.instances, 0, bytes_of(&inst));
        }
        let g: [f32; 4] = [self.config.width as f32, self.config.height as f32, 0.0, 0.0];
        // SAFETY: [f32; 4] has no padding.
        let gb = unsafe { std::slice::from_raw_parts(g.as_ptr() as *const u8, 16) };
        self.queue.write_buffer(&self.globals, 0, gb);
        inst.len() as u32
    }

    /// One scene pass over the instances, then (when the scene is persistent or a shader is set) the fullscreen post pass into `view`.
    fn encode_frame(&mut self, enc: &mut wgpu::CommandEncoder, view: &wgpu::TextureView, clear: [f32; 4], n: u32, cmds: &[DrawCmd]) {
        if !self.incremental && !self.user_shader {
            self.prev = None;
            self.encode_pass(enc, view, clear, n, true, None);
            return;
        }
        let (w, h) = (self.config.width, self.config.height);
        if self.post.is_none() {
            // Cannot fail: the plain copy is valid by construction (`shader::tests`).
            let _ = self.set_post(crate::shader::PASSTHROUGH);
        }
        self.ensure_scene();
        let damage = match &self.prev {
            Some(p) if p.clear == clear && p.epoch == self.atlas_epoch && p.size == (w, h) => damage_between(&p.cmds, cmds, w, h),
            _ => Damage::Full,
        };
        self.last_damage_px = match damage {
            Damage::Full => w as u64 * h as u64,
            Damage::Nothing => 0,
            Damage::Rect { x0, y0, x1, y1 } => (x1 - x0) as u64 * (y1 - y0) as u64,
        };
        if damage != Damage::Nothing {
            let scissor = match damage {
                Damage::Rect { x0, y0, x1, y1 } => Some([x0, y0, x1 - x0, y1 - y0]),
                _ => None,
            };
            let scene_view = self.scene.as_ref().map(|s| s.view.clone()).expect("scene");
            self.encode_pass(enc, &scene_view, clear, n, scissor.is_none(), scissor);
        }
        self.prev = (!self.incomplete).then(|| Prev { cmds: cmds.to_vec(), clear, epoch: self.atlas_epoch, size: (w, h) });
        // Post pass: always replayed in full (the swap chain does not keep the previous image).
        let (Some(post), Some(scene)) = (&self.post, &self.scene) else { return };
        // Core Animation always composites premultiplied colours, whatever wgpu calls the mode: straight colours there would
        // brighten the background and hide the desktop more than the opacity says.
        let straight = if self.config.alpha_mode == wgpu::CompositeAlphaMode::PostMultiplied && !cfg!(target_os = "macos") { 1.0 } else { 0.0 };
        let g: [f32; 4] = [w as f32, h as f32, self.started.elapsed().as_secs_f32(), straight];
        // SAFETY: [f32; 4] has no padding.
        let gb = unsafe { std::slice::from_raw_parts(g.as_ptr() as *const u8, 16) };
        self.queue.write_buffer(&post.ubo, 0, gb);
        let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("post"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT), store: wgpu::StoreOp::Store },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(&post.pipeline);
        pass.set_bind_group(0, &scene.bind, &[]);
        pass.draw(0..3, 0..1);
    }

    /// Compiles `user` (already validated or not) into the post pass. The scene is redrawn from scratch afterwards.
    fn set_post(&mut self, user: &str) -> Result<(), String> {
        crate::shader::validate(user)?;
        let format = self.config.format;
        let module = self.device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("post"), source: wgpu::ShaderSource::Wgsl(crate::shader::compose(user).into()) });
        let bgl = self.device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("post"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry { binding: 2, visibility: wgpu::ShaderStages::FRAGMENT, ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering), count: None },
            ],
        });
        let layout = self.device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("post"), bind_group_layouts: &[Some(&bgl)], immediate_size: 0 });
        let pipeline = self.device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("post"),
            layout: Some(&layout),
            vertex: wgpu::VertexState { module: &module, entry_point: Some("post_vs"), compilation_options: Default::default(), buffers: &[] },
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("post_fs"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState { format, blend: None, write_mask: wgpu::ColorWrites::ALL })],
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });
        let ubo = self.post.take().map(|p| p.ubo).unwrap_or_else(|| {
            self.device.create_buffer(&wgpu::BufferDescriptor { label: Some("post globals"), size: 16, usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false })
        });
        let sampler = self.device.create_sampler(&wgpu::SamplerDescriptor { mag_filter: wgpu::FilterMode::Linear, min_filter: wgpu::FilterMode::Linear, ..Default::default() });
        self.post = Some(Post { pipeline, bgl, ubo, sampler });
        self.scene = None;
        self.prev = None;
        Ok(())
    }

    /// Sets (or removes, with `None`) the user post-processing shader: WGSL text, see [`crate::shader`]. On error the previous state is kept.
    pub fn set_shader(&mut self, user: Option<&str>) -> Result<(), String> {
        match user {
            Some(src) => {
                self.set_post(src)?;
                self.user_shader = true;
            }
            None => {
                self.user_shader = false;
                self.post = None;
                self.scene = None;
                self.prev = None;
            }
        }
        Ok(())
    }

    /// Turns the persistent scene and damage tracking on or off (on by default for windows, off for the off-screen test device).
    #[cfg(test)]
    pub fn set_incremental(&mut self, on: bool) {
        self.incremental = on;
        self.prev = None;
        if !on && !self.user_shader {
            self.scene = None;
        }
    }

    fn ensure_scene(&mut self) {
        let (w, h) = (self.config.width, self.config.height);
        if self.scene.as_ref().is_some_and(|s| s.w == w && s.h == h) {
            return;
        }
        let Some(post) = &self.post else { return };
        let tex = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("scene"),
            size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: self.config.format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let view = tex.create_view(&wgpu::TextureViewDescriptor::default());
        let bind = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("post"),
            layout: &post.bgl,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: post.ubo.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&view) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(&post.sampler) },
            ],
        });
        self.scene = Some(Scene { view, bind, w, h });
        self.prev = None;
    }

    fn encode_pass(&self, enc: &mut wgpu::CommandEncoder, view: &wgpu::TextureView, clear: [f32; 4], n: u32, clear_first: bool, scissor: Option<[u32; 4]>) {
        let load = if clear_first {
            wgpu::LoadOp::Clear(wgpu::Color { r: clear[0] as f64, g: clear[1] as f64, b: clear[2] as f64, a: clear[3] as f64 })
        } else {
            wgpu::LoadOp::Load
        };
        let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: None,
            color_attachments: &[Some(wgpu::RenderPassColorAttachment { view, depth_slice: None, resolve_target: None, ops: wgpu::Operations { load, store: wgpu::StoreOp::Store } })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        if let Some([x, y, w, h]) = scissor {
            pass.set_scissor_rect(x, y, w, h);
        }
        pass.set_vertex_buffer(0, self.instances.slice(..));
        let _ = n;
        for &(run, start, count) in &self.runs {
            match run {
                Run::Mask => {
                    pass.set_pipeline(&self.pipeline);
                    pass.set_bind_group(0, &self.bind_group, &[]);
                }
                Run::Colour => {
                    pass.set_pipeline(&self.pipeline_color);
                    pass.set_bind_group(0, &self.bind_color, &[]);
                }
                Run::Image(id) => {
                    let Some(img) = self.images.get(&id) else { continue };
                    pass.set_pipeline(&self.pipeline_image);
                    pass.set_bind_group(0, &img.bind, &[]);
                }
            }
            pass.draw(0..4, start..start + count);
        }
    }
}

/// Loads the configured shader file into `g`; a bad file is reported on stderr and the previous shader (or none) stays.
pub fn apply_shader(g: &mut Gpu, path: &str) {
    if path.is_empty() {
        let _ = g.set_shader(None);
        return;
    }
    // A bad file leaves the previously working shader in place (`set_shader` keeps its state on error).
    if let Err(e) = crate::shader::load(path).and_then(|src| g.set_shader(Some(&src))) {
        eprintln!("termira: appearance.shader ignored (keeping the previous one): {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn adapter(name: &str, vendor: u32, device: u32, t: wgpu::DeviceType, backend: wgpu::Backend) -> wgpu::AdapterInfo {
        wgpu::AdapterInfo {
            name: name.into(),
            vendor,
            device,
            device_type: t,
            device_pci_bus_id: String::new(),
            driver: String::new(),
            driver_info: String::new(),
            backend,
            subgroup_min_size: 32,
            subgroup_max_size: 32,
            transient_saves_memory: None,
            limit_bucket: None,
        }
    }

    fn best<'a>(list: &'a [(wgpu::AdapterInfo, bool)], want_alpha: bool, pick: &GpuPick, display: &[(u32, u32)]) -> &'a str {
        &list.iter().max_by_key(|(i, t)| adapter_rank(i, *t, want_alpha, pick, display)).map(|(i, _)| i).unwrap().name
    }

    #[test]
    fn the_gpu_driving_the_screen_wins() {
        use wgpu::{Backend::*, DeviceType::*};
        let nv = adapter("NVIDIA GeForce", 0x10de, 0x2c05, DiscreteGpu, Vulkan);
        let amd = adapter("AMD Radeon (RADV)", 0x1002, 0x13c0, IntegratedGpu, Vulkan);
        let nv_gl = adapter("NVIDIA GeForce/PCIe", 0x10de, 0x2c05, Other, Gl);
        let list = [(amd.clone(), true), (nv.clone(), true), (nv_gl, false)];
        assert_eq!(best(&list, true, &GpuPick::Auto, &[(0x10de, 0x2c05)]), "NVIDIA GeForce");
        // Screen on the integrated GPU (laptop): it is used, the discrete one would cost a copy.
        assert_eq!(best(&list, true, &GpuPick::Auto, &[(0x1002, 0x13c0)]), "AMD Radeon (RADV)");
        // Unknown screen: discrete before integrated, Vulkan before GL.
        assert_eq!(best(&list, false, &GpuPick::Auto, &[]), "NVIDIA GeForce");
        // The setting wins over everything.
        assert_eq!(best(&list, true, &GpuPick::Integrated, &[(0x10de, 0x2c05)]), "AMD Radeon (RADV)");
        assert_eq!(best(&list, true, &GpuPick::parse("radv"), &[(0x10de, 0x2c05)]), "AMD Radeon (RADV)");
        // Unknown screen and a translucent window wanted: the adapter that can show it.
        let list = [(adapter("NVIDIA X11", 0x10de, 1, DiscreteGpu, Vulkan), false), (amd, true)];
        assert_eq!(best(&list, true, &GpuPick::Auto, &[]), "AMD Radeon (RADV)");
        assert_eq!(best(&list, false, &GpuPick::Auto, &[]), "NVIDIA X11");
        let _ = nv;
    }

    #[test]
    fn pick_parses_the_setting() {
        assert_eq!(GpuPick::parse(" Auto "), GpuPick::Auto);
        assert_eq!(GpuPick::parse(""), GpuPick::Auto);
        assert_eq!(GpuPick::parse("DISCRETE"), GpuPick::Discrete);
        assert_eq!(GpuPick::parse("RTX 5070"), GpuPick::Named("rtx 5070".into()));
    }

    #[test]
    fn surface_format_keeps_eight_bits_of_alpha() {
        use wgpu::TextureFormat::*;
        assert_eq!(pick_format(&[Rgb10a2Unorm, Bgra8UnormSrgb, Bgra8Unorm]), Bgra8Unorm);
        assert_eq!(pick_format(&[Rgb10a2Unorm, Rgba8UnormSrgb, Rgba8Unorm]), Rgba8Unorm);
        assert_eq!(pick_format(&[Bgra8UnormSrgb, Rgb10a2Unorm]), Rgb10a2Unorm);
        assert_eq!(pick_format(&[Bgra8UnormSrgb]), Bgra8UnormSrgb);
    }

    #[test]
    fn alpha_mode_prefers_premultiplied_and_falls_back_to_opaque() {
        use wgpu::CompositeAlphaMode::*;
        assert_eq!(pick_alpha(&[Opaque, PreMultiplied]), PreMultiplied);
        assert_eq!(pick_alpha(&[Opaque, Inherit]), Inherit);
        assert_eq!(pick_alpha(&[Opaque, PostMultiplied]), PostMultiplied);
        assert_eq!(pick_alpha(&[Opaque]), Opaque);
    }

    #[test]
    fn display_gpu_from_a_fake_sysfs() {
        let root = std::env::temp_dir().join(format!("termira-drm-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let card = |n: &str, v: &str, d: &str, boot: &str| {
            let dev = root.join(n).join("device");
            std::fs::create_dir_all(&dev).unwrap();
            std::fs::write(dev.join("vendor"), v).unwrap();
            std::fs::write(dev.join("device"), d).unwrap();
            std::fs::write(dev.join("boot_vga"), boot).unwrap();
        };
        let conn = |n: &str, st: &str| {
            std::fs::create_dir_all(root.join(n)).unwrap();
            std::fs::write(root.join(n).join("status"), st).unwrap();
        };
        card("card0", "0x1002\n", "0x13c0\n", "0\n");
        card("card1", "0x10de\n", "0x2c05\n", "1\n");
        conn("card0-HDMI-A-1", "disconnected\n");
        // No screen reported yet: the boot GPU.
        assert_eq!(display_gpus_in(&root), vec![(0x10de, 0x2c05)]);
        conn("card0-DP-2", "connected\n");
        assert_eq!(display_gpus_in(&root), vec![(0x1002, 0x13c0)]);
        conn("card1-DP-1", "connected\n");
        assert_eq!(display_gpus_in(&root), vec![(0x1002, 0x13c0), (0x10de, 0x2c05)]);
        let _ = std::fs::remove_dir_all(&root);
        assert!(display_gpus_in(&root).is_empty());
    }

    fn rect(x: i32, y: i32, w: i32, h: i32, a: u8) -> DrawCmd {
        DrawCmd::Rect { x, y, w, h, rgba: [0, 0, 0, a] }
    }

    #[test]
    fn a_change_outside_the_window_is_not_an_inverted_rect() {
        let bg = rect(0, 0, 100, 50, 255);
        let old = [bg, rect(500, 500, 10, 10, 255)];
        let new = [bg, rect(600, 600, 10, 10, 255)];
        assert_eq!(damage_between(&old, &new, 100, 50), Damage::Full);
        let (a, b) = ([bg, rect(-20, -20, 10, 10, 255)], [bg, rect(-30, -30, 10, 10, 255)]);
        assert_eq!(damage_between(&a, &b, 100, 50), Damage::Full);
    }

    #[test]
    fn a_change_inside_the_window_is_clamped() {
        let bg = rect(0, 0, 100, 50, 255);
        let old = [bg];
        let new = [bg, rect(90, 40, 30, 30, 255)];
        assert_eq!(damage_between(&old, &new, 100, 50), Damage::Rect { x0: 90, y0: 40, x1: 100, y1: 50 });
        assert_eq!(damage_between(&new, &new, 100, 50), Damage::Nothing);
    }
}
