// One triangle that covers the whole target, for passes that work on every pixel.

struct ScreenOut {
    @builtin(position) position: vec4<f32>,
    // Where the pixel is on the target: -1 to 1, up positive, as clip space has it.
    @location(0) screen: vec2<f32>,
    // The same as a texture coordinate: 0 to 1, down positive.
    @location(1) uv: vec2<f32>,
}

@vertex
fn vs_screen(@builtin(vertex_index) index: u32) -> ScreenOut {
    let p = vec2<f32>(f32((index << 1u) & 2u), f32(index & 2u));
    var out: ScreenOut;
    out.screen = p * 2.0 - 1.0;
    out.position = vec4<f32>(out.screen, 0.0, 1.0);
    out.uv = vec2<f32>(p.x, 1.0 - p.y);
    return out;
}
