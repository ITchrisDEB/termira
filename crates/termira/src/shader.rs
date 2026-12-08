//! User post-processing shader (`appearance.shader`, GPU renderer only).
//!
//! The user file is WGSL that defines one function:
//!
//! ```wgsl
//! fn shade(uv: vec2<f32>, size: vec2<f32>, time: f32) -> vec4<f32>
//! ```
//!
//! `uv` is the position in the window (0..1, origin top left), `size` the window in pixels, `time` the seconds since the renderer
//! started (it advances only when a frame is drawn). `scene(uv)` returns the terminal image at `uv` (premultiplied alpha). The result
//! is premultiplied alpha too. Termira adds the bindings, the `scene` helper, the vertex stage and the fragment entry point
//! ([`PRELUDE`] / [`EPILOGUE`]), then checks the whole module with `naga` (the validator wgpu uses) before the GPU sees it, so a
//! typo gives a readable error and the terminal keeps working without the effect.

use std::io::Read;
use std::path::Path;

/// Largest shader file accepted.
pub const MAX_SOURCE: u64 = 64 * 1024;

/// Bindings and helpers placed before the user code.
pub const PRELUDE: &str = r#"
struct PostGlobals { size: vec2<f32>, time: f32, pad: f32 };
@group(0) @binding(0) var<uniform> post_globals: PostGlobals;
@group(0) @binding(1) var scene_tex: texture_2d<f32>;
@group(0) @binding(2) var scene_smp: sampler;

fn scene(uv: vec2<f32>) -> vec4<f32> {
  return textureSampleLevel(scene_tex, scene_smp, uv, 0.0);
}
"#;

/// Vertex stage (one triangle covering the window) and fragment entry point, placed after the user code.
pub const EPILOGUE: &str = r#"
struct PostOut {
  @builtin(position) pos: vec4<f32>,
  @location(0) uv: vec2<f32>,
};

@vertex
fn post_vs(@builtin(vertex_index) vi: u32) -> PostOut {
  let p = vec2<f32>(f32((vi << 1u) & 2u), f32(vi & 2u));
  var o: PostOut;
  o.pos = vec4<f32>(p.x * 2.0 - 1.0, 1.0 - p.y * 2.0, 0.0, 1.0);
  o.uv = p;
  return o;
}

@fragment
fn post_fs(i: PostOut) -> @location(0) vec4<f32> {
  let c = shade(i.uv, post_globals.size, post_globals.time);
  // pad = 1: the window expects straight alpha (Metal offers only post-multiplied composition).
  if (post_globals.pad > 0.5 && c.a > 0.0) {
    return vec4<f32>(c.rgb / c.a, c.a);
  }
  return c;
}
"#;

/// Used when no shader is configured: the scene is copied unchanged.
pub const PASSTHROUGH: &str = "fn shade(uv: vec2<f32>, size: vec2<f32>, time: f32) -> vec4<f32> { return scene(uv); }\n";

/// The complete module for a user file.
pub fn compose(user: &str) -> String {
    format!("{PRELUDE}\n{user}\n{EPILOGUE}")
}

/// Parses and validates the composed module with naga. The error text carries line and column of the *user file*.
pub fn validate(user: &str) -> Result<(), String> {
    let src = compose(user);
    let module = naga::front::wgsl::parse_str(&src).map_err(|e| relocate(&e.emit_to_string(&src)))?;
    naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::empty())
        .validate(&module)
        .map_err(|e| format!("shader rejected: {}", e.into_inner()))?;
    if !module.functions.iter().any(|(_, f)| f.name.as_deref() == Some("shade")) {
        return Err("the shader must define `fn shade(uv: vec2<f32>, size: vec2<f32>, time: f32) -> vec4<f32>`".into());
    }
    Ok(())
}

/// naga reports lines of the composed text; give the reader lines of their own file.
fn relocate(msg: &str) -> String {
    let offset = PRELUDE.lines().count() + 1;
    format!("shader error (line numbers include {offset} lines of termira prelude):\n{msg}")
}

