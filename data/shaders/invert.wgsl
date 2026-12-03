// Inverts the colours: the smallest useful shader. `scene(uv)` is the terminal image (premultiplied alpha).
fn shade(uv: vec2<f32>, size: vec2<f32>, time: f32) -> vec4<f32> {
  let c = scene(uv);
  return vec4<f32>((vec3<f32>(1.0) - c.rgb) * c.a, c.a);
}
