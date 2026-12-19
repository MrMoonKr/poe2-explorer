// The picture's background: a gradient from the bottom colour to the top one.
#include "frame"
#include "colour"
#include "screen"

@fragment
fn fs_main(in: ScreenOut) -> @location(0) vec4<f32> {
    let t = smoothstep(0.0, 1.0, in.screen.y * 0.5 + 0.5);
    return vec4<f32>(to_linear(mix(frame.backdrop_bottom.rgb, frame.backdrop_top.rgb, t)), 1.0);
}
