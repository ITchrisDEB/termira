// CRT look: scanlines, slight barrel distortion and vignette. Set `appearance.shader = "~/.config/termira/crt.wgsl"`.
// Written for termira (MIT); the technique is the classic scanline/vignette post effect.
fn shade(uv: vec2<f32>, size: vec2<f32>, time: f32) -> vec4<f32> {
  let c = uv * 2.0 - 1.0;
  let warped = c * (1.0 + 0.04 * dot(c, c));
  let p = warped * 0.5 + 0.5;
  if (p.x < 0.0 || p.x > 1.0 || p.y < 0.0 || p.y > 1.0) {
    return vec4<f32>(0.0, 0.0, 0.0, 1.0);
  }
  var col = scene(p);
  let line = 0.88 + 0.12 * sin(p.y * size.y * 3.14159);
  let vignette = 1.0 - 0.35 * dot(c, c) * 0.5;
  col = vec4<f32>(col.rgb * line * vignette, col.a);
  return col;
}