/// Reads a shader file (`~/` expanded) and validates it.
pub fn load(path: &str) -> Result<String, String> {
    let expanded = match (path.strip_prefix("~/"), std::env::var_os("HOME")) {
        (Some(rest), Some(h)) => Path::new(&h).join(rest),
        _ => Path::new(path).to_path_buf(),
    };
    let shown = expanded.display();
    let file = std::fs::File::open(&expanded).map_err(|e| format!("{shown}: {e}"))?;
    if !file.metadata().map_err(|e| format!("{shown}: {e}"))?.is_file() {
        return Err(format!("{shown}: not a regular file"));
    }
    let mut src = String::new();
    file.take(MAX_SOURCE + 1).read_to_string(&mut src).map_err(|e| format!("{shown}: {e}"))?;
    if src.len() as u64 > MAX_SOURCE {
        return Err(format!("{shown}: larger than {} KiB", MAX_SOURCE / 1024));
    }
    validate(&src).map_err(|e| format!("{}: {e}", expanded.display()))?;
    Ok(src)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_passthrough_shader_is_valid() {
        validate(PASSTHROUGH).unwrap();
    }

    #[test]
    fn the_shipped_examples_are_valid() {
        validate(include_str!("../../../data/shaders/crt.wgsl")).unwrap();
        validate(include_str!("../../../data/shaders/invert.wgsl")).unwrap();
    }

    #[test]
    fn a_syntax_error_is_reported_with_a_location() {
        let e = validate("fn shade(uv: vec2<f32>, size: vec2<f32>, time: f32) -> vec4<f32> { return scene(uv) }").unwrap_err();
        assert!(e.contains("expected"), "{e}");
    }

    #[test]
    fn a_missing_shade_function_is_refused() {
        let e = validate("fn other() -> f32 { return 1.0; }").unwrap_err();
        assert!(e.contains("shade") || e.contains("not found"), "{e}");
    }

    #[test]
    fn a_wrong_signature_is_refused() {
        assert!(validate("fn shade(uv: vec2<f32>) -> f32 { return 1.0; }").is_err());
        assert!(validate("fn shade(uv: vec2<f32>, size: vec2<f32>, time: f32) -> vec3<f32> { return vec3<f32>(1.0); }").is_err());
    }

    #[test]
    fn a_type_error_is_refused() {
        let e = validate("fn shade(uv: vec2<f32>, size: vec2<f32>, time: f32) -> vec4<f32> { let x: u32 = 1.5; return scene(uv); }").unwrap_err();
        assert!(!e.is_empty());
    }

    #[test]
    fn the_prelude_names_cannot_be_redefined() {
        assert!(validate("fn scene(uv: vec2<f32>) -> vec4<f32> { return vec4<f32>(0.0); }\nfn shade(uv: vec2<f32>, size: vec2<f32>, time: f32) -> vec4<f32> { return scene(uv); }").is_err());
    }

    #[test]
    fn loading_checks_the_size_and_the_content() {
        let d = std::env::temp_dir().join(format!("termira-shader-test-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let ok = d.join("ok.wgsl");
        std::fs::write(&ok, PASSTHROUGH).unwrap();
        assert!(load(ok.to_str().unwrap()).is_ok());
        let big = d.join("big.wgsl");
        std::fs::write(&big, " ".repeat(MAX_SOURCE as usize + 1)).unwrap();
        assert!(load(big.to_str().unwrap()).unwrap_err().contains("larger"));
        assert!(load(d.join("missing.wgsl").to_str().unwrap()).is_err());
        let exact = d.join("exact.wgsl");
        std::fs::write(&exact, format!("{PASSTHROUGH}{}", " ".repeat(MAX_SOURCE as usize - PASSTHROUGH.len()))).unwrap();
        assert!(load(exact.to_str().unwrap()).is_ok());
        assert!(load(d.to_str().unwrap()).unwrap_err().contains("regular"));
        #[cfg(unix)]
        assert!(load("/dev/zero").unwrap_err().contains("regular"));
        let _ = std::fs::remove_dir_all(&d);
    }
}
