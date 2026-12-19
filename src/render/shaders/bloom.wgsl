// The bloom's chain, after the game's BloomCutoff (bloomcutoff.hlsl) and BrightPassPS (brightpass.hlsl): the picture's
// parts brighter than the cutoff, at half size, then each mip a 4×4 average of the one before. `present` gathers them.
#include "screen"

struct Bloom {
    // x: the cutoff, y: the intensity.
    cut: vec4<f32>,
}

@group(0) @binding(0) var source: texture_2d<f32>;
@group(0) @binding(1) var source_sampler: sampler;
@group(0) @binding(2) var<uniform> bloom: Bloom;

// What is over the cutoff by the mean of its channels, times the intensity, scales the colour.
@fragment
fn fs_cutoff(in: ScreenOut) -> @location(0) vec4<f32> {
    let c = textureSampleLevel(source, source_sampler, in.uv, 0.0).rgb;
    let luminance = (c.r + c.g + c.b) / 3.0;
    return vec4<f32>(c * max(0.0, luminance - bloom.cut.x) * bloom.cut.y, 1.0);
}

// Four bilinear taps a texel off the middle each way: the average of the 4×4 texels around it.
@fragment
fn fs_down(in: ScreenOut) -> @location(0) vec4<f32> {
    let texel = 1.0 / vec2<f32>(textureDimensions(source));
    var sum = vec3<f32>(0.0);
    for (var i = 0; i < 4; i++) {
        let offset = vec2<f32>(select(-1.0, 1.0, (i & 1) == 1), select(-1.0, 1.0, (i & 2) == 2));
        sum += textureSampleLevel(source, source_sampler, in.uv + offset * texel, 0.0).rgb;
    }
    return vec4<f32>(sum * 0.25, 1.0);
}
