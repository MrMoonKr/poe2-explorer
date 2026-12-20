// Lays the effects drawn at half size (`effect` with LOW_RES) over the picture: the colour they gathered, over what
// is behind them dimmed by how much of it still shows through, which the half-size picture keeps in its alpha.
#include "screen"

@group(0) @binding(0) var gathered: texture_2d<f32>;
@group(0) @binding(1) var gathered_sampler: sampler;

// Blended as colour + behind × alpha, the picture's own alpha kept.
@fragment
fn fs_main(in: ScreenOut) -> @location(0) vec4<f32> {
    return textureSampleLevel(gathered, gathered_sampler, in.uv, 0.0);
}
